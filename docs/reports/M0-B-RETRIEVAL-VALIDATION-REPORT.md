# M0-B retrieval and index validation report

> **Status:** M0-B · **Date:** 2026-12-02 (closed 2026-12-03) · **Disposition: ACCEPTED under the revised scope (see section 00); originally `READY_FOR_REVIEW`** (feasibility and correctness; performance is preliminary and partly incomplete, see section 9). M0 itself is **not** complete: spike C (client capabilities) and maintainer acceptance remain. Code commit tested: see section 12.

## 00. M0-B closure (2026-12-03)

> **M0-B disposition: ACCEPTED under the revised scope** (architectural feasibility; maintainer-conditional), after the closure corrections below. Performance numbers stay preliminary and partial. Sections 1-12 are history; this section wins where they differ.

* **Maintainer decisions recorded** in ADR-0009 (FTS5/BM25 baseline, workspace-scoped identity and authorization filtering mandatory), ADR-0010 (Turkish pipeline experimental and configurable; original text preserved; false matches such as `cam`/`çam`, `yazı`/`yazıcı`, collisions and overfitting documented; independent evaluation corpus required), ADR-0011 (dependency validity mandatory; bounded traversal and closure supported where required; Knowledge Graph a core feature; no unconditional graph expansion), ADR-0012 (exact vectors and RRF optional, never unconditional; ANN, USearch, sqlite-vec, Vec1, Tantivy deferred), and in `docs/RETRIEVAL.md` and `docs/DEPENDENCY-ENGINE.md`.
* **Storage regression on the final schema:** the M0-A backup/restore evidence predates the workspace-identity schema. A new targeted test (`backup_restore_preserves_workspace_isolation_on_the_final_schema`: 300 ids shared by 4 workspaces with different revision counts, 400 unique records, writes continuing during the online backup) **passed**: the restored vault equals live-at-boundary (counts, row-level two-way comparison, content hashes, projections), integrity and foreign-key checks are clean, restored idempotency records are enforced and workspace-scoped (exact replay replays, changed payload is rejected, the same key in a new workspace is independent), no workspace sees another's content, and histories match revision counts. The 10k backup test also runs on the final schema and passes. The 100k backup experiment was **not** repeated and the 100k evidence remains pre-schema-change.
* **No benchmark was re-run.** All limitations stand: 100k and trigram measurements missing, contended single run, synthetic vectors, small assistant-written corpus.

---

## 1. Summary

A small spike (`spikes/retrieval-validation/`) implements indexed exact lookup, metadata/workspace filtering, FTS5 + BM25, bounded graph traversal, explicit dependency relationships with validity, Reciprocal Rank Fusion, and exact vector search over deterministic **synthetic** vectors. A hand-written Turkish/English corpus (44 records, 13 edges, 45 queries, two workspaces) evaluates nine FTS5 tokenizer/normalisation configurations and four retrieval strategies. 20 automated tests pass.

Measured headlines (small corpus: treat as feasibility evidence, not statistics):

* **FTS5 alone is not enough for Turkish.** SQLite's default tokenizer reached Recall@5 0.833 on the language queries; its dotless-ı handling and Turkish inflection are the weak points. An application-side Turkic case mapping plus ASCII fold plus 5-character prefix queries reached 1.000 on this corpus (V7). The English Porter stemmer did not help Turkish at all.
* **Explicit dependency validity removed all stale results** (stale rate 0.14 for metadata-filtered BM25 to 0.0) and a plain SQL/closure rule achieved this **without** the graph or vectors (B+V). The graph/closure step is what raised dependency coverage from 0.667 to 1.000. Graph expansion and the synthetic vector list did **not** improve recall on this corpus and **lowered precision@5** (0.775 to 0.633 for D).
* **Workspace isolation held**: 0 leaked records over 9 tokenizer configurations x 5 strategies x 45 queries (more than 1,000 returned hits checked), and FTS operators in user text are always literal.
* **Preliminary performance** (contended machine, one run, budget exceeded and stopped): exact id lookup ~16-18 µs p50, metadata list ~31 µs, bounded BFS ~0.1 ms, exact vector scan ~1.6 ms for 2,500 x 384-d vectors; FTS5 query latency measured ~21 ms p50 on an unrepresentative synthetic vocabulary. The 100k scenario was **skipped** and trigram indexes were **not** measured.

## 2. Research findings and technology comparison

Sources read for this milestone (2026-12-02): SQLite FTS5 documentation (sqlite.org/fts5.html), SQLite WITH/recursive CTE documentation (sqlite.org/lang_with.html), the sqlite-vec README and LICENSE, the SQLite Vec1 documentation page (sqlite.org/vec1), the USearch README and LICENSE, the Tantivy README and LICENSE, crates.io metadata, plus the repository documents (RETRIEVAL, CONTEXT-COMPILER, DEPENDENCY-ENGINE, DATA-MODEL, VERSION-CONTROL, TESTING-AND-BENCHMARKS, RESEARCH). Statements below marked *(not verified)* were not confirmed from a primary source.

| Technology | Maturity | Licence / footprint | Findings | M0-B use |
|---|---|---|---|---|
| SQLite B-tree and composite indexes | mature, core | public domain, already a dependency | exact lookup and `(workspace,status,updated_seq)` listing planned as index searches; see section 8 | **used** |
| FTS5 + `bm25()` | mature, built into SQLite | public domain, no new dependency | built-in tokenizers `unicode61` (default), `ascii`, `porter`, `trigram`; `unicode61` options include `remove_diacritics` (0/1/2), `tokenchars`, `separators`; trigram supports substring and `LIKE`/`GLOB` but not terms under 3 characters; custom tokenizers possible through a C API (not tried) | **used** |
| Indexed SQL adjacency lists | mature | none | forward lookups use the primary key, reverse lookups need an explicit index (section 8) | **used** |
| Recursive CTEs | mature | none | documentation: `UNION` (not `UNION ALL`) prevents infinite recursion on cyclic graphs; measured 15x slower than the Rust BFS here and, without planner statistics, chose a poor plan | used for comparison; BFS preferred |
| Bounded BFS / weighted traversal | n/a (algorithm) | none | depth, node and kind limits plus a visited set terminate on cycles (tested) | **used** |
| Exact vector search (brute force) | trivial, exact | none | 2,500 x 384-d top-10 in ~1.6 ms p50 in memory (contended) | **used (synthetic vectors)** |
| sqlite-vec | **pre-v1** (README: "expect breaking changes"); crates.io latest is `0.1.10-alpha.4` | MIT, pure C, loadable extension | brute-force `vec0` tables; Windows supported per README | **not adopted**; candidate if exact scans prove too slow |
| SQLite Vec1 | **experimental** (documentation page: release 0.8; roadmap still lists "more and better testing" and "HNSW? DiskANN?") | part of the SQLite project; licence page not checked *(not verified)*; single C file, built from the SQLite tree (`nmake` on Windows) | approximate IVFADC + OPQ index, L2 and cosine only | **not evaluated** (needs a custom C build) |
| USearch (HNSW) | mature C++ library with Rust, Python, etc. bindings; crate `usearch` 2.26.6 | Apache-2.0 (LICENSE verified), C++ build step | Windows listed as supported in the README | **not attempted** (setup cost; ANN not needed at tested scale) |
| Tantivy | mature Rust search library, crate 0.27.0 | MIT (verified); separate on-disk index | BM25, configurable tokenizers; README says stemming for 17 Latin languages; whether Turkish is among them *(not verified)* | **not adopted**: a second index store would compete with SQLite as the single transactional authority; keep as fallback only if FTS5 fails a measured workload |
| Reciprocal Rank Fusion | published method (Cormack, Clarke, Buettcher, SIGIR 2009), constant k = 60 | none | implemented, deterministic tie-break by id | **used** |

Dependencies added to the workspace: **none** beyond the existing `rusqlite` (bundled SQLite 3.54.1 includes FTS5), `serde_json`, and a path dependency on the storage spike (for the deterministic RNG and the memory shim). No network, model, or paid service is used.

## 3. Implementation

`spikes/retrieval-validation/`: `src/text.rs` (Turkic case mapping, ASCII fold, safe FTS5 query builder), `src/db.rs` (schema, nine tokenizer configurations, upsert with FTS/vector maintenance, adjacency, bounded BFS, recursive CTE, dependency validity, write-time invalidation, revalidation), `src/search.rs` (strategies A-D plus the B+V ablation, RRF, corpus loader, metrics), `src/vector.rs` (synthetic feature-hashed vectors, exact top-k), `corpus/corpus.json`, `tests/retrieval.rs`, `tests/planner_statistics.rs`, `src/bin/rbench.rs`. Records are identified by `(workspace, id)`; the FTS5 table carries a `scope` column holding the workspace token so the **workspace filter is applied inside the index match** (`scope:"wsaa" AND (...)`), not after it.

The synthetic vectors are signed feature-hashed token bags. They validate indexing and top-k mechanics **only**; they contain no semantic knowledge and nothing here says anything about embedding quality or cross-lingual search.

## 4. Turkish and English retrieval results

Corpus: 30 language queries over dotted/dotless I, upper/lower case, suffixes, technical terms, mixed Turkish/English queries, exact phrases, identifiers (`kaiwen-memory`, `ADR-0003`, `R-15`), duplicates. The corpus and its Turkish text were written by the assistant, **not reviewed by a native speaker**. Recall@5 of strategy B (BM25 + metadata filters) per category:

| Variant | diacritics | case | inflection | technical | mixed | phrase | identifier | duplicate | all language queries: Recall@5 / MRR |
|---|---|---|---|---|---|---|---|---|---|
| V1 unicode61 (SQLite default) | 1.00 | 0.67 | 0.40 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.833 / 0.867 |
| V2 unicode61 remove_diacritics 2 | 1.00 | 0.67 | 0.40 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.833 / 0.867 |
| V3 porter unicode61 (English stemmer) | 1.00 | 0.67 | 0.40 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.833 / 0.867 |
| V4 trigram | 0.80 | 0.50 | 0.70 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.817 / 0.850 |
| V5 unicode61 + Turkic case mapping | 0.60 | 0.50 | 0.40 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.733 / 0.767 |
| V6 unicode61 + Turkic ASCII-fold | 1.00 | 1.00 | 0.40 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.900 / 0.933 |
| V7 = V6 + prefix-5 queries | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.000 / 1.000 |
| V8 trigram + Turkic ASCII-fold | 1.00 | 1.00 | 0.70 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.950 / 0.983 |
| V9 = V5 + prefix-5 queries | 0.60 | 0.50 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 0.833 / 0.833 |

Measured observations (all reproduced by tests):

* `unicode61` (V1/V2) folds `İ` and `I` to ASCII `i` (so `istanbul`, `ISTANBUL`, `İSTANBUL` all find `İstanbul`) but never folds dotless `ı`: ASCII `ISIK` does not find `ışık`, and `IĞDIR` does not find `Iğdır`. `remove_diacritics 2` made no difference on this corpus.
* **Strict Turkic case mapping alone (V5) is worse than the default** on ASCII-typed queries (`ISTANBUL`, `isparta`, `IZMIR`, `ISIK`), because users and documents mix dotted and dotless spellings. Turkic mapping plus an ASCII fold (V6) fixed every diacritic and case query.
* **Whole-token matching and the English Porter stemmer (V3) do not relate Turkish inflections**: recall on the inflection category stayed 0.40 for V1, V2, V3 and V6. Trigram substring matching helped partly (0.70) because a query that is a substring of the indexed form matches, but not the reverse (`veritabanı` is not a substring of `veritabanlarının`).
* **Prefix queries on the first 5 characters (V7, V9) reached 1.00 on inflections**: Turkish suffixes follow the root, so a prefix is a cheap morphology proxy. The price is precision (more unrelated matches) and collisions caused by the ASCII fold (distinct Turkish words that differ only by ı/i, ş/s, ğ/g, ö/o, ü/u, ç/c become one token); this precision cost was **not measured** beyond the small corpus.
* Phrases (word order matters), hyphenated identifiers (queried as phrases of sub-tokens) and technical terms worked in the word-token variants; user text containing FTS5 operators is always literal.
* V7's perfect score is on a corpus the same author wrote after seeing earlier failures, with 30 language queries: it shows the approach is **sufficient for these cases**, not that it generalises. Real Turkish morphology (vowel harmony, consonant softening such as `kitap`/`kitabı`, compound suffix chains, loanword suffixes after apostrophes) is **untested** and a prefix heuristic is known to be weak there.

Possible improvements, not implemented: a Turkish stemmer or morphological analyser (a Snowball Turkish stemmer, Zemberek) applied at index and query time *(availability and licences not verified)*; a custom FTS5 tokenizer; edit-distance fuzzy matching; a larger native-speaker-reviewed corpus.

## 5. Dependency-aware retrieval (foundation of the DACC research direction)

Synthetic cases (English): a decision is superseded; records that explicitly depend on it (bound to its revision, transitively) must not be presented as current; independent evidence and unrelated records must remain valid; a dependency cycle must terminate; historical facts must stay accessible; other-workspace records must never appear. Stored statuses mark **only** the superseded records; dependency staleness is not pre-marked, so strategies must discover it.

Strategies: **A** BM25; **B** BM25 + workspace and status filters; **C** B + bounded graph expansion (top-3 seeds, depth 2, 20 nodes, linear score blend); **D** BM25 + graph + exact synthetic-vector list (cosine >= 0.25) fused with RRF (k = 60), explicit dependency/validity constraint, and dependency-closure support records; **B+V** (extra ablation) B + the validity rule only. Metrics are over all 45 queries; *stale rate* = share of returned results that are in the labelled stale set (superseded or transitively dependent); *dependency coverage* = share of required supporting records present.

Best tokenizer configuration (V7):

**V7 = V6 + prefix-5 queries**

| Strategy | Recall@5 | Recall@10 | Precision@5 | MRR | Stale rate | Dependency coverage | Isolation violations | No-answer queries that returned results |
|---|---|---|---|---|---|---|---|---|
| A bm25 | 1.0 | 1.0 | 0.76 | 0.952 | 0.193 | 0.667 | 0 | 1 |
| B bm25+filters | 1.0 | 1.0 | 0.76 | 0.976 | 0.14 | 0.667 | 0 | 1 |
| B+V ablation: bm25+filters+dependency validity only | 1.0 | 1.0 | 0.775 | 1.0 | 0.0 | 0.667 | 0 | 1 |
| C bm25+filters+graph | 1.0 | 1.0 | 0.708 | 0.97 | 0.136 | 1.0 | 0 | 1 |
| D hybrid rrf+dependency constraints | 1.0 | 1.0 | 0.633 | 0.988 | 0.0 | 1.0 | 0 | 2 |

Default SQLite tokenizer (V1) for comparison:

| Strategy | Recall@5 | Recall@10 | Precision@5 | MRR | Stale rate | Dependency coverage | Isolation violations | No-answer queries that returned results |
|---|---|---|---|---|---|---|---|---|
| A bm25 | 0.881 | 0.881 | 0.728 | 0.857 | 0.22 | 0.333 | 0 | 1 |
| B bm25+filters | 0.881 | 0.881 | 0.742 | 0.881 | 0.169 | 0.333 | 0 | 1 |
| B+V ablation: bm25+filters+dependency validity only | 0.881 | 0.881 | 0.761 | 0.905 | 0.0 | 0.333 | 0 | 1 |
| C bm25+filters+graph | 0.881 | 0.881 | 0.685 | 0.875 | 0.155 | 1.0 | 0 | 1 |
| D hybrid rrf+dependency constraints | 0.881 | 0.881 | 0.609 | 0.905 | 0.0 | 1.0 | 0 | 2 |

Trigram + fold (V8):

| Strategy | Recall@5 | Recall@10 | Precision@5 | MRR | Stale rate | Dependency coverage | Isolation violations | No-answer queries that returned results |
|---|---|---|---|---|---|---|---|---|
| A bm25 | 0.964 | 0.964 | 0.79 | 0.913 | 0.198 | 0.667 | 0 | 1 |
| B bm25+filters | 0.964 | 0.964 | 0.799 | 0.952 | 0.144 | 0.667 | 0 | 1 |
| B+V ablation: bm25+filters+dependency validity only | 0.964 | 0.964 | 0.814 | 0.976 | 0.0 | 0.667 | 0 | 1 |
| C bm25+filters+graph | 0.964 | 0.964 | 0.743 | 0.939 | 0.143 | 1.0 | 0 | 1 |
| D hybrid rrf+dependency constraints | 0.964 | 0.964 | 0.665 | 0.988 | 0.0 | 1.0 | 0 | 2 |

What this does and does not show:

* **Measured:** stale results appear in A (0.19) and B (0.14); the explicit validity rule drives it to 0.0 for B+V and D. Dependency coverage rises from 0.667 to 1.0 only when closure/graph steps run (C, D). Recall@5 is 1.0 for every strategy on V7, so graph/vector signals gave **no measurable recall gain** here, while precision@5 fell from 0.775 (B+V) to 0.633 (D). Graph retrieval therefore **did not show a measurable improvement over metadata-filtered FTS5 for retrieval quality**; its measured value is dependency coverage, which can be provided by the cheaper closure step alone.
* **Measured:** all strategies keep historical records reachable in historical mode (tests), terminate on the cyclic pair, and never return another workspace's record.
* **Qualitative:** an exact nearest-neighbour search always returns k results; without the cosine threshold the hybrid strategy padded no-answer queries with unrelated records. Even with the threshold, one no-answer query (`secret-bravo-token`) returned partially matching records through the hashed-token vector (word `token`): similarity thresholds need calibration against real embeddings.
* **Untested hypotheses:** that DACC-style closure improves answer quality for an agent; that RRF weights should differ per signal; that the validity rule scales to deep dependency chains and large fan-out (only depth <= 8 and tiny graphs were exercised). No novelty claim is made: dependency-aware invalidation has precedent in truth-maintenance and incremental computation (as RESEARCH.md says).

Write-time invalidation (minimal engine, tests): superseding or revising a record marks direct dependents bound to an older revision, and their dependents transitively, as `needs_review`; independent and unrelated records stay `current`; cycles are visited once; a work budget reports `dirty` instead of silently truncating; revalidation is explicit, re-binds to current revisions and refuses a non-current support. Not implemented: field-level classification of metadata-only edits (so a metadata-only revision would invalidate dependents today), OR-groups, branches.

## 6. Security and isolation tests

* `workspace_isolation_holds_for_every_variant_strategy_and_query`: 9 variants x 5 strategies x 45 queries, every hit must exist in the querying workspace, plus foreign-only terms return nothing.
* `exact_id_lookup_is_workspace_qualified_and_indexed`: the same id in another workspace does not resolve.
* `fts_operators_in_user_text_are_literal_and_never_error`: `AND`, `NOT`, `NEAR(`, quotes, colons, `*`, parentheses, SQL text, NUL and control characters, run against all 9 variants. **A real defect was found and fixed**: a NUL character produced an `unterminated string` error with the trigram tokenizer because it truncated the quoted FTS5 string in the C layer; the query builder now strips control characters.
* `corpus_is_well_formed`: no edge or labelled answer crosses a workspace.
* Not covered: authorisation, timing side channels, result counts shown to unauthorised principals, per-agent grants (all production work; see ADR-0008 and the M0-A report invariant SEC-1).

## 7. Preliminary benchmarks (strictly bounded; contended; incomplete)

Budget: the experiment was capped at ~10 minutes of wall-clock time; it was **stopped by the budget** (the cap is checked between configurations, so it ran 796 s) after three of the five planned 10k configurations (V1 default, V5 Turkic, V6 Turkic+fold; **V6's queries were skipped**); the trigram configurations and the 100k scenario were **not run**. One run per configuration, 200 query samples (100 for the hybrid strategy), no repetitions, release build, file databases in the OS temp directory with WAL and `synchronous=FULL`. An unrelated compute-heavy job was running and the process ran at below-normal priority: **all numbers are preliminary contention measurements**. Large p95/p99 values (up to ~23 s for a ~40 ms operation, and a 69 s / 235 s build versus 2.2 s in another run) are machine stalls, not retrieval behaviour; only medians are meaningful, and even those are indicative. Raw data: `docs/reports/data/m0-b-perf.json`; quality data: `docs/reports/data/m0-b-eval.json`.

| Measurement (10,000 records, 2,500 per workspace, 200 samples) | V1 (unicode61 (SQLite) | V5 (unicode61 +) | V6 (unicode61 +) |
|---|---|---|---|
| Exact id lookup p50 | 18 µs | 16 µs | not run |
| Metadata list (workspace+status, top 20) p50 | 31 µs | 31 µs | not run |
| FTS5 BM25 top 10, workspace-scoped p50 | 21.48 ms | 20.48 ms | not run |
| FTS5 + status filter p50 | 21.62 ms | 23.74 ms | not run |
| Bounded BFS depth 2, max 50 nodes p50 | 103 µs | 114 µs | not run |
| Recursive CTE depth 2 (no ANALYZE) p50 | 1.63 ms | 1.79 ms | not run |
| Exact vector scan, 2,500 x 384-d, top 10 p50 | 1.55 ms | 1.61 ms | not run |
| Hybrid strategy D end to end p50 | 39.02 ms | 24.25 ms | not run |
| Index + data build time (10k records, 5,000-row transactions, FULL) | 68.89 s | 2.22 s | 234.6 s |
| Database file / FTS index bytes | 38.5 MB / 8.6 MB | 38.5 MB / 8.6 MB | 38.1 MB / 8.2 MB |
| Process working set after build (MB) | 25 (peak 29) | 26 (peak 33) | 26 (peak 34) |
| Incremental: update record (FTS delete+insert, vector, revision), p50 | 16.67 ms | 24.97 ms | not run |
| Incremental: insert record, p50 | 12.04 ms | 11.14 ms | not run |
| Incremental: invalidate dependents (BFS), p50 | 50 µs | 61 µs | not run |

Reading the numbers (measured first, interpretation after):

* **Measured:** point lookups, metadata listing and bounded BFS are tens to hundreds of microseconds; the recursive CTE took ~1.6-1.8 ms p50 versus ~0.1 ms for the Rust BFS (about 15x). Exact vector scan: ~1.6 ms p50 for 2,500 vectors; whole-matrix memory 15 MB for 10,000 x 384 floats; database 38.5 MB for 10k records of which FTS5 is 8.2-8.6 MB (the rest is records, edges, vectors and their indexes).
* **Measured but unrepresentative:** FTS5 BM25 p50 ~20 ms at 2,500 documents per workspace. The synthetic corpus uses a 36-word vocabulary, so every query term occurs in most documents and BM25 must score nearly the whole workspace; natural text with rare terms is expected to be much cheaper. This is a worst-case-like figure, not an estimate for real memories.
* **Measured:** incremental update of one record (FTS delete + insert, vector, revision) ~17-25 ms p50 and insert ~11-12 ms p50 with each statement auto-committed under `synchronous=FULL` (several fsyncs); production should wrap a record change in the same single transaction as the memory commit (ADR-0006), so these are upper bounds.
* **Untested hypothesis (not measured):** exact scan time grows linearly, so 100,000 vectors per workspace (~154 MB of f32) would take on the order of 60-70 ms per query. This must be measured before relying on it.
* **Not measured:** trigram index size and latency, 100k records, repeated runs, variance, cold-cache behaviour, concurrent readers, FTS5 merge/optimise cost.

## 8. EXPLAIN QUERY PLAN

(from the 10k database)

| Query | Plan |
|---|---|
| adjacency_in | `SEARCH edges USING COVERING INDEX idx_edges_in (workspace=? AND dst=?)` |
| adjacency_out | `SEARCH edges USING PRIMARY KEY (workspace=? AND src=?)` |
| exact_id | `SEARCH mem USING INDEX sqlite_autoindex_mem_1 (workspace=? AND id=?)` |
| fts_scoped_bm25 | `SCAN fts VIRTUAL TABLE INDEX 0:M3 | SEARCH m USING INTEGER PRIMARY KEY (rowid=?) | USE TEMP B-TREE FOR ORDER BY` |
| metadata_list | `SEARCH mem USING INDEX idx_mem_scope (workspace=? AND status=?)` |
| recursive_cte | `CO-ROUTINE walk | SETUP | SCAN CONSTANT ROW | RECURSIVE STEP | SEARCH e USING COVERING INDEX idx_edges_in (workspace=?) | SCAN w | SCAN walk | USE TEMP B-TREE FOR GROUP BY` |

Findings: exact lookups, metadata listing and forward adjacency are single index searches. The workspace filter inside the FTS5 match is a virtual-table scan with `TEMP B-TREE FOR ORDER BY` (BM25 ordering), as expected. **Two planner hazards were found:** (1) with only `(workspace, dst, kind)` in the reverse index, incoming-edge lookups were planned as a workspace-prefix scan of the primary key; making the index covering `(workspace, dst, kind, src, weight, bound_rev)` fixed it. (2) Without `ANALYZE` statistics the recursive CTE joins `edges` through the reverse covering index by `workspace` only (scanning the workspace's edges at every step); after `ANALYZE` it uses the forward primary key `(workspace, src)`. This is pinned by `tests/planner_statistics.rs`; the production engine must run `ANALYZE`/`PRAGMA optimize` or avoid recursive CTEs for traversal. The 15x CTE slowdown above was measured **without** statistics.

## 9. Limitations

* Corpus: 44 records, 45 queries, written by one author (an AI assistant), Turkish not native-reviewed; scores are feasibility evidence, not statistically meaningful, and the prefix variant was designed after seeing failures (risk of overfitting to this corpus).
* Performance: contended machine, one run, partly incomplete (see section 7); 100k not run; trigram not measured; FTS latency uses an unrepresentative vocabulary.
* Vectors are synthetic and carry no semantics; no real embedding model, multilingual retrieval, ANN/HNSW, sqlite-vec or Vec1 was run.
* Dependency engine is minimal: no field-level change classification, no OR groups, no branches, small graphs, bounded depth only.
* Isolation is tested at the storage/retrieval layer, not through an authenticated API.
* Turkish morphology is not solved; prefix matching is a heuristic.

## 10. Recommended initial production retrieval architecture

Prefer the simplest design the evidence supports.

**Mandatory (M1-M3)**

1. Records keyed by `(workspace, id)`; composite index `(workspace, status, updated_seq)`; unique `(workspace, id)` index.
2. One FTS5 table in the same SQLite database, maintained inside the memory commit transaction, with a `scope` column carrying the workspace so the workspace filter is applied by the index, plus title/body columns (BM25 weights title > body).
3. An application-owned text pipeline: Turkic case mapping, ASCII fold, and prefix-5 query expansion for terms of 4+ characters (the V7 configuration), original text preserved untouched; query builder that quotes every token and strips quotes and control characters; identifier-aware phrase queries.
4. Edge table with the forward primary key and a covering reverse index; statistics maintained (`ANALYZE`/`PRAGMA optimize`).
5. Explicit dependency validity rule (query-time check and write-time invalidation with a budget and dirty barrier), applied to every current-mode retrieval. This alone removed all stale results in the measurements.
6. Bounded traversal in application code (Rust BFS): kind allow-list, visited set, depth limits (<= 2 for similarity expansion, <= 4-8 for dependency checks), node limits (20-50), always workspace-qualified.

**Optional**

* Dependency-closure step to attach required supports (measured: coverage 0.667 to 1.0).
* Trigram index only if substring/partial-identifier search is required (index size and latency not yet measured).
* Graph expansion for recall: **not justified by the evidence**; enable only after a labelled benchmark shows a gain.
* RRF fusion when two or more independent signals exist (deterministic tie-breaks, similarity thresholds on vector candidates).
* A Turkish stemmer/analyser if real data shows the prefix heuristic is insufficient.

**Vectors**

* Exact brute-force search over an in-memory per-workspace matrix is sufficient until a measured scan exceeds the latency budget (hypothesis: roughly tens of thousands to a few hundred thousand vectors; measure on the target machine first).
* Consider ANN only when the exact scan misses its budget or memory becomes a problem; evaluate USearch (Apache-2.0) and SQLite Vec1 (still experimental) then; keep sqlite-vec as a fallback while it is pre-v1.
* Embedding providers plug in through an optional interface `embed(texts) -> vectors` with `(workspace, id, revision, model, dimension)` keys and similarity thresholds; absence of a provider simply means lexical-only retrieval. No model is mandatory; vectors are derived and rebuildable.

**Deferred dependencies:** Tantivy, sqlite-vec, Vec1, USearch, Turkish NLP libraries.

Proposed ADRs (status Proposed): [0009](../adr/0009-fts5-lexical-baseline-with-workspace-scoped-index.md), [0010](../adr/0010-turkish-text-normalisation.md), [0011](../adr/0011-bounded-graph-and-dependency-validity.md), [0012](../adr/0012-hybrid-ranking-and-vector-search.md).

## 11. Test results

Commands (debug profile; Windows; tree clean at the closure commit):

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | passed (section 12) |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | passed (section 12) |
| `cargo test --workspace --locked` | passed: 47 tests (section 12) |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | passed (section 12) |
| `bash scripts/check-doc-links.sh` | passed (section 12) |
| `target/release/rbench eval` | passed (deterministic) |
| `target/release/rbench perf` | **stopped by budget; partial** |

## 12. Commits and final check results

Local commits on branch `feat/m0-a-storage-validation` (nothing pushed):

| Commit | Content |
|---|---|
| `641437e` | M0-A closure: workspace-scoped identity, ADR-0008 |
| `e7a6724` | M0-B spike first commit (**failed `clippy -D warnings`**: too many arguments, `chunks_exact`) |
| `bb645f2` | clippy cleanups (`WalkOpts`), covering reverse-edge index, control-character-safe FTS quoting. **The benchmark and evaluation binaries were built from this commit** (`git_sha` in the data files) |
| `3cfe142` | adds `tests/planner_statistics.rs` (test only: no source change versus `bb645f2`, verified with `git diff --stat`) |
| next (documentation) | this report, ADRs 0009-0012, data files, RETRIEVAL/CURRENT-STATE/CHANGELOG/ROADMAP updates |

Final checks, run on a tree whose tracked source equals `3cfe142` (only documentation edits were uncommitted), `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1`, SQLite 3.54.1 (bundled, includes FTS5), Windows, debug profile:

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | **Passed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Passed** (no warnings) |
| `cargo test --workspace --locked` | **Passed**: 47 passed, 0 failed, 0 ignored (storage 22 + crash 3 + backup 2; retrieval 19 + planner statistics 1) |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | **Passed** |
| `bash scripts/check-doc-links.sh` | **Passed** |
| Remote CI | **Not run** (not authorised) |

The M0-A benchmark matrix was **not** re-run. `Cargo.lock` gained only the new workspace member entry (no new third-party packages). The `rust-toolchain.toml` still uses `stable` (not a pinned compiler).

Not done in M0-B (by scope or budget): 100k-record measurement, trigram index measurements, ANN/HNSW, sqlite-vec, Vec1, repeated runs, real embeddings, native-speaker corpus review, authenticated API isolation tests, production components (daemon, Context Compiler, MCP, SDKs, UI).

