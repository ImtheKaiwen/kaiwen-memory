# E5: model and runtime comparison plan (for review)

> **Status:** plan only. Nothing here is authorized, downloaded or implemented. Order, model facts and sizes come from [M5-E-PLAN](M5-E-PLAN.md) (sections 3 and 3a, maintainer-set order) and [V2 evaluation workflow](../eval/V2-EVALUATION-WORKFLOW.md); revisions and file sizes must be re-checked before a download. · **Date:** 2026-12-08

## Order (unchanged) and what each step needs

| Step | System | New download | Needs approval for | Question answered |
|---|---|---|---|---|
| 0 | E5 Small FP32, Candle (validated in M5-C) | none | nothing | baseline for quality, latency, memory |
| 1 (**deferred**, 2026-12-08, [preflight](M5-E5-PREFLIGHT.md); reconsider in M5-G) | E5 Small INT8 and ONNX Runtime | `onnx/model.onnx` 470 MB, `model_qint8_avx512_vnni.onnx` 118 MB | the files, the `ort` dependency (only a release candidate exists) and how its native library is obtained and verified | does runtime or model precision pay off |
| 2 ([preflight](M5-E5-GRANITE-PREFLIGHT.md)) | Granite Embedding 97M Multilingual R2 | about 220 MB (safetensors and tokenizer) | the files | a smaller 384-dimension model |
| 3 | E5 Base | about 1.1 GB | the files | capacity, same family |
| 4 | Qwen3-Embedding-0.6B | about 1.2 GB | the files | a different family, variable dimension |

Further models only with a written justification. Each step is approved and reported on its own; a step can end the sequence.

## Before any measurement of a step

1. Pinned revision, licence and SHA-256 recorded; loaded only through the verified package path. No remote code.
2. Numerical validation against reference outputs, as in M5-C (pooling, templates and tokenizer differ per model; Candle support for Granite is untested).
3. For step 1: check that this CPU has the instructions of the INT8 file; if not, say so and do not report it.
4. A new embedding space per system; spaces are never mixed.

## Measurements

Quality on dev-v1 (for any choice) and heldout-v1 once, per language direction (Turkish, English, cross-lingual) and surface; query and document embedding latency (p50, p95), indexing throughput, load time, retained and peak memory, package and vector bytes. Exact FP32 retrieval for every system.

## Limits on conclusions

The v1 sets are small and written by the harness author: they can reject a system, **not select a production default**. The independent v2 set is required before any default, model or dimension changes. Budget 3 to 4 times the weight size in memory per model; free disk space on the measurement machine (about 11 GB on 2026-12-08) must be checked before steps 3 and 4.
