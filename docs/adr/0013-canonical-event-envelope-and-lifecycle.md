# ADR-0013: Canonical event envelope and lifecycle

> **Status:** Accepted (contract level) (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted (contract level). Accepted at contract and fixture level (maintainer, M0-C). Runtime verification against real clients is a mandatory M4 acceptance gate.

## Context

Three clients expose different hook sets and payload shapes. Business logic must not be duplicated per client (DEVELOPMENT.md: one source of truth).

## Requirements

R-05, R-11, R-13 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-C report](../reports/M0-C-INTEGRATION-VALIDATION-REPORT.md).

## Alternatives considered

- One versioned canonical envelope plus thin adapters (proposed).
- Per-client event models with per-client logic.
- Passing native payloads straight into the engine.

## Proposed decision

Adopt `kaiwen.event/0.1` with nine canonical lifecycle events (SESSION_STARTED, SESSION_RESUMED, USER_MESSAGE_CAPTURED, ASSISTANT_MESSAGE_CAPTURED, TOOL_RESULT_CAPTURED, CHECKPOINT_REQUESTED, CONTEXT_COMPACTION_STARTED, CONTEXT_COMPACTION_COMPLETED, SESSION_ENDED). Adapters only map documented native fields; unsupported events are never fabricated and have documented fallbacks; checkpoints are policy-derived and flagged `derived`. Identity (principal, workspace, project) comes from the authenticated transport, never from client paths. Captured data defaults to `local_only`. Strict parsing: unknown protocol/event types rejected.

## Advantages and disadvantages

+ One mapping path for Claude Code and Codex, a second small one for Antigravity; testable with fixtures; fallbacks explicit.
- The envelope is unproven against live clients (fixtures are built from documentation); hook payloads have no timestamps or event ids, so ids rely on native turn/tool ids or payload digests (`dedupe_weak` can merge identical repeated prompts).

## Security implications

Client paths and names are hints only; secrets are redacted before an event exists; payload size is capped.

## Performance implications

Mapping is O(payload); no measurements were taken.

## Verification criteria

tests/events_adapters.rs (14 tests): required fields, strict validation, lifecycle table completeness, per-client mapping, secret redaction, hints vs identity. Still needed: runtime conformance per client.

## Reversal conditions

Reconsider if a client's real payloads cannot be mapped without client-specific logic, or the protocol needs a breaking change (bump the version).
