# M5: Local Multilingual Hybrid Retrieval Engine

> **Status:** Architecture proposal. Implemented so far: M5-A (evaluation), M5-A1 (retrieval isolation), both closed/accepted for continued development; M5-B (index and jobs) closed/accepted; M5-C (local runtime and packages) on a draft PR. Everything else here is not implemented · **Date:** 2026-12-04
> M4 is closed with conditions and merged (2026-12-06). M5-A is ready for review ([report](reports/M5-A-EVALUATION-BASELINE.md)); M5-B is not started and starts only when the maintainer says so.

## 1. Requirements

| ID | Requirement |
|---|---|
| M5-R1 | No mandatory paid API; no network needed for inference or indexing. |
| M5-R2 | Everything works CPU-only; GPU is optional. |
| M5-R3 | Multilingual and cross-lingual retrieval. |
| M5-R4 | Canonical text is stored unchanged and never depends on an index or model. |
| M5-R5 | Model packages have verified licence, pinned version and SHA-256. An embedding model may be bundled, optionally. |
| M5-R6 | No mandatory Python, Ollama or external vector service. |
| M5-R7 | No download and no embedding-model change without user approval. |

## 2. Principles

- The SQLite vault is the only source of truth. Every index (FTS, vectors, graph projection) is derived and can be deleted and rebuilt.
- A memory commit never waits for a model.
- Eligibility is decided once, for all channels (section 6).
- The default stays exact-token BM25 until a measured gate replaces it. The prefix, hybrid and fallback strategies of [ADR-0032](adr/0032-experimental-prefix-retrieval.md) stay experimental. Their small synthetic benchmark says nothing about production-quality multilingual retrieval.

## 3. Pipeline

```
query -> authorize + read snapshot + policy revision
      -> channels: identifier | BM25 | analysis/stemming | prefix | dense | graph
      -> eligibility (same filter per channel, re-checked on the merged set)
      -> fusion (RRF, k = 60, id tie-break) -> optional rerank
      -> multi-topic coverage -> context budget selection -> receipt
```

| Channel | Role | Rule |
|---|---|---|
| Exact identifier | ids, ticket numbers, paths, symbols | always on; an exact hit cannot be displaced by fusion or reranking |
| BM25 | lexical baseline | always on |
| Language-aware analysis | per-language folding and stemming | derived index only; language unknown means no stemming |
| Conservative prefix | inflection where no analyzer fits | never for identifiers or quoted text |
| Dense | meaning and cross-lingual | only with an installed, user-selected model |
| Graph | explicit relations and required supports | bounded depth and node count; opt-in per [ADR-0011](adr/0011-bounded-graph-and-dependency-validity.md) |
| Rerank | reorder a small candidate set | optional; time-limited; on timeout keep fused order |

Multi-topic coverage: split a request into topics deterministically, and reserve budget for the best record of each topic before filling by score. Budget selection stays separate from scoring. Every channel records which candidates it contributed in the receipt, only for records the caller may see.

## 4. Derived index and jobs

- `index_jobs` (new table): `(workspace, memory, revision, space, state, attempts, error_code)`. The job row is written in the same transaction as the commit; embedding happens later in a worker.
- An **embedding space** is `(model, model checksum, weight precision, dimension, pooling, prompt template, chunking version, normalization)`. Vectors of different spaces are never compared.
- Vectors are keyed by `(workspace, memory, revision, space, chunk)`. A vector whose revision is not current is ignored at read time and removed by the worker.
- Workers are idempotent and lease jobs; after a crash the lease expires and the job runs again. A startup reconcile compares current revisions with indexed ones.
- Reindexing builds a new space beside the active one, then switches by one transactional pointer after completeness checks. The old space is kept until the user discards it.
- While a space is incomplete, results say so and lexical channels cover the gap.
- Where vectors live (same file or a separate attached file) is decided in M5-B; a separate file keeps the vault small and makes "delete the index" trivial, but cross-file atomicity must not be assumed.

## 5. Models and precision

Candidates, as stated on their model cards on 2026-12-04. Nothing was downloaded or run; compatibility, memory use and quality are **unmeasured**.

| Candidate | Licence | Dimensions | Max tokens | Reduced dimensions | Notes |
|---|---|---|---|---|---|
| [Granite Embedding 97M Multilingual R2](https://huggingface.co/ibm-granite/granite-embedding-97m-multilingual-r2) | Apache-2.0 | 384 | 32,768 | none listed | ONNX and OpenVINO INT8 published |
| [Granite Embedding 311M Multilingual R2](https://huggingface.co/ibm-granite/granite-embedding-311m-multilingual-r2) | Apache-2.0 | 768 | 32,768 | 768/512/384/256/128 | ONNX and OpenVINO INT8 published |
| [Multilingual E5 Small](https://huggingface.co/intfloat/multilingual-e5-small) | MIT (card metadata, read 2026-12-06) | 384 | 512 | none | prefixes `query: ` and `passage: `; validated numerically in M5-C, quality unmeasured |
| [BGE-M3](https://huggingface.co/BAAI/bge-m3) | MIT | 1024 | 8,192 | not stated | no query instruction needed |
| [Qwen3 Embedding 0.6B](https://huggingface.co/Qwen/Qwen3-Embedding-0.6B) | Apache-2.0 | up to 1024 | 32K | 32 to 1024 | queries take an instruction; no ONNX/INT8 stated |

Others may be added if licence, offline use and runtime support are shown. **No winner is chosen before M5-E.**

- Runtime candidates (M5-C): ONNX Runtime through Rust bindings, a pure-Rust runtime, and llama.cpp/GGUF. Compare operator coverage, binary size, build complexity, licence, CPU speed and GPU backends.
- Weights: FP32, FP16, INT8 where the runtime really supports them (FP16 on CPU is often emulated). Report which kernels actually ran.
- Stored vectors are a separate choice: float32, float16, int8, optionally binary with float rescoring.
- Dimensions are reduced only for models trained for it, then renormalized.
- Reference for loss: the same model in FP32 with exact float32 search. Lossy compression is **not** guaranteed to return identical results.
- Search: exact scan first, then embedded indexes, then ANN, compared under real scope filters ([ADR-0012](adr/0012-hybrid-ranking-and-vector-search.md)).

### Model packages

A manifest names source, upstream revision, files with sizes and SHA-256, licence and notice text, runtime, space parameters. Install is an explicit command that shows size and licence first, or imports a local directory for offline machines. Checksums are verified at install and at load. Formats that can execute code on load are refused. A bundled model needs its notices in the distribution.

## 6. Integrity, authorization and privacy

Every channel, including graph and rerank, enforces: workspace and project isolation, principal permissions, sharing policy for the destination (fail closed), current revision, validity and dependency state, checkpoint freshness, budgets. Ineligible records must not change scores, coverage decisions, counts or timing summaries shown to the caller.

- Archive, redaction and purge ([ADR-0033](adr/0033-owner-redaction-of-immutable-history.md)) remove vectors, chunks, jobs and cached results for the affected revisions. Reads re-check eligibility, so a lagging index cannot disclose them.
- Embeddings are sensitive data: they stay local, follow vault permissions, and are not exported by default. Rebuild after restore; never restore vectors for redacted revisions.
- Deleting index rows is not forensic erasure; truncation, `VACUUM` or rebuilding the index file is part of purge.
- A model upgrade creates a new space; canonical data is never rewritten.

## 7. Profiles

Hardware profiles, **not** paid tiers. Every setting can be set by hand.

| Profile | Channels | Models | Typical target (to be calibrated) |
|---|---|---|---|
| Lite | identifier, BM25, analysis, prefix, graph | none | any machine |
| Balanced | Lite + dense | lightweight multilingual, CPU first | ordinary laptop |
| Performance | Balanced | larger model; GPU if present | mid-range or GPU |
| Ultra | Performance + rerank | highest-quality candidates | workstation |

Lite is the state of an installation until the user picks a model.

## 8. Adaptive Resource Manager

A small deterministic Rust component inside the daemon, not a monitoring service. Given the same probe results and settings it gives the same decision, and says why.

- **Probes** (on demand and before indexing batches): CPU architecture and SIMD, available RAM and disk, GPU and VRAM where an API reports them, available inference backends, system load, battery state where supported. Unknown is treated as unavailable.
- **Recommendation:** a profile from probes, with an optional short local microbenchmark the user starts. It never applies itself.
- **Budgets:** thread limit, RAM and VRAM ceilings, batch size, disk headroom.
- **Scheduling:** indexing is asynchronous and low priority; pause or shrink under load or on battery.
- **Model lifecycle:** lazy load, idle unload.
- **Fallback:** GPU to CPU **in the same space**, otherwise to lexical retrieval with a visible notice. Pressure never changes the model, dimension or precision of a space. A backend that does not reproduce the space within a measured tolerance counts as a different space.

## 9. Evaluation

Machines: low-resource CPU-only, CPU-only, mid-range, GPU. Idle machine, at least five repetitions, variance reported.

| Group | Measures |
|---|---|
| Latency | cold and warm inference; retrieval P50, P95, P99 |
| Resources | RAM, VRAM, package size, index size, build time, background CPU and energy where measurable |
| Quality | precision, recall, MRR, nDCG; cross-lingual pairs; multi-topic coverage; quality under budget pressure; exact identifiers |
| Loss | each compression against FP32 exact search |

Data: synthetic or openly licensed only, no personal memories. Test sets are written independently of the tuning data, ideally by another person, frozen and hashed before the first run. Report per language; an average must not hide a failing language.

## 10. Preserved graph and version-control requirements

These stay in M5 ([R-21, R-22](REQUIREMENTS.md), [VERSION-CONTROL](VERSION-CONTROL.md), [DEPENDENCY-ENGINE](DEPENDENCY-ENGINE.md)): richer temporal knowledge graph and graph expansion, as-of and historical retrieval (time travel), branch isolation, three-way merge, conflict inbox, cherry-pick and bisect. Retrieval must take `(branch, as-of)` as part of the snapshot, so index keys and eligibility carry revision identity from the start.

## 11. Milestones

| Milestone | Delivers | Needs | Accepted when |
|---|---|---|---|
| M5-A Evaluation foundation | frozen multilingual corpora, harness, baseline numbers | M4 retrieval | repeatable run; baseline published per language |
| M5-B Index and job layer | spaces, jobs, revision-aware vectors with a fake embedder | A | commit latency unaffected; kill-and-restart converges; purge and isolation tests pass |
| M5-C Local runtime and packages | runtime choice, manifest, install, checksums | B | offline CPU inference; tampered package refused; licences recorded |
| M5-D Exact dense retrieval | FP32 exact channel, eligibility | C | adversarial scope tests pass; FP32 reference recorded |
| M5-E Model and precision study | candidates, precisions, dimensions, index types | D | report with section 9 measures; maintainer picks defaults per profile |
| M5-F Fusion, coverage, budget, rerank | RRF, analysis, multi-topic, reranker | D, E | beats the baseline on frozen sets with no identifier regression |
| M5-G Resource manager and profiles | probes, recommendation, scheduling, fallback | C, E | deterministic tests with simulated hardware; no silent space change |
| M5-H Temporal graph | temporal relations, bounded expansion, as-of retrieval | B | ablation shows effect; historical results match history |
| M5-I Branches and merge | branch isolation, three-way merge, conflicts, cherry-pick, bisect | H | no cross-branch leakage; merge and conflict tests |
| M5-J Hardening and acceptance | cross-platform runs, upgrade, reindex, purge end to end | F, G, I | all gates on Windows, Linux, macOS; maintainer acceptance |

Entry condition for M5-B: the redaction design of ADR-0033 is implemented, or the index schema is reviewed against it.

## 12. Proposed decisions

[ADR-0034](adr/0034-derived-index-and-embedding-spaces.md) derived index and spaces · [ADR-0035](adr/0035-local-inference-runtime-and-model-packages.md) runtime and packages · [ADR-0036](adr/0036-channel-fusion-and-eligibility.md) channels and eligibility · [ADR-0037](adr/0037-hardware-profiles-and-resource-manager.md) profiles and resource manager

## 13. Open questions

Bundle a model or install on request; analyzers for which languages first; vector file placement; reranker candidates (none evaluated yet); minimum supported hardware.
