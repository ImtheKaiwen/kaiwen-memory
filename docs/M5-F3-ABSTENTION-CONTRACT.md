# M5-F3 preparation: abstention and relevance evaluation contract

> **Status:** contract and tooling only. **No rejection or abstention rule is implemented, proposed or tuned**, and nothing has been measured against this contract. · **Date:** 2026-12-08

## What is being decided

| Term | Meaning |
|---|---|
| Candidate-level rejection | one optional candidate is judged not relevant enough and is left out |
| Query-level abstention | **no optional candidate** is delivered; the package may still carry mandatory material |
| Mandatory memory | pinned; delivered by the compiler's rules, never ranked away, rejected or counted as noise |
| Dependency support | delivered because a chosen record needs it; judged with that record, not on its own relevance |
| Optional candidate | everything retrieval offers; the only thing a relevance rule may touch |
| Partial retrieval | a channel is incomplete (records without a usable vector) |
| Unavailable retrieval | a channel did not run; the answer is a fallback. **Not** an abstention and not evidence that nothing is relevant |

## Rules any later proposal must keep

- A first rank is not evidence of relevance: nearest-neighbour search returns something for every query.
- A cosine score is a number of one model, one template and one corpus, not a probability. A threshold belongs to an embedding space, is never carried to another, and needs its own calibration data.
- BM25 values are not comparable across queries or corpora.
- A rule is fixed on development data, written down, and then measured once on held-out data.
- Decisions use eligible records only; a hidden record changes no decision (interference test required).
- Abstaining is a normal result, not an error; the budget is not filled to use it.

## Measures

Over queries answered with **full** retrieval; partial and unavailable runs are separate strata.

| Measure | Definition |
|---|---|
| Relevance precision | relevant optional records delivered / optional records delivered |
| Answerable-query coverage | answerable queries with a grade-2 record delivered, in any role / answerable |
| False abstention | answerable queries with no optional record / answerable |
| No-answer rejection | queries without a relevant record that got no optional record / such queries |
| Relevant and irrelevant candidates rejected | each over the candidates of that kind |
| Context noise | irrelevant optional records per query |
| Delivered tokens | per query, everything delivered |

Proportions carry Wilson 95 % intervals, means bootstrap intervals (fixed seed, resampling queries); a cell under 10 is reported as counts. No single number combines coverage and rejection: both are always shown. Queries of one author on one corpus are not independent samples of real use, so the intervals understate uncertainty.

## Acceptance of a future rule

To be set by the maintainer **before** held-out data is opened: the largest tolerated false abstention and the smallest wanted no-answer rejection, per language. This document proposes no numbers; there is no data to base them on.

## Tooling

`python tools/eval/relevance_metrics.py SET.json RUN.json` ( `--self-test` uses synthetic cases that check the arithmetic; they are **not** quality evidence, and the self-test is not part of CI). No product code writes this run format yet.
