# ADR-0050: Experimental reciprocal rank fusion of exact lexical and dense search

> **Status:** Accepted as an experimental reference, not a production ranking decision (maintainer, 2026-12-08) · **Date:** 2026-12-08

## Context

Exact BM25 and exact dense search exist separately. Their scores are on unrelated scales. The first M5-F slice needs a way to compare their combination with each alone, without exposing it or changing a default.

## Decision

- An internal service operation, `MemoryService::search_fused`; no CLI, HTTP or MCP surface, and the Context Compiler does not call it.
- **Ranks only**: reciprocal rank fusion, `sum 1/(60 + rank)`, equal weights, 50 candidates per channel, at most 50 results, no pagination. Raw scores are never added or compared.
- **One read transaction** serves both channels, so they see one database state and one eligibility decision; a changed policy revision retries at most three times. Eligibility is applied inside each channel, before ranking and limits.
- One query embedder, one active space; a mismatch is not fused.
- A candidate is one memory at its current revision; chunks are already collapsed by the dense channel. Differing revisions are an error, not a merge.
- **Identifier protection**, switchable: lexical hits containing an identifier of the query exactly are placed first, in lexical order.
- Without a usable dense channel the result is **lexical only and says so**, with the reason. An incomplete dense index falls back by default; a caller may ask to fuse anyway and is told it is incomplete.
- Ties: fused score, then lexical rank, then dense rank.

## Alternatives

- Normalised or weighted score sums: need calibration no data here supports.
- Weights, a lexical term filter or a score threshold now: would be chosen on 42 agent-written development queries.
- Two reads with revision checks and retries: more states than one transaction.
- A learned reranker, or a combined index: excluded from this slice.

## Trade-offs

- Rank fusion discards score margins. A record found by both channels beats one found strongly by one, even when the lexical hit rests on common words. On dev-v1 this makes fusion **worse than dense alone** ([report](../reports/M5-F-FUSION-FOUNDATION.md)).
- A channel's tie order (newer commit first) turns into a fused score difference. Vaults with different commit histories can rank equal records differently.
- It does not abstain: the dense channel always returns something.
- One read transaction is held across both searches.

## Verification

`memory-storage/tests/m5f_fusion.rs` (differential against an independent RRF of the public searches, identifiers, isolation, fallbacks, incomplete index, a commit between the channels), unit tests in `fusion.rs`, and `memory-inference/tests/m5f_fusion_eval.rs` (isolation on both frozen sets with a fake embedder in CI; the real-model dev-v1 report is run by hand).
