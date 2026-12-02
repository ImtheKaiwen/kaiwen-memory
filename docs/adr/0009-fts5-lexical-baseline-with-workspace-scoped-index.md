# ADR-0009: FTS5 as the lexical baseline with a workspace-scoped index

> **Status:** Accepted for the baseline decision (maintainer, M0-B closure, 2026-12-03) · **Milestone:** M0-B · Performance remains preliminary.

## Status

Accepted by the maintainer (2026-12-03) for: SQLite FTS5 with BM25 as the initial production retrieval baseline; workspace-scoped identities and authorization filtering as mandatory. Performance targets stay open validation items (M7).

## Context

Retrieval needs scoped full-text search with ranking that lives in the same transactional store as memory (docs/RETRIEVAL.md). Foreign workspace records must never enter candidates.

## Requirements

R-08, R-02 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-B report](../reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md).

## Alternatives considered

- FTS5 + `bm25()` inside the vault database (proposed).
- Tantivy (separate Rust index; second storage authority; Turkish stemming availability not verified).
- LIKE/GLOB scans (no ranking, no index).
- One FTS table per workspace (isolation by construction, but table sprawl and cross-workspace admin cost).

## Proposed decision

Use one FTS5 table maintained in the same transaction as the memory commit, with a `scope` column holding the workspace token so the workspace filter is applied by the index match (`scope:"ws" AND (...)`), title and body columns (BM25 weights 4:1), and status/validity filtering by join. All query text passes through a builder that quotes every token and strips quotes and control characters. Keep original text untouched in the record table.

## Advantages and disadvantages

+ No new dependency (FTS5 is in the bundled SQLite); transactional with revisions; isolation applied inside the index; operators in user text are literal (tested).
- Index duplicates text (FTS5 was 8.2-8.6 MB of a 38.5 MB database for 10k synthetic records); status filter is applied after the match; ranking quality for Turkish needs ADR-0010.

## Security implications

Workspace isolation is enforced by the index and re-checked by join; 0 leaks over 9 configurations x 5 strategies x 45 queries. Found and fixed: a NUL byte truncated the quoted query string under the trigram tokenizer, now stripped.

## Performance implications

Preliminary, contended, one run: scoped BM25 top-10 about 20 ms p50 on a 2,500-document-per-workspace synthetic corpus with a 36-word vocabulary (every term matches most documents: worst-case-like, not representative). Real-text latency unmeasured.

## Verification criteria

Isolation test over all variants/strategies; operator-injection test; EXPLAIN QUERY PLAN shows the virtual-table match plus a rowid join; incremental update keeps FTS consistent (old terms removed).

## Maintainer decisions (M0-B closure, 2026-12-03)

* SQLite FTS5 and BM25 are the **initial production retrieval baseline**.
* **Workspace-scoped identities and authorization filtering are mandatory** on every retrieval path (candidate generation and final eligibility).
* Tantivy stays deferred. Original text is always preserved; the index is derived and rebuildable.

## Reversal conditions

Reconsider (Tantivy) if FTS5 fails the FTS query p95 < 50 ms target on a representative corpus, or if Turkish needs analysers FTS5 cannot host.
