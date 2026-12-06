# ADR-0044: Exact dense retrieval (M5-D)

- Status: **Proposed** (M5-D implementation on a draft PR; maintainer review required). Experimental: dense retrieval is never the default and no adapter exposes it. Refines [ADR-0036](0036-channel-fusion-and-eligibility.md) (channels and eligibility) and [ADR-0034](0034-derived-index-and-embedding-spaces.md); builds on [ADR-0042](0042-vector-index-storage-and-jobs.md) and [ADR-0043](0043-local-inference-runtime-and-model-packages.md). Does not change them.
- Date: 2026-12-06
- Related: [M5 architecture](../M5-ARCHITECTURE.md) section 11 (M5-D), [M5-D report](../reports/M5-D-EXACT-DENSE-RETRIEVAL.md), [ADR-0041](0041-eligibility-scoped-lexical-ranking.md), [eval/GATES.md](../../eval/GATES.md)

## Context

M5-B stores vectors per embedding space; M5-C produces them with a real, verified model. M5-D adds the first channel that reads them: exact nearest-neighbour search by cosine similarity, the FP32 reference every later index, precision or dimension is measured against. The rules of ADR-0041 hold unchanged: a record the request may not receive must not influence a score, an order, a candidate limit, a completeness flag or a fallback.

## Decision

1. **One store primitive, one snapshot.** `IndexStore::dense_search(workspace, expected_space, query, eligibility, limit, offset)` runs in one read transaction. It decides the eligible records first (`rank::eligible_rows`, the same function lexical search uses), keeps only their identifiers, current revisions and commits, then streams the vectors of the workspace's **active** space once, in primary-key order, scoring each in place. A vector is read only if its memory is eligible and its revision is the record's current revision; it is scored and dropped. Memory is O(eligible records) for identifiers plus O(top-K); the vectors are never collected. No vector leaves the store: the result is records and scores.
2. **Exact FP32 cosine.** `QueryVector::cosine_blob`: products of `f32` components accumulated in `f64`, eight fixed lanes with a fixed reduction (identical on every machine, no reassociation), divided by both norms. A stored vector with the wrong byte length for the space's dimension, a non-finite component or a zero norm is **unusable**: skipped, counted (`unusable_vectors`, eligible records only) and the result is reported incomplete. The query vector is validated before any read (dimension, finite, non-zero).
3. **Memory-level results.** The score of a memory is its best chunk; each memory appears once. Order: score descending, then newer commit, then identifier ascending (total and reproducible, also for exactly equal scores). Selection is a bounded heap of `offset + limit + 1` candidates. Pagination and the cursor are those of lexical search.
4. **Space identity is enforced at the read.** The caller passes the id of the embedder's space. If the workspace has no active space the channel is `no_active_space`; if the active space is another one (another model digest, template, dimension, tokenizer, token limit, inference semantics) it is `space_mismatch`. Vectors of any other space are never read. A building or retired space is never searched.
5. **Completeness is judged over eligible records only.** `complete` is true when every record the request may receive has at least one usable vector of its current revision. A revised record whose new revision is not yet indexed is missing (its old vector never stands in). Records the request may not receive change nothing, including a record that is not indexed yet.
6. **Service API (experimental).** `MemoryService::search_dense(principal, workspace, query, project, limit, cursor, embedder, options)`. Order of work: authorization and visibility; validation; query embedding; the single read snapshot; the sharing-policy revision of that snapshot compared with the visibility decision (retry up to three times, then `POLICY_CHANGING`, exactly as lexical search). Nothing calls it by default; a caller must pass a `QueryEmbedder` explicitly. Result: channel (`dense`, `lexical_fallback`, `unavailable`), the page, `complete`, a stable `unavailable` code, `unusable_vectors`.
7. **Unavailable channel.** An embedder that fails, is busy past its deadline or returns an unusable vector, a missing or different active space: the result says so by code. With `DenseFallback::Lexical` the page is the ordinary lexical result under the same eligibility, labelled `lexical_fallback`; with `None` it is empty. The decision to fall back depends only on the embedder and the workspace's space state, never on any record. Codes carry no text and no identifier.
8. **Queries and background indexing share one model without starving each other.** The model lock is held for one *group* at a time (at most 8 texts and 2 400 characters, about two full chunks), released between groups; a waiting query is served before the next group (a background batch yields for at most 2 s per group boundary, so a stream of queries cannot stop indexing). A query waits at most its deadline for the lock and the (re)load, then fails with the retryable `inference_busy`. A background batch therefore delays a query by at most one group.
9. **No threshold, no fusion.** Exact search ranks every eligible record; there is no score floor (none was tuned) and no abstention. Lexical retrieval stays the default. Fusion, coverage, budgeting and reranking are M5-F.

## Alternatives considered

- **Read all eligible vectors into the service and score there** (`eligible_vectors`, M5-B): simple, but O(corpus) memory per query and raw vectors cross the store boundary. Kept only for tests and diagnostics.
- **Per-row join of vectors with the current-state table** (first implementation): same results, no per-query map, but about 10 % slower at 10 000 records; replaced by the identifier map.
- **An in-memory vector cache:** removes the scan cost at the price of resident memory (about 154 MB of `f32` at 100 000 records of 384 dimensions) and invalidation rules; not decided here.
- **Approximate indexes (HNSW, IVF), quantization, a vector SQLite extension:** the purpose of M5-E; this ADR produces the exact reference they are measured against.
- **A contiguous vector file next to the database:** open question of ADR-0034; the measured scan cost (below) is the argument for studying it.

## Trade-offs

- A scan is O(records x dimension): linear and, with the current storage layout, slow at scale (see the report: the target of 50 ms is not met at 100 000 records, and neither is the lexical baseline's).
- `current_state` and `memory_vectors` rows are large and spill to overflow pages, and the reader connections use SQLite's default 2 MB page cache; a larger reader cache cut the identifier-map phase from 69 ms to 8 ms at 10 000 records in an experiment that is **not** adopted here because it changes the footprint of every reader.
- Without a score floor, a query with no answer still returns the nearest records; abstention is measured as zero.
- The tokenizer-dependent token limit means long records are embedded as several chunks; a long record that matches only in a part is found by that part.

## Verification

Storage and service tests with the deterministic fake embedder (`crates/memory-storage/tests/m5d_dense.rs`, 14): equality with an independent brute-force reference including multi-chunk records, tie order, paging, interference by every ineligible kind with more noise than any limit (other workspace, archived, redacted, superseded, disputed, not shareable, other project; each noise record is the query text itself), unindexed ineligible records, revised records, other spaces, unusable vectors, failed and unusable query embeddings with both fallbacks, authorization before embedding, concurrent archive, redaction, sharing, revision and policy changes. Engine tests (`crates/memory-inference/tests/m5d_engine.rs`, 5): query latency behind a long background batch, deadline, group bounds, query template, no starvation. Frozen-set tests (`m5d_eval.rs`): zero violations, leaks, interference or repeat differences on every query of both frozen sets. Real-model quality and scale measurements are in the report.

## Limitations (not decided here)

No CLI, REST or MCP exposure; no persistent or shared query cache; no score threshold; no per-workspace choice of embedder; the scan is single-threaded; retrieval quality was measured on small synthetic sets only (38 and 69 records), written by the same author as the harness, and the independent v2 set is still required before any default changes.
