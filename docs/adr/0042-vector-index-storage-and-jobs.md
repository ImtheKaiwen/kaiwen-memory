# ADR-0042: Vector index storage, durable jobs and the eligibility read primitive

- Status: Proposed (M5-B implementation; maintainer review required). Refines [ADR-0034](0034-derived-index-and-embedding-spaces.md); does not change it.
- Date: 2026-12-06
- Related: [ADR-0036](0036-channel-fusion-and-eligibility.md), [ADR-0041](0041-eligibility-scoped-lexical-ranking.md), [M5-B report](../reports/M5-B-EMBEDDING-INDEX-AND-JOBS.md)

## Context

M5-B adds the storage and job layer under dense retrieval: no model, no dense channel, no fusion. Requirements: canonical commits never wait for inference; a crash converges; purge and isolation hold; everything is rebuildable.

## Decision

1. **Same file, own tables** (migration 10): `embedding_spaces` (immutable parameters; id is a hash of model, checksum, precision, dimension, pooling, prompt template, chunking version, normalization, vector encoding), `embedding_space_state` (per workspace; `building`, `active`, `retired`; a partial unique index allows one active space per workspace), `index_jobs`, `memory_vectors` (float32 little endian, keyed workspace, memory, revision, space, chunk). Nothing canonical refers to them; they can be deleted and rebuilt.
2. **Jobs are written by the commit that creates the revision**, in the same transaction, for every non-retired space of the workspace (one lookup when there is none). A new revision replaces earlier jobs of the record; an archived revision removes the record's vectors and jobs. The embedder is never called inside a store call.
3. **Workers are leased and idempotent.** Claim (lease with expiry), embed outside the store, complete (one transaction: delete the record's earlier vectors in the space, insert, mark done). A completion from an attempt that no longer holds the lease, or whose revision is no longer current, stores nothing. Failures keep a code (never text), back off, and become `dead` after 5 attempts; an administrator can retry them.
4. **Reads re-check.** `eligible_vectors(workspace, space, eligibility)` joins vectors to the current revision, applies the ADR-0041 eligibility (same function as ranking) in one read snapshot, and reports whether the space is complete. A vector of a non-current revision is never returned. With no active space it returns nothing and says so.
5. **Reindexing** builds a second space beside the active one; `activate` refuses unless every current, indexable record has a vector, and then switches the single pointer in one transaction. Old spaces are retired and may be discarded with their vectors.
6. **Purge.** Redaction and archive delete vectors and jobs of the record in every space inside their transaction. Deleting rows is not forensic erasure (same rule as the text: compact/VACUUM). `reconcile` (run at start and on demand) removes vectors and jobs of non-current or non-indexable revisions and enqueues what is missing; vectors of redacted records are never recreated.
7. **Administration** is owner-class user only (`index_*` service methods); agents have no access.

## Alternatives considered

- **Separate vector database or file:** extra consistency problem with canonical state and purge; rejected for M5-B.
- **sqlite-vec or an ANN structure:** no dependency approved; brute-force reads over eligible rows are enough to specify correctness. Revisit in M5-C.
- **Embedding inside the commit:** violates the first requirement.

## Consequences and limits

- Commit cost: no space, one indexed lookup; with spaces, one row per space and revision. A running worker competes for the single writer; measured in the report (not "unaffected").
- Storage about 1.8 KB per indexed record at 64 dimensions (fake embedder, including SQLite overhead).
- Ordering between workers is by retry time then identifier; no fairness across workspaces.
- Reading all eligible vectors is linear. Nothing here is a retrieval default or a quality claim.
- Not done: dense channel, fusion, model runtime, adapters, throttling policy beyond a pause setting.

## Verification

`crates/memory-storage/tests/m5b_index.rs` (13 tests), migration tests, `m5b_cost.rs` (ignored harness), results in the report.
