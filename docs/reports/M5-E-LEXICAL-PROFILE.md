# M5-E A0/A1: lexical retrieval and context compilation profile

> **Status:** measurement report; **no optimization (A2 to A5) is implemented** and no behaviour changed. Plan: [M5-E-NEXT-PACKAGES](../M5-E-NEXT-PACKAGES.md), package A. · **Date:** 2026-12-07
> Reference implementation unchanged: the profile only adds timers behind the cargo feature `profile` (compiled out of default builds).

## Scope and method

- **Instrumented:** `rank.rs` (`Ranker::new_with`, `score()`, `rank()`), `read.rs::search_with`, `inbox.rs::snapshot` (context compilation). Phase timers are thread-local and live in `crates/memory-storage/src/prof.rs`; the harness is `lexprof` in `crates/memory-storage/tests/m5_eval/scale.rs`.
- **Phases (leaf spans do not overlap; `outer:` spans contain leaf spans):** `ranker_setup`, `eligible_rows`, `tokenize`, `occ_scan_filter` (count = occurrences read), `occ_kept` (count = kept after eligibility), `phrase_shift_sort_intersect`, `phrase_aggregate`, `bm25`, `stats_average`, `topk_sort`, `key_lookup_final_sort`, `hydrate`. Compile: `snap_ranker_new`, `snap_listed`, `snap_rank_fts`, `snap_rank_expansions`, `snap_withheld`, `snap_load`.
- **A0 workload (synthetic, deterministic, seeded; no private text):** 8 query classes x 24 queries per class, 3 repetitions, warm (after a warm-up pass), query embedding not involved. Classes: `rare_numbered` (a token with 0 to 1 occurrences), `exact_identifier`, `common_word`, `common_3` (three common words), `multi_topic`, `prefix`, `long_12` (twelve terms, stress). Scopes: `owner/all`, `agent/all` (a non-owner principal over shared records), `*/project` (project-scoped, used for compilation). Context compilation: expansion `off` and `hybrid`.
- **Sizes:** 1 000, 10 000, and **one** controlled 100 000 run (build 1 700 s). One machine (Windows 11, Intel x86_64, 12 logical CPUs, release build). Only one benchmark ran at a time. Disk was checked first; the disk-full incident did not recur. No user files or model packages were touched; fixtures live in the session scratchpad.
- **Environment caveat:** the 100 000 raw file records `commit 5b0ce7d` and `uncommitted_changes: true` because the harness was edited after the test started; the instrumentation commits are `ed6db49` and `f97ca4c`. The numbers are a profile, not a certification.
- Raw data: [m5e-lexprofile-1000](data/m5e-lexprofile-1000.json), [10000](data/m5e-lexprofile-10000.json), [10000 without snapshot](data/m5e-lexprofile-10000-noelig.json), [100000](data/m5e-lexprofile-100000.json), probes [10000](data/m5e-lexprobe-10000.json) and [100000](data/m5e-lexprobe-100000.json).

## A1 result 1: lexical search

Milliseconds at 100 000 records. "At or above p95" phases are means over the calls at or above the p95 of the class; `occ read / kept` is the number of FTS occurrences read and kept after eligibility.

| Class | Scope | p50 | p95 | p99 | occ read / kept | `occ_scan_filter` | other leaf phases (>= 2 ms) |
|---|---|---|---|---|---|---|---|
| long_12 | owner/all | 225.6 | 298.0 | 319.0 | 945 266 / 944 784 | **215.4** | bm25 43.5, aggregate 35.8, sort-intersect 4.7 |
| long_12 | agent/all | 244.7 | 303.6 | 314.8 | 927 354 / 638 457 | **198.5** | bm25 29.1, aggregate 20.8 |
| prefix | owner/all | 117.9 | 153.4 | 174.2 | 441 423 / 441 202 | **117.6** | bm25 13.5, sort-intersect 17.5, aggregate 12.4 |
| prefix | agent/all | 149.8 | 183.1 | 207.2 | 443 459 / 305 626 | **110.8** | sort-intersect 11.3, bm25 9.9 |
| common_3 | owner/all | 107.7 | 112.2 | 133.5 | 315 738 / 315 584 | **78.9** | bm25 16.7, aggregate 14.4 |
| common_3 | agent/all | 144.7 | 155.1 | 209.5 | 326 987 / 225 216 | **82.2** | bm25 12.1, aggregate 7.8 |
| multi_topic | owner/all | 47.4 | 58.8 | 61.5 | 155 910 / 155 839 | **37.1** | bm25 8.9, aggregate 5.9 |
| common_word | owner/all | 40.7 | 43.5 | 45.6 | 108 202 / 108 141 | **26.4** | bm25 6.4, aggregate 4.3 |
| exact_identifier | owner/all | 24.8 | 28.0 | 31.5 | 96 970 / 96 921 | **24.7** | eligible_rows 3.0 |
| exact_identifier | agent/all | 75.3 | 86.3 | 87.3 | 96 970 / 66 638 | 25.2 | (see result 2) |
| rare_numbered | owner/all | 4.3 | 5.5 | 10.1 | 17 / 17 | 0 | eligible_rows 3.0, hydrate 2.6 |
| rare_numbered | agent/all | 53.5 | 55.7 | 60.3 | 9 / 6 | 0 | (see result 2) |

Findings:

1. **The dominant contributor to the p95/p99 tail is occurrence scanning with eligibility filtering (`occ_scan_filter`).** It is 65 to 85 % of the owner total for every non-trivial class and about 0.21 to 0.24 microseconds per occurrence at every size (1 000: 0.236, 10 000: 0.209, 100 000: 0.228), i.e. cost is linear in the occurrences of the query terms and does not depend on how many rows are eligible or returned. At 100 000 records `long_12` reads about 0.95 million occurrences per query; the 100 000 tail of 298 to 319 ms is exactly that scan.
2. The next phases are `bm25` (the per-document score loop; 5 to 15 %), `phrase_aggregate` (5 to 12 %) and, for prefix clauses, `phrase_shift_sort_intersect` (up to 12 %). **Top-K selection, hydration and eligible-rows (2 to 3 ms with the snapshot present) are not the tail** (each below 3 ms at 100 000).
3. **A single common term is already at the Q5 limit by itself:** `common_word` owner p95 is 43.5 ms and `exact_identifier` (an identifier token that appears about 97 000 times in the synthetic corpus) is 28 ms, because raw occurrence reading over this vocabulary-table path is 10 ms per 96 000 to 110 000 occurrences even without any filtering (`raw_occurrence_scan` in the raw data: 10 to 15 ms to fetch the rows without a filter). Multi-term queries add their postings linearly.
4. The hypothesis in the plan (cost proportional to the occurrences of the query's terms in the workspace, not to eligible or returned records) is **confirmed** for owner queries.

Scaling check (owner/all `long_12` p95): 5.6 ms at 1 000, 27.4 ms at 10 000, 298 ms at 100 000, i.e. linear in corpus size at about 10x per decade, as the occurrence count is.

## A1 result 2: the principal matters (agent versus owner)

The earlier dense and lexical figures in this repository (for example lexical p95 469.9 ms) were measured with the **owner** principal. For a non-owner principal (`PrincipalKind::Agent`) the service layer calls `store.sharing_policy(workspace)` on every request, which loads the whole append-only `sharing_policy` table into maps before search starts. That cost is outside the store search spans, so it appears as the agent minus owner difference:

| Size | agent minus owner, `rare_numbered` p50 | `sharing_policy` rows | load p50 (probe) |
|---|---|---|---|
| 1 000 | 0.3 ms | not probed | not probed |
| 10 000 | 2.6 ms | 6 668 | 2.98 ms |
| 100 000 | **49.2 ms** | 66 668 (66 666 labels) | **48.3 ms** (p95 51.9, p99 59.3) |

So for an agent at 100 000 records **about 49 ms of every request, including ones that read zero occurrences, is the policy load**; `rare_numbered` is 53.5 ms for an agent and 4.3 ms for the owner. This alone consumes the whole Q5 budget for any agent request, independent of the ranking algorithm. The cost is O(sharing-label rows), not O(query). It was invisible until now because every earlier lexical and dense benchmark used the owner. It must be stated next to any Q5 claim: **a Q5 figure measured with the owner principal does not describe the agent path.** (Fixture note: one label row per shared memory, one third of the records shared; the real ratio is workload dependent.)

## A1 result 3: context compilation

Milliseconds at 100 000 records, scope `project`, means over all calls; `elig` is `Ranker::new` (SQLite `eligible_rows`; the compiler does **not** use the eligibility snapshot), `listed` is the pinned/kind queries, `fts` the main lexical rank, `exp` the per-expansion exact/prefix ranks (hybrid only), `wh` the withheld pass, `load` candidate and dependency record loading.

| Expansion | Class | Principal | p50 | p95 | p99 | elig | listed | fts | exp | wh | load |
|---|---|---|---|---|---|---|---|---|---|---|---|
| off | rare_numbered | owner | 545 | 564 | 602 | 280 | 132 | 0 | 0 | 26 | 3 |
| off | rare_numbered | agent | 528 | 542 | 545 | 316 | 88 | 0 | 0 | 18 | 3 |
| off | common_word | owner | 604 | 615 | 626 | 279 | 131 | 25 | 0 | 27 | 31 |
| off | long_12 | owner | 713 | 778 | 800 | 280 | 131 | 149 | 0 | 27 | 31 |
| hybrid | exact_identifier | owner | 561 | 566 | 568 | 279 | 131 | 19 | 0 | 27 | 0 |
| hybrid | common_word | owner | 680 | 694 | 695 | 279 | 131 | 25 | 64 | 27 | 45 |
| hybrid | common_3 | owner | 970 | 1 002 | 1 018 | 279 | 133 | 72 | 165 | 27 | 140 |
| hybrid | long_12 | owner | 1 467 | 1 760 | 1 766 | 280 | 132 | 150 | 362 | 27 | 401 |
| hybrid | long_12 | agent | 1 395 | 1 668 | 1 675 | 316 | 88 | 138 | 339 | 18 | 402 |

(All 28 cells of the 100 000 run are in the raw data; the table shows the representative ones.)

Findings:

1. **Compilation at 100 000 records is 527 to 1 760 ms (p50 to p95 extremes), 10 to 35 times the Q5 search budget, and it is dominated by fixed costs, not by lexical scanning:** even the query with no matches (`rare_numbered`) takes 528 to 548 ms. About 280 to 317 ms is the SQLite eligible-rows pass (`snap_ranker_new`), 88 to 133 ms the pinned/kind `listed` scan (the planner uses `idx_current_compact` and then `USE TEMP B-TREE FOR ORDER BY`, so it scans and sorts all permitted rows; `pinned_records` was 0 here, so this is pure overhead), and 18 to 27 ms the second eligibility pass of `withheld`. A further 55 to 75 ms is service-side work outside `snapshot` (dependency warnings, selection, rendering).
2. The eligible-rows pass is not linear: 7 ms at 10 000 and 280 to 317 ms at 100 000 (40x for 10x data). The probable cause is the SQLite page cache and index scan crossing the cache size, but this was **not** isolated and is a hypothesis.
3. `hybrid` expansion adds the per-expansion ranks (`exp` 61 to 362 ms) and the loading of the extra candidates (`load` 45 to 402 ms); with `long_12` these two phases are 760 ms of 1 467.
4. Compilation therefore has a different bottleneck structure from search: the first target is the **fixed cost (eligibility pass + `listed`)**, which the eligibility snapshot of ADR-0046 already eliminates for the dense path and could for the compiler (plan step A3). Lexical scanning is the main variable cost only in the `long_12` class.
5. At 10 000 records the compile cost is 27 to 183 ms (the same structure with a 7 ms eligibility pass and 9 to 15 ms `listed`).

## Which phases are not the problem

Tokenization (0.5 to 1.8 ms), `stats_average` (below 0.2 ms), `topk_sort` (1 to 3 ms), final key lookup and sort (0.3 ms), hydration (1 to 3 ms) and the snapshot-backed eligible-rows pass (2 to 3 ms) together are below 5 % of the p95 for every class that scans occurrences. The earlier finding stands: the eligibility snapshot lowers the median and does not move the tail, and the profile shows why (the tail is occurrence scanning).

## Smallest justified optimization set (proposal for review; nothing implemented)

Ordered by measured value per added complexity. Every item keeps the eligibility-scoped statistics, no candidate displacement, bit-identical scores and tie order, and SQLite as the oracle (invariants 1 to 5 of the plan).

| # | Change | Targets | Expected effect (from the profile, not a result) | Risk |
|---|---|---|---|---|
| 1 | **Memoize the loaded sharing policy per request snapshot** (keyed by the policy revision read in the same read transaction; fail closed if the revision changes or cannot be read; not shared across principals) instead of loading the whole table in `visibility()` on every call. A cheaper alternative is an indexed per-principal query that loads only the labels the principal's grants can reach. | agent path, about 49 ms at 100 000 | removes up to 49 ms of every agent request, for all query classes | authorization surface: needs the isolation, revocation and race tests of M5-A1/E3 to pass unchanged; this is the item that most needs maintainer review |
| 2 | **Compiler uses the eligibility snapshot** (plan step A3) and a bounded pinned/kind query instead of a full permitted scan plus `ORDER BY` | compile fixed cost, about 400 ms of the 527 ms floor | brings the no-match compile toward 100 to 150 ms at 100 000; outputs, order, completeness and receipts identical | generation rule of ADR-0046; the SQLite path stays as reference and fallback |
| 3 | **Cheap exact scan wins** (plan step A2): replace the per-occurrence `HashMap` lookup by a dense lookup indexed by record handle, skip vector building and sorting for single-token clauses, early-exit on empty eligibility | `occ_scan_filter` (65 to 85 % of owner time) | not estimated: the 0.21 to 0.24 us per occurrence includes the SQLite vocabulary-table read, which these changes do not shrink (raw unfiltered fetch is about 10 ms per 100 000 occurrences); a gain is possible but must be measured per change and dropped if not measurable | low; pure refactoring with differential tests against the existing path |

Not proposed: a derived postings structure, WAND or block-max pruning (A4), caches of results, or any new index architecture. **Honest expectation:** for common-term and multi-term queries at 100 000 records the occurrence count alone (100 000 to 950 000 per query) puts the owner path at 25 to 300 ms with the current data path, so **lexical Q5 at 100 000 records is probably not reachable by items 1 to 3**. Items 1 and 2 are justified independently of Q5 (they remove fixed costs of 49 ms and about 400 ms); item 3 can bring the single-term classes closer; reaching Q5 for `common_3`, `prefix`, `multi_topic` and `long_12` would need A4 (exact pruning under request-scoped statistics) or a derived postings structure outside SQLite, and the profile does not yet justify either. The report on A5 must say NOT MET if that remains the case.

## Limitations

- Synthetic corpus with a controlled vocabulary; the real distribution of term frequencies, shared-label ratios and grants differs. The 100 000 occurrence counts are specific to this generator.
- One machine, one controlled 100 000 run, 72 samples per class and scope for the search classes; intervals are not computed here. Percentiles near p99 on 72 samples are the maximum of a handful of values.
- The environment record of the 100 000 run lists commit `5b0ce7d` and uncommitted changes (see above); the instrumentation is in `ed6db49` and `f97ca4c`.
- The instrumentation has overhead (clock reads per span); spans are per clause or per phase, not per occurrence, and the `profile` feature is off in release builds used for certification.
- The cause of the non-linear eligible-rows time (7 ms to 280 ms) is a hypothesis.
- No ranking, authorization or eligibility behaviour was altered, and no quality claim is made.
- Lexical Q5 is still **NOT MET**; the commit-p95 gate is still unproven; the Windows intermittent timeout of `eligibility_precedes_the_pinned_limit` is unresolved; an end-to-end query deadline is still required before adapter exposure; the independent v2 evaluation is still required.

## Reproduction

```powershell
$env:KAIWEN_EVAL_SIZES = "10000"
$env:KAIWEN_EVAL_VAULT = "<empty directory on a disk with ample free space>"
cargo test --release -p memory-storage --features profile --test m5_eval -- --ignored --nocapture lexical_profile_report
cargo test --release -p memory-storage --features profile --test m5_eval -- --ignored --nocapture lexical_profile_probe
```

Check free disk first (the 100 000 fixture needs several GB and the release build more). Output goes to `target/tmp/m5e-lexprofile-<size>.json` and `m5e-lexprobe-<size>.json`.
