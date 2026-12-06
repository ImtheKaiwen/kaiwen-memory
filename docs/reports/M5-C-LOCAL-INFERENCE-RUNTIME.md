# M5-C: Local inference runtime and model packages

> **Status:** **CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06; PR #6, reviewed HEAD `70d5720f`); validated against a real model (`intfloat/multilingual-e5-small`, an evaluation model, **not** the production default); not released · **Date:** 2026-12-06
> Decision record: [ADR-0043](../adr/0043-local-inference-runtime-and-model-packages.md) (Accepted). Requirements: [M5 architecture](../M5-ARCHITECTURE.md) sections 5 and 6, [ADR-0034](../adr/0034-derived-index-and-embedding-spaces.md), [ADR-0035](../adr/0035-local-inference-runtime-and-model-packages.md), [ADR-0042](../adr/0042-vector-index-storage-and-jobs.md).

**One real model was downloaded (maintainer-approved, exact revision and files) and validated; no other model, no paid API, no live client, no large benchmark, no dense retrieval (M5-D), no model-quality evaluation (M5-E).** Every test and measurement uses synthetic text. Model weights are outside the repository and never committed.

## What exists

New crate `crates/memory-inference` (no database access; it implements the `Embedder` port):

| Module | Purpose |
|---|---|
| `manifest` | `kaiwen-model.json`: pinned source and commit revision, SPDX licence, runtime kind and format, space parameters, files with size, SHA-256 and role. Strict validation. |
| `package` | verify a directory (exact file set, sizes, digests, no symlinks), preview, offline install with approval (temp directory, verify, atomic rename, idempotent), open/list/remove by safe name. |
| `tokenizer` | built-in WordPiece (`vocab.txt`); Hugging Face `tokenizer.json` with the `candle` feature. |
| `pooling` | mean, CLS, last-token over the attention mask; L2 normalisation that rejects zero and non-finite vectors. |
| `backend` | `Backend` and `BackendFactory` traits, `DevicePolicy` with CPU-first selection and recorded fallback, `ReferenceBackend` (deterministic, non-semantic), `CandleCpuFactory` (feature `candle`). |
| `engine` | `LocalEmbedder`: verify and read in one step, derive the embedding space, validate compatibility, embed (`Purpose::Document` or `Query`) in micro-batches, contain failures, unload and reload (the reload must reproduce the identical space). |
| `bin/kaiwen_model` | offline packaging tool: `pack` (in place, hashes, checks upstream hashes given with `--expect`, copies the notice, writes the manifest), `verify`, `install` (preview; copies only with `--yes`), `list`. |

Also changed: `eligible_vectors` completeness (below), CI (the `candle` feature is clippy-checked and tested on Windows, Linux and macOS; job timeout 30 to 45 minutes), `Cargo.lock` (+about 180 crates for the optional feature).

## Requirement coverage

| Requirement | Status |
|---|---|
| Rust-native integration with the selected runtime | Candle (pure Rust), feature `candle`. **Initial backend, not the exclusive or permanent runtime** (maintainer, 2026-12-06): ONNX Runtime, tract and llama.cpp stay future options behind the `Backend` trait. Proven on `intfloat/multilingual-e5-small` (below). |
| CPU-first; optional acceleration interfaces | CPU only. `BackendFactory` and `DevicePolicy` exist; no accelerator implemented or tested on hardware. |
| Model package manifests; pinned model and tokenizer identities | Done, schema 2: both templates, `reference` role for provenance files. The space identity covers weights, config and tokenizer digests, tokenizer implementation, effective token limit, runtime kind and inference semantics. |
| SHA-256 verification | At pack (against upstream hashes), install, open and every reload, over the exact bytes that are loaded (no second read). |
| Offline installation and packaging | `kaiwen_model pack/verify/install/list`; local directories only; approval after preview; no network code or network crates in the tree. |
| Lifecycle and cleanup | `unload`, `unload_if_idle`, drop; reload re-verifies and must reproduce the same space; a panicking backend is dropped. Measured: unloading returns the process to about 15 MiB. |
| Tokenization, pooling, normalisation | Real XLM-R Unigram `tokenizer.json`: token ids identical to the reference for 34 cases; mean pooling and L2 identical within 2.2e-7. |
| Space compatibility validation | Dimension, max tokens and `SpaceSpec::validate` at load; query and document templates are separate and both part of the space. |
| Graceful failure | Stable codes, retry classification, no input text; worker retry and dead-letter path tested (synthetic); tampered real package rejected at open and reload. |
| Index worker integration | Real model under the existing `IndexWorker` and `SqliteStore`: 6 records indexed, space activated, eligible read, query-purpose search finds the right record. |
| Eligibility-scoped completeness before M5-D | Fixed and tested (below). |

## Finding fixed: completeness leaked workspace state

`eligible_vectors` set `complete` from `status()`, which counts every indexable record of the workspace. A caller restricted to one project therefore saw `complete = false` when a record **outside** its scope was not indexed yet: an existence and timing signal, and a wrong fallback decision (lexical fallback triggered by content the caller cannot see). `complete` is now `every record the request may receive has a vector for its current revision`; the administrator `index_status` (workspace-wide, owner-only) is unchanged. Test `completeness_depends_only_on_records_the_caller_may_see` reproduces the leak (it fails on the previous code) and passes now. Before M5-D exposes dense retrieval, any other flag that feeds a fallback decision must be reviewed the same way; none other exists in this change.

## Tests

| Command | Result |
|---|---|
| `cargo test --workspace --locked` | see the pull request (default features; the real-model tests skip without a package) |
| `cargo test -p memory-inference --features candle` | all pass (synthetic packages, packaging tool, identity, race, Candle on a tiny BERT) |
| `KAIWEN_E5_PACKAGE=<installed package> cargo test --release -p memory-inference --features candle --test m5c_real_model -- --test-threads=1` | 7 passed (47 s) |
| `cargo fmt --all --check`, `cargo clippy ... -D warnings` (default and `--features candle`) | clean |

Linux and macOS are CI only; the real-model tests run locally only (CI has no model).

Negative cases covered: flipped weight byte; changed size; missing, extra and nested files; unsafe, absolute, backslash and drive paths; pickle, executable and non-safetensors formats; branch names instead of revisions; upper-case or short digests; missing licence or notice; duplicate and case-colliding paths; install without approval; tampered source leaves no residue; package changed after install; weights, tokenizer or manifest changed or swapped while unloaded; a file replaced or grown after verification; templates edited on reload; manifest that disagrees with the model; garbage safetensors, missing tensors, broken config, broken `tokenizer.json`; backend error, panic, NaN, wrong output count; accelerator unavailable (fallback and strict); wrong upstream hash at pack time; real package tampered (weights byte, tokenizer byte) at open and at reload.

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

- One model, one language pair, 34 synthetic cases: the validation proves that this pipeline reproduces the upstream implementation numerically. It says **nothing** about retrieval quality (M5-E) and does not select a production default.
- The reference is the Hugging Face stack (torch 2.7.0, transformers 4.57.1, CPU, float32), which was already installed; it is a development-only tool (`tools/reference/e5_reference.py`), not a runtime dependency. Both sides use the same `tokenizers` library family, so identical token ids show that this crate drives it identically, not that the library is correct in general.
- `f16`/`bf16` weights are converted to `f32` at load; INT8 and reduced-precision kernels are not implemented. ModernBERT is not implemented.
- Peak working set while loading is about 2.8 times the weight file (the verified buffer and the tensors coexist); the buffer is dropped after load. Releasing the buffer earlier would lower the peak; not done.
- CPU speed is modest (below); no threading control, no quantisation, no batching policy beyond micro-batches of 8.
- No CLI or daemon command selects a package yet; the tool and `PackageStore` are libraries. Idle unload is a method that nothing calls yet.
- The tokenizer implementation identity (`hf-tokenizers-0.23.2`) is a constant maintained by hand; the golden token test is what detects a behaviour change after a dependency upgrade.
- "Without network" is supported by: no network crates in the dependency tree, no sockets observed from the process during the whole benchmark (56 checks), and the Python reference run with offline flags. The machine's network was **not** physically disabled, and no firewall rule was added.
- The notice file for E5 is authored by this project: the upstream repository has no LICENSE file and names no copyright holder; the MIT declaration comes from the card metadata. Redistribution needs the licence confirmed upstream.
- Measurements are one Windows machine (12 logical threads), small synthetic workloads, one run.
- Power-loss validation of the relaxed index flush (ADR-0042) remains mandatory before production.

## Model download: proposal, approval and execution

Candidate 1 was **approved by the maintainer (2026-12-06) for validation only** and downloaded; candidate 2 was not downloaded and needs separate approval. Execution notes are in "Real-model validation" below.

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

### What the approval unlocked (done)

1. A packaging tool (local, offline) that writes `kaiwen-model.json` from a downloaded directory and prints the preview.
2. A golden test: tokenizer ids and a reference embedding for a fixed synthetic sentence, produced by the upstream reference implementation, compared to this crate within a stated tolerance, before the space may be activated.
3. M5-E: speed, memory and quality on the frozen evaluation sets.

Candidate 1 was downloaded once into a directory outside the repository (`model-validation/e5-small-src`, installed into `model-validation/store`).

## Real-model validation (intfloat/multilingual-e5-small)

### Download and package

- Exactly the approved revision `614241f622f53c4eeff9890bdc4f31cfecc418b3`, six files, 487,725,795 bytes, outside the repository; no pickle, ONNX or OpenVINO file. The weights hash (`1a55775f...8477`) and the tokenizer hash (`0b44a9d7...4c39`) equal the upstream LFS values; sizes of the four small files equal the API values. `kaiwen_model pack --expect` enforced both hashes.
- A first parallel-range download produced a corrupt weights file (my script reused a truncated file as a prefix); the hash check caught it, the file was deleted and downloaded again from scratch. Nothing from the corrupt file was used.
- Package: the six files plus the project-written notice (1,346 bytes) and `kaiwen-model.json`: 487,728,964 bytes installed (the same in the source directory). Peak disk during install: both copies, 975,457,928 bytes (930 MiB), as approved. Package digest `662428a3c657eae1717a6a1ac22dcf4d247f3d87443980556b98b36b2a6144d6`.
- Licence MIT per card metadata; notice: `docs/model-notices/multilingual-e5-small.NOTICE.txt`.
- No additional dependency downloads were needed: Rust crates were already in the lock file; Python, torch and transformers were already installed.

### Tolerances (fixed in commit `964bf01` before the first comparison was run)

| Quantity | Tolerance |
|---|---|
| Token ids | exactly equal |
| Vector component (unit vectors) | absolute difference at most 1e-4 |
| Cosine, Rust against reference | at least 1 - 1e-5 |
| Pairwise cosine over all 34 cases | difference at most 1e-4 |
| Batched against single inference | at most 5e-5 per component |
| Reload after unload | bit-identical |

### Results

| Check | Result |
|---|---|
| Token ids: Turkish and English, Turkish casing (`İ`, `ı`, `I`), composed and decomposed Unicode, emoji, CJK, numbers, empty and blank input, query and document prefixes, truncation at 512 including texts of 511, 512 and 513 tokens | identical for all 34 cases; truncated cases keep 512 tokens and the closing token |
| Vectors against the reference | worst component difference 2.2e-7; worst cosine 1.000000000; worst pairwise cosine difference 1.5e-7 |
| Ranking | question to answer ordering identical to the reference, English and Turkish |
| Batched against single (17 texts, mixed lengths, padding) | worst difference 1.3e-7 |
| Reload | bit-identical after unload and reload; query and document vectors of one text differ (cosine between 0.8 and 1) |
| Tampered package | flipped weight byte and flipped tokenizer byte rejected at open and at reload with `model_integrity` |
| Index worker | 6 synthetic Turkish and English records indexed with the real model, space activated, `complete`, 384-dimension vectors, query-purpose search ranks the billing record first |

The golden data is in `docs/reports/data/m5c-e5-small-golden.json` (vectors of synthetic text only).

### Embedding-space identity and races

- One embedding space holds both purposes. The space `prompt_template` field is the canonical JSON of the pair of templates (`{"document":"passage: {text}","query":"query: {text}"}`); `model_sha256` is the digest of the weights, config and tokenizer digests, the tokenizer implementation id, the effective maximum token length, the runtime kind and `infer-v1:right-pad+mask;truncate-keep-closing-token;template-special-tokens;f32-compute`. Tests show that changing either template, swapping them, the token limit, pooling, normalisation, weights or vocabulary yields a different space.
- Race review. Before: verification hashed the files and the backend then read them again, so a file replaced in between would have been loaded. Now `load_verified` reads each role file once, bounded by its pinned size, and hashes those very buffers; the backend is built from the buffers; the manifest is re-read afterwards and must be unchanged. A reload computes the full space again and refuses (`model_integrity`) unless it equals the space the embedder was created with, including both templates. Residual: while a model is loaded, a change on disk is not noticed until the next reload (the loaded bytes are the verified ones, so this does not affect results); a process that can write the package directory can still cause a refusal at reload, never a silent use.

### Measurements (CPU, Windows, 12 logical threads, one run, release build)

| Item | Value |
|---|---|
| Verify and read the package (hash 487 MB) | about 415 ms (files in the OS cache; not a cold-disk figure) |
| Cold open (verify, read, tensors, tokenizer) | about 980 ms |
| Reload after unload (first embedding) | about 960 ms |
| Resident size while loaded | about 700 to 730 MiB (idle process 4 MiB) |
| Peak working set | about 1,256 MiB, during the load |
| After unload | about 15 MiB |
| Warm latency, one document of 45 tokens, 200 calls | p50 66.5 ms, p95 81.6 ms, p99 86.6 ms |
| Installed package | 487,728,964 bytes |

Throughput (median of a time-bounded run per cell, 5 to 60 calls; p99 of 5 calls is the maximum):

| Tokens | Batch | p50 ms | p95 ms | texts/s | tokens/s |
|---|---|---|---|---|---|
| 25 | 1 | 34.9 | 41.3 | 28.6 | 716 |
| 25 | 2 | 65.9 | 81.1 | 30.3 | 758 |
| 25 | 4 | 89.7 | 110.5 | 44.6 | 1115 |
| 25 | 8 | 252.0 | 290.2 | 31.7 | 794 |
| 45 | 1 | 67.0 | 80.7 | 14.9 | 672 |
| 45 | 2 | 90.2 | 108.1 | 22.2 | 998 |
| 45 | 4 | 277.8 | 336.2 | 14.4 | 648 |
| 45 | 8 | 391.9 | 433.5 | 20.4 | 919 |
| 145 | 1 | 178.0 | 215.5 | 5.6 | 815 |
| 145 | 2 | 400.2 | 443.2 | 5.0 | 725 |
| 145 | 4 | 623.6 | 702.8 | 6.4 | 930 |
| 145 | 8 | 1256.8 | 1280.5 | 6.4 | 923 |
| 512 | 1 | 797.2 | 931.7 | 1.3 | 642 |
| 512 | 2 | 1318.6 | 1421.7 | 1.5 | 777 |
| 512 | 4 | 1327.4 | 1364.6 | 3.0 | 1543 |
| 512 | 8 | 2544.4 | 2607.0 | 3.1 | 1610 |

Reading: roughly 600 to 1,600 tokens per second on this CPU, higher for 512-token inputs in batches of 4 or more. Run-to-run noise is large: an earlier run of the same binary (not kept) showed cells up to 2 times slower (for example 2.8 s against 1.3 s for 4 x 512 tokens, with the same memory and load figures), so treat every figure as plus or minus a factor of two and do not compare cells at a precision finer than that. A 512-token chunk takes about one second. The M5-B index worker's chunks are at most 1,000 characters (about 300 tokens with this tokenizer), so indexing one record costs roughly 0.2 to 0.5 s of CPU. This measures this implementation (no quantisation, no thread tuning), not the model's best case; ONNX Runtime with INT8 may be faster (not measured).

Network: no TCP or UDP endpoint was observed for the process in 56 checks over the run (`docs/reports/data/m5c-e5-small-bench.json`); the dependency tree has no HTTP, TLS or socket crates.
