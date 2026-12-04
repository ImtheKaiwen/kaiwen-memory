# ADR-0031: Per-session capture authorization, call-id binding and session purge

- Status: Proposed
- Date: 2026-12-04

## Context

A live retest showed a client's own background task, in a trusted directory, being captured, including results of external account connectors. A claim it left behind could also have attributed another conversation's call to it. No erase operation existed.

## Decision

1. Capture is fail closed per session: the owner runs `consent allow` for each conversation. Unauthorized sessions leave only identifiers. Events carrying `agent_id` are dropped.
2. Tool results are stored as metadata only, unless the tool is named exactly with `--capture-tool-content`.
3. A call is bound only if the client's call id is both in the hook payload and in the MCP request `_meta`. Unbound writes are refused. Supersedes the digest matching of ADR-0030.
4. Owner-only session purge (migration 6): payloads and checkpoint text destroyed, session closed to new records, write-ahead log truncated, `secure_delete` on. Memories are only listed.
5. Revision authorship is derived from the revision author's principal and shown beside the original source.

## Alternatives

- Capture only sessions that fired a user-prompt hook: guesses at session type; a scheduled task has a prompt.
- Authorize per workspace or by time window: the incident happened inside a trusted workspace.
- Match calls by argument digest or recency: not proof of identity.
- Erase memories during purge: breaks immutable history; needs its own decision.

## Trade-offs

One manual step per conversation; what happens before it is lost. A client that sends no call id in `_meta` cannot write through MCP. Authorization is enforced by the adapter, not by the service, and is a file of the same OS user: an agent with shell access could allow itself. Not a sandbox.

## Verification

`binding` unit tests; `m4_e2e` unauthorized-session test; `m3` purge and attribution tests; migration 6 test. Live acceptance is pending.

## Amendment (2026-12-04, M4-R3, independent review)

- Replaces decision 1: `capture` and `read` are separate permissions of one authorization (`consent allow` grants both unless `--read-only` or `--capture-only`). Every MCP tool needs a bound conversation: writes need capture, reads need read, `memory_context` needs both. An unpermitted `memory_status` reports only whether the daemon answers. Authorizations made earlier become capture-only.
- Decision 3: the call id is read from one field per client (Claude Code `claudecode/toolUseId`, Codex `callId`). Neither is a published contract, and live equality is unproven. A call id is consumed once, across processes (24-hour marker).
- Every authorization has a generation. Queued events and claims of a revoked generation are discarded. Hooks, the spool and tools hold a shared file lock while sending; revoke takes it exclusively.
- After a recognised external tool (other MCP servers, web fetch and search, configured names) the conversation is marked for good: replies and non-user transcript records are not stored and agent writes are refused. Shell commands are not recognised.
- A purged session blocks its client conversation from being allowed or captured again (CLI purge only; a direct API purge does not).
