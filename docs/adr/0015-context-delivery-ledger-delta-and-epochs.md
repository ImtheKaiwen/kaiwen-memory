# ADR-0015: Context delivery ledger, delta suppression and context epochs

> **Status:** Accepted (contract level) (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted (contract level). Accepted against a mock provider (maintainer, M0-C). The production Context Compiler is M3; real context injection is a mandatory M4 gate.

## Context

Clients inject context through different mechanisms, none documents delivery confirmation, and compaction or resume may change what the client still holds.

## Requirements

R-09, R-10, R-12 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-C report](../reports/M0-C-INTEGRATION-VALIDATION-REPORT.md).

## Alternatives considered

- Ledger of delivered (id, revision) per session with epochs (proposed).
- Always resend everything (token waste).
- Assume the client remembers (stale or missing context after compaction).

## Proposed decision

Compile deterministic packs with a ledger keyed by (workspace, session): suppress already delivered `(memory id, revision)` in the current epoch, redeliver newer revisions, and start a new epoch (clear the ledger) on compaction completed, resume (state unknown) and clear. Track `Attempted` and `HandedToClient`; never record confirmation because no client documents it. Mandatory context over budget is an error. Render memory as untrusted data in the client's documented injection shape and cap; withhold `local_only` records from external destinations unless an explicit policy allows them. Provide an MCP pull fallback.

## Advantages and disadvantages

+ Predictable, auditable, token-efficient; safe refresh when unsure.
- Delivery is not comprehension; the delimiter mitigation depends on the model; Antigravity's cap and compaction behaviour are undocumented; whether clients keep injected context across resume is unverified.

## Security implications

Everything delivered reaches the client's model provider; local-only withholding controls what Kaiwen sends, not what the client does. Delimiter neutralisation prevents tag break-outs only.

## Performance implications

Deterministic and in-memory; not measured.

## Verification criteria

tests/context_handoff.rs (14 tests): determinism, scope, privacy, delta, epochs, budget, delivery states, rendering, injection hardening, handoff.

## Reversal conditions

Reconsider when a client exposes delivery confirmation or context-state callbacks, or when real behaviour contradicts the epoch rules.
