# M5-E report: derived vector segments, coverage metadata and exact parallel search (E1 to E3)

> **Status:** implemented on a draft PR; [ADR-0045](../adr/0045-derived-vector-segments.md) **Proposed**; maintainer review pending. **Q5 is NOT MET** (details below). Changes no retrieval default; no adapter exposure. · **Date:** 2026-12-07
> Measurements: commit `b78938ab35d84bd5601aad5e3182a4dd380d2fac`, `uncommitted_changes: false`, one machine (Windows 11, Intel 12th-gen, 12 logical CPUs), release build, deterministic synthetic 384-dimension vectors (speed and exactness only, nothing about retrieval quality). Data: [1k](data/m5e-engines-1000.json), [10k](data/m5e-engines-10000.json), [100k](data/m5e-engines-100000.json). Engines compared: the SQLite scan of M5-D (the oracle), `SegmentScalar` (oracle arithmetic over the mapped segment), `SegmentF32` (f32 pre-score, exact rescoring of the near-ties).

## Result in one table (warm, 100 queries x 5 repetitions, query embedding excluded; mean over repetitions)

| Records | SQLite oracle p95 | SegmentScalar 1 thread p95 | SegmentF32 1 thread p95 | SegmentF32 4 threads p95 | Identical to oracle (25 queries, all engines) |
|---|---|---|---|---|---|
| 1 000 | 14.2 ms | 4.3 ms | 4.0 ms | 3.8 ms | yes |
| 10 000 | 126.3 ms | 10.5 ms | 8.9 ms | 8.3 ms | yes |
| 100 000 | 1 257 ms | 109.8 ms | 85.5 ms | **74.6 ms** (range 72.5 to 76.8) | yes |

**Q5 (warm p95 below 50 ms at 100 000 records) is NOT MET.** The best configuration (SegmentF32, 4 threads) is 74.6 ms; 8 threads gave 74.9 ms (no gain). The exact result is 15 to 17 times faster than the SQLite scan, but 1.5 times above the target.

## Where the 100 000-record time goes (median per phase, SegmentF32, ms)

| Threads | Eligibility (SQLite, per request) | Compact metadata to mask | Vector scan | Select + exact rescoring | Result loading |
|---|---|---|---|---|---|
| 1 | 54.3 | 1.1 | 16.2 | 0.5 | 4.0 |
| 4 | 53.1 | 1.1 | 7.4 | 0.5 | 3.9 |

The vector scan itself (154 MB of `f32`) is fast (7 to 16 ms, as projected in the plan) and parallelism helps it. **Eligibility now dominates (about 54 ms): the same predicate as `eligible_rows`, evaluated per request over every record of the workspace through the covering index, with the authorization semantics unchanged.** I did not remove it: caching an eligibility decision across requests (for example keyed by `PRAGMA data_version`) is a memoized authorization decision and was left out of this slice on purpose (see ADR-0045, alternatives). Reaching 50 ms with the exact method therefore needs either that cache, designed and tested as its own slice, or a cheaper way to evaluate eligibility (for example pre-materialized per-workspace eligibility that is invalidated by any canonical change). No approximate index was built or is needed on the evidence: the scan phase is not the bottleneck.

## E1: storage, binding, deletion

- Segment bytes: 1.6 KB per record (162.4 MB at 100 000, 16.2 MB at 10 000, 1.6 MB at 1 000). Build time from a database read snapshot: 0.04 s, 0.34 s, 2.96 s. Disk overhead at 100 000: 17.5 % over the 928.8 MB vault.
- Memory: process peak grew 158 MB at 100 000 (the mapped segment, 28.6 MB to 186.9 MB). Pages are shared with the OS cache, not private heap.
- Behaviour verified by tests (`m5e_segments`, 12): exact equality with the oracle for every engine; stale generation never used and rebuilt; damaged or truncated files rejected with fallback; redaction and archive remove segment files before the acknowledgement; a purge is not reported complete while a reader lease holds a segment; deletion happens after the last lease drops (Windows mapped-file restriction); backups contain no segment bytes and a restore starts empty; a slow build never blocks canonical commits; concurrent publication and readers never see a torn or wrong answer.

## E2: coverage and eligibility metadata

- `memory_vectors.chunk_count` (migration 11) detects a missing or unusable chunk on both engines: the record is still scored by its remaining chunks, the result is not `complete`. Rows written before migration 11 were backfilled with the observed count, so earlier losses are not detectable.
- A record the caller may not see cannot change completeness, ranking or fallback (tested with a hidden record whose vectors were deleted).
- Cross-workspace, cross-project, policy-flip, archive, redaction, purge, restore and rebuild cases are covered by the M5-D matrix, re-run on the segment engine (`KAIWEN_DENSE_WARM=1`, 15 tests, also a CI step) plus `m5e_segments`.

## E3: kernels and parallelism

- `SegmentScalar` is bit-identical to the oracle. `SegmentF32` returned the same records, scores and order on every checked query at every size (25 queries per size against the oracle); its exactness argument depends on the 1e-3 rescoring margin and the f32 error bound (see ADR-0045), not on the test alone.
- At 100 000: scan 31.8 ms (scalar, 1 thread), 9.7 (scalar, 4), 16.2 (f32, 1), 9.7 (f32, 2), 7.4 (f32, 4), 7.2 (f32, 8). Gains stop at 4 threads. Ranking is deterministic whatever the thread count (total order score, newer commit, identifier).
- No hand-written SIMD intrinsics and no new dependency beyond `memmap2` and `rayon`: the f32 kernel is an 8-lane loop that the compiler vectorizes. Whether it uses AVX2 on a given build was not inspected; it was not compared with a dedicated SIMD crate.

## Cost on the write path (honest, measured differently from the target)

Canonical record creation in the evaluation harness (including the covering index `idx_current_compact` and the vector triggers; index synthetic vectors excluded) was slower than in the M5-D runs: 1k 4.36 s to 4.96 s (+14 %), 10k 64.5 s to 86.0 s (+33 %), 100k 655.6 s to 742.3 s (+13 %). These are single runs on different days with other work running on the machine in some of them, so the figures are indicative, not a controlled A/B; the direction is expected, because the covering index duplicates the eligibility columns and `fts_tokens` for every current revision. A controlled with/without comparison of foreground commit latency, with and without a concurrent segment build, was **not** done; the test `a_slow_segment_build_never_blocks_canonical_commits` proves absence of blocking, not latency. Segment builds read on a separate reader connection and never take the writer.

## Limitations and what is not claimed

- Q5 not met (above). Warm only; the first request after any vector change pays the SQLite scan (1.2 s at 100 000) until the background build finishes (about 3 s).
- Single machine, synthetic vectors, no CI numbers; the Windows writer timeout of M5-D and the mandatory end-to-end deadline before adapter exposure remain open.
- Missing chunks are detected only for rows written after migration 11.
- One `unsafe` module (the read-only mapping); soundness argument in the code and ADR.
- The power-loss validation of ADR-0042 still applies. No million-record run; no ANN; no quantization (E4) or model comparison (E5) was started.

## Next (proposals, not started)

1. A separate slice for eligibility cost (the 54 ms), with its own ADR and authorization tests.
2. E4 and E5 preparation per the [plan](../M5-E-PLAN.md#3a-model-comparison-order-maintainer-set-2026-12-06): no downloads without approval.
