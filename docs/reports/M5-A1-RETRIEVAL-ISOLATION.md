# M5-A1: retrieval isolation

> **Status:** **CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06); merged (PR #4, `2901bf6`); not released. Accepted: eligibility-scoped lexical ranking, candidate/pinned/kind-limit isolation, migration 9, the reserved warning allowance (provisional, may be revisited in M5-F), policy-change retry and fail-closed behaviour, the documented quality trade-offs and the transitional performance results. Limitations below remain in force · **Date:** 2026-12-06
> **Measured commits:** `83c4ec1` (latency incl. 100 000), `b71f6fe` (final quality and 10 000 check) · **Design:** [ADR-0041](../adr/0041-eligibility-scoped-lexical-ranking.md) · **Plan:** [M5-A1](../M5-A1-PLAN.md)

## Change

Recall and context compilation compute BM25 over the records the request may receive, from the existing FTS5 index. Eligibility (workspace, project, status, validity, privacy label, redaction and, for compilation, a deliverable dependency closure) applies before every statistic, ranking, candidate limit and fallback decision, within one read snapshot. Equal scores: newer current-revision commit first, then identifier. Migration 9; compiler `dacc-5`. Review warnings have a [reserved allowance](../adr/0041-eligibility-scoped-lexical-ranking.md#review-warning-allowance-maintainer-2026-12-06).

## Correctness evidence

| Claim | Test (`crates/memory-storage/tests/`) |
|---|---|
| Scorer equals FTS5 `bm25` (1e-9): three normalisations, exact and prefix clauses, phrases, identifiers, diacritics, field weights, length normalisation; a subset equals an index of that subset alone | `rank_parity.rs` |
| No difference in recall scores (bit equal), recall order, compiled order for Task and Detailed profiles, expansion off, hybrid and fallback, with 70 matching ineligible records per case: other workspace, other project, archived, redacted, superseded, disputed, stale, privacy label, unavailable support | `m5a1_isolation.rs` |
| Records the recipient may not know about leave no identifier in the receipt | same |
| Hidden records do not use up the per-kind limit; label changes apply to the next request; ties list the newer revision first | same |
| Reproduced candidate displacement is fixed | `m5a1_isolation_prototype.rs` |
| Review warnings never change selection or order (7 budgets); total budget never exceeded; shortening is stated; no unauthorized dependant named; replay exact | `m5a1_isolation.rs` |
| Eligibility precedes the pinned limit (405 newer undeliverable pinned records) | same |
| Policy change between reading policy and records: retried once; refused with `POLICY_CHANGING` after three attempts (search and compilation, deterministic store hook) | same |
| Exact identifier retrieval unchanged | `rank_parity.rs`, v1 identifier categories |


## Migration results

| Case (`migration.rs`) | Result |
|---|---|
| Schema 8 to 9 with existing records and labels: lengths filled, latest label wins, unlabelled stays local only, `doctor` passes | pass |
| Failure after migration 9's statements and backfill: schema stays 8, no new column, retry succeeds | pass |
| Fault during a write: length unchanged; label ledger row and column commit or roll back together | pass |
| `doctor` detects a disagreement; `reindex` repairs it | pass |
| Redaction and rebuild keep redacted records out of ranking | pass |
| Earlier migration, backup, restore and purge-inventory tests | pass |

Migration time on a large existing vault was not measured. There is no in-place downgrade.

## Latency

Frozen M5-A harness and seed, release build, Windows, one machine, warm p95 in milliseconds (mean of the repetitions). Raw files: `data/m5a1-scale-*.json`, to compare with `data/m5a-scale-*.json`.

| Surface | 1 000 | 10 000 | 100 000 |
|---|---|---|---|
| search | 6.4 → 5.5 (0.87×) | 51 → 41 (0.80×) | 488 → 446 (0.91×) |
| compile, exact | 11.5 → 24.1 (2.10×) | 64 → 71 (1.11×) | 521 → 698 (1.34×) |
| compile, prefix5 | 16.1 → 34.9 (2.17×) | 96 → 125 (1.31×) | 881 → 1383 (1.57×) |
| compile, hybrid | 73 → 82 (1.12×) | 444 → 226 (0.51×) | 4245 → 2019 (0.48×) |
| compile, fallback | 72 → 77 (1.06×) | 448 → 217 (0.48×) | 3232 → 1831 (0.57×) |

- **Transitional gates met:** at most 1.31× at 10 000 and 1.57× at 100 000, both under 2×. Option C was therefore not evaluated.
- At 1 000 records two compilation figures are above 2× (11.5 to 24 ms and 16 to 35 ms). No gate applies at that size.
- **Final M5 targets are not met** at 100 000 (search p95 446 ms against below 50; compile 698 ms and more against 150). At 10 000, search and compile exact and prefix5 are within them; hybrid and fallback are not.

| Cost at 100 000 | M5-A | M5-A1 |
|---|---|---|
| Commit p50 / p95 / p99 ms | 4.4 / 17 / 29 | 5.9 / 22 / 49 |
| Build of the whole vault, s | 649 | 923 |
| Vault size, MB | 378 | 385 |
| Peak process memory, MB | 22 | 30 |

**Measurement caveat:** the 100 000 run was not on an idle machine. Debug builds and test runs of this work overlapped part of it, and the spread between repetitions is larger than in M5-A. It was run once, as planned.

## Quality on the unchanged v1 sets

`data/m5a1-baseline.json` against `data/m5a-baseline.json`:

- Compilation: no aggregate quality figure changed, and no query missed a different relevant record.
- Recall (`exact`, `turkic_ascii`), held-out: `long_query` MRR 0.688 → 0.675 and nDCG@5 0.765 → 0.754; `synonym_paraphrase` MRR 0.472 → 0.475; `en` MRR 0.760 → 0.759, nDCG@5 0.765 → 0.764. No missed record changed. These come from the changed statistics and tie order.
- The order of returned lists changed for some queries (1 to 13 per run and set); the report files list the failing queries' returned order.
- Other-workspace probe: records whose score changed, 1 → 0.
- Recall: scores and order are now identical with and without undeliverable records (before: most queries differed). Rebuilt vaults repeat identically.
- Compilation: **11 strategy and query pairs on held-out still differ** between the two vaults. See below.

### Review warnings (resolved)

At `83c4ec1`, 11 held-out compilation strategy and query pairs still differed: a delivered record's warning about its stale dependants used item budget, and one record fewer fitted. With the reserved allowance (`b71f6fe`, `data/m5a1-final-baseline.json`): **no order or selection difference in any run on either set**, 0 violations, 0 leaks, other-workspace probe 0, rebuilt vaults identical.

### Cost of the allowance

Recall results are unchanged from `83c4ec1`. Compilation has less room for records:

| Compile, exact unless said | M5-A | final |
|---|---|---|
| dev recall@5 | 0.788 | 0.778 |
| dev context recall | 0.821 | 0.795 |
| dev `budget` category recall@5 (all compile strategies) | 1.000 | 0.667 |
| held-out context precision | 0.164 | 0.178 |
| held-out `prefix5` context recall | 0.867 | 0.856 |

The reservation applies whether or not warnings exist, as specified. The size (`cap / 8`) is an implementation choice and was not tuned against these sets.

### 10 000-record check at `b71f6fe`

Warm p95 ms (M5-A in brackets): search 49 (51), compile exact 74 (64), prefix5 126 (96), hybrid 253 (444), fallback 238 (448); at most 1.31×. The 100 000 run was not repeated: the later changes do not touch ranking or the measured retrieval path materially (pinned and kind listings, budgeting).

Latency acceptance (maintainer, 2026-12-06): the transitional results are accepted with option B; final targets unchanged. **Commit p95 rose about 30 % at 100 000 records and is recorded as a cost regression to consider in M5-B.**

## Remaining limitations

- Timing side channel unresolved: response time depends on ineligible rows and postings. Side channels are not claimed to be eliminated.
- The allowance reduces room for records (above); at very small budgets warnings are summarised or only counted.
- The receipt lists at most 50 undeliverable pinned records.
- **Same-batch ties:** records written by one batch commit (for example `memory_batch`) share a commit sequence; equal scores among them are ordered by random identifier. Stable within one vault, not reproducible across rebuilds, and not covered by the isolation tests, which write one record per commit.
- Permitted records that are not current can still appear as exclusions in a receipt.
- Disclosure of tags, history and diff (open since ADR-0040) is not addressed.
- v1 data was written by the implementing agent; v2 needs the [blinded authoring workflow](../../eval/v2/CRITERIA.md#blinded-authoring-workflow) before any quality-based default.
- Linux and macOS results come from CI only.

## Not done

No embeddings or M5-B, no paid API, model download, live client, million-record run, merge or release.
