# ADR-0004: Model-independent, local-first core

> **Status:** Proposed · **Date:** 2026-12-02 · **Milestone:** M0-A · Maintainer review pending. Implementation in a spike does not make this Accepted.

## Status

Proposed

## Context

The product must work offline with no LLM, paid API, cloud service or telemetry. Agents may separately use cloud models.

## Requirements

R-01, R-18 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- Model-free deterministic core; optional model-based extraction as an external capability (proposed).
- Core with built-in LLM calls for summarisation/extraction.
- Hosted memory service.

## Proposed decision

The core, storage and CI contain no network client, no model dependency and no telemetry. Optional embeddings/extractors are later, separate, opt-in capabilities behind explicit interfaces. All fixtures and CI data are synthetic.

## Advantages and disadvantages

+ Privacy by construction, reproducible tests, zero marginal cost.
- Extraction quality is limited to deterministic rules and agent-supplied claims.

## Security implications

No outbound network from the core; the dependency set is minimal (spike: rusqlite, sha2, serde_json, tempfile for tests), all MIT or Apache-2.0 (SQLite itself is public domain).

## Performance implications

No effect on latency; avoids network variance.

## Verification criteria

CI runs offline-capable tests with no secrets; `cargo tree` for the spike shows no HTTP/TLS crates.

## Reversal conditions

Reconsider only if a model-dependent capability becomes a requirement; it would still be optional and isolated.
