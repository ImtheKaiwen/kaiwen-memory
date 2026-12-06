# ADR-0043: Local inference runtime and model packages (M5-C)

- Status: **Accepted** by the maintainer on 2026-12-06 (M5-C CLOSED / ACCEPTED for continued development; PR #6, reviewed HEAD `70d5720f`). Accepted: Candle as the initial CPU backend (not the exclusive or permanent runtime), verified offline model packages, the real E5 numerical validation, separate query and document templates, embedding-space identity and compatibility checks, single-read verified loading, lifecycle and failure handling, and eligibility-scoped index completeness. All documented limitations are preserved. The upstream licence must be confirmed before redistributing model weights. ONNX Runtime and other backends remain future options. `intfloat/multilingual-e5-small` is approved for validation, not as the production default. Refines [ADR-0035](0035-local-inference-runtime-and-model-packages.md); does not change it.
- Date: 2026-12-06
- Related: [ADR-0042](0042-vector-index-storage-and-jobs.md), [M5 architecture](../M5-ARCHITECTURE.md) section 5, [M5-C report](../reports/M5-C-LOCAL-INFERENCE-RUNTIME.md)

## Context

M5-B stores vectors and runs jobs with a fake embedder. M5-C must produce real vectors offline, on CPU, without Python, a model server or a network, and must let a package be verified before it is used. No permanent model is chosen here; no weights are downloaded.

## Decision

1. **New crate `memory-inference`** (adapter-level, no business rules). It implements the existing `Embedder` port, so the asynchronous index worker, leases, revision checks and eligibility are unchanged. It never touches the database.
2. **Runtime: Candle (pure Rust, CPU) behind the cargo feature `candle`, off by default.** Candle runs the BERT family from `safetensors` files with no native library, no C++ toolchain and no runtime download. The default workspace build does not compile it. A `Backend` trait (token ids in, per-token hidden states out) and a `BackendFactory` trait (probe a device, load a backend) keep tokenization, pooling and normalisation outside the runtime, so any backend is held to the same embedding space. A deterministic `reference-hash` backend (no linguistic meaning) exists for tests.
3. **CPU first, accelerators by interface.** `DevicePolicy` lists devices in order; an unavailable device is skipped and recorded, falling back to CPU unless `strict`. No accelerator ships in M5-C (`Cuda`, `Metal`, `Other` are names only).
4. **Model package = directory + `kaiwen-model.json` (schema 2).** The manifest pins upstream source and a commit-hash revision, licence (SPDX), runtime kind and container format, the space parameters (dimension, precision, pooling, **document template and query template**, normalisation, max tokens) and every file with size and SHA-256 and a role (weights, config, tokenizer, notice, reference). A package contains exactly what it lists; symbolic links, unlisted files, unsafe or case-colliding paths, pickle and executable formats (`.pt .pkl .bin .ckpt .py .dll ...`) and any container other than `safetensors` are refused. A notice/licence file is required.
5. **Verification at install and at every load, over the bytes that are loaded.** Install (offline, from a local directory) needs explicit approval after a preview (name, licence, source, revision, bytes, digest), copies through a temporary directory, verifies the copy and renames atomically; installing the same package twice is a no-op. Loading uses `load_verified`: each role file is read once, bounded by its pinned size, and the digests are computed over those very buffers, from which the backend is built (no second read, so no verify-then-load race); the manifest is re-read and must be unchanged. A reload must reproduce the identical embedding space or it is refused (`model_integrity`). The offline tool `kaiwen_model` (`pack`, `verify`, `install`, `list`) packs a downloaded directory in place, enforces upstream hashes with `--expect`, and installs only with `--yes`.
6. **Pinned identities.** The embedding space's `model_sha256` is derived from the weights, config and tokenizer digests, the **tokenizer implementation id**, the **effective maximum token length** (the smaller of the manifest and the model), the runtime kind and the **inference semantics version** (`infer-v1`: right padding with attention mask, truncation that keeps the closing special token, special tokens from the tokenizer template, f32 compute). The space's prompt-template field is the canonical JSON of **both** templates. Re-packaging the same bytes gives the same space; any change of any of these gives a new one, so incompatible vectors cannot share a space (ADR-0034: a new space, canonical data untouched).
7. **Tokenizers.** Built-in WordPiece for `vocab.txt` (no accent stripping; no SentencePiece or byte-level BPE). `tokenizer.json` (Hugging Face `tokenizers`: Unigram, BPE, WordPiece) is read when the `candle` feature is on; it brings no new dependency because Candle already depends on `tokenizers`. Validated on the real XLM-R Unigram tokenizer of multilingual-e5-small: identical ids to the reference for Turkish and English text, Turkish casing, composed and decomposed Unicode, and truncation at 512.
8. **Compatibility is validated at load.** Manifest dimension must equal the model's hidden size; `max_tokens` must not exceed the model's positions; the space must pass `SpaceSpec::validate`; mismatches are refused with a manifest error.
9. **Failure handling.** Stable error codes only (`model_integrity`, `model_unavailable`, `inference_failed` (retryable), `inference_panic`, `inference_bad_output`); no input text in any error. A panicking backend is contained, dropped and reloaded on next use. Non-finite output, a zero vector or a wrong count is rejected, never stored.
10. **Lifecycle.** Load once at construction; `unload` and `unload_if_idle` release the model; the next use verifies and reloads; no background thread.
11. **Eligibility-scoped completeness (M5-D prerequisite).** `eligible_vectors` computes `complete` over the records the request may receive. A record in another project, privacy class or workspace no longer changes the flag, the coverage decision or the work done to compute it.
12. **Purposes.** `Purpose::Document` (what the index worker embeds through the `Embedder` port) and `Purpose::Query` select the template; both vectors live in one space and are meant to be compared with each other (asymmetric models such as E5).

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

- Real model (multilingual-e5-small, CPU, one run, 12 threads): cold open about 0.98 s, resident about 700 to 730 MiB, peak about 1.26 GiB while loading, after unload about 15 MiB, warm latency for one 45-token document p50 66.5 ms, p95 81.6 ms, p99 86.6 ms, roughly 600 to 1,600 tokens per second (large run-to-run noise); installed package 487,728,964 bytes. Numerical agreement with the reference: ids identical, components within 2.2e-7. Details: [report](../reports/M5-C-LOCAL-INFERENCE-RUNTIME.md).
- Probe binary, release, without Candle: 403,968 bytes. With Candle: 6,038,016 bytes (+5.6 MB).
- Cold dependency compile of the Candle feature: about 8 minutes (debug), about 4 minutes (release); incremental about 10 s.
- Linux and macOS: compiled and tested in CI only (not measured here).

## Verification

`crates/memory-inference/tests`: `m5c_packages.rs` (tamper, path and format refusal, install atomicity, approval), `m5c_engine.rs` (tokenizer, pooling, determinism, space identity, purposes, verify-to-load race, lifecycle, panic and failure containment, device fallback, index-worker integration, scoped completeness), `m5c_candle.rs` (feature `candle`: synthetic BERT, padding invariance, `bert.` prefix, malformed models, `tokenizer.json` equivalence), `m5c_tool.rs` (the packaging tool as a process), `m5c_real_model.rs` (real model against the Python reference with tolerances fixed beforehand; needs `KAIWEN_E5_PACKAGE`). Synthetic text; no network.

## Not done

Retrieval quality of any model (M5-E) and any choice of production default; a second model; ModernBERT; INT8/FP16 kernels; accelerators; the dense retrieval channel and fusion (M5-D, M5-F); a CLI/daemon command to install or select a package; power-loss validation (ADR-0042).
