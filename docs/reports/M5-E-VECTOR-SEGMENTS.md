# M5-E report: derived vector segments, coverage metadata and exact parallel search (E1 to E3)

> **Status:** E1 to E3 closed with conditions; [ADR-0045](../adr/0045-derived-vector-segments.md) **Accepted with conditions** (2026-12-07). **Q5 was NOT MET by this slice** (details below; the later eligibility slice, ADR-0046, changes this for dense only). Changes no retrieval default; no adapter exposure. · **Date:** 2026-12-07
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

- `SegmentScalar` is bit-identical to the oracle. `SegmentF32` returned the same records, scores and order on every checked query at every size (25 queries per size against the oracle); its exactness argument depends on a rescoring margin of twice the f32 error bound and on that bound holding, which it does only for vectors with a Euclidean norm in [2^-48, 2^48]. **Review finding (2026-12-07):** the first version relied on the bound for every finite vector; a test with extreme finite stored vectors (overflowing or underflowing products, subnormal elements) returned a wrong top-1 when the range guard was disabled. Now a query outside the range is answered by the scalar f64 kernel and a stored row outside it is scored with the f64 reference inside the fast scan; the margin scales with the dimension (`m5e_exactness`: near ties, exact duplicates, extreme vectors, extreme queries, dimension 4096).
- At 100 000: scan 31.8 ms (scalar, 1 thread), 9.7 (scalar, 4), 16.2 (f32, 1), 9.7 (f32, 2), 7.4 (f32, 4), 7.2 (f32, 8). Gains stop at 4 threads. Ranking is deterministic whatever the thread count (total order score, newer commit, identifier).
- No hand-written SIMD intrinsics and no new dependency beyond `memmap2` and `rayon`: the f32 kernel is an 8-lane loop that the compiler vectorizes. Whether it uses AVX2 on a given build was not inspected; it was not compared with a dedicated SIMD crate.

## Cost on the write path (controlled A/B, review of 2026-12-07)

Method: the existing M5-B cost harness (fresh vault per run, 2 000 base records, 400 timed foreground commits per run, synthetic text, 64-dimension fake embedder), extended with M5-E variants. The baseline binary (`70ffd90`, the M5-D merge, clean worktree) and the head binary (`ba89821`, clean) were built first and then run **alternately** (baseline, head, baseline, head, baseline, head; 2 rounds each, so 6 runs per variant) on the same machine so that load changes hit both. Data: [baseline runs](data/m5e-cost-baseline-70ffd90-run1.json) (runs 2 and 3 alongside), [head runs](data/m5e-cost-head-ba89821-run1.json). Values are medians over the 6 per-run percentiles, foreground `create_memory` latency in ms.

| Condition | p50 | p95 | p99 | p95 vs its baseline |
|---|---|---|---|---|
| A0 baseline `70ffd90`: no space | 4.30 | 7.45 | 21.3 | (reference) |
| A1 baseline: space exists, jobs queue, no worker | 4.39 | 8.99 | 23.0 | (reference) |
| A2 baseline: full index worker | 5.40 | 9.49 | 26.8 | (reference) |
| B0 head: no space (migration 11 and covering index, segments enabled, none built) | 5.29 | 12.52 | 26.3 | +68 % (see below) |
| B1 head: space exists, no worker | 5.21 | 9.36 | 27.4 | +4 % |
| B2 head: full index worker | 5.16 | 11.16 | 30.8 | +18 % |
| C1 head: B1 with `idx_current_compact` dropped | 4.87 | 8.57 | 25.1 | -5 % |
| D1 head: space active and indexed, **segments off**, idle | 5.21 | 13.99 | 25.0 | |
| D2 head: same, **segment built and valid, idle** | 5.06 | 13.06 | 23.6 | -7 % vs D1 |
| E1 head: worker plus continuous dense querier, **segments off** (control) | 7.91 | 12.82 | 27.7 | |
| E2 head: same, **segments on, rebuilding concurrently** | 5.87 | 12.99 | 24.4 | +1 % vs E1 |

Reading, with the uncertainty stated: the per-run p95 values scatter by a factor of 2 to 4 inside one condition (for example B0: 6.6 to 24.6 ms; A1: 7.2 to 24.7 ms), so differences below roughly 30 % in p95 are **not resolvable** with 6 runs; p50 is steadier (about 10 % scatter).
- **Covering index** (B1 against C1, same code, index dropped): about +7 % p50 and +9 % p95. This is the write cost of `idx_current_compact` that is attributable.
- **Migration 11 and the covering index against the M5-D baseline**: p50 +19 to +23 % in B0 and B1, p50 -4 % in B2; p95 +4 % (B1) and +18 % (B2), **+68 % in B0**. The B0 figure exceeds the 20 % p95 target on its face, but its spread (6.6 to 24.6 ms) overlaps the baseline's, and the same code with a space (B1) shows +4 %; I cannot attribute the B0 excess to the change rather than to noise, and I do not claim the 20 % p95 target is met for B0. A quieter machine and more runs would be needed to settle it.
- **Segments enabled and idle** (D2 against D1): no measurable difference (p50 -3 %, p95 -7 %).
- **Concurrent segment rebuilding** (E2 against E1): no measurable p95 difference (+1 %), and p50 is lower than the control because the control's queries run the SQLite scan on the reader pool. During E2 the segment answered 94 % of the dense queries (for example 859 of 877) and 3 to 4 builds were published per run; the builds read on their own reader connection and never take the writer.
- **Rebuild throughput and memory**: a 2 000-record, 64-dimension segment is 0.69 MB; at 100 000 records and 384 dimensions a build took 2.96 s for 162.4 MB (about 34 000 rows per second, 55 MB per second) and the process peak grew by 158 MB, the mapped file.

## Final targeted checks before closure (2026-12-07)

- **Retrying a committed purge.** `submit_lane` suppressed a sweep failure whenever the purge counter had not moved during the call. Through today's service paths every retry (same idempotency key, no key, another key, a replayed redaction plan) already fails earlier on state ("the memory is archived", plan token) and the new tests `retrying_a_committed_*` pin that, but a store-level command that commits nothing could have been acknowledged while the cleanup obligation was open. **Fixed:** a failed sweep now also refuses the acknowledgement of any command that names a workspace whose obligation is still open (`WriteCommand::workspace_hint`; commands naming no workspace keep the old rule). Consequence, deliberate and fail-safe: while a workspace's cleanup is failing, writes to that workspace report "committed, but the purge is not complete, retry"; other workspaces are unaffected (`a_write_to_a_workspace_with_an_open_obligation...`, mutation-checked: disabling the new rule fails it).
- **`wipe_derived_dir` ignored errors.** It now returns an error when the directory cannot be removed or still exists afterwards, and a restore propagates it instead of claiming success (`a_restore_that_cannot_remove_the_derived_directory...`, with fault injection `fault_fail_restore_wipe`). A restore already refuses a non-empty target, so a leftover directory cannot normally occur there; this closes the silent-failure path rather than a reproduced one.
- Not reopened: the numerical range guard and scalar fallback (accepted), the write-path measurements (unchanged, including the observed +68 % p95 in the no-space condition and the undemonstrated 20 % gate).

## Limitations and what is not claimed

- Q5 not met (above). Warm only; the first request after any vector change pays the SQLite scan (1.2 s at 100 000) until the background build finishes (about 3 s).
- Single machine, synthetic vectors, no CI numbers; the Windows writer timeout of M5-D and the mandatory end-to-end deadline before adapter exposure remain open.
- Missing chunks are detected only for rows written after migration 11.
- One `unsafe` module (the read-only mapping). Its soundness argument holds against this process only: another process of the same user can modify or truncate a mapped segment file, which is undefined behaviour for the borrowed slice (a crash, a wrong dense result or a panic), not only a guaranteed fault. Accepted and documented in `segment_map.rs` and ADR-0045; the same user can already rewrite `vault.db`.
- **Purge correctness review (2026-12-07):** purge obligations are now rows committed in the purging transaction (`derived_purge_seq`) and fulfilled per workspace by a serialized sweep that removes and verifies the workspace directory; a failed removal, an orphaned `.seg` or `.part` file, a lease, a build in flight, one failing workspace among several and concurrent acknowledging callers are covered by `m5e_purge` (7 tests, fault injection and counters, no sleeps for ordering). The race between a concurrent caller and a draining caller was found by reading the code; two attempts to trigger it dynamically on the old code did not reproduce it (the redaction plan tokens serialize concurrent redactions), so the new test proves the new behaviour, not the old failure.
- The power-loss validation of ADR-0042 still applies. No million-record run; no ANN; no quantization (E4) or model comparison (E5) was started.

## Next (proposals, not started)

1. A separate slice for eligibility cost (the 54 ms), with its own ADR and authorization tests.
2. E4 and E5 preparation per the [plan](../M5-E-PLAN.md#3a-model-comparison-order-maintainer-set-2026-12-06): no downloads without approval.
