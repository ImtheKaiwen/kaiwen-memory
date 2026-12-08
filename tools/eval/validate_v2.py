#!/usr/bin/env python3
"""Mechanical checks of a v2 evaluation set (eval/v2/CRITERIA.md): format, minimum counts,
a development split, second-annotator labels and overlap, and file hashes. It writes no data and no labels, and prints only
counts and identifiers, never record or query text, so the implementer may see its output
before the data is opened. Passing says nothing about the quality or independence of the set.

    python tools/eval/validate_v2.py HELDOUT.json --dev DEV.json --second LABELS.json
    python tools/eval/validate_v2.py --self-test
"""

import hashlib
import json
import sys

SCHEMA = "kaiwen-eval/1"
SET_KEYS = {"schema", "set", "provenance", "projects", "records", "queries"}
RECORD_KEYS = {"id", "lang", "title", "body", "project", "share", "ws", "status",
               "supersedes", "contradicts", "depends_on", "revised_from"}
QUERY_KEYS = {"id", "lang", "cat", "q", "rel", "to", "project", "as", "budget", "topics"}
LANGS = {"tr", "en", "mixed"}


def digests(path):
    """(SHA-256 of the file's bytes, SHA-256 with CRLF read as LF, as the harness computes it)."""
    with open(path, "rb") as f:
        raw = f.read()
    return (hashlib.sha256(raw).hexdigest(),
            hashlib.sha256(raw.replace(b"\r\n", b"\n")).hexdigest())


def unique_keys(pairs):
    # json.load would silently keep the last of two equal keys, hiding a conflicting label
    keys = [k for k, _ in pairs]
    if len(keys) != len(set(keys)):
        raise ValueError("duplicate key in a JSON object")
    return dict(pairs)


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f, object_pairs_hook=unique_keys)


def grade(value, allowed):
    return type(value) is int and value in allowed  # not True, not 1.0


def format_errors(data):
    errors = []
    if set(data) != SET_KEYS or data.get("schema") != SCHEMA:
        return [f"top level must be exactly {sorted(SET_KEYS)} with schema {SCHEMA}"]
    if not data["provenance"].strip():
        errors.append("empty provenance")
    records = {}
    for r in data["records"]:
        rid = r.get("id")
        if rid in records:
            errors.append(f"record {rid}: duplicate id")
        records[rid] = r
        if set(r) - RECORD_KEYS or not all(r.get(k) for k in ("id", "lang", "title", "body")):
            errors.append(f"record {rid}: unknown or missing field")
        if r.get("project") not in (None, *data["projects"]):
            errors.append(f"record {rid}: unknown project")
        if r.get("share") not in (None, "local_only", "trusted_agents", "shareable"):
            errors.append(f"record {rid}: unknown share")
    for rid, r in records.items():
        links = [r.get("supersedes"), r.get("contradicts"), *r.get("depends_on", [])]
        if any(x is not None and x not in records for x in links):
            errors.append(f"record {rid}: link to a missing record")
    seen = set()
    for q in data["queries"]:
        qid = q.get("id")
        if qid in seen:
            errors.append(f"query {qid}: duplicate id")
        seen.add(qid)
        if set(q) - QUERY_KEYS or not all(q.get(k) for k in ("id", "lang", "cat", "q")):
            errors.append(f"query {qid}: unknown or missing field")
            continue
        if q["lang"] not in LANGS:
            errors.append(f"query {qid}: language not in {sorted(LANGS)}")
        rel = q.get("rel")
        if rel is None or any(x not in records or not grade(g, (1, 2)) for x, g in rel.items()):
            errors.append(f"query {qid}: rel must map existing records to 1 or 2 (0 is omission)")
        for topic in q.get("topics", []):
            if any(x not in (rel or {}) for x in topic):
                errors.append(f"query {qid}: topic record not labelled relevant")
        if q["cat"] == "multi_topic" and len(q.get("topics", [])) < 2:
            errors.append(f"query {qid}: multi_topic needs at least two topics")
    return errors


def cells(data):
    """(name, count, minimum) for every cell the criteria give a minimum for."""
    lang = {r["id"]: r["lang"] for r in data["records"]}
    queries = data["queries"]

    def count(test):
        return sum(1 for q in queries if test(q))

    def crosses(q, source, target):
        return (q["cat"] == "cross_lingual" and q["lang"] == source
                and any(lang[x] == target for x in q["rel"]))

    return [
        ("held-out queries", len(queries), 300),
        ("records", len(data["records"]), 500),
        ("lang tr", count(lambda q: q["lang"] == "tr"), 60),
        ("lang en", count(lambda q: q["lang"] == "en"), 60),
        ("lang mixed", count(lambda q: q["lang"] == "mixed"), 30),
        ("cross tr>en", count(lambda q: crosses(q, "tr", "en")), 30),
        ("cross en>tr", count(lambda q: crosses(q, "en", "tr")), 30),
        *[(c, count(lambda q, c=c: q["cat"] == c), 30)
          for c in ("inflection", "synonym_paraphrase", "identifier", "multi_topic")],
    ]


def second_errors(heldout, second):
    if (not isinstance(second, dict) or set(second) != {"annotator", "labels"}
            or not isinstance(second["annotator"], str) or not second["annotator"].strip()
            or not isinstance(second["labels"], dict)):
        return ['second annotator file must be {"annotator": name, "labels": {query: {record: grade}}}']
    queries = {q["id"] for q in heldout["queries"]}
    records = {r["id"] for r in heldout["records"]}
    errors = []
    for qid, rel in second["labels"].items():
        if qid not in queries:
            errors.append(f"second annotator: unknown query {qid}")
        if not isinstance(rel, dict):
            errors.append(f"second annotator: query {qid}: labels must be an object")
            continue
        for rid, g in rel.items():
            if rid not in records:
                errors.append(f"second annotator: query {qid}: unknown record {rid}")
            if not grade(g, (0, 1, 2)):
                errors.append(f"second annotator: query {qid}: record {rid}: grade not 0, 1 or 2")
    return errors


def agreement(data, second):
    """Overlap share and exact agreement of grades 0..2 over every pair either annotator marked."""
    first = {q["id"]: q["rel"] for q in data["queries"]}
    other = second["labels"]
    pairs = [(first[q].get(r, 0), other[q].get(r, 0))
             for q in other if q in first for r in set(first[q]) | set(other[q])]
    share = len(set(other) & set(first)) / len(first) if first else 0.0
    exact = sum(a == b for a, b in pairs) / len(pairs) if pairs else None
    return share, len(pairs), exact


def check(heldout, dev=None, second=None):
    errors = format_errors(heldout)
    if errors:
        return errors, []
    lines = []
    for name, got, need in cells(heldout):
        lines.append(f"{name}: {got} (minimum {need})")
        if got < need:
            errors.append(f"{name}: {got} < {need}")
    if dev is None:
        errors.append("no development split (required for acceptance)")
    else:
        bad = format_errors(dev)
        errors += [f"dev: {e}" for e in bad]
        if not bad:
            lines.append(f"development split: {len(dev['queries'])} queries")
            if not dev["queries"]:
                errors.append("dev: no queries")
            if dev["set"] == heldout["set"]:
                errors.append("dev: same set name as the held-out split")
            shared = {q["q"] for q in heldout["queries"]} & {q["q"] for q in dev["queries"]}
            if shared:
                errors.append(f"{len(shared)} query texts occur in both splits")
    if second is None:
        errors.append("no second-annotator labels (at least 20 % overlap required)")
    elif bad := second_errors(heldout, second):
        errors += bad
    else:
        share, pairs, exact = agreement(heldout, second)
        lines.append(f"second annotator: {share:.1%} of queries, {pairs} pairs, exact agreement "
                     + ("n/a" if exact is None else f"{exact:.1%}"))
        # Only marked pairs are compared, so agreement on unmarked records does not inflate it.
        if share < 0.20:
            errors.append(f"second annotator covers {share:.1%} < 20 %")
    return errors, lines


def self_test():
    data = {"schema": SCHEMA, "set": "t", "provenance": "synthetic self-test", "projects": [],
            "records": [{"id": "r1", "lang": "en", "title": "a", "body": "b"}],
            "queries": [{"id": "q1", "lang": "tr", "cat": "cross_lingual", "q": "x",
                         "rel": {"r1": 2}}]}
    assert format_errors(data) == []
    assert dict((n, c) for n, c, _ in cells(data))["cross tr>en"] == 1
    assert agreement(data, {"labels": {"q1": {"r1": 1}}}) == (1.0, 1, 0.0)
    errors, _ = check(data)
    assert any("held-out queries" in e for e in errors)
    assert any("second-annotator" in e for e in errors)
    assert any("development split" in e for e in errors)

    def labels(value):
        return {"annotator": "b", "labels": value}

    assert second_errors(data, labels({"q1": {"r1": 0}})) == []
    for bad in ([], {"labels": {}}, labels([]), labels({"q9": {}}), labels({"q1": []}),
                labels({"q1": {"r9": 1}}), labels({"q1": {"r1": 3}}), labels({"q1": {"r1": -1}}),
                labels({"q1": {"r1": "2"}}), labels({"q1": {"r1": 1.0}}),
                labels({"q1": {"r1": True}}), {"annotator": " ", "labels": {}}):
        assert second_errors(data, bad), bad
    try:
        json.loads('{"r1": 1, "r1": 2}', object_pairs_hook=unique_keys)
        raise AssertionError("duplicate key accepted")
    except ValueError:
        pass
    data["queries"][0]["rel"] = {"r1": True}
    assert format_errors(data)
    data["queries"][0]["rel"] = {"nope": 2}
    assert format_errors(data)
    print("self-test passed")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    paths = {}
    rest = list(argv)
    for flag in ("--dev", "--second"):
        if flag in rest:
            i = rest.index(flag)
            paths[flag] = rest[i + 1]
            del rest[i:i + 2]
    if len(rest) != 1:
        print(__doc__)
        return 2
    paths["heldout"] = rest[0]
    try:
        loaded = {k: load(v) for k, v in paths.items()}
        errors, lines = check(loaded["heldout"], loaded.get("--dev"), loaded.get("--second"))
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as e:
        # the exception text may quote data, so only its type is shown
        errors, lines = [f"unreadable or malformed input ({type(e).__name__})"], []
    for line in lines:
        print(line)
    for path in paths.values():
        name = path.replace(chr(92), "/").rsplit("/", 1)[-1]
        try:
            raw, normalised = digests(path)
        except OSError:
            continue
        print(f"{name}\n  sha256 raw bytes:        {raw}\n  sha256 newline-normalised: {normalised}")
    for e in errors[:50]:
        print(f"FAIL {e}")
    print(f"{len(errors)} problem(s)")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
