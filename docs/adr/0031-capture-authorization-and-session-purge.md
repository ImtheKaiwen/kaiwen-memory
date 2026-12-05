# ADR-0031: Per-session capture authorization, call-id binding and session purge

- Status: Accepted (architecture; not production), as amended below and by later decisions. Accepted by the maintainer 2026-12-06 at M4 closure
- Supersedes: decision 1 of [ADR-0030](0030-session-binding-and-checkpoint-freshness.md)
- Amended by: [ADR-0033](0033-owner-redaction-of-immutable-history.md) (redaction of derived memories). Decision 1 is replaced by the M4-R3 amendment below
- **Required before any production release:** service-side enforcement of conversation authorization and an independent security review
- Date: 2026-12-04

## Context

A live retest showed a client's own background task, in a trusted directory, being captured, including results of external account connectors. A claim it left behind could also have attributed another conversation's call to it. No erase operation existed.

## Decision

1. Capture is fail closed per session: the owner runs `consent allow` for each conversation. Unauthorized sessions leave only identifiers. Events carrying `agent_id` are dropped.
2. Tool results are stored as metadata only, unless the tool is named exactly with `--capture-tool-content`.
3. A call is bound only if the client's call id is both in the hook payload and in the MCP request `_meta`. Unbound writes are refused. Supersedes the digest matching of ADR-0030.
4. Owner-only session purge (migration 6): payloads and checkpoint text destroyed, session closed to new records, write-ahead log truncated, `secure_delete` on. Session purge only lists memories; the owner removes them by redaction (ADR-0033). What the service refuses afterwards is stated in the 2026-12-06 amendment.
5. Revision authorship is derived from the revision author's principal and shown beside the original source.

## Alternatives

- Capture only sessions that fired a user-prompt hook: guesses at session type; a scheduled task has a prompt.
- Authorize per workspace or by time window: the incident happened inside a trusted workspace.
- Match calls by argument digest or recency: not proof of identity.
- Erase memories during purge: breaks immutable history; needs its own decision.

## Trade-offs

One manual step per conversation; what happens before it is lost. A client that sends no call id in `_meta` cannot write through MCP. Authorization is enforced by the adapter, not by the service, and is a file of the same OS user: an agent with shell access could allow itself. Not a sandbox.

## Verification

`binding` unit tests; `m4_e2e` unauthorized-session test; `m3` purge and attribution tests; migration 6 test. Live results on Windows, including what was not met, are in the [final assessment](../reports/M4-FINAL-ASSESSMENT.md).

## Amendment (2026-12-04, M4-R3, independent review)

- Replaces decision 1: `capture` and `read` are separate permissions of one authorization (`consent allow` grants both unless `--read-only` or `--capture-only`). Every MCP tool needs a bound conversation: writes need capture, reads need read, `memory_context` needs both. An unpermitted `memory_status` reports only whether the daemon answers. Authorizations made earlier become capture-only.
- Decision 3: the call id is read from one field per client (Claude Code `claudecode/toolUseId`, Codex `callId`). Neither is a published contract, and live equality is unproven. A call id is consumed once, across processes (24-hour marker).
- Every authorization has a generation. Queued events and claims of a revoked generation are discarded. Hooks, the spool and tools hold a shared file lock while sending; revoke takes it exclusively.
- After a recognised external tool (other MCP servers, web fetch and search, configured names) the conversation is marked for good: replies and non-user transcript records are not stored and agent writes are refused. Shell commands are not recognised.
- A purged session blocks its client conversation from being captured again through the adapter (see the 2026-12-06 amendment for the exact guarantee); only the CLI also clears the adapter's consent entry at once.

## Amendment (2026-12-04, M4-R4): linearization and the external mark

- An operation that gives memory to a client or writes for it is ordered at the moment it holds the conversation's shared lock and re-reads the authorization. A revoke takes the lock exclusively: ordered before, the operation is refused; ordered after, the revoke waits until the hook has written its output or the MCP response is written. Output already handed to a client cannot be recalled. A client that stops reading a hook's or server's output can delay a revoke.
- The external mark is set before and after a recognised external tool, then in-flight operations are drained. MCP writes check it again, so an earlier claim does not bypass it. If it cannot be written, the authorization is withdrawn and, before the tool runs, the call is denied (whether Codex honours the denial is unverified).
- Not covered: both hooks missed or killed before running, a client without synchronous hooks, shell output, pasted text, and a failed mark for a conversation that is allowed only later. No sensitive-content detection is promised.

## Amendment (2026-12-06, pre-merge review): sessions of captured events

An automated review of PR #1 found, and tests reproduced, that when a session could not be created (for example a session quota) the adapter sent the captured event **without a session**, directly or from the spool. A session or conversation purge could not find such an event.

- The adapter now sends no captured event without its session. While the daemon cannot be reached, or the refusal clears by waiting, the event waits in the spool; after any other refusal, including `QUOTA_EXCEEDED` for the session, its text is destroyed and the hook reports it as not stored.
- A refused entry kept for inspection carries the session it was sent under.
- **Exact service guarantee:** the service refuses events that name a purged session, and refuses a new session for a purged conversation. It does **not** require events to have a session, and cannot relate a sessionless event to a conversation. The purge guarantee for captured conversations therefore rests on the adapter. Any holder of an agent token can still submit sessionless events. Service-side enforcement stays a requirement before production.
- Events stored without a session before this change are not migrated or found automatically.
