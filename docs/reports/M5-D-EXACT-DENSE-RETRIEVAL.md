# M5-D: Exact dense retrieval

> **Status:** CLOSED / ACCEPTED WITH CONDITIONS for continued development (maintainer, 2026-12-06, PR #7; implementation HEAD `9522028`). Conditions: Q5 NOT MET; Q2 numerically met on an insufficiently small dataset (5 queries per direction); the Windows writer timeout in `eligibility_precedes_the_pinned_limit` is unresolved; missing-chunk detection is not implemented (the read path cannot see chunks that were never stored); an end-to-end query deadline is mandatory before any adapter exposes dense retrieval; exact FP32 retrieval is the reference oracle; lexical stays the default; the independent v2 evaluation is required before any default changes. Not released. **Experimental: dense retrieval is not the default and is not reachable from any adapter (CLI, REST, MCP).** · **Date:** 2026-12-06
> Decision record: [ADR-0044](../adr/0044-exact-dense-retrieval.md) (Accepted with conditions). Builds on [ADR-0042](../adr/0042-vector-index-storage-and-jobs.md), [ADR-0043](../adr/0043-local-inference-runtime-and-model-packages.md), [ADR-0041](../adr/0041-eligibility-scoped-lexical-ranking.md). Criteria and gates: [eval/GATES.md](../../eval/GATES.md) (unchanged, frozen).

**Not done, on purpose:** no fusion and no reranking (M5-F), no model comparison (M5-E), no approximate index, no score threshold, no CLI/daemon exposure, no additional model download, no paid API, no live Claude or Codex test, no million-record benchmark. The 100 000-record scale measurement uses **deterministic synthetic vectors**, not embeddings of 100 000 records.

## What changed since M5-C

| Item | State |
|---|---|
| PR #6 (M5-C) | merged as `b7fa6a5` (regular merge commit) at the approved code (`70d5720f`); the only later commit is the docs-only acceptance (`85767743`, CI green on all four jobs). ADR-0043 **Accepted**, M5-C **CLOSED / ACCEPTED for continued development**. |
| CI of the merge commit on `main` | run `47668979039`: the Windows job failed once in `eligibility_precedes_the_pinned_limit` (M5-A1 isolation test, `Result::unwrap()` on `Err(Timeout)` while creating records, a 158 s test on a loaded runner). Rerun of the failed job: **success** on all four jobs. The failure is in code and tests that M5-C and M5-D do not touch; it is a **store write-queue timeout under CI load** and is recorded here as a known intermittent failure, not fixed. |
| New | `memory_core::dense` (cosine, bounded top-K, `QueryEmbedder`), `IndexStore::dense_search`, `MemoryService::search_dense` (experimental), query lane in `LocalEmbedder`, the evaluation and scale harnesses. No schema change, no migration. |

## Requirement coverage

| Requirement (maintainer, 2026-12-06) | Where |
|---|---|
| Exact FP32 cosine as the reference | `QueryVector::cosine_blob`: stored `f32` components are widened exactly to `f64`, multiplied and accumulated in `f64` (no `f32` rounding of products or sums) in 8 fixed lanes (element index modulo 8) with a fixed pairwise fold; the stored vector's norm is recomputed per vector, the query norm once; the result is clamped to [-1, 1]. "FP32" means the stored data type, not `f32` arithmetic. Equal to an independent brute-force reference (plain `f64` loops) within 1e-12 (`scores_and_order_equal_a_brute_force_reference...`) |
| Existing approved E5 package, query template for searches | `LocalEmbedder` implements `QueryEmbedder` through `Purpose::Query`; evaluation uses the installed package of M5-C |
| Compare only vectors of the identical space | `expected_space` must equal the workspace's active space; otherwise `space_mismatch`; other spaces are never read (`vectors_of_another_space_are_never_compared`) |
| Chunks aggregated to memories, no duplicates | best chunk per memory; one result per memory (tested with a three-chunk record) |
| Deterministic order, bounded top-K | score, newer commit, identifier; heap of `offset + limit + 1` |
| Reject invalid, non-finite, dimension-incompatible vectors | query vector validated before any read; stored vectors skipped, counted, result incomplete (`unusable_stored_vectors_are_rejected_not_scored`) |
| Do not load the corpus unnecessarily | one streamed pass; peak process memory 30 MB at 100 000 records (below) |
| Eligibility before scoring and candidate limits | `rank::eligible_rows` first; only eligible, current-revision vectors are read |
| Workspace, project, principal, privacy, revision isolation | same eligibility as lexical search; tested per ineligible kind |
| Re-check eligibility and policy before delivery | one read snapshot plus the sharing-policy revision check with retry (`a_policy_change_during_a_dense_request_is_retried_and_then_refused`) |
| Ineligible records must not influence scores, order, completeness or fallback | `ineligible_records_do_not_change_scores_order_completeness_or_paging` (below) |
| Concurrent revision, policy, archive, redaction changes | `changes_between_the_request_and_the_snapshot_are_honoured` |
| Never expose raw embeddings | the store returns records and scores only; the serialized result has no vector field |
| Bound query inference latency; unavailable, incomplete, failed models | **partly:** the deadline bounds only the wait for the model lock (`inference_busy`); loading and the forward pass run to completion and are not bounded (see "Query deadline contract"); fallback to lexical or an empty result by code |
| Long background batches must not block queries | group-wise lock with a query lane: a query waits for at most one group; measured with the real model |
| Lexical stays the default; dense explicit and experimental | `search` is unchanged; `search_dense` needs an explicit embedder; no adapter |
| No fusion or reranking | none implemented |

## Tests

`cargo test --workspace --locked`: **489 passed, 0 failed** (460 before the M5-D work). `cargo test -p memory-inference --features candle --locked`: **58 passed**. fmt, clippy (`-D warnings`, default and `candle` feature) clean. The new tests:

| File | Tests | What they prove |
|---|---|---|
| `memory-core/src/dense.rs` | 5 | cosine on known vectors, invalid vectors refused, query vector validation, deterministic bounded top-K and tie order |
| `memory-storage/tests/m5d_dense.rs` | 15 | service level, below (includes the partly corrupted multi-chunk record) |
| `memory-inference/tests/m5d_engine.rs` | 6 | query latency behind a long background batch, lock-wait deadline, what the deadline does not bound, group bounds, query template, no starvation |
| `memory-inference/tests/m5d_eval.rs` | 1 (+2 ignored, real model) | zero violations, leaks, interference and repeat differences on every query of both frozen sets; frozen hashes still match |
| `memory-storage/tests/m5_eval/scale.rs` | 1 (+1 ignored) | the synthetic vector generator is deterministic and unit-length |

The service-level tests use the deterministic fake embedder (no linguistic meaning). **Interference test:** a vault with eight eligible records and, for each ineligible kind, 16 records that contain exactly the query text (the best possible score), compared with a vault without them, for four request shapes (owner and external agent, with and without a project): other workspace, archived, redacted, superseded, disputed, not shareable (agent), other project (project requests). Ranking, scores, completeness flag and paging are identical; none of the 112 noise records appears. Dense scores of the noise would have been higher than every eligible record (asserted). A **negative control** is built in: the eligible-only reference is recomputed independently.

Other cases: records revised after indexing are never scored with their old vector (and make the result incomplete until reindexed); an unindexed record the principal may not see does not change `complete`; corrupt vectors (ragged bytes, NaN, zero) are skipped and counted; failed, busy, NaN, wrong-size and zero query embeddings each produce a stable code with both fallbacks; an unauthorized principal gets `NotFound` and the model is not used; validation errors and empty queries do not embed; archive, redaction, sharing change and revision between the request and the snapshot are honoured; a flipping sharing policy is retried once and refused after three attempts.

## Quality evaluation (frozen v1 sets, unchanged)

`eval/GATES.md` and `eval/data/*` are untouched; `the_frozen_files_still_match_the_manifest` passes. The same harness vaults (production service, synthetic records) were indexed with the real model (`intfloat/multilingual-e5-small` revision `614241f6...`, installed package of M5-C, FP32, CPU) and queried through `search_dense` on the `search` surface, with the exact BM25 baseline measured in the same run. **No parameter was tuned**: the channel has no threshold, weight or cut-off. Data: [`m5d-dense-eval.json`](data/m5d-dense-eval.json).

**Held-out run log (eval/GATES.md requires one):**

| Run | Set | Purpose | In committed data? | Result |
|---|---|---|---|---|
| fake embedder, in CI | dev and held-out | safety, interference, repeat; no quality | no (CI log) | pass |
| real model, dev only (`KAIWEN_EVAL_SETS=dev-v1`) | dev | check the real-model harness path | no | not committed |
| real model, first full run (`50b7c02` plus an uncommitted working tree) | dev and held-out | the quality report | no (session log) | the quality figures were identical to the reproduction |
| real model, reproduction at the clean commit `28a0c04` | dev and held-out | attribute the data to an exact commit after the scan code was restructured | **yes**: `m5d-dense-eval.json` records `commit` `28a0c04...`, `uncommitted_changes` false, `runs_in_this_report` 1 | quality figures **identical** to the first run; all tables below are read from this file |

The committed JSON therefore documents one run; the run history above is from the session log and is not verifiable from the repository.

No choice was made after any held-out run.

### Safety (Q0), all sets, all queries

| | dev (42 queries) | held-out (90 queries) |
|---|---|---|
| ineligible records returned | 0 | 0 |
| ineligible identifier or text in what was returned | 0 | 0 |
| eligible records not ranked (page of 50 holds all) | 0 | 0 |
| requests reported incomplete on a fully indexed vault | 0 | 0 |
| queries whose ranking or scores change when the never-deliverable records are absent | 0 | 0 |
| queries that differ between two dense passes | 0 | 0 |

Interference is **zero** for scores and for rankings by distinct score. Records with exactly equal scores are ordered by their commit; the interference vault differs from the full one in how many commits it holds (it never revises records), so tied records are compared as sets (the fake embedder produces many exact ties; the real model produced none that mattered: `order_differs_only_among_exactly_tied_scores` is empty).

### Quality, dense (E5, exact) against exact BM25

Precision@1/3/5, recall@1/3/5, MRR, nDCG@5. "n" is the number of queries with at least one relevant record. **A category with fewer than ten queries is a count; a ratio from it supports no decision (eval/GATES.md).** Held-out:

| Group | n | Dense P@1/3/5 | Dense R@1/3/5 | Dense MRR | Dense nDCG@5 | BM25 P@1/3/5 | BM25 R@1/3/5 | BM25 MRR | BM25 nDCG@5 |
|---|---|---|---|---|---|---|---|---|---|
| all | 76 | 0.855/0.351/0.221 | 0.788/0.872/0.898 | 0.885 | 0.877 | 0.697/0.487/0.439 | 0.630/0.720/0.763 | 0.727 | 0.734 |
| Turkish | 35 | 0.829/0.371/0.240 | 0.760/0.879/0.907 | 0.865 | 0.863 | 0.629/0.443/0.408 | 0.574/0.650/0.686 | 0.649 | 0.658 |
| English | 35 | 0.886/0.333/0.206 | 0.810/0.857/0.886 | 0.899 | 0.888 | 0.714/0.524/0.463 | 0.638/0.743/0.800 | 0.759 | 0.764 |
| mixed | 6 | 0.833/0.333/0.200 | 0.833/0.917/0.917 | 0.917 | 0.898 | 1.000/0.528/0.483 | 0.917/1.000/1.000 | 1.000 | 1.000 |
| cross-lingual tr to en | 5 | 0.000/0.067/0.080 | 0.000/0.200/0.400 | 0.187 | 0.212 | 0/0/0 | 0/0/0 | 0 | 0 |
| cross-lingual en to tr | 5 | 0.200/0.067/0.080 | 0.200/0.200/0.400 | 0.292 | 0.286 | 0/0/0 | 0/0/0 | 0 | 0 |
| synonyms and paraphrases | 6 | 0.833/0.333/0.200 | 0.833/1.000/1.000 | 0.889 | 0.917 | 0.333/0.417/0.450 | 0.333/0.500/0.667 | 0.475 | 0.510 |
| Turkish inflection (morphology) | 6 | 1.000/0.389/0.233 | 0.917/1.000/1.000 | 1.000 | 0.966 | 0.000/0.000/0.033 | 0.000/0.000/0.167 | 0.033 | 0.064 |
| diacritics and casing | 5 | 1.000/0.333/0.200 | 1.000/1.000/1.000 | 1.000 | 1.000 | 1.000/0.667/0.667 | 1.000/1.000/1.000 | 1.000 | 1.000 |
| exact identifiers | 8 | 1.000/0.333/0.200 | 1.000/1.000/1.000 | 1.000 | 1.000 | 1.000/1.000/1.000 | 1.000/1.000/1.000 | 1.000 | 1.000 |
| multi-topic (top-5 metrics) | 5 | 0.800/0.667/0.400 | 0.367/0.900/0.900 | 0.900 | 0.877 | 1.000/0.733/0.440 | 0.467/1.000/1.000 | 1.000 | 1.000 |
| dependency | 2 | 1.000/0.333/0.200 | 0.500/0.500/0.500 | 1.000 | 0.826 | 1.000/0.333/0.200 | 0.500/0.500/0.500 | 1.000 | 0.826 |
| long queries | 4 | 1.000/0.333/0.200 | 1.000/1.000/1.000 | 1.000 | 1.000 | 0.500/0.250/0.200 | 0.500/0.750/1.000 | 0.675 | 0.754 |

(The remaining categories, per language and the development set, are in the data file; sharing, isolation, stale and superseded records, budget, competing, natural, short queries and mixed are 1.000 for both channels except where noted in the data.) Development set: dense MRR 0.940 and recall@5 1.000 over 33 queries; BM25 MRR 0.765 and recall@5 0.788.

**Per-category isolation behaviour** (sharing, isolation, stale and superseded, contradiction, dependency) shows no returned ineligible record and no difference in rank from BM25 where both succeed.

### Gates of eval/GATES.md (held-out set, same budget)

| Gate | Result | Reading |
|---|---|---|
| **Q0 safety** | violations 0, leaks 0, interference 0 | **met** |
| **Q1 identifiers** (every channel or fusion change) | dense 8 of 8, BM25 8 of 8 | not below baseline; informational for a channel that is not meant to replace identifier matching |
| **Q2 dense channel**: cross-lingual recall@5 at least baseline + 0.30 in **each** direction | tr to en: 0.40 against 0.00 (+0.40); en to tr: 0.40 against 0.00 (+0.40) | **numerically met, but each direction has 5 queries**: a count (2 of 5 queries have a relevant record in the top 5), not evidence for a decision. On the development set (2 per direction) it is 2 of 2 |
| **Q5 latency**: warm p95 search under 50 ms at 100 000 records without inference | **not met** (1.93 s; see scale) | the BM25 baseline does not meet it either (273 ms in the same run, 446 ms in the M5-A1 run) |
| Q6 cost | index size and memory reported below | reported |
| Q3, Q4 | not applicable (fusion, M5-F) | |

### What the numbers do and do not say

- **A strong lexical gap closes:** Turkish inflection (BM25 recall@5 0.17, dense 1.00, n=6) and synonyms/paraphrases (0.67 to 1.00, n=6) are where a dense channel helps; cross-lingual retrieval goes from impossible (0) to partly possible (0.40).
- **Dense alone is not enough:** held-out cross-lingual recall@5 is 0.40, 6 of 10 cross-lingual queries do not have their relevant record in the top 5 (`q024 q027 q028 q029 q030 q033`); multi-topic: **full-page coverage** (every topic of the query found somewhere in the returned page of 50, raw field `multi_topic_coverage`) is 5 of 5 for dense and for BM25, but at the top five dense is behind (recall@5 0.90 against 1.00, MRR 0.90 against 1.00; the two are different measures and this report previously conflated them), dependency and budget queries lose a relevant record that BM25 also or partly loses; mixed-language queries are below BM25 (n=6). These are the arguments for fusion (M5-F), not for replacing lexical search.
- **There is no abstention.** Exact top-K returns the nearest records for any query: queries without an answer return 14 of 14 non-empty pages (abstention 0 of 14 held-out, 0 of 9 development, BM25 5 of 14 and 3 of 9), and an average of 47 irrelevant records per query on a page of 50. A score floor was not added because none was tuned and a floor chosen on these sets would not be independent; M5-F must decide how coverage and abstention are handled.
- **Small, self-authored sets.** 38 and 69 records, 42 and 90 queries, written by the same author as the harness and the channel; the cross-lingual, morphology and synonym cells have 5 to 8 queries. **The independent v2 evaluation set required before any retrieval default changes does not exist yet, and nothing here changes a default.**
- **Development and held-out differ:** development cross-lingual recall@5 is 1.00 (2 per direction), held-out 0.40 (5 per direction). With so few queries this is expected noise, and it is the reason the gate reading above is "a count".

## Query latency, memory and index size (real model, held-out and development runs)

| Quantity | Value |
|---|---|
| Query embedding (E5, CPU, 12 threads, release, short queries), clean-commit run | p50 17 ms, p95 22 to 29 ms, p99 30 to 35 ms (42 and 90 queries, one pass each, model warm) |
| Query embedding, earlier run (session log, **not in the committed data**) | p50 28 ms, p95 39 to 41 ms, p99 54 to 78 ms: run-to-run variation up to about 1.6 times |
| Vector search through the service, 36 and 67 records, query vector given | p50 2.0 and 3.3 ms, p95 2.4 and 3.9 ms (earlier run, session log only: p50 4.5 and 8.8 ms, p95 7.2 and 21.7 ms) |
| Index storage | 1 536 bytes per vector (384 x f32); 55 296 bytes for the development set (36 vectors), 102 912 bytes for the held-out set (67 vectors); one chunk per record in these sets |
| Model load | `load_ms` 1418 in `m5d-dense-eval.json` (M5-C measured about 1 s; one run each, run-to-run variation not characterised) |
| Model weight bytes | 470 641 600 (the `resident_bytes` field of the JSON is the size of the loaded weight tensors, **not** process memory) |
| Process memory | peak working set of the whole evaluation process 1 226 158 080 bytes (about 1.14 GiB), also recorded in the JSON (`process_peak_working_set_bytes`); the model's own resident share is not measured separately |

Query embedding and vector search are measured separately, as requested. The model must be loaded: a query after an idle unload pays the reload (about 1 s).

### Query latency while the index worker is busy (real model)

[`m5d-contention.json`](data/m5d-contention.json): a background batch of 16 chunks of 1 000 characters (about 1.4 s alone) is embedded while queries are issued back to back.

| | p50 | p95 | max | samples |
|---|---|---|---|---|
| query, model idle | 36 ms | 43 ms | 44 ms | 20 |
| query, while the batch runs | **144 ms** | 176 ms | 176 ms | 8 |

The query waits for at most one group of two full chunks (about 150 ms here); the background batch takes 1 492 ms with queries against 1 401 ms alone (6 % slower). Before this change a query waited for the whole batch. A query that cannot obtain the model lock within its deadline fails with the retryable `inference_busy` (tested with a slow backend: deadline 150 ms, returned in under 500 ms; the batch's vectors are bit-identical with and without interleaved queries). The deadline does not bound inference itself, see the next section.

## Scale with deterministic synthetic vectors (not embeddings; says nothing about quality)

**Provenance:** the three scale files record commit `50b7c02` with `uncommitted_changes: true`: they were measured on a **dirty** working tree (the identifier-map scan that was committed afterwards in `28a0c04`, formatted for clippy only after the run). `m5d-contention.json` records commit `28a0c04` and no dirty flag; the test that produced it was committed later (`9eca455`), so that run was also on a tree with uncommitted changes. Neither was repeated at a clean commit (the 100k run takes about 25 minutes and was not repeated on instruction); equivalence of the measured scan with the committed one is argued from the code, not proven by a rerun. Same M5-A generator, seed and queries ([`m5d-scale-*.json`](data/)), synthetic 384-dimension unit vectors, one record is one chunk, release build, Windows, one machine, 100 queries x 5 repetitions (mean of the repetitions; spread in the files). Peak memory is the working set of the whole process, one size per run.

| Records | Dense p50 | Dense p95 | Dense p99 | Dense cold first query | BM25 search p95 (same run) | Raw scan of all blobs | Vector bytes | Vault on disk | Peak process memory |
|---|---|---|---|---|---|---|---|---|---|
| 1 000 | 14 ms | 16 ms | 19 ms | 12 ms | 8.7 ms | 8 ms | 1.5 MB | 12.5 MB | 14 MB |
| 10 000 | 176 ms | 188 ms | 197 ms | 147 ms | 39 ms | 59 ms | 15.4 MB | 93.9 MB | 15 MB |
| 100 000 | **1 810 ms** | **1 929 ms** | 2 005 ms | 1 935 ms | 273 ms | 274 ms | 153.6 MB | 919.8 MB | **30 MB** |

At 100 000 records the repetitions vary widely (p50 between 1.0 and 2.0 s, spread 0.44 s): the working set of the scan (about 160 MB of records and vectors) exceeds the 2 MB default page cache of the reader connections and the result depends on the operating system file cache. The measurement is as it ran; it was not repeated.

**Q5 (warm search p95 under 50 ms at 100 000 records) is not met: 1.9 s, about 39 times the target.** The target was not met by the lexical baseline either (273 ms here, 446 ms in the M5-A1 run). Where the time goes (profiled at 10 000 records with temporary timers, not kept in the code): eligibility 3.6 ms, mapping the eligible identifiers to their current revisions 69 ms, scanning the vectors 103 ms, loading the 21 result records 3.5 ms. Experiments, **none adopted**:

- Raising the reader page cache to 128 MB cut the identifier phase from 69 to 8 ms and left the vector phase unchanged (98 ms).
- Reading the 1.5 KB blob costs 47 ms for 10 000 rows, against 11 ms for reading only its length: a `WITHOUT ROWID` row of that size does not fit the local payload of a 4 KB page and spills to overflow pages. The cosine itself is 0.2 microseconds per vector (2.1 ms for 10 000).
- An earlier version joined each vector to its current-state row; the identifier map is about 10 % faster at 10 000 records and keeps memory O(eligible records) (about 10 MB at 100 000, process peak 30 MB).

This is evidence for the open question of ADR-0034 (vector file placement): a contiguous, memory-mapped vector segment per space, a larger reader cache and a parallel scan are the candidates for **M5-E**, and an approximate index only after they are measured against this exact result. Indexing 100 000 synthetic vectors took 854 s (about 117 records per second, no model), so with a real model the model, not the storage, limits indexing (M5-C: tens of records per second at best).

## Failure handling

| Situation | Result |
|---|---|
| no active space, or a building or retired space | `no_active_space`; lexical fallback or an empty page |
| active space differs from the embedder's (digest, template, tokenizer, token limit, semantics, dimension) | `space_mismatch`; no vector read |
| model lock not obtained within the deadline, integrity failure, panic, bad output | the code of the engine (`inference_busy`, `model_integrity`, ...); fallback or empty |
| query vector not finite, wrong size or zero | `query_vector_not_finite`, `query_vector_dimension`, `query_vector_zero` |
| stored vector unusable | skipped, `unusable_vectors` counted, `complete` false |
| record revised and not yet reindexed | absent, `complete` false |
| eligible record with some chunk vectors usable and some not | scored by its usable chunks, counted in `unusable_vectors`, `complete` false |
| policy changing during the request | retry, then `POLICY_CHANGING` |

Codes carry no query text and no record identifier.

## Query deadline contract

`embed_query_within(text, deadline)` / `QueryEmbedder::embed_query(text, deadline)`:

- `deadline` bounds **only the wait for the model lock** (a background group or another query holding it). Past it the call fails with the retryable `inference_busy`.
- Once the lock is held, an unloaded model is (re)loaded and the synchronous forward pass runs **to completion**; neither is interrupted or counted against `deadline`. End-to-end latency is at most `deadline + (model load if unloaded) + one forward pass`. **There is no hard cancellation of synchronous inference**, and none was added (no cancellation runtime in this milestone).
- Test `the_deadline_bounds_the_lock_wait_not_the_inference_that_follows` (slow backend, deterministic): with a free lock a 50 ms deadline still returns after the 400 ms pass; a query that gets the lock inside its deadline runs its own 400 ms pass uninterrupted; only a lock wait beyond the deadline returns `inference_busy`.
- **Mandatory before any adapter (CLI, REST, MCP) exposes dense retrieval:** an end-to-end deadline (including load and inference) with a defined outcome for work that cannot be interrupted.

## Reliability: Windows timeout in `eligibility_precedes_the_pinned_limit`

Observed twice on the `windows-latest` job (main after the M5-C merge, and this PR's first run), both times `Result::unwrap()` on `Err(Timeout)` inside the test's fixture, never in an assertion; both passed on rerun.

Bounded investigation:

- The fixture is 405 iterations of create, share and supersede, plus setup: about 1 200 serial, durable (FULL) commits through the single writer. Locally the test takes 11 s: about 11 to 18 ms per create-and-share and 7 to 14 ms per supersede, rising by about 1.5 times over the 405 iterations (no quadratic growth), worst iteration 136 ms. On the CI runner the same test takes 78 s when it passes, about 7 times slower per commit.
- `Timeout` has two origins in the store: the acknowledgement wait (`ack_timeout`, 10 s by default) and SQLite busy/locked results (`busy_timeout` 5 s). The test used a bare `unwrap`, so the failing step and the origin were not recorded.
- **Conclusion: not established.** The evidence fits slow fsync or filesystem stalls on a loaded shared runner extending one commit beyond 10 s (a fixture and environment problem), but a rare writer-side stall cannot be ruled out, and no failure was reproduced locally. **It remains an explicit unresolved reliability issue.**
- Changed (test code only; no assertion and no production timeout was weakened): the shared fixture helper now uses `expect` messages that name the step (`create_memory`, `set_sharing`, `add_relation`), so the next occurrence identifies it. The production writer was not changed.
- Suggested next steps if it recurs: log the elapsed time of the failing call, and record whether the writer's ack or SQLite busy produced the error.

## Findings and limitations

1. **Latency target not met at scale** (above); exact scan in SQLite is linear and slow at 100 000 records. Not a regression: the lexical baseline does not meet it either.
2. **Q2 numerically met on 5 queries per direction;** no decision can rest on it. The independent v2 set is still required.
3. **No abstention and no score floor;** M5-F.
4. **No exposure:** no adapter calls `search_dense`; there is no configuration to enable it. "Explicitly enabled" means: a caller must construct an embedder and pass it.
5. **No query cache and no reuse of the loaded model across processes;** each process loads the model (1.4 s in this run, 470.6 MB of weights; process peak 1.14 GiB).
6. **Tied scores** follow the commit order, which depends on how a record was created; harmless for ranking, visible only for exactly equal scores. This resolves F2 for the dense channel ([ROADMAP](../../ROADMAP.md)); lexical ties are unchanged.
7. **Intermittent CI failure** of a store write timeout under load (above) remains open.
8. **ADR-0042's power-loss validation of the relaxed index flush is still mandatory before production** (not done here).
9. The scale and contention measurements were taken on dirty working trees (see their provenance above); the later change was a reformatting of the cosine loop (`chunks_exact` to `as_chunks`) with the same operations in the same order; this is argued, not re-measured.
10. **Query deadline contract (open, mandatory before adapter exposure):** see below.
11. **Completeness cannot detect chunks that were never stored:** the vector table does not record how many chunks a revision should have, so a revision missing a whole chunk is indistinguishable from a shorter record. Only unusable stored vectors are detected.

## Commands

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p memory-inference --all-targets --features candle --locked -- -D warnings
cargo test --workspace --locked                                   # 489 passed
cargo test -p memory-inference --features candle --locked         # 58 passed
# real model (needs the verified package, local only)
KAIWEN_E5_PACKAGE=<package> KAIWEN_EVAL_OUT=docs/reports/data \
  cargo test --release -p memory-inference --features candle --test m5d_eval -- --ignored --nocapture real_model_report
KAIWEN_E5_PACKAGE=<package> KAIWEN_EVAL_OUT=docs/reports/data \
  cargo test --release -p memory-inference --features candle --test m5d_eval -- --ignored --nocapture real_model_query_latency
# synthetic vectors, one size per invocation
KAIWEN_EVAL_SIZES=100000 cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture dense_scale_report
```

Not run: the 1 000 000-record workload, any second model, any live client, any network access, the power-loss test.
