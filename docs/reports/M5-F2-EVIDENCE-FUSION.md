# M5-F second slice: lexical evidence-aware fusion

> **Status:** experimental, internal; accepted as an experiment (2026-12-08). No default, adapter or compiler change. · **Date:** 2026-12-08 · **Code measured:** `8fb629f0b319b904f7be9dca08042c550ddb811d` · **Rule fixed in:** `1a24805bceeda9f710fa768c1487a289686dbcdf`, before implementation

The rule is [M5-F2-EVIDENCE-RULE](../M5-F2-EVIDENCE-RULE.md), run once, unchanged, with no deviation. Its author had already seen dev-v1: **this is not a blind result and selects nothing.** dev-v1 only: 38 records, 42 queries (33 with a relevant record), written by the harness author. Raw per-query results: [data](data/m5f2-evidence-dev.json). The plain-fusion and single-channel results equal those of the first slice exactly.

## Overall

| System | Recall@5 | nDCG@5 | MRR | Identifier at 1 | Multi-topic | Irrelevant in top 5 | Abstained (of 9) |
|---|---|---|---|---|---|---|---|
| BM25 | 0.788 | 0.770 | 0.765 | 4/4 | 2/2 | 1.57 | 3 |
| Dense E5 | 1.000 | 0.955 | 0.940 | 4/4 | 2/2 | 3.88 | 0 |
| Dense Granite | 0.970 | 0.938 | 0.939 | 3/4 | 2/2 | 3.91 | 0 |
| Plain RRF E5 | 0.909 | 0.897 | 0.907 | 4/4 | 2/2 | 3.95 | 0 |
| Plain RRF Granite | 0.939 | 0.892 | 0.889 | 4/4 | 2/2 | 3.93 | 0 |
| Evidence E5 | 1.000 | 0.954 | 0.940 | 4/4 | 2/2 | 3.88 | 0 |
| Evidence Granite | 1.000 | 0.983 | 0.980 | 4/4 | 2/2 | 3.88 | 0 |

Irrelevant records in the **whole** returned list are 27.6 per query for every dense and fused system (3.5 for BM25): the dense channel returns the whole small corpus.

## Per category (Recall@5 / nDCG@5; categories where any system differs)

| Category (queries) | BM25 | Dense E5 | Dense Gr. | RRF E5 | RRF Gr. | Evid. E5 | Evid. Gr. |
|---|---|---|---|---|---|---|---|
| synonym_paraphrase (2) | .50/.50 | 1/1 | 1/1 | .50/.50 | .50/.50 | 1/1 | 1/1 |
| cross_lingual (4) | 0/0 | 1/.629 | 1/.875 | .50/.408 | .75/.472 | 1/.629 | 1/.875 |
| inflection (2) | 0/0 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 |
| long_query (2) | 1/.715 | 1/1 | 1/1 | 1/1 | 1/.815 | 1/1 | 1/1 |
| competing (2) | 1/.982 | 1/1 | 1/1 | 1/.982 | 1/.982 | 1/1 | 1/1 |
| short_query (2) | 1/1 | 1/1 | .50/.50 | 1/1 | 1/1 | 1/1 | 1/1 |
| identifier (4) | 1/1 | 1/1 | 1/.908 | 1/1 | 1/1 | 1/1 | 1/1 |
| budget (1) | 1/1 | 1/1 | 1/.815 | 1/1 | 1/.951 | 1/**.951** | 1/.951 |

All other categories are identical across the six non-BM25 systems; every per-category and per-language figure, including MRR, is in the data file. The one loss against plain RRF is the budget query with E5 (nDCG 1.000 to 0.951).

## Reading

- The pre-stated criterion is **met** for both models: nDCG@5 +0.057 (E5) and +0.091 (Granite) over plain RRF, recall, identifiers and multi-topic not lower.
- **Mostly because the lexical channel stops counting.** The evidence top five is identical to the dense-only top five for 41 of 42 queries with E5 and 39 of 42 with Granite (plain RRF: 23 and 19). Against dense alone, E5 gains nothing (0.954 vs 0.955); Granite gains 0.045, from a handful of queries including its identifier miss.
- Abstention and noise are unchanged, as expected.
- So: the hypothesis about common-word agreement is consistent with this data; a benefit of **hybrid** retrieval over dense retrieval is not demonstrated. Plain RRF remains the experimental baseline until the rule is measured on independent data.

Identifier protection changed no result of the evidence variant on dev-v1; its behaviour is shown by constructed tests only.

## Isolation and behaviour

| Check | Result |
|---|---|
| Sixty hidden records containing the rare query word change no share, count decision, score or order for a recipient who may not see them; they do for the owner; archived they change nothing | pass |
| A hidden record containing all identifiers changes no protection for that recipient; for the owner it replaces the two partial matches | pass |
| Private, other project, other workspace, archived and superseded records change nothing, under both rules | pass |
| Common-word matches give no term; ranks are not renumbered | pass |
| Both frozen sets with the fake embedder, both rules: no ineligible or forbidden record, no interference, deterministic | pass |

Both channels, and the rule's statistics, are read in one transaction from the same eligible rows.

**Ties:** fused score, counted lexical rank, dense rank; a channel's own ties are ordered by commit, which becomes a score difference. **Identifiers:** whole-word, case-insensitive; the recogniser is a shape heuristic and misses identifiers without digits or punctuation. **Depth:** 50 per channel, not exercised by 38 records; a full identifier match below it is not seen.

Commands: `cargo fmt --all`; `cargo clippy --workspace --all-targets --locked -- -D warnings` (also `-p memory-inference --features candle`); `cargo test --locked -p memory-core fusion`; `cargo test --locked -p memory-storage --test m5f_fusion`; `cargo test --locked -p memory-inference --test m5f_fusion_eval`; the ignored `real_models_dev_report` with `--release --features candle` and both package paths.

## Receipt design

[M5-F2-RECEIPT-DESIGN](../M5-F2-RECEIPT-DESIGN.md), not implemented. It records an unresolved tension: keeping dense-only candidates out of context until abstention exists would remove most of what dense retrieval adds here.

## Open

No abstention rule; no latency or memory figure for the fused path; no end-to-end deadline; compiler, receipt and replay untested; lexical and compilation Q5 NOT MET, Q6 NOT DEMONSTRATED; earlier durability, authorization, writer-timeout, purge and platform reliability findings unchanged. v2 blocks any default.

Also open: `the_deadline_bounds_the_lock_wait_not_the_inference_that_follows` (M5-D) failed once on macOS at `95ff24d` (run 48094003287, attempt 1: 585 ms against an expected 600 ms; the test assumes its 100 ms sleep leaves the lock holder about 300 ms) and passed on a rerun of the same commit. **Unresolved**: test and contract unchanged.

**Reliability, unresolved (2026-12-08):** the Windows writer timeout recurred in `m5a1_isolation` fixtures: `main` at `7038eea` (run 48099805762 attempt 1, `eligibility_precedes_the_pinned_limit`, `create_memory: Timeout`) and `15ac604` (run 48100886095, `disputed_records_do_not_interfere`, `add_relation: Timeout`). Ubuntu and macOS passed; Windows tests after that file did not run in those attempts. No timeout or assertion changed; a passing rerun does not resolve it.

## Recommended next step

Obtain the independent v2 set and measure plain RRF, `evidence-1` and both dense channels on it once, unchanged. Do not add a second rule or tune this one on dev-v1.
