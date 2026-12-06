# ADR-0042: Vector index storage, durable jobs and the eligibility read primitive

- Status: **Accepted** by the maintainer on 2026-12-06 (M5-B CLOSED / ACCEPTED for continued development; PR #5, merge commit `99fc53f`). Accepted: same-vault derived vector storage, transactional job enqueueing, batched job completions, foreground-priority writer scheduling, the bounded background queue, relaxed durability exclusively for rebuildable background index transactions, and the measured latency and throughput trade-offs. Canonical writes, redaction and purge keep FULL durability. **Power-loss validation of the relaxed index flush is mandatory before production** (not done). Refines [ADR-0034](0034-derived-index-and-embedding-spaces.md); does not change it.
- Date: 2026-12-06
- Related: [ADR-0036](0036-channel-fusion-and-eligibility.md), [ADR-0041](0041-eligibility-scoped-lexical-ranking.md), [M5-B report](../reports/M5-B-EMBEDDING-INDEX-AND-JOBS.md)

## Context

M5-B adds the storage and job layer under dense retrieval: no model, no dense channel, no fusion. Requirements: canonical commits never wait for inference; a crash converges; purge and isolation hold; everything is rebuildable.

## Decision

1. **Same file, own tables** (migration 10): `embedding_spaces` (immutable parameters; id is a hash of model, checksum, precision, dimension, pooling, prompt template, chunking version, normalization, vector encoding), `embedding_space_state` (per workspace; `building`, `active`, `retired`; a partial unique index allows one active space per workspace), `index_jobs`, `memory_vectors` (float32 little endian, keyed workspace, memory, revision, space, chunk). Nothing canonical refers to them; they can be deleted and rebuilt.
2. **Jobs are written by the commit that creates the revision**, in the same transaction, for every non-retired space of the workspace (one lookup when there is none). A new revision replaces earlier jobs of the record; an archived revision removes the record's vectors and jobs. The embedder is never called inside a store call.
3. **Workers are leased and idempotent.** Claim (lease with expiry), embed outside the store, then complete the whole batch in one bounded transaction (`complete_jobs`, at most the worker's batch size, 16 by default): each item is decided on its own in a savepoint (stored: earlier vectors of the record in the space replaced, job marked done; obsolete; lease lost; rejected), a store failure rolls the batch back and leaves every job leased. A completion from an attempt that no longer holds the lease, or whose revision is no longer current, stores nothing. Failures keep a code (never text), back off, and become `dead` after 5 attempts; an administrator can retry them.
4. **Reads re-check.** `eligible_vectors(workspace, space, eligibility)` joins vectors to the current revision, applies the ADR-0041 eligibility (same function as ranking) in one read snapshot, and reports whether the space is complete. A vector of a non-current revision is never returned. With no active space it returns nothing and says so.
5. **Reindexing** builds a second space beside the active one; `activate` refuses unless every current, indexable record has a vector, and then switches the single pointer in one transaction. Old spaces are retired and may be discarded with their vectors.
6. **Purge.** Redaction and archive delete vectors and jobs of the record in every space inside their transaction. Deleting rows is not forensic erasure (same rule as the text: compact/VACUUM). `reconcile` (run at start and on demand) removes vectors and jobs of non-current or non-indexable revisions and enqueues what is missing; vectors of redacted records are never recreated.
7. **Administration** is owner-class user only (`index_*` service methods); agents have no access.
8. **Background lane for the writer** (added after measurement). Job claims, completions and failures use a separate bounded queue (4 jobs) served by the same writer thread, never the foreground queue. The writer serves foreground groups first and starts a background job only after 2 ms without a foreground job; while foreground writes are active (within 1 s) it rests 15 times as long as the previous background job took (background duty at most 1 in 16); with no recent foreground write the index catches up at full speed; a waiting background job is let through at least every 500 ms so a saturated foreground cannot starve it. An idle writer blocks on its channel (with a timeout only while background work waits for the quiet period): no polling. A foreground write that arrives during a background transaction waits for that one bounded transaction.
9. **Relaxed flush for derived transactions.** Background transactions commit with `synchronous=NORMAL` and the writer restores FULL before it runs anything else (failure to restore stops the writer). The WAL is sequential, so the next canonical commit's flush also makes them durable, and a lost tail only returns jobs to leased or pending, which lease expiry and `reconcile` repair. Canonical transactions are unchanged.

## Alternatives considered

- **Separate vector database or file:** extra consistency problem with canonical state and purge; rejected for M5-B.
- **sqlite-vec or an ANN structure:** no dependency approved; brute-force reads over eligible rows are enough to specify correctness. Revisit in M5-C.
- **Embedding inside the commit:** violates the first requirement.

## Consequences and limits

- Commit cost: no space, one indexed lookup; with spaces, one row per space and revision. Measured (report): with the background lane, quiet window and duty cap a running worker adds about 4 to 6 % to commit p95 against indexing inactive, at the price of indexing speed while foreground writes are active (about 27 records/s with back-to-back commits, about 100 records/s at 50 commits/s; 1 000 or more with none). Before these changes the worker added 40 to 55 % to p50.
- Storage about 1.8 KB per indexed record at 64 dimensions (fake embedder, including SQLite overhead).
- Ordering between workers is by retry time then identifier; no fairness across workspaces.
- Reading all eligible vectors is linear. Nothing here is a retrieval default or a quality claim.
- The duty cap is a fixed policy, not tuned beyond the harness; a loaded daemon with many writers may want other values. Indexing latency (time until a new record has a vector) is unbounded under sustained foreground writes by design.
- Not done: dense channel, fusion, adapters. (The model runtime follows in M5-C, [ADR-0043](0043-local-inference-runtime-and-model-packages.md).)
- Amendment (M5-C): `eligible_vectors` reported `complete` from workspace-wide counts, so a record the caller cannot see could change the flag. It is now computed over the records the request may receive and nothing else (test `completeness_depends_only_on_records_the_caller_may_see`, which fails on the earlier code).

## Verification

`crates/memory-storage/tests/m5b_index.rs` (15 tests, including batch atomicity and no starvation or blocking), migration tests, `m5b_cost.rs` (ignored harness), results in the report.
