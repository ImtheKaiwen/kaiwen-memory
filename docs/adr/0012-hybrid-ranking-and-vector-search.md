# ADR-0012: Optional hybrid ranking (RRF) and exact vector search first

> **Status:** Optional capability, ANN and extensions deferred (maintainer, M0-B closure, 2026-12-03) · **Milestone:** M0-B

## Status

Accepted as **optional**, with deferrals, by the maintainer (2026-12-03): exact vector search and Reciprocal Rank Fusion are optional; ANN indexes, USearch, sqlite-vec, Vec1 and Tantivy are deferred.

## Context

Semantic retrieval is optional (R-01: no mandatory model). docs/RETRIEVAL.md says exact scoped vector KNN first and ANN only if measured.

## Requirements

R-22, R-01 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-B report](../reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md).

## Alternatives considered

- Exact brute-force over an in-memory per-workspace matrix (proposed first step).
- sqlite-vec (MIT, pre-v1/alpha).
- SQLite Vec1 (experimental IVFADC+OPQ, custom C build).
- USearch HNSW (Apache-2.0, C++ build).
- No vectors at all (lexical + graph only).

## Proposed decision

Ship lexical retrieval first. Treat vectors as a derived, rebuildable, optional index keyed by `(workspace, id, revision, model, dimension)` behind an `embed(texts)` provider interface (no mandatory model). Use exact brute-force top-k with a similarity threshold (without one it always returns k results). Fuse signals with Reciprocal Rank Fusion (k = 60, id tie-break) only when at least two independent signals exist. Evaluate ANN (USearch, Vec1) only after a measured exact-scan budget miss.

## Advantages and disadvantages

+ No dependency, exact, deterministic, trivially correct; measured 15 MB for 10k x 384 floats and ~1.6 ms p50 for a 2,500-vector scan (contended).
- Linear cost (100k x 384 f32 ~154 MB; ~60-70 ms per scan is an UNTESTED extrapolation); the M0-B vectors were synthetic hashed tokens and say nothing about semantic or cross-lingual quality.

## Security implications

Embedding providers are external and optional; the architecture must not send private text to a service by default.

## Performance implications

Brute-force scan is memory-bandwidth-bound; ANN adds build/update cost and approximation error.

## Verification criteria

tests: exact top-k equals brute-force sort, determinism, blob round trip, RRF formula and tie-breaks. Still needed: real embeddings, threshold calibration, 100k measurement.

## Maintainer decisions (M0-B closure, 2026-12-03)

* **Exact vector search and RRF remain optional.** Neither runs unconditionally: vector fusion needs a configured provider and an explicit request or policy; absence of a provider means lexical-only retrieval.
* **Deferred:** ANN indexes, USearch, sqlite-vec (pre-v1), SQLite Vec1 (experimental), Tantivy. Revisit only after a measured exact-scan budget miss or an FTS5 failure on a representative corpus.
* No embedding model is mandatory; the M0-B vectors were synthetic and prove nothing about semantic quality.

## Reversal conditions

Adopt ANN when exact scans miss the latency budget at target scale; drop vectors entirely if they show no measured benefit on real memories.
