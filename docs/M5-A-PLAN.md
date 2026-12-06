# M5-A: evaluation foundation (implementation plan)

> **Status:** prepared, **not implemented**; starts only on the maintainer's instruction · **Date:** 2026-12-06 · Base: `main` at `b26540c` (M4 merge)
>
> Implemented 2026-12-06; this is the plan as prepared. Results and differences: [M5-A report](reports/M5-A-EVALUATION-BASELINE.md) (data lives in `eval/`, harness in `crates/memory-storage/tests/m5_eval/`).

Scope is the M5-A row of the [M5 architecture](M5-ARCHITECTURE.md#11-milestones): frozen multilingual corpora, a harness and baseline numbers, so that later retrieval changes can be judged. Requirements: R-20, R-22 (evaluation part), M5-R1, M5-R3, M5-R4.

## Not in scope

No embedding, model, download, new runtime or inference. No index or schema change, no migration. No change to default retrieval, ranking or compilation. Nothing of M5-B or later. No live client or model turn. No performance certification (M7).

## Starting point

| Asset | What it gives | What it lacks |
|---|---|---|
| `crates/memory-storage/tests/retrieval_eval.rs` | production search and compilation at 800 tokens; strategies, guarantees | Turkish only; table printed, no stored result file; no MRR or nDCG |
| `crates/memory-storage/tests/data/retrieval_heldout_tr.json` | synthetic Turkish held-out set | same author as the code |
| `spikes/retrieval-validation/corpus/corpus.json` | Turkish and English records and queries | assistant-written, not reviewed by a native speaker |
| [M4-R2 evaluation](reports/M4-R2-RETRIEVAL-EVALUATION.md) | earlier figures | small sets; not per language beyond Turkish |

## Work items

| # | Deliverable | Allowed files | Done when |
|---|---|---|---|
| A1 | Corpus format: records, queries, graded relevance, language of each, category (identifier, inflection, cross-lingual, multi-topic, stale, withheld) and provenance of the set | `eval/` (new) | format documented; loader rejects unknown ids, duplicate ids and missing language |
| A2 | Synthetic Turkish, English and cross-lingual sets, split into development and frozen held-out | `eval/data/` | frozen files hashed in a committed manifest **before** the first run; a test fails if a hash changes |
| A3 | Metrics: precision and recall at k, MRR, nDCG, multi-topic coverage, identifier rank, stale and withheld inclusion, tokens | `eval/` or the test crate | each metric tested on hand-computed cases |
| A4 | Harness through the application service on temporary vaults, machine-readable output with commit, command, platform and set hashes | test or bin target; no production crate behaviour change | two runs on one commit give identical quality figures |
| A5 | Baseline report, per language and category, for the default and the existing experimental strategies | `docs/reports/` | published with commands and limits; no average hides a failing language |

## Acceptance

From the architecture: repeatable run; baseline published per language. In addition:

- zero stale, withheld or foreign-scope records in any strategy's results;
- default retrieval output unchanged;
- existing tests pass; CI runs the loader, metric and hash tests but no timing assertion;
- only synthetic or openly licensed data; no personal memories or transcripts.

## Decisions needed before starting

| Decision | Proposal |
|---|---|
| Who writes the held-out set | a person other than the harness author; otherwise label it "not independent", as before |
| Languages | Turkish and English, plus cross-lingual pairs between them |
| Openly licensed external data | none in M5-A; revisit in M5-E after licence review |
| Where the code lives | `eval/` for data, harness as a test target of `memory-storage`; no new dependency |
| Latency | record, do not gate |

## Known risks

- A set written by the implementer measures conformance more than quality.
- Small corpora give unstable figures; report counts beside ratios.
- Two intermittent test failures are open ([roadmap](../ROADMAP.md#deferred-reliability-issues)); a flaky run must not be read as a retrieval result.

## Rollback

Test and data files only; deleting them restores the previous state.
