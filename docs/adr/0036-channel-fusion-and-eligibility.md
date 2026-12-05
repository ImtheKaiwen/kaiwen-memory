# ADR-0036: Retrieval channels, fusion and one eligibility rule

- Status: Proposed. Not implemented.
- Date: 2026-12-04
- Context document: [M5 architecture](../M5-ARCHITECTURE.md)

## Context

More channels mean more ways to leak or revive withheld records.

## Decision (proposed)

Each channel applies the same authorization, scope, sharing, revision and validity filter, and the fused set is checked again. Exact identifiers cannot be displaced. Fusion is RRF; reranking is optional and time-limited. Exact-token BM25 stays the default until a frozen-set gate is met.

## Alternatives

Filter only after fusion (ineligible records change ranks); one learned score without a baseline.

## Trade-offs

Filtering before scoring costs index design effort.

## Verification

Adversarial tests per channel: withheld records change nothing the caller sees.
