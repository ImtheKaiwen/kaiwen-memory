# M5-F first slice: fusion foundation

> **Status:** experimental, internal; for review. No default, adapter or compiler change. · **Date:** 2026-12-08 · **Code measured:** `eaf12979026abd45bf341f249ba39cc2de9a234f`

## What was built

`search_fused` ([ADR-0050](../adr/0050-experimental-rank-fusion.md)): both channels in one read transaction, reciprocal rank fusion with `k` = 60 over 50 candidates each, switchable identifier protection, marked lexical fallback. Policies for a later compiler wiring: [M5-F-FUSION-POLICIES](../M5-F-FUSION-POLICIES.md).

## Development results (dev-v1 only)

**These do not select anything.** 38 records and 42 queries written by the same agent as the harness; 33 queries have a relevant record. With 38 records the 50-candidate depth never cuts anything, so candidate limits are not exercised. heldout-v1 was not used for quality. Raw results: [data](data/m5f-fusion-dev.json).

Ranking:

| System | Recall@5 | nDCG@5 | MRR | Identifier at rank 1 |
|---|---|---|---|---|
| BM25 | 0.788 | 0.770 | 0.765 | 4/4 |
| Dense E5 Small | 1.000 | 0.955 | 0.940 | 4/4 |
| Dense Granite | 0.970 | 0.938 | 0.939 | 3/4 |
| Fused BM25 + E5 | 0.909 | 0.897 | 0.907 | 4/4 |
| Fused BM25 + Granite | 0.939 | 0.892 | 0.889 | 4/4 |

Top five used as if it were context (no budget, closure or compiler rules), and the existing compiler:

| System | Context precision | Irrelevant per query | Abstained (of 9) | Multi-topic |
|---|---|---|---|---|
| BM25 top 5 | 0.410 | 1.57 | 3 | 2/2 |
| Dense E5 top 5 | 0.242 | 3.88 | 0 | 2/2 |
| Dense Granite top 5 | 0.236 | 3.91 | 0 | 2/2 |
| Fused E5 top 5 | 0.224 | 3.95 | 0 | 2/2 |
| Fused Granite top 5 | 0.230 | 3.93 | 0 | 2/2 |
| Compiler (BM25), full selection, 800 tokens | 0.256 | 2.83 | 2 | 2/2 |

**Plain RRF is worse than dense alone here, and no better than BM25 at keeping context clean.** The losses are paraphrase and cross-lingual queries: BM25 matches common words, those records appear in both channels, and they pass the right record that only the dense channel ranks first. English to Turkish (2 queries) drops from recall 1.0 dense to 0.0 fused with E5 and 0.5 with Granite. Fusion helps in places: Granite's identifier and short-query misses disappear when fused. Cells this small are anecdotes, not rates. No weight or threshold was changed after seeing these numbers.

Identifier protection changed no top five on dev-v1: plain fusion already placed those four first. Its effect is shown only by a constructed test.

## Tests

| Check | Result |
|---|---|
| Differential against an independent RRF of the public lexical and dense searches; prefixes, determinism, limit | pass |
| Identifier protection on and off | pass |
| Isolation: private, other project and workspace, archived, superseded records change nothing | pass |
| Fallbacks: space mismatch, embedder busy, no active space; incomplete index policy | pass |
| A commit between the two channels is seen by neither | pass |
| Both frozen sets, fake embedder: no ineligible record returned, no forbidden record, no interference against a clean vault with the same revision history, deterministic | pass |

Commands: `cargo fmt --all`; `cargo clippy --workspace --all-targets --locked -- -D warnings`, also with the `candle` feature; `cargo test --locked -p memory-storage --test m5f_fusion` (6 passed); `cargo test --locked -p memory-inference --test m5f_fusion_eval`; `retrieval_eval` (3 passed, 1 ignored); `python tools/eval/validate_v2.py --self-test`. The dev report: `m5f_fusion_eval` with `--features candle --release -- --ignored real_models_dev_report` and both package paths.

The interference test first failed: the clean vault created revised records directly with their final text, changing the commit order, and so the tie order, of visible records. Not a leak. It now replays the same revisions, as CRITERIA requires.

## Independent v2

[Authoring instructions](../../eval/v2/AUTHORING.md) and a validator (`tools/eval/validate_v2.py`: format, minimum counts, second-annotator overlap, hashes; self-test not part of CI). No data or labels were written. The workflow file's 10 % reviewer sample was raised to the 20 % of CRITERIA (maintainer instruction); CRITERIA is unchanged. The validator also checks second-annotator ids and grades, requires a development split and prints raw and newline-normalised hashes.

## Remaining risks

- No abstention; context noise is high with any dense channel.
- Tie order becomes a score difference in RRF.
- Compiler, receipt and replay behaviour with fusion is undesigned in code and untested.
- No latency, memory or large-vault measurement of the fused path; no end-to-end deadline.
- **New, unresolved:** at `5112769` (run 48085447773) the Ubuntu job failed `online_backup_during_writes_restores_to_an_isolated_directory` (M0-A spike, `storage.rs:803`, "operation records survive backup/restore"); this PR does not touch that crate; Windows and macOS passed. Hypothesis, not shown: the backup was taken before the concurrent writer committed the key the test replays (it only sleeps 200 ms). The log cannot rule out a lost operation record. Test unchanged; later Ubuntu tests did not run in that job; a passing later run does not resolve it.
- Follow-up on that failure (2026-12-08): delaying the writer reproduced the same assertion at the same line, so the test could take its backup before any write was acknowledged. The test now waits for the first acknowledgement, keeps writing during the backup, and also checks that every write acknowledged before the backup replays in the restored vault; under the same delay it passes. This explains a way to get the failure; the CI run itself cannot be re-examined. No product or timeout change.
- Unchanged from before: lexical and compilation Q5 NOT MET, Q6 NOT DEMONSTRATED, Windows writer timeouts and intermittent CI failures, purge-test intermittency, other durability and authorization findings.

## Recommended next slice

Bounded, still internal: (1) have the independent v2 set written, which no further tuning can replace; (2) meanwhile, on dev-v1 only, state in advance and then try one rule against lexical common-word matches, with identifier and isolation tests unchanged; (3) design the receipt fields. Do not wire fusion into the compiler and choose no default.
