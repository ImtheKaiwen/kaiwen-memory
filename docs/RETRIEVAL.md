# Retrieval engine and data structures

> **Status:** M2 implemented on `feat/m2-version-dependency` (READY_FOR_REVIEW) · **Date:** 2026-12-03

## Principle

Optimize queries, not technology count. Start with SQLite indexes, FTS5 and bounded explicit graph expansion. No full graph scan or full-history replay in current recall. Optional semantic search must justify incremental cost with measured recall gains.

| Query | Implementation |
|---|---|
| Exact ID, recent checkpoint, scoped status/date | Primary/composite SQLite B-tree indexes |
| Text terms | FTS5 inverted index and BM25 |
| Nearby related knowledge | Indexed adjacency lists, bounded BFS/weighted expansion |
| Semantic candidates | Exact scoped vector KNN first; ANN only if benchmark supports it |
| Top K | Bounded heap or partial selection; stable tie break |
| Dedup | Scoped normalized digest + exact verification |
| Hot context | Bounded size-aware cache; no unbounded in-memory graph |

## Query pipeline

Authorize caller and scope; capture read snapshot and policy revision; route exact requests directly; fetch lexical candidates and optional semantic candidates; expand allowed relations within node/depth budgets; remove obsolete or inaccessible revisions; merge ranks; return evidence and scores. Candidate retrieval must enforce visibility before scoring where possible; always recheck final eligibility. No cross-scope candidate IDs or counts in user-facing traces. If a derived index lags, validate each candidate against the current snapshot; report partial indexing if relevant.

Use Reciprocal Rank Fusion as a simple optional baseline, with configurable constant `k` and deterministic ID tie break. Lexical retrieval today computes BM25 over the eligible records only and breaks ties by newer current-revision commit, then identifier ([ADR-0041](adr/0041-eligibility-scoped-lexical-ranking.md)); any later channel must also apply eligibility before ranking and limits. Importance/pinned status can boost relevant candidates, but cannot override security or stale-state exclusion. Freshness should distinguish current-state queries from historical queries. Access counts must not substitute for correctness. Separate retrieval scoring from context budget selection.

## Text and language

Keep original Unicode text; define canonical normalization, test Turkish I/İ/ı/i, inflection, mixed Turkish/English technical identifiers, paths, code tokens and exact phrase matching. Escape FTS query operators for literal search; allow advanced query syntax only by explicit mode. Evaluate trigram/prefix indexes on demand. Tantivy is a fallback candidate if FTS5 fails the measured workload.

## Vector evaluation (v0.2)

Candidates: sqlite-vec exact, SQLite Vec1 ANN if supported and mature, USearch HNSW. Compare against brute-force ground truth under actual scope filters. Test 10k/100k/1m vectors, 384 dimensions initially; Float32 vs lower precision only if supported. 100k × 384 × 4 bytes = 153.6 MB raw Float32, excluding index overhead. Benchmark build, updates, deletes, recall@K, p95, RSS and disk. Use versioned embedding provider and index; never mix dimensions/models. Optional local multilingual embeddings (e.g. multilingual-e5-small candidate); no mandatory GPU or external API. No performance winner chosen yet.

## Runtime controls

Prepared statements; short read transactions; keyset pagination; incremental indexing; bounded worker pool; content hashes; per-scope cache keyed by snapshot, branch, policy, algorithm and query. Invalidate using relevant revisions; a permission change invalidates any affected receipt/cache. Use singleflight for duplicate expensive work if justified. Limit traversal depth (initial two for similarity expansion), node count, time and response size; dependency safety checks are separate from similarity expansion. Benchmark before adopting ANN, roaring bitmap, Bloom filters, CSR, LSM or external databases.

## Evidence from M0-B (proposed amendments, pending maintainer acceptance)

Source: [M0-B report](reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md). No decision above was changed; these are evidence-based proposals.

- **FTS5 default tokenization is not sufficient for Turkish.** Plan application-owned normalisation (Turkic case mapping, ASCII fold, prefix queries for inflection) with original text preserved; do not rely on the English Porter stemmer. See ADR-0010.
- **Workspace filtering inside the FTS match** (a `scope` column) rather than only after it. See ADR-0009.
- **Explicit dependency validity** removed all stale results in the labelled cases without graph or vectors; graph expansion for recall showed no measured gain and lowered precision, so keep expansion off by default and use closure only for required supports. See ADR-0011.
- **Planner hazards:** maintain statistics (`ANALYZE`/`PRAGMA optimize`); recursive CTEs chose a poor plan without them; the reverse-edge index must be covering.
- **Vectors:** exact search first with a similarity threshold, optional provider interface, RRF only with two or more independent signals. See ADR-0012.
- Open: real Turkish morphology, real embeddings, 100k+ measurements, repeated idle-machine runs (deferred to M7).

## Maintainer decisions (M0-B closure, 2026-12-03)

These decisions refine this document; see ADR-0009 to ADR-0012.

- **Baseline:** SQLite FTS5 with BM25 is the initial production retrieval baseline.
- **Mandatory:** workspace-scoped identities and authorization filtering on every retrieval path; dependency validity filtering for current-mode retrieval.
- **Supported:** bounded graph traversal and dependency closure, applied where the task and the memory relationships require it. The Knowledge Graph remains a core product feature even though this experiment did not show a retrieval-quality benefit.
- **Not unconditional:** graph expansion and vector fusion never run by default; they need an explicit trigger or policy.
- **Optional:** exact vector search and Reciprocal Rank Fusion.
- **Deferred:** ANN indexes, USearch, sqlite-vec, SQLite Vec1, Tantivy.
- **Turkish:** the normalisation pipeline (Turkic case mapping, ASCII folding, five-character prefix matching) is an *experimental, configurable* strategy, not a validated production language standard. Original text is preserved; only the derived index and query text are normalised. False matches (for example `cam`/`çam`, `yazı`/`yazıcı`), collisions and overfitting to a small corpus are known risks. A future independent Turkish evaluation corpus must be created without tuning against its test queries.

## Implementation status (M2, 2026-12-03)

Current-mode retrieval is **validity-aware** (the mandatory filtering of ADR-0011): default `recall`/`list` return only memories that are `active` AND `validity = current`. `needs_review`, `disputed`, `superseded` or `any` are explicit, authorised filters (`--validity`, API `validity`); direct reads (`get`), `history` and archived listings are never hidden. Search results carry `validity`, the active marks (reason, trigger, path) and an evidence summary of the current revision, so a caller can show why a record was excluded or flagged. FTS indexes all active memories; validity is filtered at read time from the projected column, so flagging never requires re-indexing. Relevance (BM25) stays separate from trust and validity.

Not implemented: graph-expansion retrieval, closure attachment of supports, vectors/ANN/RRF, the Context Compiler. Graph expansion stays opt-in and bounded per ADR-0011.

## Experimental expansion (M4-R2)

`search.expansion` (`off` default, `prefix5`, `hybrid`, `fallback`) widens context compilation only ([ADR-0032](adr/0032-experimental-prefix-retrieval.md)); [evaluation](reports/M4-R2-RETRIEVAL-EVALUATION.md).

## M5 proposal

Exact-token retrieval remains the default. The expansion strategies are experimental research evidence from a small synthetic benchmark, not proof of production-quality multilingual retrieval. Planned engine: [M5 architecture](M5-ARCHITECTURE.md). Measured baseline and known limits: [M5-A report](reports/M5-A-EVALUATION-BASELINE.md); known gap: full-text statistics are shared across workspaces and undeliverable records, so they affect recall scores.
