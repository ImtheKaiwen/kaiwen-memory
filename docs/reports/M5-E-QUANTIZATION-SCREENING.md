# M5-E E4: FP16 and INT8 screening against the FP32 reference (ADR-0047 B1)

> **Status:** harness-only screening at 1 000 and 10 000 records; nothing is wired into the product. **Decision (maintainer, 2026-12-08): keep FP32; E4 closed as evaluated, quantized representations deferred.** Design: [ADR-0047](../adr/0047-additional-vector-representations.md). · **Date:** 2026-12-08

## What was run

- Harness: `memory-storage/tests/quant_common` and `m5e_quant` (representations, bound, shortlist over distinct eligible memories, FP32 fallback above 512 shortlisted memories). FP16 is converted in safe Rust (no new dependency, no F16C); INT8 uses one scale per vector. K = 20, 200 queries.
- Vectors: E5 Small embeddings of synthetic sentences (approved local package; `memory-inference/tests/m5e_vectors.rs`), synthetic clustered, synthetic random. The E5 pool has 8 192 document vectors, so the 10 000 vaults (17 798 rows) contain exact duplicates. Every fifth record has several chunks. Owner and an externally bound agent (half the records).
- One vault per size and vector kind; one process per representation and rescoring source; three measured passes after one warm-up pass. One machine, one run, not a certified idle machine. Raw data: `data/m5e-quant-*.txt`.

## Correctness

- In every vault the harness's FP32 reference equals the product's dense search (identifiers, score bits, order) for owner and agent on all 200 queries.
- Every representation and source returned the reference top-K on **600 of 600** requests per principal and vault. **No error-bound violation** over every row and query (largest observed error / bound: FP32 0.006, FP16 0.11, INT8 0.13) and **no FP32 fallback** at these sizes.
- Synthetic adversarial tests (CI): random, clustered, near and exact ties, norms from 1e-30 to 1e30, components at `f32::MAX`, subnormals, mixed magnitudes, single non-zero, unusable vectors, memories with 40 identical chunks, dimensions 3, 17 and 384, small shortlist cap to exercise the fallback. No counterexample; largest error / bound 0.50. This is testing, not a proof.

## Storage at 10 000 records (vector bytes, MB; 17 798 rows)

| Design | Derived | Canonical FP32 + derived | Against today |
|---|---|---|---|
| FP32 segment (today) | 27.5 | 54.8 | |
| FP16, rescoring from SQLite | 13.8 | 41.1 | -25 % |
| INT8, rescoring from SQLite | 7.0 | 34.3 | -37 % |
| FP16 and the FP32 segment kept | 41.3 | 68.6 | +25 % |
| INT8 and the FP32 segment kept | 34.5 | 61.8 | +13 % |

The database file itself is about 149 MB, so the INT8 saving is about a tenth of database plus derived data. Encoding time: FP32 43 to 52 ms, FP16 242 to 276 ms, INT8 86 to 88 ms (excluding reading SQLite and writing files).

## Process memory added by retrieval (10 000, MB; retained equals peak)

| Representation | FP32 segment source | SQLite source |
|---|---|---|
| FP32 | 35 to 51 | 33 |
| FP16 | 23 to 44 | 20 |
| INT8 | 33 to 38 | 13 |

Working-set growth from before mapping the files, including record loading. Variation between vector kinds is large with the segment source. The operating system's file cache of `vault.db`, on which SQLite rescoring relies, is not counted.

## Latency at 10 000 records (p95 ms over the three vector kinds, owner / agent)

| Representation, source | Scan | Rescoring | Retrieval | With loading 20 records | Shortlist p95 (memories) |
|---|---|---|---|---|---|
| FP32, segment | 2.2-2.8 / 2.1 | 0.02 / 0.03 | 2.2-2.9 / 2.2 | 4.4-7.0 / 6.9-7.5 | 21-27 / 21-25 |
| FP16, segment | 3.6-4.0 / 2.2-2.7 | 0.03-0.08 / 0.03-0.08 | 3.6-4.1 / 2.2-2.8 | 7.6-8.5 / 6.6-7.8 | 24-85 / 23-64 |
| INT8, segment | 1.3-4.2 / 1.1-1.3 | 0.07-0.20 / 0.07-0.15 | 1.5-4.4 / 1.2-1.4 | 3.4-16.3 / 5.6-6.6 | 67-279 / 63-150 |
| FP32, SQLite | 2.0-3.0 / 1.5-1.9 | 1.9-2.5 / 2.1-2.6 | 4.0-5.2 / 3.6-4.2 | 7.8-9.6 / 7.6-8.6 | 21-27 / 21-25 |
| FP16, SQLite | 3.9-4.8 / 2.4-2.7 | 2.3-7.4 / 2.6-5.8 | 6.1-11.3 / 5.2-8.0 | 10.1-15.4 / 9.6-12.1 | 24-85 / 23-64 |
| INT8, SQLite | 2.1-2.2 / 1.1-1.3 | 5.9-28 / 6.1-14 | 7.8-30 / 7.4-15 | 12-35 / 12-20 | 67-279 / 63-150 |

Harness retrieval excludes eligibility, which is the same for all (product measurement: p95 0.1 to 0.2 ms at 10 000, 0.2 to 0.4 ms at 1 000). The product's whole dense search for comparison: p95 6.3 to 9.4 ms at 10 000, 3.4 to 3.9 ms at 1 000. At 1 000 records retrieval with the segment source is below 0.4 ms for every representation; SQLite rescoring costs 0.6 to 2.5 ms, up to 8 ms for INT8 on E5 vectors.

## Reading

- **FP16: no meaningful advantage.** The scan is slower here (software conversion), and it saves storage only without the FP32 segment.
- **INT8 with the segment kept:** often a faster scan, but more disk and no clear memory saving.
- **INT8 with SQLite rescoring:** the only design with a consistent resource benefit (derived data a quarter, about 20 MB less memory at 10 000). It pays with rescoring latency that follows the shortlist size (p95 up to 28 ms of point lookups, against 0.02 ms from the segment), and the shortlist is 3 to 11 times that of FP32.

## Recommendation

**Keep FP32.** There is no stated memory or disk requirement that FP32 fails, and the absolute saving at these sizes is small. **No 100 000 evaluation is recommended now.** If a resource requirement appears, INT8 with canonical rescoring is the candidate to evaluate, with these open questions first: shortlist growth and fallback frequency with denser neighbourhoods at larger sizes (an FP32 fallback through SQLite would be expensive and was never triggered here), a batched read of the shortlist instead of point lookups (not tried), and purge, restore and snapshot behaviour of a second derived representation.

## Limits

Synthetic text, no quality claim; one run; `K = 20` only (offsets enlarge the shortlist); the harness scan is single-threaded without explicit SIMD; the 512 cap is a screening choice.
