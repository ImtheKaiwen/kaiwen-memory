# ADR-0030: Conversation binding, memory origin and checkpoint freshness

- Status: Proposed
- Date: 2026-12-03
- Builds on: [ADR-0028](0028-agent-integration-architecture.md), [ADR-0029](0029-consolidation-checkpoints-transcripts.md)

## Context

The [live run](../reports/M4-LIVE-VALIDATION-REPORT.md) showed that MCP calls used a session of their own, agent memories had no origin, agent checkpoints looked user-requested, a lookup produced a checkpoint, and a summary naming a replaced decision was injected at session start without a receipt. MCP does not tell a server which conversation is calling.

## Decision

1. **Binding.** The client's `PreToolUse` hook, matched to Kaiwen tools only and printing nothing, writes a short-lived claim (conversation session, tool, argument digest, call id if given). The MCP server consumes a claim only if the matching claims name exactly one session. Otherwise the call is **unbound**: it uses a `<client>/unbound` session and says so. No latest-session fallback.
2. **Origin.** A bound write carries `origin_session_id`; the service, not the agent, records evidence `event:<latest user message of that session>` (or `session:<id>`), state asserted. It is relatedness, not proof; verification is unchanged. Agents cannot write such references.
3. **Checkpoints.** Agent checkpoints have trigger `agent`. The service keeps structured references (given or named in text). An agent save with no remaining work, blocker, decision or next action, and no commit since its last checkpoint, is refused (`CHECKPOINT_NOT_WARRANTED`).
4. **Freshness.** `current`, `stale` or `needs_review`, computed from the dependency engine at every handoff. For the last two the free text is withheld and only current permitted records are rendered. Stored checkpoints are not rewritten.
5. **Receipts.** A handoff into a session leaves an identifier-and-hash receipt (profile `handoff`).

## Alternatives

- One MCP server per conversation with the id in its environment: client configuration cannot express it.
- A session id as a tool argument: the model could name any session of the principal.
- "Latest active session": wrong with two open conversations.
- Rewriting or summarising stale checkpoints: loses history or needs a model.

## Trade-offs and limits

- One more hook; Codex asks the user to trust it again.
- Claims are files of the same OS user. A claim left by a call that never ran can be taken by an identical call from a conversation without the hook for up to ten minutes.
- Whether Codex runs `PreToolUse` for MCP tools is **unverified**; if not, its calls are unbound.
- Withholding is coarse: one changed reference hides a whole summary. A summary with no references is withheld after any later commit.
- Legacy checkpoints are checked against ids found in their text only.

## Verification

Offline: unit tests of the claim store, `m3` service tests, and an end-to-end test with interleaved conversations. Live: the targeted retest in the [remediation report](../reports/M4-REMEDIATION-REPORT.md).
