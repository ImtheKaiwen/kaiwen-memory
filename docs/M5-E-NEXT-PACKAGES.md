# M5-E next work packages: lexical ranking (A) and vector representations (B)

> **Status:** historical plan, written before the work; A0 to A3 and B1 were done later (see CURRENT-STATE; B closed with FP32 retained, 2026-12-08). The text and its numbers are the proposal, not results. Proposals, not decisions: each package needs its own ADR created as Proposed and a maintainer go-ahead before code. Starts after the closure of the E1 to E3 and eligibility slices ([ADR-0045](adr/0045-derived-vector-segments.md), [ADR-0046](adr/0046-materialized-eligibility-metadata.md), both Accepted with conditions). · **Date:** 2026-12-07
> Unchanged constraints: no ANN, no model download, no native runtime download, no paid API, no live agent test, no million-record benchmark, no M5-F, no release; the independent v2 evaluation ([eval/V2-EVALUATION-WORKFLOW.md](../eval/V2-EVALUATION-WORKFLOW.md)) is still required before any default changes. SQLite stays canonical and the reference of every derived path.

## Starting point (measured, one machine, 100 000 synthetic records, warm, query embedding excluded)

| Path | p50 | p95 | Q5 (p95 below 50 ms) |
|---|---|---|---|
| Dense, SegmentF32 + eligibility snapshot (one controlled run) | 26.5 ms | 36.4 ms | preliminary evidence it is achievable; not certified |
| Lexical with the eligibility snapshot | 72.8 ms | **469.9 ms** | **NOT MET** |
| Lexical without it | 103.0 ms | 470.0 ms | NOT MET |

The eligibility snapshot lowered the lexical median by about 30 % and left the tail untouched, so the tail is not eligibility.

## Package A: lexical ranking optimization

### What the code does today (read from `rank.rs`; to be confirmed by the profile, not assumed)

`score()` evaluates each query clause by reading **every occurrence** of its terms from the FTS5 vocabulary table `memory_terms` (`SELECT doc, col, offset ... WHERE term = ?` or a prefix range), dropping occurrences of ineligible rows through a `HashMap` lookup, building a vector of `(doc, column, position)` per token, sorting it for phrase alignment, intersecting token by token, then summing weighted frequencies per document and applying BM25 with **statistics of the eligible set** (`rows = eligible.len()`, document frequency = eligible documents that contain the phrase, average length over eligible rows). The top-K is then cut with ties resolved by newer commit and identifier, and each result is hydrated by key lookups. Cost therefore grows with the number of occurrences of the query's terms in the whole workspace, not with the number of eligible or returned records: a query made of common words touches a large share of the corpus, which is the likely source of the 340 to 590 ms tail. This is a hypothesis; step A1 tests it.

### Invariants that no optimization may change (acceptance, not preference)

1. **Eligibility-scoped statistics.** IDF, document frequency, average length and row count are computed over the eligible set of the request, exactly as today. No global FTS5 `bm25()` statistics, no corpus-wide counts, no precomputed global IDF: they would leak the existence and rough content of records the principal may not see and change scores.
2. **No candidate displacement.** Eligibility is applied before any candidate limit: no "take the top N from FTS, then filter" (the M5-A1 defect). A shortlist is allowed only if it is proven to contain the exact top-K for the request's scope (a safe upper bound, see A4), never a heuristic cut.
3. **Identical results.** Same scores (bit-identical where the arithmetic order is unchanged, otherwise a stated 1e-12 relative tolerance with identical order), same tie order (score, newer commit, identifier), same completeness. The current implementation is the oracle in every test.
4. **Exact identifier behaviour** (identifier-like tokens, prefix clauses, quoting, operators literal in user text) unchanged; the existing lexical, isolation and interference suites pass unchanged.
5. SQLite eligibility remains the reference and the fail-closed fallback; any derived structure is bound to a canonical generation (as ADR-0045/0046) and is never persisted into backups.

### Steps and acceptance

| Step | Work | Acceptance |
|---|---|---|
| A0 | Decide the profile workload: the existing deterministic 100-query set plus a **stress set of common-word and prefix queries** (synthetic, generated, committed as a generator, no private text). No new data source. | Workload and seed recorded; reproducible. |
| A1 | **Profile before changing anything:** per-phase timings inside `score()` and `rank()` (occurrence scan per clause, eligibility filtering, sort, intersection, aggregation, top-K cut, hydration), occurrences touched per query versus eligible rows and versus returned rows, per query percentile contribution. Also profile **context compilation** (Shared scope, `deliverable_supports`, the snapshot query path, which today does not use the eligibility snapshot) at 10 000 and 100 000. | A table that names the dominant phase of the p95 tail with numbers; no optimization starts without it. Clean commit, one machine, 10k then one 100k. |
| A2 | Cheap exact wins the profile justifies, in this order of expected value: replace the per-occurrence `HashMap` lookup by a bitmap or dense array indexed by record handle (the snapshot already has handles); avoid materializing and sorting per-token vectors when the phrase has one token; early exit when the eligible set is empty. | Differential tests (random corpora, every clause shape, prefix and phrase, eligible-set shapes) equal the oracle; p95 gain reported per change; any change with no measurable gain is dropped. |
| A3 | Context compilation: use the eligibility snapshot (or its bitmap) in the snapshot-query path with the same generation rule; keep the SQLite path as reference. | Compilation outputs (items, order, completeness, receipt) identical; measured separately from search. |
| A4 | **Only if A1 to A3 leave the tail above target:** an exact top-K with a proven upper bound (per-term maximum contribution computed over the **eligible** statistics for this request, block or document-at-a-time pruning in the style of WAND), so that documents that provably cannot enter the top-K are not fully scored. The bound must use the same request-scoped IDF; if it cannot be made exact it is not adopted. | Property test: result equals the oracle on randomized corpora including adversarial tie and near-tie cases; zero displacement cases; the ADR states the proof. |
| A5 | Report: before and after per path (lexical search, context compilation), p50/p95/p99 at 1k, 10k and one controlled 100k, with intervals; Q5 verdict for lexical stated separately from dense. | Q5 is claimed only if the lexical p95 is below 50 ms at 100 000 in a controlled run; otherwise the report says NOT MET and what remains. |

Not included: a new tokenizer, stemming or any ranking-quality change (that is retrieval-quality work and belongs to the v2 evaluation), global indexes outside SQLite, ANN, caching of final results across requests.

### Risks

A frequent-term query is inherently proportional to its postings; pruning (A4) is the only way to bound it, and exactness under request-scoped statistics makes pruning harder than in a global-statistics engine. If A4 cannot be made exact the honest outcome is that lexical Q5 is not met at 100 000 records with this storage design, and the report says so.

## Package B: E4 vector representation comparison

Existing assets only: the approved E5 Small model (FP32, 384 dimensions) and the deterministic synthetic vectors of the evaluation harness; no new model, runtime or download. Every candidate is an **additional derived representation** next to the FP32 reference; FP32 stays the reference and is never replaced by this package.

### Candidates

1. **FP32** (current segment): the reference for scores, order and exactness.
2. **FP16 storage** with conversion to f32 at scan time (half the bytes; the scan is memory-bound).
3. **INT8** per-vector scale scalar quantization used as a **shortlist** stage with **exact rescoring** of the shortlist from the FP32 vectors; the returned scores and order are always the exact FP32 ones.

### Hard rules (from the E4 section of the plan, now binding)

- Eligibility mask applied inside the scan (as today), never a post-filter; the shortlist size is chosen so the shortlist provably contains the exact top-K, or the request falls back to the FP32 scan. A shortlist heuristic that can lose a true top-K member is a rejection, not a trade-off.
- **Rejection rule written in advance:** any configuration that loses an exact top-K member on the frozen sets, or on randomized synthetic workloads, without a stated and approved reason, is not adopted. For FP16 used as the final scoring representation (no rescoring), scores differ from FP32 by definition: it is evaluated as a candidate for an *approximate* mode only, labelled as such, and is not a replacement of the exact mode.
- Derived data rules of ADR-0045 apply unchanged (generation and epoch binding, never in backups, removed before a purge is acknowledged).
- No claim about retrieval quality on the v1 sets (small, written by the harness author); quality loss is measured as **exact top-K agreement with FP32** and, separately, on the existing frozen sets only as a smoke check. A model, dimension or default is never chosen here.

### Steps and acceptance

| Step | Work | Acceptance |
|---|---|---|
| B0 | ADR (Proposed): representation file formats (header, scale, version), generation binding, shortlist-size rule, rescoring contract, fallback. | Maintainer review of the ADR before B1. |
| B1 | Harness-only comparison (no production wiring): build FP16 and INT8 segments from the same vectors at 1k, 10k and 100k; scan, shortlist and rescore with the same masks. | Per representation: exact top-K agreement (recall@K of the true top-K and the first lost member) on 1 000 randomized queries per size including near-tie and clustered vectors; bytes per vector and on disk; build time; peak memory; warm p50/p95/p99 single-thread and bounded-parallel; scalar-oracle equality of the final rescored result. |
| B2 | Decision report: the table above, Q5 effect for dense (against the 36.4 ms baseline), and a recommendation that names what, if anything, to wire into the segment path. | No default changes; no adapter exposure; the maintainer decides what proceeds to implementation. |
| B3 (conditional, separate approval) | Production wiring of the chosen representation behind `StoreOptions`, with purge, restore, damage and crash tests as in `m5e_segments` and `m5e_purge`. | Same acceptance as ADR-0045 plus the B1 agreement gate on every checked workload. |

### Metrics to report for every representation

Exact top-K agreement (recall@K of the true top-K, first lost member, number of requests that fell back to FP32), quality loss relative to FP32 on the frozen sets (smoke check only), memory (retained mapped bytes and peak process memory), disk bytes, build time, latency p50/p95/p99 warm, query-embedding time excluded and reported separately.

## Implementation order and gates

1. **A0 and A1 first** (profiling only, no behaviour change): they decide whether A2 to A4 are needed and which. Report the profile and stop for approval of the concrete optimization list.
2. **B0 and B1 in parallel with A** only as harness work in separate files (no shared production code), so neither blocks the other; B1's report precedes any wiring decision.
3. Every package: one ADR (Proposed), differential tests against the existing implementation as the oracle, small workloads first, at most one controlled 100k comparison per package, free CI only, a separate draft PR per package, and a stop at its gate. No broad optimization cycle is started without reporting the plan to the maintainer.
4. The independent v2 evaluation workflow stays a precondition for any retrieval default, model, dimension or precision choice; none of the above decides one.
