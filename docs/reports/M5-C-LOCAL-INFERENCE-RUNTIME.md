# M5-C: Local inference runtime and model packages

> **Status:** implemented on a draft PR; awaiting maintainer decision; not merged, not released · **Date:** 2026-12-06
> Decision record: [ADR-0043](../adr/0043-local-inference-runtime-and-model-packages.md) (Proposed). Requirements: [M5 architecture](../M5-ARCHITECTURE.md) sections 5 and 6, [ADR-0034](../adr/0034-derived-index-and-embedding-spaces.md), [ADR-0035](../adr/0035-local-inference-runtime-and-model-packages.md), [ADR-0042](../adr/0042-vector-index-storage-and-jobs.md).

**No real model was downloaded or run. No paid API, no network, no live client, no large benchmark, no dense retrieval (M5-D).** Every test uses synthetic packages and synthetic text.

## What exists

New crate `crates/memory-inference` (no database access; it implements the `Embedder` port):

| Module | Purpose |
|---|---|
| `manifest` | `kaiwen-model.json`: pinned source and commit revision, SPDX licence, runtime kind and format, space parameters, files with size, SHA-256 and role. Strict validation. |
| `package` | verify a directory (exact file set, sizes, digests, no symlinks), preview, offline install with approval (temp directory, verify, atomic rename, idempotent), open/list/remove by safe name. |
| `tokenizer` | built-in WordPiece (`vocab.txt`); Hugging Face `tokenizer.json` with the `candle` feature. |
| `pooling` | mean, CLS, last-token over the attention mask; L2 normalisation that rejects zero and non-finite vectors. |
| `backend` | `Backend` and `BackendFactory` traits, `DevicePolicy` with CPU-first selection and recorded fallback, `ReferenceBackend` (deterministic, non-semantic), `CandleCpuFactory` (feature `candle`). |
| `engine` | `LocalEmbedder`: verify, load, derive the embedding space, validate compatibility, embed in micro-batches, contain failures, unload and reload. |

Also changed: `eligible_vectors` completeness (below), CI (the `candle` feature is clippy-checked and tested on Windows, Linux and macOS; job timeout 30 to 45 minutes), `Cargo.lock` (+about 180 crates for the optional feature).

## Requirement coverage

| Requirement | Status |
|---|---|
| Rust-native integration with the selected runtime | Candle (pure Rust), feature `candle`, BERT family from safetensors. Proven on a synthetic BERT only. |
| CPU-first; optional acceleration interfaces | CPU only. `BackendFactory` and `DevicePolicy` exist; no accelerator implemented or tested on hardware. |
| Model package manifests; pinned model and tokenizer identities | Done. The space `model_sha256` derives from the weights, config and tokenizer digests. |
| SHA-256 verification | At install, at open and at every reload; a changed byte, size, missing or extra file is refused. |
| Offline installation | From a local directory only; approval after preview; no network code in the crate. |
| Lifecycle and cleanup | `unload`, `unload_if_idle`, drop; reload re-verifies; a panicking backend is dropped. |
| Tokenization, pooling, normalisation | WordPiece and `tokenizer.json` (equivalence tested on a synthetic vocabulary); three poolings; L2. Real XLM-R/Unigram behaviour is **untested** until a real tokenizer file is approved. |
| Space compatibility validation | Dimension, max tokens and `SpaceSpec::validate` at load. |
| Graceful failure | Stable codes, retry classification, no input text; worker retry and dead-letter path tested. |
| Index worker integration | `LocalEmbedder` runs under the existing `IndexWorker` and `SqliteStore`; vectors stored, space activated, eligible read tested. |
| Eligibility-scoped completeness before M5-D | Fixed and tested (below). |

## Finding fixed: completeness leaked workspace state

`eligible_vectors` set `complete` from `status()`, which counts every indexable record of the workspace. A caller restricted to one project therefore saw `complete = false` when a record **outside** its scope was not indexed yet: an existence and timing signal, and a wrong fallback decision (lexical fallback triggered by content the caller cannot see). `complete` is now `every record the request may receive has a vector for its current revision`; the administrator `index_status` (workspace-wide, owner-only) is unchanged. Test `completeness_depends_only_on_records_the_caller_may_see` reproduces the leak (it fails on the previous code) and passes now. Before M5-D exposes dense retrieval, any other flag that feeds a fallback decision must be reviewed the same way; none other exists in this change.

## Tests

| Command | Result |
|---|---|
| `cargo test -p memory-inference --features candle` | 37 passed (packages 10, engine 20, candle 7) |
| `cargo test -p memory-inference` (no Candle) | 30 passed |
| `cargo fmt --all --check`, `cargo clippy ... -D warnings` (default and `--features candle`) | clean |

The full workspace result and CI status are in the pull request. Linux and macOS are CI only.

Negative cases covered: flipped weight byte; changed size; missing, extra and nested files; unsafe, absolute, backslash and drive paths; pickle, executable and non-safetensors formats; branch names instead of revisions; upper-case or short digests; missing licence or notice; duplicate and case-colliding paths; install without approval; tampered source leaves no residue; package changed after install; weights changed or swapped while unloaded; manifest that disagrees with the model; garbage safetensors, missing tensors, broken config, broken `tokenizer.json`; backend error, panic, NaN, wrong output count; accelerator unavailable (fallback and strict).

## Runtime evaluation

| Candidate | Licence | Offline build | Built here | Notes |
|---|---|---|---|---|
| **Candle 0.11.1** (`candle-core`, `-nn`, `-transformers`) | MIT OR Apache-2.0 | yes: pure Rust, no native library | **yes** | BERT supported; safetensors loaded without code execution. ModernBERT availability unchecked. CPU kernels via `gemm`. |
| ONNX Runtime (`ort`) | crate and runtime permissive (not verified here) | needs the native library (download or supply) | no | Best INT8 and accelerator story; native supply chain. |
| tract-onnx 0.23.11 | MIT OR Apache-2.0 (crates.io metadata) | yes: pure Rust | no | Operator coverage for current encoders unverified. |
| llama.cpp / GGUF | MIT (not verified here) | C++ toolchain per platform | no | Separate GGUF parsing surface. |

Only Candle was built and measured. The others are listed from crates.io metadata and general knowledge, **not** evaluated; the choice is reversible behind the `Backend` trait.

Measured on this Windows machine:

| Item | Value |
|---|---|
| Probe binary (release, `debug = "line-tables-only"`), without Candle | 403,968 bytes |
| Same with Candle | 6,038,016 bytes (+5.6 MB) |
| Cold dependency compile, Candle feature | about 8 min debug, about 4 min release; incremental about 10 s |
| Licences of the Candle dependency tree (`cargo tree`, about 180 crates) | MIT, Apache-2.0, Unlicense, Zlib, Unicode-3.0, CC0, BSD (all permissive) |
| Cross-platform | Windows measured; Linux and macOS compile and tests run in CI |

Speed, memory and quality with real weights are **unmeasured**.

## Limitations and open items

- No real model has been run; the Candle path is proven on an 8-unit synthetic BERT. Real-model load time, peak memory (estimated about twice the weight file while loading, then the `f32` weight size, unmeasured), throughput and quality belong to M5-E.
- Real multilingual models need `tokenizer.json` with Unigram/SentencePiece (untested) and, for ModernBERT checkpoints, a model implementation that is not here.
- `f16`/`bf16` weights are converted to `f32` at load; INT8 and reduced-precision kernels are not implemented.
- The pinned `tokenizer` identity is the file digest; a tokenizer behaviour change inside a library upgrade is not detected. The space parameters do not record the `tokenizers` crate version. Recommended: add a golden-token test per approved model.
- No CLI or daemon command installs or selects a package yet; `PackageStore` is a library.
- Idle unload is a method a maintenance tick must call; nothing calls it yet.
- Power-loss validation of the relaxed index flush (ADR-0042) remains mandatory before production.
- A Windows file lock or antivirus scan can make `verify_dir` of a large package slow; not measured.

## Model download proposal (nothing downloaded; needs separate approval)

Facts below were read on 2026-12-06 from the public Hugging Face API and the small configuration files at the pinned revisions. No weights were fetched. File digests marked "LFS" come from the API; for non-LFS files the SHA-256 must be computed at download time.

### Candidate 1 (recommended first): `intfloat/multilingual-e5-small`

| Item | Value |
|---|---|
| Source | https://huggingface.co/intfloat/multilingual-e5-small |
| Revision | `614241f622f53c4eeff9890bdc4f31cfecc418b3` (last modified 2026-04-02) |
| Licence | MIT (card metadata). The repository lists **no LICENSE file**: a notice file must be authored from the card and approved. |
| Architecture | `BertModel`, 12 layers, hidden 384, 12 heads, `float32`, vocabulary 250,037, max positions 512 (runs on the existing `candle-bert` backend) |
| Pooling | mean (`1_Pooling/config.json`), then L2 normalisation (to be confirmed by a golden-vector check) |
| Prefixes | `query: ` and `passage: ` (model card; to be confirmed) |
| Tokenizer | XLM-R SentencePiece-Unigram via `tokenizer.json` (needs `tokenizers`, already in the Candle build) |

Files needed:

| File | Bytes | SHA-256 |
|---|---|---|
| `model.safetensors` | 470,641,600 | `1a55775f53449dac10a2bcbc312469fac40b96d53198c407081a831f81c98477` (LFS) |
| `tokenizer.json` | 17,082,730 | `0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39` (LFS) |
| `config.json` | 655 | compute at download |
| `tokenizer_config.json` | 443 | compute at download |
| `special_tokens_map.json` | 167 | compute at download |
| `1_Pooling/config.json` | 200 | compute at download |
| **Total** | **487,725,795 (about 465 MiB)** | |

Disk: about 465 MiB for the download, about 465 MiB for the installed copy (the installer copies; the source can then be deleted): about 930 MiB peak. Memory while running: about 450 MiB resident for `f32` weights, up to about twice that while loading (estimate). Not downloaded: the ONNX, OpenVINO and `pytorch_model.bin` variants (`pytorch_model.bin` is a pickle and is refused by the package format).

Weakness to measure in M5-E: the 250k-token vocabulary makes most of the file embedding table; a model with a smaller vocabulary is cheaper.

### Candidate 2: `ibm-granite/granite-embedding-97m-multilingual-r2`

| Item | Value |
|---|---|
| Source | https://huggingface.co/ibm-granite/granite-embedding-97m-multilingual-r2 |
| Revision | `d0638e6c9b1f30388df3fd3187951b547c422883` (last modified 2026-12-02) |
| Licence | Apache-2.0 (card metadata; `LICENSE` file present, 11,358 bytes) |
| Architecture | `ModernBertModel`, 12 layers, hidden 384, `bfloat16`, 97,441,152 parameters, vocabulary 180,000, max positions 32,768 |
| Pooling | CLS (`1_Pooling/config.json`) |
| Blocker | needs a ModernBERT implementation; **not available in this PR** (availability in Candle unchecked) |

Files needed: `model.safetensors` 194,889,568 B (`f3ea88b230492811046145513710e76b4cc8c2ad49e8708da0e7247e548903be`, LFS), `tokenizer.json` 25,301,672 B (`4f2842d568e2724370aec203652a42ac783c7937f8347a1a2cc7506d71f1582f`, LFS), `config.json` 1,216 B, `tokenizer_config.json` 12,860 B, `special_tokens_map.json` 871 B, `1_Pooling/config.json` 313 B, `LICENSE` 11,358 B. Total **220,217,858 bytes (about 210 MiB)**; installed copy about the same; resident about 390 MiB as `f32` after conversion from `bfloat16`. The card was not read for prompt templates: confirm before packaging.

### What approval would unlock

1. A packaging tool (local, offline) that writes `kaiwen-model.json` from a downloaded directory and prints the preview.
2. A golden test: tokenizer ids and a reference embedding for a fixed synthetic sentence, produced by the upstream reference implementation, compared to this crate within a stated tolerance, before the space may be activated.
3. M5-E: speed, memory and quality on the frozen evaluation sets.

Approval requested for: the exact repository, revision and file list of one candidate, to be downloaded once by the maintainer or by the agent on the maintainer's instruction, into a directory outside the repository.
