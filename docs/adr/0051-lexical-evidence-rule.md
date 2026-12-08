# ADR-0051: A lexical evidence rule for rank fusion (experimental)

> **Status:** Accepted as an experimental rule, not a production ranking decision (maintainer, 2026-12-08) · **Date:** 2026-12-08

## Context

[ADR-0050](0050-experimental-rank-fusion.md): plain fusion ranked below dense search on dev-v1; common-word lexical matches earned a second RRF term.

## Decision

An optional rule of the internal operation, `evidence-1`, fixed before measurement in [M5-F2-EVIDENCE-RULE](../M5-F2-EVIDENCE-RULE.md): a lexical rank counts only if the record matches at least half of the query's IDF, counted over eligible records in the same snapshot; identifier protection requires all identifiers, else the best record of each. **Plain RRF stays the default of the operation and the baseline.** Nothing is exposed or wired.

## Alternatives

A stop-word list (language dependent); a BM25 score threshold (not comparable across queries); weights or a threshold search on dev-v1 (fitting 42 queries); a learned reranker (excluded).

## Trade-offs

The lexical channel counts rarely in long or cross-lingual queries, so the result is mostly the dense order. One more pass over the term index per request. It does not abstain.

## Verification

Unit tests in `fusion.rs`; `m5f_fusion.rs` (rule, hidden-record interference with positive controls); `m5f_fusion_eval.rs`; [report](../reports/M5-F2-EVIDENCE-FUSION.md).
