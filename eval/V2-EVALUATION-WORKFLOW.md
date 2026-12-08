# Independent v2 evaluation workflow (preparation only)

> **Status:** prepared, **not run**; no v2 data exists. Changes no default. Complements [v2/CRITERIA.md](v2/CRITERIA.md); the frozen v1 datasets, manifest and raw results are not touched. · **Date:** 2026-12-06

No production embedding model, dimension, precision or retrieval default may be chosen from the v1 sets (small, written by the harness author). This file is the workflow that must have been followed before any such choice.

## 1. Roles and independence

- **Author** of queries and relevance judgements: a person or process that did not write the harness, did not see model outputs, and is named in the dataset manifest. Agent-generated text may be used only if the independent reviewer labels relevance blind to any system's ranking.
- **Reviewer** (second person): labels at least 20 % of the held-out queries ([criteria](v2/CRITERIA.md)) without seeing the first labels; the disagreement rate is reported.
- **Operator** runs the harness; may not edit data after freezing.

## 2. Dataset requirements

- Turkish, English, mixed-language and cross-lingual queries, at least **ten queries per reported cell**; no cell with fewer is reported as a number.
- Synthetic or explicitly permitted content only; no real private memory, transcripts or credentials; the manifest records the provenance of every file and the licence of any text taken from elsewhere.
- Interference records per [v2/CRITERIA.md](v2/CRITERIA.md): other workspace, out-of-scope project, archived, redacted, superseded, disputed, stale, unpermitted privacy, old revisions, per recipient.
- Hard negatives, near-duplicates, long and short records, and records whose only relevant part sits in a later chunk.

## 3. Freezing

1. Write data; compute SHA-256 of every file; commit the manifest (`eval/data/v2/manifest.json`) in its own commit.
2. A held-out split is fixed by the author before any system runs. Development runs may use the dev split only; **the held-out split is run once per change set, and every run is logged** (commit, configuration hash, result file).
3. After freezing, a change to any dataset file means a new version (v3), never an edit.

## 4. Runs

- Systems compared, in this order: the exact FP32 reference (existing E5 Small), then candidates in the order of the [M5-E plan](../docs/M5-E-PLAN.md) (E5 Small INT8 / ONNX Runtime, Granite Embedding 97M Multilingual R2, E5 Base, Qwen3-Embedding-0.6B, others justified in writing). Each is its own embedding space; spaces are never mixed in one index.
- Every approximate or quantized representation is compared with the **exact FP32 result** (recall@K of the true top-K and the first lost member), not only with relevance labels.
- Metrics: those of v1 plus interference (zero tolerance), latency (query embedding reported separately from vector search), index bytes, process memory, build throughput. Each from a clean commit with the `uncommitted_changes` flag recorded.
- Raw per-query results are kept (`docs/reports/data/`), including failures and timeouts; nothing is dropped.

## 5. Decision

A model, dimension or default is proposed only when: the v2 criteria are met on the held-out split, every cell with enough queries is reported with its interval, interference is zero, the licence and redistribution terms are confirmed, and the maintainer approves in writing. M5-E may prepare this workflow but may not declare a winner.

## 6. Not allowed here

Paid APIs, live agent runs, a million-record workload, tuning on held-out data, and any download of a model or native runtime without a separate approval.
