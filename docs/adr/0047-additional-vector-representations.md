# ADR-0047: Additional derived vector representations next to the FP32 reference (M5-E, B0 design proposal)

- Status: **Proposed** (design only; B1 measurements and any production wiring are not started and need maintainer approval). Builds on [ADR-0045](0045-derived-vector-segments.md) (segments, generation binding, purge obligations) and [ADR-0046](0046-materialized-eligibility-metadata.md) (eligibility snapshot). Plan: [M5-E-NEXT-PACKAGES](../M5-E-NEXT-PACKAGES.md), package B.
- Date: 2026-12-07
- Related: [eval/GATES.md](../../eval/GATES.md) (Q5, frozen), [V2 evaluation workflow](../../eval/V2-EVALUATION-WORKFLOW.md)

## Context

After the closure of E1 to E3 and the eligibility slice, dense search at 100 000 records is 26.5 ms p50 and 36.4 ms p95 in one controlled run. Of that, the vector scan over the 154 MB FP32 segment is the part a smaller representation could shrink (7 to 16 ms at 100 000 records in the E1 to E3 report; the rest is eligibility, mask construction, result hydration and the exact rescoring). The question of this ADR is whether additional, smaller representations are worth their complexity, **against the exact FP32 reference** and without assuming they are.

## What a representation costs: payload is not total storage

The comparison that matters is not "bytes per vector of the new representation" but what the system holds in total, because the FP32 vector is retained in every exact design:

- **Canonical copy.** `memory_vectors` in SQLite already stores the FP32 vector (D x 4 bytes, 1 536 bytes at D = 384). It is canonical, backed up, and the oracle.
- **Derived FP32 segment (today).** A second FP32 copy, memory-mapped, 1.6 KB per record, never in backups.

| Design | Derived bytes per vector (D = 384) | Retained FP32 | Total disk per vector (canonical + derived) | Hot working set of a scan |
|---|---|---|---|---|
| Today: FP32 segment | 1 536 + metadata | in the segment itself | 3 072 | 1 536 |
| FP16 segment, exact rescoring from the canonical FP32 | 768 | SQLite only | 2 304 | 768 |
| INT8 segment (+ scale and norm, about 392), exact rescoring from the canonical FP32 | about 392 | SQLite only | about 1 928 | about 392 |
| INT8 segment **and** the FP32 segment kept for rescoring | 392 + 1 536 | segment | 3 464 (**larger than today**) | 392 per scan; shortlist rows touch the FP32 pages |

Three consequences, to be tested rather than assumed:

1. **Disk can grow, not shrink**, when the derived FP32 segment is kept next to a quantized one. A representation saves disk only if rescoring reads the canonical FP32 from SQLite (no FP32 segment), which has its own cost: random reads of the shortlist rows through SQLite (page reads and BLOB copies for hundreds of rows per query) instead of a memory-mapped index. That latency is unmeasured and may cancel the scan saving.
2. **Memory benefit is bandwidth and working set, not total bytes.** The scan touches only the small representation (39 MB instead of 154 MB at 100 000 records for INT8); the shortlist touches a few FP32 rows. Whether that lowers p95 depends on whether the scan is memory-bound at the measured thread counts (the E1 to E3 evidence says 8 threads gave no gain over 4, which suggests it is partly bound already).
3. **The achievable gain on Q5 is bounded** by the scan phase (7 to 16 ms of 36 ms p95 at 100 000 records). It does not change a Q5 verdict that is already below target for dense; its value is at larger sizes and lower memory, and the report must say so rather than present a smaller file as a win.

## Candidates and the exactness contract

All candidates are **derived** (ADR-0045: bound to generation and epoch, never in backups, removed before a purge is acknowledged). FP32 stays the reference. The returned scores and order are always the exact FP32 ones; a representation only chooses which rows are rescored.

1. **FP16 storage** (scan converts to f32). Per-element relative error at most 2^-11, so the dot-product error is at most about 5e-4 for unit vectors: a tight shortlist bound. Conversion needs either integer bit manipulation (no dependency, slower) or the `half` crate (a new dependency, needs approval); `unsafe_code` stays denied outside `segment_map.rs`.
2. **INT8 with a per-vector scale** (scale and norm stored per vector). A rigorous worst-case dot error is `||q|| * (s/2) * sqrt(D)` with `s = max|x| / 127`: about 0.012 to 0.023 for unit vectors at D = 384, **orders of magnitude larger than the score gaps near the top-K** in clustered data. The rigorous shortlist (every candidate whose upper bound reaches the K-th largest lower bound) can therefore be large; typical errors are far smaller than the worst case, but exactness requires the worst-case bound. The design must have a cap on the shortlist and an **exact fallback to the FP32 scan** when it is exceeded; the fraction of requests that fall back is a primary metric. If that fraction is high, INT8 is not beneficial regardless of its payload size.
3. **Not in this ADR:** binary vectors, product quantization, Matryoshka truncation (model-specific), graph indexes. They are outside B0.

Rejection rule written in advance: a configuration that returns anything other than the exact FP32 top-K (ids, scores, order) in exact mode is rejected. FP16 or INT8 used as the *final* scoring representation (no rescoring) would be an approximate mode; it would be labelled as such, never the default, and is evaluated separately if at all.

## Decision proposed (for review, not yet taken)

1. B1 is a **harness-only** comparison (no production wiring): build FP16 and INT8 segments from the same vectors at 1 000, 10 000 and 100 000 records, with the existing eligibility masks, and measure the metrics below against the FP32 reference.
2. Production wiring (B3) only on a separate approval after the B1 report, behind `StoreOptions`, with the purge, restore, damage and crash tests of `m5e_segments` and `m5e_purge`.
3. The decision between "rescore from the canonical SQLite FP32" and "keep an FP32 segment" is made on B1 numbers (disk, memory, latency), not before.

## Metrics B1 must report (per representation and size)

Exact top-K agreement (recall@K of the true top-K, first lost member, **fraction of requests that fall back to FP32**), shortlist size distribution (median, p95, p99, max), derived bytes and **total disk including the canonical copy**, retained mapped bytes and peak process memory, build time, warm p50/p95/p99 single-thread and bounded-parallel with the scan, shortlist and rescoring phases separate, rescoring latency from SQLite versus from an FP32 segment. Synthetic vectors must include clustered and near-tie cases (the uniform random case flatters quantization). Quality loss on the frozen v1 sets is a smoke check only; no model, dimension or default is chosen from it ([V2 workflow](../../eval/V2-EVALUATION-WORKFLOW.md)).

## Alternatives considered

- **Do nothing:** keeps the simplest design; dense is already at the Q5 target in one controlled run. The reason to continue is memory and disk at larger sizes, which the E1 to E3 report projects (1.6 KB per record) and which have not been shown to matter yet.
- **Quantize and score approximately:** rejected for the exact mode (ranking changes without a bound).
- **ANN:** out of scope; its entry condition (exact approaches fail Q5) is not met for dense.

## Limitations

Nothing here is measured; the bounds above are arithmetic. The B1 report may conclude that neither representation is worth wiring, and that is an acceptable outcome. A smaller payload is not evidence of benefit.
