# ADR-0034: Derived vector index and embedding spaces

- Status: Proposed. Not implemented.
- Date: 2026-12-04
- Context document: [M5 architecture](../M5-ARCHITECTURE.md)

## Context

Embeddings are slow, model-specific and lossy; memory commits must stay fast and exact.

## Decision (proposed)

Canonical SQLite stays independent. Index jobs are written with the commit and run later. Vectors are keyed by revision and by an immutable embedding space. Reindexing builds beside the active space and switches atomically.

## Alternatives

Embed inside the commit (blocks writes, fails without a model); external vector database (violates local-first); overwrite vectors in place (mixes spaces).

## Trade-offs

Eventual consistency of the dense channel; extra disk during reindex.

## Verification

Kill during indexing converges; stale revisions are never returned; purge leaves no vector; spaces never mix.
