#!/usr/bin/env python3
"""Abstention, relevance and paired ranking metrics for recorded runs (docs/M5-F3-ABSTENTION-CONTRACT.md,
eval/v2/COMPARISON-PROTOCOL.md). It reads labels and a run; it selects nothing and writes no data.

    python tools/eval/relevance_metrics.py SET.json RUN.json [--against OTHER_RUN.json]
    python tools/eval/relevance_metrics.py --self-test

RUN.json: {"system": name, "queries": {query id: {
    "retrieval": "full" | "partial" | "unavailable",
    "delivered": [{"id": record, "role": "mandatory" | "support" | "optional"}],
    "rejected": [record, ...],          # optional candidates considered and turned down
    "ranked": [record, ...],            # retrieval order, for the paired ranking metrics
    "tokens": delivered tokens}}}
Every query of the set must be present: a missing one is an error, never a silent omission.
"""

import json
import math
import random
import sys

MIN_CELL = 10  # eval/V2-EVALUATION-WORKFLOW.md: smaller cells are reported as counts
ROLES = ("mandatory", "support", "optional")
RETRIEVAL = ("full", "partial", "unavailable")
SEED, DRAWS = 20261208, 2000


def wilson(k, n):
    """95 % Wilson score interval of a proportion."""
    z, p = 1.959963984540054, k / n
    d = 1 + z * z / n
    centre = (p + z * z / (2 * n)) / d
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return [round(max(0.0, centre - half), 4), round(min(1.0, centre + half), 4)]


def bootstrap(values, seed=SEED, draws=DRAWS):
    """95 % percentile interval of the mean, resampling queries. Deterministic."""
    rng, n = random.Random(seed), len(values)
    means = sorted(sum(values[rng.randrange(n)] for _ in range(n)) / n for _ in range(draws))
    return [round(means[int(0.025 * draws)], 4), round(means[int(0.975 * draws) - 1], 4)]


def proportion(k, n):
    out = {"count": k, "of": n}
    if n >= MIN_CELL:
        out.update(value=round(k / n, 4), ci95=wilson(k, n))
    return out


def mean(values):
    out = {"of": len(values), "total": round(sum(values), 4)}
    if len(values) >= MIN_CELL:
        out.update(value=round(sum(values) / len(values), 4), ci95=bootstrap(values))
    return out


def check_run(data, run):
    records = {r["id"] for r in data["records"]}
    queries = {q["id"] for q in data["queries"]}
    got = run["queries"]
    if set(got) != queries:
        raise ValueError(f"run has {len(set(got) - queries)} unknown and misses "
                         f"{len(queries - set(got))} queries")
    for qid, a in got.items():
        if a["retrieval"] not in RETRIEVAL:
            raise ValueError(f"query {qid}: retrieval")
        ids = [d["id"] for d in a["delivered"]]
        if len(ids) != len(set(ids)) or any(d["role"] not in ROLES for d in a["delivered"]):
            raise ValueError(f"query {qid}: duplicate record or unknown role")
        optional = {d["id"] for d in a["delivered"] if d["role"] == "optional"}
        if optional & set(a["rejected"]):
            raise ValueError(f"query {qid}: a record is both delivered and rejected")
        if not set(ids) | set(a["rejected"]) | set(a["ranked"]) <= records:
            raise ValueError(f"query {qid}: unknown record")
        if type(a["tokens"]) is not int or a["tokens"] < 0:
            raise ValueError(f"query {qid}: tokens")


def abstention(queries, run):
    """Metrics over one group of queries. Only OPTIONAL records decide relevance and abstention:
    mandatory records and dependency supports are delivered whatever retrieval says."""
    answerable = rejected_none = covered = false_abstain = rejected_answerless = 0
    relevant_optional = optional_total = 0
    rel_rejected = rel_candidates = irr_rejected = irr_candidates = 0
    noise, tokens = [], []
    for q in queries:
        a, rel = run["queries"][q["id"]], q["rel"]
        optional = [d["id"] for d in a["delivered"] if d["role"] == "optional"]
        delivered = [d["id"] for d in a["delivered"]]
        optional_total += len(optional)
        relevant_optional += sum(x in rel for x in optional)
        noise.append(sum(x not in rel for x in optional))
        tokens.append(a["tokens"])
        for x in optional:
            rel_candidates += x in rel
            irr_candidates += x not in rel
        for x in a["rejected"]:
            rel_candidates += x in rel
            irr_candidates += x not in rel
            rel_rejected += x in rel
            irr_rejected += x not in rel
        if rel:
            answerable += 1
            # an answer delivered in any role counts as covered
            covered += any(rel.get(x) == 2 for x in delivered)
            false_abstain += not optional
        else:
            rejected_none += 1
            rejected_answerless += not optional
    return {
        "queries": len(queries),
        "relevance_precision": proportion(relevant_optional, optional_total),
        "answerable_coverage": proportion(covered, answerable),
        "false_abstention": proportion(false_abstain, answerable),
        "no_answer_rejection": proportion(rejected_answerless, rejected_none),
        "relevant_candidates_rejected": proportion(rel_rejected, rel_candidates),
        "irrelevant_candidates_rejected": proportion(irr_rejected, irr_candidates),
        "noise_records_per_query": mean(noise),
        "delivered_tokens_per_query": mean(tokens),
    }


def report(data, run):
    check_run(data, run)
    groups = {}
    for q in data["queries"]:
        state = run["queries"][q["id"]]["retrieval"]
        # partial or unavailable retrieval is its own stratum, never counted as abstention
        keys = [f"retrieval:{state}"]
        if state == "full":
            keys += ["all", f"lang:{q['lang']}", f"cat:{q['cat']}"]
        for k in keys:
            groups.setdefault(k, []).append(q)
    return {"system": run["system"], "groups": {k: abstention(v, run) for k, v in
                                               sorted(groups.items())}}


def ndcg5(ranked, rel):
    def dcg(grades):
        return sum((2 ** g - 1) / math.log2(i + 2) for i, g in enumerate(grades[:5]))
    ideal = dcg(sorted(rel.values(), reverse=True))
    return dcg([rel.get(x, 0) for x in ranked]) / ideal


def recall5(ranked, rel):
    return sum(x in rel for x in ranked[:5]) / len(rel)


def mrr(ranked, rel):
    return next((1 / (i + 1) for i, x in enumerate(ranked) if x in rel), 0.0)


def paired(data, a, b):
    """a minus b per query with a relevant record, and the interval of the mean difference."""
    check_run(data, a)
    check_run(data, b)
    groups = {}
    for q in data["queries"]:
        if q["rel"]:
            for k in ("all", f"lang:{q['lang']}", f"cat:{q['cat']}"):
                groups.setdefault(k, []).append(q)
    out = {}
    for k, qs in sorted(groups.items()):
        out[k] = {name: mean([f(a["queries"][q["id"]]["ranked"], q["rel"])
                              - f(b["queries"][q["id"]]["ranked"], q["rel"]) for q in qs])
                  for name, f in (("ndcg@5", ndcg5), ("recall@5", recall5), ("mrr", mrr))}
    return {"difference": f"{a['system']} minus {b['system']}", "groups": out}


def self_test():
    def q(i, rel, cat="x"):
        return {"id": f"q{i}", "lang": "en", "cat": cat, "rel": rel}

    def answer(optional=(), rejected=(), mandatory=(), retrieval="full", ranked=(), tokens=0):
        delivered = ([{"id": x, "role": "optional"} for x in optional]
                     + [{"id": x, "role": "mandatory"} for x in mandatory])
        return {"retrieval": retrieval, "delivered": delivered, "rejected": list(rejected),
                "ranked": list(ranked), "tokens": tokens}

    data = {"records": [{"id": r} for r in ("a", "b", "m")],
            "queries": [q(1, {"a": 2}), q(2, {"a": 2}), q(3, {}), q(4, {}), q(5, {"a": 2})]}
    run = {"system": "s", "queries": {
        "q1": answer(["a", "b"], tokens=10, ranked=["a"]),
        "q2": answer(rejected=["a"], mandatory=["m"]),      # false abstention, mandatory stays
        "q3": answer(mandatory=["m"]),                      # rightly rejected
        "q4": answer(["b"]),                                # noise
        "q5": answer(retrieval="unavailable")}}             # its own stratum
    g = report(data, run)["groups"]
    full = g["all"]
    assert full["queries"] == 4 and g["retrieval:unavailable"]["queries"] == 1
    assert full["relevance_precision"] == {"count": 1, "of": 3}
    assert full["false_abstention"] == {"count": 1, "of": 2}
    assert full["no_answer_rejection"] == {"count": 1, "of": 2}
    assert full["relevant_candidates_rejected"] == {"count": 1, "of": 2}
    assert full["noise_records_per_query"] == {"of": 4, "total": 2}
    assert "value" not in full["answerable_coverage"]  # fewer than MIN_CELL
    assert wilson(5, 10) == [0.2366, 0.7634]
    assert bootstrap([1.0] * 20) == [1.0, 1.0] and bootstrap([0, 1] * 20) == bootstrap([0, 1] * 20)
    assert ndcg5(["b", "a"], {"a": 2}) < ndcg5(["a"], {"a": 2}) == 1.0
    assert paired(data, run, run)["groups"]["all"]["ndcg@5"]["total"] == 0
    for broken in ({"q1": run["queries"]["q1"]},
                   {**run["queries"], "q1": answer(["a"], rejected=["a"])},
                   {**run["queries"], "q1": answer(["zz"])}):
        try:
            check_run(data, {"system": "s", "queries": broken})
            raise AssertionError("accepted a broken run")
        except ValueError:
            pass
    print("self-test passed")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    if len(argv) not in (2, 4) or (len(argv) == 4 and argv[2] != "--against"):
        print(__doc__)
        return 2
    load = lambda p: json.load(open(p, encoding="utf-8"))
    data, run = load(argv[0]), load(argv[1])
    out = report(data, run)
    if len(argv) == 4:
        out["paired"] = paired(data, run, load(argv[3]))
    print(json.dumps(out, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
