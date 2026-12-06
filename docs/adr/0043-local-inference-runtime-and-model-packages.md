# ADR-0043: Local inference runtime and model packages (M5-C)

- Status: Proposed (M5-C implementation on a draft PR; maintainer review required). Refines [ADR-0035](0035-local-inference-runtime-and-model-packages.md); does not change it.
- Date: 2026-12-06
- Related: [ADR-0042](0042-vector-index-storage-and-jobs.md), [M5 architecture](../M5-ARCHITECTURE.md) section 5, [M5-C report](../reports/M5-C-LOCAL-INFERENCE-RUNTIME.md)

## Context

M5-B stores vectors and runs jobs with a fake embedder. M5-C must produce real vectors offline, on CPU, without Python, a model server or a network, and must let a package be verified before it is used. No permanent model is chosen here; no weights are downloaded.

## Decision

1. **New crate `memory-inference`** (adapter-level, no business rules). It implements the existing `Embedder` port, so the asynchronous index worker, leases, revision checks and eligibility are unchanged. It never touches the database.
2. **Runtime: Candle (pure Rust, CPU) behind the cargo feature `candle`, off by default.** Candle runs the BERT family from `safetensors` files with no native library, no C++ toolchain and no runtime download. The default workspace build does not compile it. A `Backend` trait (token ids in, per-token hidden states out) and a `BackendFactory` trait (probe a device, load a backend) keep tokenization, pooling and normalisation outside the runtime, so any backend is held to the same embedding space. A deterministic `reference-hash` backend (no linguistic meaning) exists for tests.
3. **CPU first, accelerators by interface.** `DevicePolicy` lists devices in order; an unavailable device is skipped and recorded, falling back to CPU unless `strict`. No accelerator ships in M5-C (`Cuda`, `Metal`, `Other` are names only).
4. **Model package = directory + `kaiwen-model.json`.** The manifest pins upstream source and a commit-hash revision, licence (SPDX), runtime kind and container format, the space parameters (dimension, precision, pooling, prompt template, normalisation, max tokens) and every file with size and SHA-256 and a role (weights, config, tokenizer, notice). A package contains exactly what it lists; symbolic links, unlisted files, unsafe or case-colliding paths, pickle and executable formats (`.pt .pkl .bin .ckpt .py .dll ...`) and any container other than `safetensors` are refused. A notice/licence file is required.
5. **Verification at install and at every load.** Install (offline, from a local directory) needs explicit approval after a preview (name, licence, source, revision, bytes, digest), copies through a temporary directory, verifies the copy and renames atomically; installing the same package twice is a no-op. Loading re-verifies, and also checks that the files still produce the space the embedder was created for.
6. **Pinned identities.** The embedding space's `model_sha256` is derived from the weights, config and tokenizer digests, so re-packaging the same bytes gives the same space and any change of weights, config or tokenizer gives a new one (ADR-0034: a new space, canonical data untouched).
7. **Tokenizers.** Built-in WordPiece for `vocab.txt` (no accent stripping; no SentencePiece or byte-level BPE). `tokenizer.json` (Hugging Face `tokenizers`: Unigram, BPE, WordPiece) is read when the `candle` feature is on; it brings no new dependency because Candle already depends on `tokenizers`.
8. **Compatibility is validated at load.** Manifest dimension must equal the model's hidden size; `max_tokens` must not exceed the model's positions; the space must pass `SpaceSpec::validate`; mismatches are refused with a manifest error.
9. **Failure handling.** Stable error codes only (`model_integrity`, `model_unavailable`, `inference_failed` (retryable), `inference_panic`, `inference_bad_output`); no input text in any error. A panicking backend is contained, dropped and reloaded on next use. Non-finite output, a zero vector or a wrong count is rejected, never stored.
10. **Lifecycle.** Load once at construction; `unload` and `unload_if_idle` release the model; the next use verifies and reloads; no background thread.
11. **Eligibility-scoped completeness (M5-D prerequisite).** `eligible_vectors` computes `complete` over the records the request may receive. A record in another project, privacy class or workspace no longer changes the flag, the coverage decision or the work done to compute it.

## Alternatives considered

- **ONNX Runtime (`ort`):** broad operator coverage, INT8 and accelerators, but the Rust binding needs the native ONNX Runtime library (a build-time download or a user-supplied DLL), which conflicts with offline builds and adds a native supply chain. **Not built or measured here.** The best candidate if Candle's speed or operator coverage proves insufficient.
- **tract (pure-Rust ONNX):** attractive for ONNX files; operator coverage for modern encoders is unverified. Not built or measured.
- **llama.cpp / GGUF bindings:** needs a C++ toolchain per platform; GGUF parsing is a separate attack surface. Not built or measured.
- **A model server (Ollama) or a remote embedding API:** violates the offline and no-service constraints.

## Trade-offs

- Candle on CPU is slower than ONNX Runtime with INT8 kernels; whether that matters is for M5-E to measure with real models.
- Candle loads `safetensors` into memory as `f32`: peak memory during load is about twice the weight file (estimate, unmeasured with real weights), then about the `f32` weight size.
- Real multilingual models need `tokenizer.json` (XLM-R SentencePiece-Unigram) and, for ModernBERT checkpoints, a model implementation that this crate does not have yet.
- Cargo.lock grows by about 180 crates (all permissive: MIT, Apache-2.0, Unlicense, Zlib, Unicode-3.0, CC0, BSD) even though the feature is optional.

## Measured (Windows, this machine; report has the commands)

- Probe binary, release, without Candle: 403,968 bytes. With Candle: 6,038,016 bytes (+5.6 MB).
- Cold dependency compile of the Candle feature: about 8 minutes (debug), about 4 minutes (release); incremental about 10 s.
- Linux and macOS: compiled and tested in CI only (not measured here).

## Verification

`crates/memory-inference/tests`: `m5c_packages.rs` (10: tamper, path and format refusal, install atomicity, approval), `m5c_engine.rs` (20: tokenizer, pooling, determinism, space identity, lifecycle, panic and failure containment, device fallback, index-worker integration, scoped completeness), `m5c_candle.rs` (7, feature `candle`: synthetic BERT, padding invariance, `bert.` prefix, malformed models, `tokenizer.json` equivalence). All synthetic; no network.

## Not done

Real model weights, real-model speed and memory, accuracy and any quality claim; ModernBERT; INT8/FP16 kernels; accelerators; the dense retrieval channel and fusion (M5-D, M5-F); a CLI/daemon command to install or select a package; power-loss validation (ADR-0042).
