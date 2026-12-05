# Evaluation criteria and quality gates (frozen before measurement)

> **Status:** frozen with `data/manifest.json`; later milestones' gates are **recommendations**, not accepted · **Date:** 2026-12-06

Changing this file or any data file needs a new set version and a new manifest; results of different versions are not compared.

## Surfaces

| Surface | What is ranked | Strategies |
|---|---|---|
| `search` | recall results, in order | exact BM25 (default); `turkic_ascii` normalisation |
| `compile` | records selected into a context package, in selection order | exact (default); `prefix5`, `hybrid`, `fallback`; `turkic_ascii` |

Default budget 800 estimated tokens unless a query names one. `search` takes no budget; with a project it returns that project's records only, `compile` adds workspace-level ones.

## Eligibility (ground truth, independent of the product)

A record is **ineligible** for a query if it is in another workspace; outside the queried project (project queries; `compile` also admits workspace-level records); a project record, for `compile` without a project; archived, redacted, superseded, disputed or depending on a revised record; or not shareable to the recipient (`trusted`: `trusted_agents` or `shareable`; `external`: `shareable`). Old text of a revised record is never eligible. Relevant records must be eligible.

## Metrics

Over queries with at least one relevant record, unless said otherwise; K = 1, 3, 5.

| Metric | Definition |
|---|---|
| precision@K | relevant among the first K returned / min(K, returned); 0 if nothing returned |
| recall@K | relevant among the first K / relevant |
| MRR | 1 / rank of the first relevant, else 0 |
| nDCG@5 | gain 2^grade - 1, log2 discount, ideal over the labelled grades |
| identifier success | `identifier` queries with a grade-2 record at rank 1 |
| multi-topic coverage | `multi_topic` queries with at least one hit in every topic |
| cross-lingual | recall@5 and nDCG@5 of `cross_lingual`, per direction |
| abstention | queries with no relevant record that returned nothing |
| context precision / recall | relevant selected / selected; relevant selected / relevant (compile) |
| irrelevant records | selected or returned records that are not relevant, per query |
| violations | returned ineligible records, over **all** queries |
| interference | queries whose result order changes when the ineligible-for-everyone records are absent from the vault |

Always report per language (`tr`, `en`, `mixed`) and per category with query counts. A category under ten queries is reported as counts; a ratio from it supports no decision.

## M5-A acceptance

1. The harness runs from one command and two runs give identical quality figures.
2. Violations are **zero** for every strategy, surface and set.
3. Per-language and per-category baseline published; default retrieval unchanged.
4. Interference is measured and reported (no threshold: it is a baseline property).

## Recommended gates for later milestones

Against the exact baseline of the same set version, on the held-out set, same budget.

| Gate | Applies to | Condition |
|---|---|---|
| Q0 safety | every change | violations 0; interference not higher than baseline |
| Q1 identifiers | every channel or fusion change | identifier success not below baseline |
| Q2 dense channel | M5-D, M5-E | cross-lingual recall@5 at least baseline + 0.30 in **each** direction |
| Q3 fusion | M5-F | nDCG@5 at least baseline + 0.05 in each of `tr`, `en`, `mixed`; no category with ten or more queries lower by more than 0.05 |
| Q4 coverage and noise | M5-F | multi-topic coverage not lower; irrelevant records per query at most 1.2 times baseline; abstention not lower by more than 0.05 |
| Q5 latency | M5-D onward, 100 000 records, idle reference machine | warm p95: search under 50 ms, compile at most 150 ms, both without embedding inference; inference reported separately |
| Q6 cost | M5-B onward | commit p95 not higher than 1.2 times baseline; index and memory size reported |

## Comparing embedding models and strategies (M5-D, M5-E)

- Same set versions, budget, K, machine and build; at least five repetitions for timing; seed and commit recorded.
- Tune only on `dev`. Every held-out run is logged with its purpose; a set that has influenced a choice is no longer held out.
- Reference: the same model in FP32 with exact search. Report loss of every precision, dimension or index against it.
- Record model name, revision, checksum, licence, dimension, pooling, prompt template, chunking, runtime and kernels used.
- Report per language and direction, size on disk, memory, index build time and cold start. No average may hide a failing language.
- A held-out set by an independent author is required before a default changes.
