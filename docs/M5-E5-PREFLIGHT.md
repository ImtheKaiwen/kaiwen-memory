# E5 preflight: ONNX Runtime evaluation of E5 Small (proposal, nothing installed)

> **Status:** **DEFERRED** by the maintainer (2026-12-08): the proposed downloads and dependencies are **not authorized**; see the decision below. No model weight, native runtime or dependency was downloaded or installed; facts below come from this machine, the existing package, M5-C and public metadata pages read on 2026-12-08. Order of the whole comparison: [M5-E5-COMPARISON-PLAN](M5-E5-COMPARISON-PLAN.md). · **Date:** 2026-12-08

## Decision (maintainer, 2026-12-08)

The findings are accepted and the ONNX Runtime evaluation is deferred, because: the official INT8 file does not fit this CPU; the alternative INT8 file has unresolved licensing and provenance; the Rust binding is a release candidate; distributing a native runtime adds complexity; and telemetry that is on by default on Windows conflicts with the local-first privacy requirements. This is **not a permanent rejection**: reconsider in M5-G (hardware and runtime management) if justified. Next candidate: Granite. The recommendation at the end of this document is superseded by this section.

## This machine

Intel Core i5-12450H, 8 cores / 12 threads, Windows 11. `is_x86_feature_detected!`: **AVX2 yes, AVX-VNNI yes, FMA and F16C yes; AVX-512 (F, BW, VL, VNNI) no.** RAM 15.7 GB (about 2 GB free when checked). Free disk 5.9 GB. `C:\Windows\System32\onnxruntime.dll` exists (version 1.17, part of Windows): a loader that searches by name could pick it up.

## Model files

Official repository `intfloat/multilingual-e5-small`, revision `614241f622f53c4eeff9890bdc4f31cfecc418b3` (MIT, not gated), the revision of the existing package. The existing `tokenizer.json` (SHA-256 `0b44a9d7...4c39`) is reused; `model.safetensors` stays the Candle reference.

| File | Bytes | Upstream SHA-256 (LFS) | Usable here |
|---|---|---|---|
| `onnx/model.onnx` (FP32) | 470 268 510 | `ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665` | yes |
| `onnx/model_O4.onnx` | 235 052 531 | `4654c156...05b0` | no: graph optimized for GPU mixed precision, not proposed |
| `onnx/model_qint8_avx512_vnni.onnx` | 118 346 824 | `dd476dd0...2d88` | **no: built for AVX-512 VNNI; will not be downloaded** |

The official revision has **no AVX2 INT8 file**. Compatible candidates found by metadata only:

| Candidate | Revision | File, bytes, SHA-256 | Notes |
|---|---|---|---|
| `Xenova/multilingual-e5-small` (proposed) | `761b726dd34fb83930e26aab4e9ac3899aa1fa78` | `onnx/model_quantized.onnx`, 118 308 185, `f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193` | QInt8 weights, per channel, `reduce_range` (intended for CPUs without VNNI); declares the official model as base; same tokenizer hash; **third-party conversion, no licence on its card** (base model MIT) |
| `deepfile/multilingual-e5-small-onnx-qint8` (not proposed) | `953f3cbda2dea51e7e2845d697366e0f65925958` | `onnx/model_quint8_avx2.onnx`, 118 388 296 | card says MIT; little known publisher, hash not read |

Weight lineage of a third-party file cannot be established from metadata; it is checked numerically (below). INT8 **model weights** are unrelated to stored-vector quantization: the vectors it produces are stored and searched as FP32.

## Runtime and dependency

| Item | Value |
|---|---|
| Crate | `ort` **=2.0.0-rc.15** (2026-10-19), MIT OR Apache-2.0, MSRV 1.92 (toolchain here 1.99.1). **No stable release exists** (only release candidates) |
| Features | `default-features = false`, `std`, `load-dynamic`, `api-31` |
| New crates | `ort` (168 000 B, checksum `37c87aa7...3c`), `ort-sys` (59 054 B, `8d22b041...2b`), `libloading` 0.9 (33 816 B, ISC, `754ca22d...60`). `smallvec` is already in the lock file. Exact tree to be confirmed with `cargo tree` before commit |
| Native runtime | ONNX Runtime **1.31.1** (the minor version `ort` rc.15 binds), MIT, `github.com/microsoft/onnxruntime` release `v1.31.1`, asset `onnxruntime-win-x64-1.31.1.zip`, **82 929 944 B**, SHA-256 `5869e26bb25314375f2d5ef1877e3ea06b1543d6c710e6e4a1ec2f7177ab4b2c` (GitHub asset digest) |

**Build-time downloads.** The default features of `ort` include `download-binaries`: its build script then fetches a runtime built by a third party (pyke) from their CDN. With `default-features = false` and `load-dynamic`, `ort-sys` enables `disable-linking` and the build script returns before any download (`ort-sys/build/main.rs` at tag `v2.0.0-rc.15`). `fetch-models` stays off. A CI check must fail if `download-binaries` ever appears in the feature graph.

**Telemetry (important).** According to `docs/Privacy.md` of ONNX Runtime v1.31.1, **official Windows builds have telemetry on by default and send it to Microsoft over HTTPS.** This conflicts with the project rule of no mandatory external telemetry. Conditions proposed: the evaluation process refuses to start unless `ORT_DISABLE_TELEMETRY=1` is set (documented to prevent uploader, events and device identifier from being created), and additionally disables telemetry through the API. We can rely only on the vendor's statement; it is not verified by network capture. **This runtime must not become a product dependency in this form** (a `--no_telemetry` source build or another solution would be a separate decision).

## Offline installation and verification

1. The maintainer approves the exact files; each is downloaded once, by URL pinned to revision or tag, into a new empty directory outside the repository.
2. Size and SHA-256 are compared with this document before anything is unpacked or opened. Only `onnxruntime.dll` (and a provider DLL if it requires one) is taken from the zip, with its licence and third-party notices; their hashes are recorded.
3. The model goes into a verified package (as in M5-C): pinned hashes, no external-data references, no custom operator libraries. Pickle or executable files are refused.
4. The harness loads the DLL **by absolute path** (`ort::init_from`), after verifying its hash; `ORT_DYLIB_PATH` and the system search path are not used.
5. Later builds and runs need no network.

## Resources

| | Estimate |
|---|---|
| Downloads | 470 268 510 + 118 308 185 + 82 929 944 + 260 870 (crates) = **671 767 509 B (about 672 MB)** |
| Disk during evaluation | about 1.5 GB (files, packages, unpacked runtime, build output); 5.9 GB free |
| Peak memory | not known before running; Candle FP32 peaked at about 1.26 GiB on load (M5-C). Require 3 GB free before a run |

## Implementation scope (if approved)

Harness only, behind an off-by-default cargo feature of `memory-inference` (`onnx`): one `Backend` over `ort`, pooling, normalisation, templates and tokenizer unchanged; manifest accepts runtime `ort-bert` with format `onnx` only under that feature. No adapter, no default change, no storage or schema change. **Embedding spaces:** runtime kind, weights hash and precision are part of the space identity, so ONNX FP32 and ONNX INT8 are two new spaces, never mixed with the Candle space.

## Numerical validation and evaluation

- Same token ids as the Candle path (same tokenizer file), on fixed synthetic texts: Turkish, English, mixed, empty-adjacent, truncated at 512 tokens, batches with padding.
- ONNX FP32 against Candle FP32: minimum cosine per text at least 0.9999 and the largest component difference reported; below that, stop and investigate.
- INT8: no equivalence is expected; report the cosine distribution against FP32 and top-K agreement of exact retrieval.
- Embedding inference is measured apart from retrieval: cold start, query latency (p50, p95), document throughput for the M5-C token and batch cells, retained and peak memory, package bytes. Candle figures are reused from M5-C unless the machine state differs, in which case that is said.
- Retrieval quality: exact FP32 retrieval, Turkish, English and cross-lingual separately; dev-v1 for any choice, heldout-v1 once as smoke evidence. No production default without the independent v2 evaluation.
- Stop rules: telemetry cannot be disabled as documented, the runtime needs more than the listed files, FP32 validation fails, or integration needs product-code changes beyond the feature.

## Recommendation

Proceed with this bounded step, **if** the three conditions are acceptable: a release-candidate binding, a runtime whose telemetry is switched off by environment variable, and a third-party INT8 file. Complexity is moderate (one backend, one manifest variant) but it is evaluation-only. If any condition is unacceptable, drop INT8 (FP32 ONNX alone answers the runtime question) or **skip to Granite**, which needs about 220 MB of files, no native runtime, and its own Candle validation.
