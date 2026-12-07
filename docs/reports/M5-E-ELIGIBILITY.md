# M5-E eligibility slice: materialized eligibility metadata (ADR-0046)

> **Status:** implemented on a **separate draft PR** stacked on the E1 to E3 PR; [ADR-0046](../adr/0046-materialized-eligibility-metadata.md) **Proposed**; maintainer review pending. **Q5 is met for dense retrieval in the controlled 100 000-record run and NOT MET for lexical retrieval.** Changes no default; no adapter exposure. · **Date:** 2026-12-07
> Measurements: commit `31cd45688779097b10159c624c586e04acde90d3`, `uncommitted_changes: false`, one machine (Windows 11, 12 logical CPUs), release build, deterministic synthetic 384-dimension vectors (speed and exactness only). Data: [1k](data/m5e-eligibility-1000.json), [10k](data/m5e-eligibility-10000.json), [100k](data/m5e-eligibility-100000.json), [write cost](data/) (`m5e-cost-mig12-*`).

## What was built

Per-request eligibility was 54 ms of the 74.6 ms E1 to E3 result at 100 000 records. It is a pure function of the request scope, the `current_state` columns and the live dependency relations ([ADR-0046](../adr/0046-materialized-eligibility-metadata.md)). The slice therefore materializes **metadata, not decisions**:

- Migration 12: `eligibility_generations`, advanced by triggers inside the transaction that changes any input (no code path, including a hand edit, can change an input without moving it).
- `eligibility.rs`: an immutable in-memory per-workspace snapshot (about 50 bytes per record: 5.0 MB at 100 000), built in the background from one read snapshot together with the generation read in it. A request uses it only if its own read transaction reads the **same generation**; otherwise (no snapshot, stale, over budget, build running) it uses the unchanged SQLite path, which stays the reference. The request scope (project, privacy rank, validity, dependency requirement) is applied afresh on every request with bit operations and a closure over the dependency edges, so no authorization decision is cached; principal, grant and policy changes change the scope argument, not a stored value. No TTL, no `PRAGMA data_version`.
- Bounded memory (`eligibility_cache_bytes`, default 64 MB) with eviction by a per-request use counter; dropped on purge.
- Both retrieval paths use it: the dense segment path (mask) and lexical `search` (`rid -> token count`).

## Results (warm, 100 queries x 5 repetitions, query embedding excluded; mean over repetitions; min to max in brackets)

| Records | Path | Off p50 | On p50 | Off p95 | On p95 | Identical (25 queries, ids + score bits) |
|---|---|---|---|---|---|---|
| 1 000 | dense (SegmentF32, 1 thread) | 1.9 ms | 3.0 ms | 3.4 ms | 3.7 ms | yes |
| 1 000 | lexical | 2.7 ms | 4.2 ms | 6.9 ms | 9.4 ms | yes |
| 10 000 | dense | 10.2 ms | 3.9 ms | 12.2 ms | 5.7 ms | yes |
| 10 000 | lexical | 12.7 ms | 7.2 ms | 42.7 ms | 32.8 ms | yes |
| 100 000 | dense | 77.1 ms | 26.5 ms | 91.2 ms | **36.4 ms** (23.7 to 48.2) | yes |
| 100 000 | lexical | 103.0 ms | 72.8 ms | 470.0 ms | **469.9 ms** (340 to 587) | yes |

- **Dense Q5 (p95 below 50 ms at 100 000): met in this run**, with a margin that is not large (the slowest repetition was 48.2 ms; run to run noise on this machine is several milliseconds). It was one controlled run; the claim should be repeated on the CI-like baseline before it is treated as settled.
- **Lexical Q5: NOT MET.** The snapshot lowers lexical p50 by about 30 % but leaves the p95 tail untouched at 470 ms: the tail is not eligibility; it is FTS matching and ranking of queries with very large candidate sets. This slice does not address it. **No overall Q5 success is claimed from the dense result.**
- At **1 000 records the snapshot is slower** (about +1 ms): evaluating the scope over a snapshot costs more than the small SQLite query at that size. Break-even is between 1 000 and 10 000. A size threshold below which the SQLite path is used is an obvious follow-up and was not added.
- Snapshot build: 0.01 s (1k), 0.02 s (10k), 0.27 s (100k). Peak process memory grew by about 7 MB at 100 000 (190.5 to 197.3 MB; includes the 5 MB snapshot).
- One unexplained observation: in the 100 000 run the segment build took 23.7 s in the "on" configuration against 3.0 s in "off" (the snapshot build itself took 0.27 s). It happened once, in the second of two sequential opens of the same vault; it did not affect the query results or the warm numbers but I have not found the cause and did not re-run it.

## Write-path cost of the triggers (migration 12)

Interleaved A/B with the existing cost harness, 3 runs x 2 rounds per side, the E1 to E3 head (`c2a3b11`) versus this branch, 400 commits per run.

| Condition | p50 | p95 | p99 |
|---|---|---|---|
| indexing inactive, no space | 5.26 -> 5.57 ms (+6 %) | 8.55 -> 13.51 ms (+58 %) | +6 % |
| space exists, no worker | 5.98 -> 6.08 ms (+2 %) | 21.47 -> 10.40 ms (-52 %) | -15 % |
| sparse foreground 50/s | 7.07 -> 5.94 ms (-16 %) | 20.41 -> 15.85 ms (-22 %) | -34 % |

p50 moves by at most +6 % and in both directions; p95 swings between -52 % and +58 % in the same comparison, i.e. **noise (2 to 4 times between rounds) is larger than any effect this A/B can resolve**. As for the covering index in the E1 to E3 report, the 20 % commit-p95 target is therefore **not demonstrated** by this harness; the triggers add one single-row update per affected statement and no measurable p50 cost. The other harness variants (rebuilding, segments busy) were not re-run for this slice because the triggers do not interact with them.

## Tests (`m5e_eligibility`, 11; workspace total 524 passed)

- Differential, randomized (4 seeds x 60 steps over creation in two projects and the workspace level, relations including dependency chains and cycles, supersession, archive, privacy changes, revision, redaction, writes in another workspace): snapshot equals the SQLite reference for **all 72 scope shapes** after every sixth step.
- Staleness: five kinds of canonical change each make the existing snapshot unusable until rebuilt; a hand edit of `current_state` moves the generation; another workspace's writes neither invalidate nor leak into this one.
- Revocation: withdrawing sharing, with a snapshot present, takes effect on the next request; removing the grant fails the request before any eligibility is built.
- Lexical results equal with and without the snapshot (ids and score bits, owner and agent, three project scopes), and the accelerated run does use the snapshot.
- Purge: the snapshot is dropped and rebuilt without the record; project isolation across the five scope shapes; dependency closure for chains, cycles and a broken support.

Not covered, stated plainly: the eviction **order** is not tested directly (the budget test checks that a snapshot that cannot fit is never kept and results are unchanged); the "racing commit" test is deterministic (pinned generations), not a multi-threaded race; the differential test was mutation-checked once (the privacy comparison of the snapshot weakened by one rank: `random_histories...` failed, the other ten passed) but triggers were not mutated individually.

## Limitations and unchanged requirements

- Lexical Q5 is not met; dense Q5 is met in one controlled run only. E4, E5, ANN and M5-F are not started; nothing about model choice changes.
- The memory snapshot is a derived accelerator; the SQLite path remains the reference and the fallback for every uncertain case. The end-to-end query deadline before adapter exposure, the Windows `eligibility_precedes_the_pinned_limit` timeout and the other reliability and production requirements are unchanged and unresolved.
