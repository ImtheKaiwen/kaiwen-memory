# M5-E bounded optimization: policy reads, context compilation, lexical scoring

> **Status:** measurement report for the authorized slice (A2 and A3, items 1 to 3). Decision record: [ADR-0048](../adr/0048-bounded-m5e-optimizations.md) (Proposed). Profile it answers: [M5-E-LEXICAL-PROFILE](M5-E-LEXICAL-PROFILE.md). No ranking-quality change; A4 not started. · **Date:** 2026-12-08

## What changed

1. **Sharing policy:** providers, bindings and revision instead of the whole ledger; labels one at a time as of that revision. No cache.
2. **Context compilation:** eligibility snapshot (SQLite as reference and fallback); **migration 13** (two partial indexes, no in-place downgrade) for pinned and kind listings.
3. **Lexical scoring:** record slots in a bounded dense array, per-document accumulators, a one-token path without temporary vectors or sorting, selection for the top-K cut. The empty-eligibility early return already existed and was kept as it was. The changes of item 3 were measured together, not one by one.

A defect of the first version of item 1 was found by the 10 000 comparison and fixed before the 100 000 run: SQLite chose the primary key for the label lookup, which read the ledger on every lookup (hybrid compilation got slower). The query now names its index and a test checks the plan.

## Method

Same machine and synthetic fixtures as the A1 profile. "Before" is `main` at `e0ea26a`, "after" this slice; both built in release with the `profile` feature and the same harness source, run one at a time on separate copies of one fixture. The machine was not a certified idle reference. One controlled 100 000 comparison; 1 000 and 10 000 during development. The environment block of the raw files names the working tree's commit at run time, not the binary's. Raw data: `data/m5e-opt-*.json`.

In the 100 000 run the second measurement of "after" (dense, writes, memory) failed once with a write timeout while indexing synthetic vectors, and was repeated on a fresh copy.

## Sharing-policy loading

A point read of one shared record is authorization plus one record; the owner needs no policy.

| Measure (ms, before / after) | 1 000 | 10 000 | 100 000 |
|---|---|---|---|
| Point read, agent | 0.32 / 0.10 (p95 0.43 / 0.13) | 2.77 / 0.11 (p95 3.12 / 0.19) | 46.51 / 0.12 (p95 48.93 / 0.23) |
| Point read, owner | 0.07 / 0.07 (p95 0.08 / 0.08) | 0.07 / 0.07 (p95 0.11 / 0.09) | 0.07 / 0.07 (p95 0.09 / 0.11) |

## Lexical search (100 000 records, scope `all`, ms)

| Class | Principal | p50 before / after | p95 before / after | p99 before / after | Q5 search (p95 < 50) |
|---|---|---|---|---|---|
| rare_numbered | owner | 4.1 / 4.6 | 5.2 / 5.7 | 5.4 / 6.2 | met |
| rare_numbered | agent | 51.1 / 3.8 | 53.6 / 4.3 | 56.7 / 4.7 | met |
| exact_identifier | owner | 23.6 / 20.4 | 25.8 / 21.7 | 27.9 / 21.8 | met |
| exact_identifier | agent | 71.2 / 18.3 | 74.6 / 19.7 | 79.0 / 22.0 | met |
| common_word | owner | 43.2 / 22.6 | 47.2 / 24.0 | 55.7 / 25.0 | met |
| common_word | agent | 88.8 / 21.6 | 93.4 / 22.9 | 93.9 / 23.1 | met |
| multi_topic | owner | 45.6 / 25.8 | 57.5 / 31.0 | 61.3 / 34.2 | met |
| multi_topic | agent | 88.2 / 23.0 | 97.9 / 28.5 | 98.9 / 30.0 | met |
| common_3 | owner | 104 / 57.2 | 110 / 60.1 | 111 / 60.5 | **not met** |
| common_3 | agent | 142 / 51.4 | 147 / 53.7 | 150 / 56.9 | **not met** |
| prefix | owner | 113 / 61.7 | 150 / 79.1 | 175 / 94.2 | **not met** |
| prefix | agent | 149 / 58.5 | 184 / 79.9 | 209 / 90.0 | **not met** |
| long_12 | owner | 219 / 115 | 295 / 152 | 302 / 157 | **not met** |
| long_12 | agent | 241 / 106 | 307 / 145 | 319 / 149 | **not met** |

Bit-identical scores to the previous implementation (differential test).

## Dense search including service authorization (synthetic vectors)

| Measure (ms, before / after) | 1 000 | 10 000 | 100 000 |
|---|---|---|---|
| Dense, agent | 1.75 / 1.48 (p95 2.03 / 1.76) | 5.90 / 2.66 (p95 6.48 / 3.05) | 60.32 / 13.83 (p95 64.36 / 14.97) |
| Dense, owner | 1.52 / 1.51 (p95 1.82 / 1.84) | 2.87 / 2.75 (p95 3.27 / 3.18) | 14.79 / 15.71 (p95 15.97 / 16.91) |

## Context compilation (100 000 records, scope `project`, ms)

The default configuration is expansion `off`.

| Expansion | Class | Principal | p50 before / after | p95 before / after | Q5 compile (p95 <= 150) |
|---|---|---|---|---|---|
| off | rare_numbered | owner | 545 / 20.0 | 570 / 36.0 | met |
| off | rare_numbered | agent | 907 / 18.1 | 944 / 38.7 | met |
| off | exact_identifier | owner | 560 / 36.5 | 589 / 61.9 | met |
| off | exact_identifier | agent | 960 / 27.4 | 998 / 43.8 | met |
| off | common_word | owner | 599 / 75.0 | 620 / 89.5 | met |
| off | common_word | agent | 681 / 63.1 | 1119 / 77.4 | met |
| off | multi_topic | owner | 595 / 71.5 | 608 / 95.7 | met |
| off | multi_topic | agent | 1007 / 62.0 | 1177 / 74.0 | met |
| off | common_3 | owner | 644 / 102 | 670 / 151 | **not met** |
| off | common_3 | agent | 1079 / 89.7 | 1137 / 126 | met |
| off | long_12 | owner | 700 / 131 | 775 / 181 | **not met** |
| off | long_12 | agent | 1179 / 132 | 1397 / 170 | **not met** |
| hybrid | rare_numbered | owner | 1045 / 18.6 | 1133 / 46.4 | met |
| hybrid | rare_numbered | agent | 912 / 16.8 | 1122 / 43.8 | met |
| hybrid | exact_identifier | owner | 1012 / 27.9 | 1050 / 38.0 | met |
| hybrid | exact_identifier | agent | 947 / 29.5 | 982 / 76.3 | met |
| hybrid | common_word | owner | 1169 / 118 | 1245 / 139 | met |
| hybrid | common_word | agent | 1132 / 121 | 1224 / 127 | met |
| hybrid | multi_topic | owner | 1363 / 171 | 1511 / 213 | **not met** |
| hybrid | multi_topic | agent | 664 / 161 | 715 / 187 | **not met** |
| hybrid | common_3 | owner | 1584 / 345 | 1701 / 378 | **not met** |
| hybrid | common_3 | agent | 1563 / 342 | 1712 / 356 | **not met** |
| hybrid | long_12 | owner | 2576 / 779 | 3702 / 955 | **not met** |
| hybrid | long_12 | agent | 1367 / 746 | 1611 / 915 | **not met** |

## Foreground commit latency

| Measure (ms, before / after) | 1 000 | 10 000 | 100 000 |
|---|---|---|---|
| Create a record | 15.67 / 16.12 (p95 59.50 / 54.62) | 17.45 / 15.34 (p95 66.85 / 62.16) | 18.92 / 28.02 (p95 21.38 / 55.49) |
| Change a label | 9.54 / 9.70 (p95 21.33 / 21.60) | 10.56 / 9.94 (p95 22.10 / 23.39) | 3.10 / 9.78 (p95 4.07 / 20.62) |

**Q6 (commit p95 at most 1.2 times the baseline) is not demonstrated.** In the 100 000 run "after" is 2.6 times (create) and 5 times (label) higher than "before". Those "before" values are also far below every other run of either code (p95 55 to 67 ms for a creation at 1 000 and 10 000), while the "after" values are inside that range. To check, writes alone were run five times alternating at 10 000: creation p50 13.9 to 14.9 ms before and 13.2 to 16.6 ms after; creation p95 27 to 29 ms before and 29 to 32 ms after, with one "after" round stalled at 73 ms; label p95 15 to 20 ms before and 17 to 20 ms after (stalled round 52 ms). One "before" round of the same series failed with a write timeout, so such stalls are not specific to this change. The cause of the 100 000 difference is **not isolated**; migration 13 does add index maintenance to writes.

## Memory (whole test process, MB, before / after)

| Measure | 1 000 | 10 000 | 100 000 |
|---|---|---|---|
| Working set after the reads | 16 / 17 | 33 / 32 | 188 / 180 |
| Peak working set | 18 / 18 | 33 / 35 | 199 / 186 |

Disk growth of the two new indexes was not measured separately.

## Verdicts and what remains

- **Lexical Q5: NOT MET.** At 100 000 records `common_3` (54 to 60 ms), `prefix` (about 80 ms) and `long_12` (145 to 152 ms) are above 50 ms. The remaining cost is reading postings through the FTS5 vocabulary table, proportional to the occurrences of the query's terms.
- **Compilation Q5: NOT MET.** With the default expansion `off`, `long_12` (170 to 181 ms) and `common_3` for the owner (151 ms) exceed 150 ms. With `hybrid`, `common_3` (356 to 378 ms), `multi_topic` (187 to 214 ms) and `long_12` (915 to 955 ms) do; there the remaining cost is the per-term expansion ranks and the loading of their candidates.
- **Dense:** below 50 ms in this run for both principals; one run with synthetic vectors, not a certification.
- **Q6:** not demonstrated (above). The commit-p95 gate stays unproven.
- Unchanged and open: the intermittent Windows timeout in `eligibility_precedes_the_pinned_limit`; `an_outstanding_reader_lease_delays_physical_deletion_and_the_purge_is_not_reported_complete` failed once under full-suite load on this machine and passed alone and in later full runs; an end-to-end query deadline before adapter exposure; the independent v2 evaluation.

As instructed, no further optimization was started.
