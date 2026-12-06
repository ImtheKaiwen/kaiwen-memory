# ADR-0041: Ranking sees only records the caller may receive

- Status: Accepted as architecture (maintainer, 2026-12-06): option B, option C as fallback if correctness or performance gates fail, the tie order below, M5-A1 mandatory before M5-B, eligibility before every ranking operation and candidate limit. Implementation merged and **CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06; PR #4, merge `2901bf6`). Accepted with the documented trade-offs and limits; the review-warning allowance is provisional and may be revisited in M5-F ([report](../reports/M5-A1-RETRIEVAL-ISOLATION.md)).
- Date: 2026-12-06
- Builds on: ADR-0036 (one eligibility rule), ADR-0033. Evidence: [M5-A finding F1](../reports/M5-A-EVALUATION-BASELINE.md#f1-ineligible-records-change-recall-scores-open-security-relevant), prototype `crates/memory-storage/tests/m5a1_isolation_prototype.rs`.

## Context

One FTS5 table holds the current text of every active record of every workspace. Two defects follow.

1. **Statistics.** BM25 uses the number of documents, average length and per-term document counts of the whole table. Records the caller may not receive change scores and order, and recall returns the scores.
2. **Candidate displacement.** Context compilation takes the best 30 (detailed: 60) active records of the workspace and applies project, validity, privacy and dependency rules **afterwards**. Reproduced: 40 records of another project push the only eligible record out of the compiled context. Recall is not affected in this way (it filters before or while paging).

Only the current revision is indexed, so old revisions do not contribute. Archived records are not indexed. Superseded, disputed and stale records, other projects, other privacy labels and redacted records (indexed as the redaction marker) are.

## Rule

For one request, the **eligible set** is exactly what that surface may deliver to that recipient: workspace and grant; project scope; status; validity (wider only where historical records were requested); privacy label for the destination; not redacted; and, for compilation, a deliverable dependency closure. The rule is defined once in the application service (ADR-0036).

Every ranking input (document count, average length, term document counts, candidate limits, fallback decisions, ties) is computed **over the eligible set only**. Removing scores from responses is not a remedy: order and candidate membership would still depend on ineligible records.

## Options

| | A. one index per workspace | B. eligible-set BM25 over the existing index | C. own postings table, eligible-set BM25 | D. C with maintained per-cell statistics | (E. one index per eligibility cell) |
|---|---|---|---|---|---|
| Isolates other workspaces | yes | yes | yes | yes | yes |
| Isolates project, label, validity, closure | **no** | yes | yes | only for dimensions that are cells; closure not | needs one index per combination; label or validity change moves text |
| Verdict | insufficient | **recommended** | alternative | rejected | rejected, not prototyped |

B reads matches and term frequencies from FTS5 (`fts5vocab`, instance form), joins them to the eligibility predicate and computes BM25 itself. D keeps term counts per (workspace, validity, project, label) and sums the permitted cells.

### Measured (prototype, not the product)

Plain SQLite, release build, synthetic random words with very common terms (close to a worst case), 3/4 of records in the queried workspace, eligibility by workspace, validity, project and label, 60 queries of 1, 3 and 12 single-word terms, 3 repetitions, machine not idle. "Differing" = queries whose scores differ from the same option built over only the eligible records.

| Records | Option | db MB | query p50 / p95 ms, owner | query p50 / p95 ms, external | differing (owner, external) of 60 | insert p50 / p95 ms | purge one record ms |
|---|---|---|---|---|---|---|---|
| 10 000 | today | 8.7 | 11 / 20 | 9 / 15 | 56, 60 | 8.6 / 17 | 516 |
| 10 000 | A | 9.7 | 10 / 18 | 7 / 14 | 56, 60 | 7.4 / 21 | 346 |
| 10 000 | B | 8.7 | 10 / 53 | 9 / 49 | 0, 0 | 4.7 / 7.7 | 262 |
| 10 000 | C | 16.6 | 7 / 37 | 7 / 38 | 0, 0 | 3.2 / 20 | 20 |
| 10 000 | D | 18.6 | 5 / 21 | 6 / 36 | 0, 0 | 4.4 / 29 | 6 |
| 100 000 | today | 86.7 | 53 / 102 | 68 / 141 | 51, 51 | 2.7 / 4.0 | 3801 |
| 100 000 | A | 87.4 | 110 / 205 | 82 / 137 | 52, 52 | 2.9 / 4.8 | 3499 |
| 100 000 | B | 86.7 | 125 / 570 | 103 / 483 | 0, 0 | 2.6 / 4.2 | 4164 |
| 100 000 | C | 173.8 | 95 / 408 | 98 / 402 | 0, 0 | 4.8 / 27 | 4 |
| 100 000 | D | 181.3 | 103 / 413 | 90 / 394 | 0, 0 | 7.7 / 44 | 6 |

With every record eligible, B, C and D reproduced FTS5's `bm25` on 60 of 60 queries (to 1e-9).

Reading: isolation costs query time, about 2× at p50 and 4× to 5× at p95 at 100 000 on this workload. Maintaining statistics (D) does not buy it back, because the cost is scoring the matching postings, not counting. Insert timings are noisy (200 samples each); only the larger p95 and the doubled size of C and D are consistent. The first B query plan joined in the wrong order and was two orders of magnitude slower: the join order must be pinned and tested.

### Other criteria

| | B | C | D |
|---|---|---|---|
| Schema | token count and effective privacy label per record (derived) | those, plus postings | those, plus postings, term and cell counts |
| Tokenizer | unchanged (FTS5) | **own tokenizer: changes what matches** | as C |
| Phrases and prefixes | must be computed from token positions and term ranges | same, and positions must be stored | same |
| Write path | unchanged apart from the two values | one row per distinct term | plus counters that must stay consistent |
| Purge (ADR-0033) | as today: drop and rebuild | row deletion; secure-delete must be verified | also counters, which are derived content |
| Complexity | medium | high | highest |

## Decision

**B.** Exact isolation without a second copy of the text, without changing the tokenizer or the purge procedure. C is the fallback if correctness or performance gates fail.

The points the prototype did not show were proved before production retrieval changed: with everything eligible the scorer equals FTS5 `bm25` within 1e-9 for all three normalisations, exact and prefix clauses and phrases, including field weights and length normalisation; with a subset eligible it equals an index built from that subset alone (`crates/memory-storage/tests/rank_parity.rs`). Query text is tokenised by a private in-memory FTS5 table with the index's tokenizer.

## Ties

Equal scores: newer current-revision commit sequence first, then identifier. The relative commit order of eligible records does not change when ineligible records are added. Records written by one batch commit share a sequence and are then ordered by their random identifier: stable in one vault, not reproducible across rebuilds.

## Migration

1. Migration 9 adds `current_state.privacy` (derived from the append-only `sharing_policy` ledger, which stays authoritative) and `current_state.fts_tokens` (from FTS5's `%_docsize`; empty for rows that are never ranked), with a covering index. Existing rows are filled inside the migration transaction after the usual verified backup. Triggers keep the label in the same transaction as the ledger row. `doctor` compares both; `reindex` repairs them.
2. `memory_terms`, an `fts5vocab` instance view of `memory_fts`, is a **persistent** virtual table created by the writer (readers are query-only and cannot create temporary tables). It stores nothing.
3. No in-place downgrade, as for every migration. Rollback is the pre-migration backup with the previous binary.
4. Ranking and budgeting change: the compiler version is now `dacc-5`.

## Behaviour

- Recall and compilation read eligibility, statistics, records and policy revision from one read snapshot; if the policy moved the destination, candidates are chosen again.
- Redacted records (indexed as the marker) are no longer found by searching for the marker.
- Pinned records and per-kind listings apply eligibility before their limits. Permitted pinned records that cannot be delivered are listed up to 50, only to be reported; if more exist or they do not fit, the package says incomplete (before, more than 400 permitted pinned records of any state failed the request).
- Permitted, in-scope records that are not current may still be reported as exclusions of a package. They are ranked in a separate bounded list and take no part in the ranking or limits of eligible records.

## Review warning allowance (maintainer, 2026-12-06)

Amends the budgeting of [ADR-0038](0038-dependency-review-status-in-retrieval.md).

- `cap = min(max_bytes, 4 × budget_tokens)`. The allowance is `cap / 8`, at least 160 and at most 2048 bytes, reserved whether or not any warning exists. Records are selected in `cap` minus the allowance, so selection and order never depend on warnings. Header, records, warnings and footer never exceed `cap`.
- If all warnings fit, they are written in full as before. If not: every affected entry keeps its own `REVIEW` line where the allowance holds one, with as many dependants as the rest takes (leading entries first); further affected entries are named in one `REVIEW INCOMPLETE` line, or counted if not even the names fit. Any shortening sets `complete=false`.
- The receipt keeps each entry's full (authorized) review; replay places warnings by the same rule from the stored budget, and re-filters dependants under current policy. Warnings never name records the recipient may not know about. A delta sends the warnings of changed entries under the same allowance; removal notices use the records' room.
- Cost: less room for records. See the report for the measured effect.

## Consequences and limits

- Scores changed once for everyone; M5-A figures were re-measured on the same frozen sets ([report](../reports/M5-A1-RETRIEVAL-ISOLATION.md)).
- **Open: timing side channel.** Response time still depends on the postings and rows of ineligible records. Side channels are not claimed to be eliminated; only physical partitioning would address this one.
- Records written by one batch commit tie on sequence and order by random identifier (see Ties). Open.
- Commit p95 rose about 30 % at 100 000 records (16.9 to 22.0 ms): a cost regression to consider in M5-B.
- Later channels (dense, graph) must meet the same rule; filtering after an approximate top-k would reintroduce displacement.

## Verification

See [M5-A1 plan](../M5-A1-PLAN.md).
