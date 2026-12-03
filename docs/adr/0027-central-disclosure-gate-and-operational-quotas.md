# ADR-0027: Central disclosure gate and operational quotas

- Status: Accepted (M3 closure, required by the maintainer's conditional acceptance of M3, 2026-12-03)
- Date: 2026-12-03
- Amends: ADR-0025

## Context

The M3 sharing firewall governed context packaging only: an agent with a read grant could read `local_only` records through direct APIs.

## Decision

One gate in the application service (`service_disclosure.rs`) is consulted by every operation that returns or acts on stored records. A user principal is local administration. An agent principal sees what its owner-set destination binding permits; unbound or unknown destinations fail closed (`SHARING_POLICY_UNKNOWN`). Callers cannot state a destination that widens access.

- A withheld record answers like a missing one. Lists, search and pagination filter before counting.
- A commit is disclosed only if every record it touches or mentions is. Messages, relation endpoints, validity paths, impact reports and refusal item lists are filtered with it.
- Idempotent replays are re-checked against the current policy.
- Storage status, backup and event processing require a user principal.

Quotas (`config.json`, section `quotas`) bound active sessions per principal and sessions, checkpoints and receipts per workspace, checked inside the writer transaction. Excess work is refused (`QUOTA_EXCEEDED`, HTTP 429). Nothing acknowledged is deleted to make room.

## Alternatives

- Filter in each adapter: every new adapter could reopen the bypass.
- Deny agents all direct reads: removes legitimate local use.
- Prune old receipts automatically: silently destroys audit data.

## Consequences and limits

- **Breaking:** an agent principal needs an owner-set binding before it can read anything.
- Commit sequence numbers and the head sequence reveal that other activity exists.
- Workspace and project names are visible to any granted principal.
- Evidence references and notes of a visible record are part of it.
- A process of the same OS user can read the owner token; this is not a sandbox.
- Quotas are not rate limits. A full receipt or checkpoint quota stays full until the owner raises it; there is no pruning command.

## Verification

`crates/memory-daemon/tests/disclosure_http.rs` (every read and mutating route, real HTTP), `m3_http.rs`, and the quota test in `crates/memory-storage/tests/m3.rs`.
