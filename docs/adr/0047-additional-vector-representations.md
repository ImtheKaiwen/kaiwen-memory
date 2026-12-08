# ADR-0047: Additional derived vector representations next to the FP32 reference (M5-E, B0 design proposal)

- Status: **Proposed**; accepted by the maintainer as a design proposal, not as an implementation decision (2026-12-08) (design only; B1 measurements and any production wiring are not started and need maintainer approval). Builds on [ADR-0045](0045-derived-vector-segments.md) (segments, generation binding, purge obligations) and [ADR-0046](0046-materialized-eligibility-metadata.md) (eligibility snapshot). Plan: [M5-E-NEXT-PACKAGES](../M5-E-NEXT-PACKAGES.md), package B.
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

1. **FP16 storage** (scan converts to f32). Conversion needs either integer bit manipulation (no dependency, slower) or the `half` crate (a new dependency, needs approval); `unsafe_code` stays denied outside `segment_map.rs`.
2. **INT8 with a per-vector scale.** Expected to be much looser than FP16: with a scale of `max|x| / 127` the worst-case cosine uncertainty of a 384-dimensional unit vector is of the order of 0.01 to 0.05, larger than the score gaps near the top-K in clustered data. If most requests fall back to FP32, INT8 is not beneficial regardless of its payload size.
3. **Not in this ADR:** binary vectors, product quantization, Matryoshka truncation (model-specific), graph indexes. They are outside B0.

## Error bound (required before B1)

The reference score is `cos(q, x) = (q . x) / (|q| |x|)` over the stored vectors as they are (they need not be unit vectors), accumulated in `f64` and clamped to [-1, 1]. A shortlist is exact only if its bound holds for that quantity for **every** finite input, so the bound is not derived from assumed unit norms or from a type's nominal precision:

1. **Cosine-invariant prescaling, per vector, before conversion.** `x` is multiplied by the power of two (FP16) or divided by `max|x|` (INT8), computed in `f64`, that brings its largest magnitude into the representation's range. Components near `f32::MAX` cannot overflow, and a vector made entirely of small or subnormal values keeps its direction. Without this, FP16 overflows above 65 504 and flushes components below 2^-25.
2. **Measured residual, not nominal precision.** At build time, in `f64`: `r = |x' - x^| / |x'|`, where `x'` is the prescaled vector and `x^` is what the scan will actually decode. This includes every rounding, every component that became zero or subnormal, and the quantization step. It is stored with the vector, rounded **up** (never to nearest).
3. **Normalization.** For non-zero `u`, `v`: `|u/|u| - v/|v|| <= 2 |u - v| / |u|`. Therefore `|cos(q, x) - cos(q, x^)| <= 2 r`. The approximate score divides by the norm of the **decoded** vector, `|x^|`, never by the norm of the original.
4. **Quantized query** (INT8 integer dot): the query has its own measured residual `r_q`, and the bound is `2 r + 2 r_q`. With an unquantized query `r_q = 0`.
5. **Arithmetic of the approximate scan.** If it accumulates in `f32`, add the summation bound `gamma = D u / (1 - D u)` with `u = 2^-24` (about 2.3e-5 at D = 384); an exact integer dot or `f64` accumulation needs only the `f64` term (below 1e-12). The reference's own `f64` rounding is added as the same constant.
6. **Degenerate inputs.** A vector with a non-finite component or zero norm stays unusable, exactly as in the reference. A vector whose decoded form is zero or non-finite, or whose `r` is not finite, is flagged **always rescore**. A query the reference accepts but that cannot be quantized takes the FP32 path.

**Rounding of the approximate score itself.** In `f32` the term of item 5 uses `n = 2D + 4` operations (dot product, decoded norm, square root, division) in `gamma = n u / (1 - n u)`, and every stored or computed bound is rounded up.

**Shortlist rule, over distinct memories.** A memory's reference score is the cosine of its **best chunk**. With `eps_c` the sum above for chunk `c`, a memory `m` has `L(m) = max_c (approx_c - eps_c)` over its chunks. `T` is the K-th largest `L(m)` over **distinct eligible memories** (K = offset + limit), never over chunks: K chunks of one memory would otherwise raise `T` and displace another true top-K memory. Every chunk of an eligible memory with `approx_c + eps_c >= T` is rescored exactly (equality included, so ties resolved by commit and identifier cannot be lost), and the rescored chunks are reduced to one score per memory. With fewer than K eligible memories all are rescored. If the shortlist exceeds its cap, the request takes the exact FP32 scan. **Both the exact rescoring and this fallback are mandatory in exact mode.**

B1 must test the bound itself (no observed `|reference - approx| > eps`) on random, clustered and near-tie vectors, non-unit norms spanning many orders of magnitude, all-subnormal vectors, components near `f32::MAX`, mixed huge and tiny components, and single-non-zero vectors, and memories with many near-identical chunks competing with single-chunk memories at the K boundary.

Rejection rule written in advance: a configuration that returns anything other than the exact FP32 top-K (ids, scores, order) in exact mode is rejected. FP16 or INT8 used as the *final* scoring representation (no rescoring) would be an approximate mode; it would be labelled as such, never the default, and is evaluated separately if at all.

## Decision proposed (for review, not yet taken)

1. B1 is a **harness-only** comparison (no production wiring): first a small screening at 1 000 and 10 000 records comparing the existing FP32 segment, FP16 with exact rescoring and INT8 with exact rescoring, from the same vectors (including multi-chunk memories) and with the existing eligibility masks; 100 000 records are considered only after that report. Given the current dense latency, the main justification for quantization is resource efficiency (total storage and peak memory), not more speed.
2. Production wiring (B3) only on a separate approval after the B1 report, behind `StoreOptions`, with the purge, restore, damage and crash tests of `m5e_segments` and `m5e_purge`.
3. The decision between "rescore from the canonical SQLite FP32" and "keep an FP32 segment" is made on B1 numbers (disk, memory, latency), not before.

## Metrics B1 must report (per representation and size)

Exact top-K agreement (recall@K of the true top-K, first lost member, **fraction of requests that fall back to FP32**), shortlist size distribution (median, p95, p99, max), derived bytes and **total disk including the canonical copy**, retained mapped bytes and peak process memory, build time, warm p50/p95/p99 single-thread and bounded-parallel with the scan, shortlist and rescoring phases separate, rescoring latency from SQLite versus from an FP32 segment. Synthetic vectors must include clustered and near-tie cases (the uniform random case flatters quantization). Quality loss on the frozen v1 sets is a smoke check only; no model, dimension or default is chosen from it ([V2 workflow](../../eval/V2-EVALUATION-WORKFLOW.md)).

## Alternatives considered

- **Do nothing:** keeps the simplest design; dense is already at the Q5 target in one controlled run. The reason to continue is memory and disk at larger sizes, which the E1 to E3 report projects (1.6 KB per record) and which have not been shown to matter yet.
- **Quantize and score approximately:** rejected for the exact mode (ranking changes without a bound).
- **ANN:** out of scope; its entry condition (exact approaches fail Q5) is not met for dense.

## Limitations

Nothing here is measured; the bounds above are arithmetic and untested. The B1 report may conclude that neither representation is worth wiring, and that is an acceptable outcome. A smaller payload is not evidence of benefit.

## B1 screening result (2026-12-08)

Harness only, 1 000 and 10 000 records ([report](../reports/M5-E-QUANTIZATION-SCREENING.md)): no bound violation and exact agreement with FP32; recommendation to keep FP32. Nothing is wired; B3 is not proposed.
