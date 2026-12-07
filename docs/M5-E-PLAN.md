# M5-E implementation plan: fast exact search, precision and model comparison

> **Status:** E1 to E3 implemented on draft PRs (ADR-0045 Proposed, [report](reports/M5-E-VECTOR-SEGMENTS.md)); **E4, E5 and the v2 evaluation are still plan only**: no model or native runtime has been downloaded or installed, and nothing in E4 to E7 starts before maintainer approval. Proposals, not decisions; every ADR would be created as Proposed. · **Date:** 2026-12-06
> Inputs: [M5-D report](reports/M5-D-EXACT-DENSE-RETRIEVAL.md), [ADR-0044](adr/0044-exact-dense-retrieval.md), [ADR-0042](adr/0042-vector-index-storage-and-jobs.md), [ADR-0034](adr/0034-derived-index-and-embedding-spaces.md), [M5 architecture](M5-ARCHITECTURE.md), [eval/GATES.md](../eval/GATES.md) (frozen).

## 1. Goal and what M5-D measured

Goal: meet Q5 (warm search p95 below 50 ms at 100 000 records, without query embedding) **while keeping the FP32 result of M5-D as the reference**, then compare precision, dimension, runtime and model choices against it. M5-D left these measured facts (one machine, Windows, 100 000 synthetic 384-dimension vectors, [data](reports/data/m5d-scale-100000.json), dirty-tree provenance noted in the report):

| Fact | Value |
|---|---|
| dense p50 / p95 | 1.81 s / 1.93 s (repetition spread 1.0 to 2.0 s) |
| raw scan of every blob, no scoring | 274 ms |
| cosine arithmetic | about 0.2 microseconds per vector (about 20 ms per 100 000, single thread) |
| profile at 10 000 records | eligibility 3.6 ms, identifier map 69 ms, vector scan 103 ms, result load 3.5 ms |
| reading the 1.5 KB blob vs only its length | 47 ms vs 11 ms per 10 000 rows (overflow pages of a `WITHOUT ROWID` row) |
| reader page cache 2 MB to 128 MB | identifier map 69 ms to 8 ms, vector scan unchanged |
| vector payload | 153.6 MB of `f32` at 100 000 x 384 |

Reading: the arithmetic is not the cost; page-structured storage, per-row overhead and the identifier map are. A contiguous array of 100 000 x 384 `f32` is 154 MB; at a memory bandwidth of the order of 10 GB/s a full pass is of the order of 15 ms before any parallelism. **That is a projection, not a measurement**; M5-E must measure it before any claim, and the lexical baseline (273 ms) shows that eligibility and ranking outside the vector pass also need to fit the budget.

## 2. Work packages, in order, each with its gate

Every package: a Proposed ADR first, a comparison against the **unchanged M5-D FP32 exact result** on the same frozen sets and the same synthetic generator, safety tests (eligibility, revision, scope isolation, purge, interference) re-run unchanged, and a report with exact commit and clean-tree status.

### E1. Contiguous FP32 vector storage, memory-mapped derived index (priority 1)
- A derived, rebuildable segment per (workspace, space): fixed-width records `[f32; D]`, 64-byte aligned, plus a small header (space id, dimension, count, format version, checksum). Memory-mapped read-only (`memmap2`, already in the dependency tree at 0.9.12, MIT OR Apache-2.0).
- SQLite stays the source of truth (ADR-0042). The segment is derived: lost, stale or checksum-failing means fall back to the M5-D SQLite scan and schedule a rebuild; never serve a segment that does not match the committed vector rows.
- Open questions to decide in the ADR (ADR-0034 left them open): segment per space or per workspace; where it lives (inside the vault directory, covered by backup and by the secrets/permissions rules); atomic publish (write temp, fsync, rename) and the generation number that binds a segment to a database state; behaviour on Windows memory mappings (open file prevents replacement; reader lease and generation swap).
- Gate: results (scores to 1e-12 where the arithmetic is identical, and identical order) equal to the SQLite scan; mapped read p95 measured at 10 000, 100 000 records.

### E2. Compact eligibility and revision metadata (priority 1)
- The identifier map and current-revision check cost 69 ms of 175 ms at 10 000 records. Replace the per-query `HashMap<String, ...>` with a compact per-segment table: row index to (memory-id handle, revision, chunk, commit sequence), and a per-request **eligibility bitmap/selection vector** computed from the existing eligibility decision (`rank::eligible_rows`, unchanged semantics) before any score is computed.
- Staleness rule unchanged: a row whose revision is not the current revision is not scored and makes the result incomplete.
- Authorization stays outside the segment: the segment holds no privacy or sharing decision; sharing-policy and project eligibility are evaluated per request in the one read snapshot (as in M5-D), then applied as a mask.
- Gate: interference tests of M5-D (112 noise records, every ineligible kind) pass unchanged; per-request metadata cost measured separately from scoring.

### E3. SIMD and bounded parallel exact search (priority 2)
- Scoring over the mapped segment with explicit SIMD (portable, runtime-detected; `std::arch` or a vetted crate) and a **bounded** thread pool (e.g. at most `min(available_parallelism, 4)` workers via `rayon` 1.12.0, already in the tree), each worker with a local bounded top-K, merged deterministically (same total order: score, newer commit, identifier).
- Determinism: M5-D's results are bit-reproducible by a fixed lane layout. Parallelism must not change a score; the merge order is total, so identical results are required. If a SIMD width changes accumulation order, either keep the 8-lane `f64` layout or declare a new "arithmetic profile" and compare with a tolerance, in the ADR, with the FP32/f64 reference kept as the test oracle.
- Interactive requests must not starve the writer or the index worker: cap on worker count, never run inside the writer thread.
- Gate: p95 at 100 000 records, single-thread and bounded-parallel, against Q5; results equal to the reference.

### E4. Quantized vectors and alternative dimensions (priority 3, only against the exact reference)
- Candidates, each as an **additional derived representation**, never replacing FP32 until proven: `f16` storage; int8 scalar quantization (per-vector scale) with exact FP32 re-scoring of a bounded shortlist; binary vectors as a pre-filter only; Matryoshka truncation where the model supports it (smaller `D`).
- Re-scoring uses the FP32 vectors; the final score and order remain the exact FP32 ones for the returned records.
- Measured: recall@K of the shortlist against the exact result (not only quality metrics), bytes per vector, p95. Rejection rule written in advance: any configuration that loses an exact top-K member on the frozen sets without a stated and approved reason is not adopted.

### E5. Runtime and model-precision comparison (priority 3)
- Backends: the current Candle CPU (0.11.1) against ONNX Runtime through the `ort` crate, **which has no stable release (2.0.0-rc.15 at the time of writing)**; adopting a release candidate for a native-library dependency is a decision for the ADR and needs maintainer approval. Also precision of the model itself: FP32 against FP16/BF16 and the int8 ONNX variants that some packages ship.
- A package is a new embedding space (M5-C rule: template, tokenizer, precision and runtime are identity). Numerical validation against a reference as in M5-C; speed and memory measured per backend.

### E6. Approximate nearest neighbour only if exact approaches fail (priority 4, conditional)
- Entry condition: E1 to E4 together cannot meet Q5 at 100 000 records on the project machine and CI baseline. Candidates to *evaluate*, not adopt: an in-process graph index (`hnsw_rs` 0.3.5, `usearch` 2.26.6 with native code) behind the same segment/eligibility contract.
- Hard constraints: an ANN must never return or rank an ineligible record (eligibility is a mask applied **inside** the search, not post-filtering, otherwise candidate limits would reintroduce the M5-A1 displacement defect); results are compared with the exact reference (recall@K of the true top-K); purge, redaction and archive must remove or tombstone entries before the next read; the index is derived and rebuildable.
- Skipped entirely if exact search meets the target.

### E7. Index freshness, purge, rebuild and isolation (runs through E1 to E6)
- Freshness: the segment generation follows the committed vector rows; revised, archived, redacted and purged records are masked immediately by the per-request eligibility and removed from the segment by the next rebuild. Rebuild is background, bounded, resumable, and observable via `doctor`.
- Tests added in every package: crash during publish, stale segment after restore from backup (generation mismatch), purge of a redacted record leaves no vector bytes in a segment after the rebuild (bounded and measured; until then masked, and the plan states the window), workspace isolation of segment files, no vector bytes in logs or errors.
- The ADR-0042 power-loss validation of the relaxed flush remains mandatory before production and applies to segment publish as well.

## 3. Evaluation rules for M5-E

- Frozen v1 datasets unchanged; one held-out run per change set, logged; no tuning on held-out data.
- Model comparison (E5 and the candidate table) uses dev-v1 for any selection and heldout-v1 once. Both sets are small and written by the harness author; **no production default may be selected from them.** The **independent v2 evaluation set remains required** before choosing a production model, dimension or default. M5-E should *prepare the v2 requirements* (size, authorship independent of the harness author, Turkish/English/cross-lingual coverage with at least ten queries per reported cell) but may not declare a winner.
- Report quality, latency (query embedding separately from vector search), index bytes, process memory and build/index throughput, each with the exact commit and `uncommitted_changes` flag, and run each measurement at a clean commit.
- No million-record run; 100 000 is the largest size, using deterministic synthetic vectors (no embedding of 100 000 records). Large synthetic runs are optional and local, not CI.

## 3a. Model comparison order (maintainer-set, 2026-12-06)

Comparison order for E4/E5, always against the exact FP32 result of the existing reference first:

1. **Existing E5 Small FP32 reference** (`intfloat/multilingual-e5-small`, validated in M5-C): the baseline; nothing new is downloaded.
2. **E5 Small INT8 and ONNX Runtime comparison**: the ONNX files already published in the same revision (`onnx/model.onnx` fp32 470 268 510 B, `onnx/model_qint8_avx512_vnni.onnx` 118 346 824 B; the int8 file targets AVX-512 VNNI and **must be checked against this machine's CPU before any claim**). Needs the `ort` decision below.
3. **Granite Embedding 97M Multilingual R2** (`ibm-granite/granite-embedding-97m-multilingual-r2`), read-only metadata on 2026-12-06: revision `d0638e6c9b1f30388df3fd3187951b547c422883`, licence Apache-2.0 (card tag), not gated, `ModernBertModel`, hidden size 384, 12 layers, `max_position_embeddings` 32768, **CLS pooling then L2 normalisation** (`1_Pooling/config.json`, `modules.json`), empty query and document prompts (`config_sentence_transformers.json`), weights `model.safetensors` 194 889 568 B (bfloat16 in `config.json`), `tokenizer.json` 25 301 672 B, ONNX `onnx/model.onnx` 390 004 608 B and `onnx/model_quint8_avx2.onnx` 98 247 878 B (the avx2 quantized file is the one more likely to run on this machine; verify). Candle 0.11.1 contains `models/modernbert.rs`, so a Candle run is plausible; **whether that module reproduces the reference outputs for this checkpoint is untested** and needs the M5-C style numerical validation. Same 384 dimension as E5 Small: the segment layout is unchanged. Different tokenizer, pooling and template: a new embedding space.
4. **E5 Base** (#1 in the table below).
5. **Qwen3-Embedding-0.6B** (#4 below).
6. **Other candidates only with a written justification** (the table below lists the ones already examined; none is preferred).

Every step: exact revision, licence, hardware compatibility, runtime support, required files and byte sizes are verified from the repository metadata and written into the proposal **before** any download, and each download needs separate approval. The `ort` release candidate may be evaluated in the design (what it needs, how the native library would be obtained and checked offline, its licence), but installing the dependency or fetching a native runtime is a separate approval. No ANN unless the exact-search measurements of E3 show a need (they do not for the synthetic 100 000 target, see the report).

## 3b. Independent v2 evaluation workflow (to prepare, not to run)

[eval/V2-EVALUATION-WORKFLOW.md](../eval/V2-EVALUATION-WORKFLOW.md) lists what the independent set must satisfy before any production model, dimension or retrieval default is chosen. The frozen v1 datasets and raw results stay untouched.

## 4. Exact download proposals (nothing downloaded; each needs explicit maintainer approval, in the M5-C way: from the pinned revision, SHA-256 recorded, offline package built with `kaiwen_model`)

Facts below were read from the public model repositories' metadata (revision hash, licence tag, file sizes) on 2026-12-06; dimension, context length and architecture notes come from the model cards from memory and **must be re-verified from the card and `config.json` at the pinned revision before download**. Weights are not part of the repository; the licence must be confirmed again before any redistribution.

| # | Model (Hugging Face) | Pinned revision | Licence tag | Weight files at that revision | Dimension (verify) | Why | Caveats |
|---|---|---|---|---|---|---|---|
| 0 | `intfloat/multilingual-e5-small` (already validated, M5-C) | `614241f622f53c4eeff9890bdc4f31cfecc418b3` | MIT | `model.safetensors` 470 641 600 B; ONNX variants 470 268 510 B (fp32), 235 052 531 B (O4), 118 346 824 B (int8 avx512 vnni) | 384 | the baseline for every comparison; ONNX variants allow E5 runtime/precision tests **without a new model** | evaluation model, not a production default |
| 1 | `intfloat/multilingual-e5-base` | `d128750597153bb5987e10b1c3493a34e5a4502a` | MIT | `model.safetensors` 1 112 201 288 B; ONNX int8 278 686 411 B | 768 | same family and templates, one size up: isolates the effect of capacity on the same tokenizer and Candle support | about 2.4 times the weights of e5-small; 2 times the vector bytes |
| 2 | `intfloat/multilingual-e5-large` | `3d7cfbdacd47fdda877c5cd8a79fbcc4f2a574f3` | MIT | `model.safetensors` 2 239 611 368 B; ONNX int8 561 845 741 B | 1024 | upper bound of the family for the quality ceiling | about 4.8 times the weights of e5-small, 2.7 times the vector bytes; slow on CPU; the fp32 ONNX file in the repository looks like an external-data stub (545 850 B): use safetensors |
| 3 | `Alibaba-NLP/gte-multilingual-base` | `6dde5e2ebcac02a5459a3cf310346901fa1dc8ff` | Apache-2.0 | `model.safetensors` 610 753 338 B | 768, Matryoshka (verify) | a different family with a permissive licence, a smaller footprint than e5-base, supports reduced dimensions for E4 | uses a custom architecture that its card loads with `trust_remote_code`: **Candle cannot load it without a new model implementation** (a code task and a risk), and remote code must not be executed; evaluate only if the architecture is implemented from its specification |
| 4 | `Qwen/Qwen3-Embedding-0.6B` | `97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3` | Apache-2.0 | `model.safetensors` 1 191 586 416 B | 1024, Matryoshka 32 to 1024 (verify) | strong recent multilingual retrieval model with variable dimension; Qwen3 architecture exists in Candle | last-token pooling and an instruction-style query template (a different identity from E5); 2.5 times the weights of e5-small |
| 5 | `Snowflake/snowflake-arctic-embed-m-v2.0` | `95c2741480856aa9666782eb4afe11959938017f` | Apache-2.0 | `model.safetensors` 1 221 487 872 B; ONNX int8 310 916 060 B | 768, Matryoshka (verify) | multilingual retrieval model that ships quantized ONNX files, useful for E5 runtime comparison | custom architecture like #3 (verify); likely not loadable by Candle without new code |

Not proposed, with the reason: `BAAI/bge-m3` (MIT, revision `5617a9f61b028005a4858fdac845db406aefb181`): the repository publishes **only `pytorch_model.bin` (pickle, 2 271 145 830 B) and no safetensors**; converting would mean loading a pickle, which the M5-C package rules avoid. `google/embeddinggemma-300m`: gated (manual approval) under the Gemma licence, not a standard open licence. `jinaai/jina-embeddings-v3`: licence is non-commercial (CC BY-NC). All three can be reconsidered by the maintainer.

**Recommended first approval (smallest useful set): #1 `multilingual-e5-base` and #4 `Qwen3-Embedding-0.6B`, plus the already-listed ONNX files of #0 for the runtime comparison only if E5 (ONNX Runtime) is approved.** Total new weight download for #1 and #4: about 2.3 GB (1 112 201 288 + 1 191 586 416 B). Disk during validation: weights plus a converted package, about twice that. Peak memory: weights plus activations; the M5-C measurement for e5-small was a peak working set of 1.14 GiB for a 0.44 GiB weight file, so budget 3 to 4 times the weight size per model on CPU (about 3.5 to 4.5 GiB for #1 and #4 each); CPU inference time will be several times that of e5-small (not yet measured for these).

### Runtime and library packages (crates; pinned by `Cargo.lock`, no download until approved)

| Package | Version | Licence | Already in the tree? | Use |
|---|---|---|---|---|
| `candle-core`, `candle-nn`, `candle-transformers` | 0.11.1 | MIT OR Apache-2.0 | yes (feature `candle`) | current backend; Qwen3 and BERT-family models |
| `safetensors` | 0.8.0 | Apache-2.0 | yes | weights |
| `tokenizers` | 0.23.2 | Apache-2.0 | yes | tokenization (identity part of the space) |
| `memmap2` | 0.9.12 | MIT OR Apache-2.0 | yes (transitive) | E1 mapped segment (becomes a direct dependency) |
| `rayon` | 1.12.0 | MIT OR Apache-2.0 | yes (transitive) | E3 bounded parallel scan (becomes a direct dependency) |
| `ort` (ONNX Runtime bindings) | 2.0.0-rc.15 (no stable release) | MIT OR Apache-2.0 for the crate; the native runtime has its own licence and binary download | no | E5 runtime comparison only; needs a decision on a release-candidate and on how the native library is obtained and verified offline |
| `simsimd` | 6.5.16 | Apache-2.0 | no | optional SIMD kernels to compare against hand-written ones (native code; evaluate, do not assume) |
| `hnsw_rs` 0.3.5, `usearch` 2.26.6 | as listed | check at evaluation | no | E6 only if reached |

Licences of crates not yet in `Cargo.lock` must be verified from the crate metadata when a dependency is proposed. Any new dependency needs its own ADR line and the repository's dependency checks (to be confirmed against the current CI configuration when proposed).

## 5. Risks and decisions needed from the maintainer

1. Approve (or change) the first model set above; each download needs explicit approval with filename, source and size (listed).
2. Approve E1 as the first work package and the segment as a derived file inside the vault directory (ADR-0034 open question).
3. Whether a release-candidate `ort` is acceptable for the comparison (otherwise E5 compares Candle precisions only).
4. The unresolved Windows CI timeout in `eligibility_precedes_the_pinned_limit` ([M5-D report](reports/M5-D-EXACT-DENSE-RETRIEVAL.md)) will slow every M5-E CI cycle; decide whether to give it a bounded investigation budget first.
5. The mandatory end-to-end query deadline before any adapter exposure belongs to the adapter milestone, not M5-E, unless the maintainer moves it.

## 6. Not in scope of M5-E

Fusion, reranking, abstention and coverage policy (M5-F); CLI, REST, MCP exposure of dense search; changing the production default (lexical stays the default until the independent v2 set exists and the maintainer decides); paid APIs; live agent tests; a million-record run.
