# ADR-0052 part B: consent authority, operation identity and recovery (WP-05A)

> **Status:** technically accepted by the maintainer for internal experimental development (2026-12-13, PR #66); **not production accepted** (see the production-readiness blocker) · **Date:** 2026-12-13 · Design: [ADR-0052](../adr/0052-atomic-write-and-retry-contract.md), section B and its implementation status. Builds on [slice 1](M5-MCP-OPERATION-IDENTITY-B.md) and [slice 2](M5-OPERATION-JOURNAL-B2.md); where they differ, this report holds. Experimental; not a production acceptance.

## Who decides

The **vault** is the authority on consent. `consent allow` and `consent revoke` are commands of the owner (a human who administers the workspace, checked again by the writer). The vault issues the generation; at most one per client conversation is current, a revoked one never comes back (triggers), and history is permanent (`consent_grants`, migration 19). The adapter's files are a copy that can only withhold.

Every write of the MCP contract (`memory_remember`, `memory_update`, `memory_link`, `memory_batch`, `memory_checkpoint` save) carries a **claim** in the `Kaiwen-Operation` header: operation, tool, client, conversation, session, generation. In the transaction of the write, the writer requires that

- the principal is enabled and holds the read and write grant;
- the claimed generation is the **current** one of exactly this principal, client and conversation, with the capture permission;
- the session is this principal's session of that conversation, and neither is purged.

Otherwise `CONSENT_NOT_CURRENT`: nothing is written, and nothing is said about the operation.

**Order of events.** Grant, revocation, commit and replay all go through the one writer, so the order of commits is the order of events. A command that carries an operation is alone in its SQLite transaction (the WP-03 rule for receipts): no withdrawal can become durable together with the write or the stored result it authorizes. (The later commit of an accepted batch is checked in its own transaction, which may hold other commands; it discloses nothing.) `consent revoke` tells the vault first, then removes the local copy, then waits for calls in flight; when it returns nothing of the old authorization is on its way. If the vault cannot be reached the local copy goes anyway, the command fails, and repeating it finishes the revocation.

A batch is accepted durably and committed a little later: its consent is checked at **both** moments. Accepted under a consent that has ended by then, it is quarantined, not committed.

## Identity of an operation

Three identities stay apart: the JSON-RPC request id, the native tool-call id (one-time authorization binding, used once), and the logical operation.

Five things are kept apart:

| | What it is |
| --- | --- |
| caller-supplied `operation_id` | the caller's name for one intended write; never stored, never sent to the vault |
| tool namespace | the adapter derives the identity from tool **and** `operation_id`: the same `operation_id` under two tools is two operations (tested) |
| logical identity | that digest (32 hex); the vault treats it as opaque and holds it to its tool |
| scope | unique per workspace and principal |
| bindings | conversation, session and consent generation are recorded with it and must match; they are not part of the key, so none of them can turn a used identity into a new write |
- The caller may choose the `operation_id`. Otherwise the adapter generates one (`auto-...`). Either way it is in the journal, flushed, **before** the request is sent. Identical payloads without a common id are separate writes; nothing is inferred.
- A completed operation is recorded in `logical_operations` in the transaction of its result (commit, checkpoint or accepted event), for good.

| A repeat with | Answer |
| --- | --- |
| the same request, under the same current authorization | the stored result; nothing is written |
| another canonical payload, an invalid one included | `OPERATION_ID_CONFLICT`, also when the service refuses before the writer is reached (for example a record hidden since) |
| the same identity under another tool (only a forged claim can do this; the adapter's identity includes the tool) | `OPERATION_ID_CONFLICT` |
| the same id in another conversation or session | `OPERATION_ID_OTHER_CONVERSATION` |
| the same id after consent was granted again | `OPERATION_ID_EARLIER_AUTHORIZATION` |
| the same canonical request, whose result the caller may not read any more | `OPERATION_ALREADY_COMMITTED`: that it was recorded, and nothing else |
| any request, once the stored digest was redacted | `OPERATION_ALREADY_COMMITTED`: nothing can be compared, and the digest is not rebuilt |

These answers go only to the caller whose consent and access are current and whose claim matches the recorded conversation, session and generation. Anyone else gets an ordinary refusal that says nothing about the operation.

The last answer is a deliberate addition to ADR-0052 A.6, which answers `NotFound`. It goes only to the caller that completed the operation, under the same current consent, and names no record, revision or reason. It exists so that a durable write is not mistaken for a failed one and repeated under a new id.

Other HTTP callers are unchanged: `Idempotency-Key` works as before, except that keys starting with `mcpop-` are reserved, so a stored operation result cannot be fetched around the consent check.

## Checkpoints

`memory_checkpoint` save takes an `operation_id`. The operation decides whether this save already happened; the mapping is written with the checkpoint. A repeat returns the same checkpoint even after newer ones were saved, which content comparison alone did not. Content-based deduplication of independent saves is unchanged: two operations with the same content may name one checkpoint.

## Recovery by the owner

An MCP error of unknown outcome carries `outcome: "unknown"` and the `operation_id` to repeat with. If that answer is lost too, the owner uses the CLI:

```powershell
kaiwen-memory consent operations claude-code --pending
```

```powershell
kaiwen-memory consent operations claude-code 3f9c1a2b7d40 --workspace ws_example
```

```powershell
Get-Content request.json -Raw | kaiwen-memory consent recover claude-code 3f9c1a2b7d40 --stdin
```

The first lists what is in doubt; the second asks the vault whether it committed and whether its authorization is still current; the third repeats it. The journal has no payload, so the original tool arguments must be supplied, as a file (`--file`) or on standard input, never as arguments (shells keep a history). They are compared with the recorded digest before anything is sent. The write is the agent's, with its credential and permissions, and passes the checks of a first attempt: consent here and in the vault, session, workspace, principal, tool, and the external-source mark. No MCP recovery tool was added.

## Journal: retention and capacity

Format `/2` (a `/1` file is read and upgraded; an older build refuses the new one). An entry holds the logical id, tool, workspace, principal, conversation, session, generation, payload digest, state and times. Never content, arguments, results, credentials or the `operation_id`.

- **Recovery metadata** expires 30 days (provisional, configurable) after the entry last changed, **whatever its state, an operation of unknown outcome included**. After that it can no longer be listed or recovered from the journal; its identity stays refused (a tombstone, or for a generated id the reserved prefix), and the vault still knows whether it committed. If the 5,000 entries are used up, finished ones are retired early, oldest first; an operation of unknown outcome never is.
- **Protection of the identity** does not expire. A caller-chosen id leaves a tombstone. A generated id needs none: an id with the reserved prefix is refused (`OPERATION_ID_UNKNOWN`) unless the journal still holds it, so ordinary use does not consume tombstones.
- A call that never left the process is not in doubt (`not_sent`), and one that fails its own validation is not recorded.
- 50,000 tombstones. When there is no safe room, new identities are refused (`OPERATION_JOURNAL_UNAVAILABLE`) and nothing is forgotten.
- **Redaction cleaning has two supported entry points only:** `redact` and `session purge` of the CLI. A redaction through the HTTP API by any other client does not clean the adapters' journals; their digests then stay until the retention ends.
- **Changed:** an unreadable or vanished journal now stops **every** MCP write, not only those that name an id, because every write must be recorded first. Reads go on. Nothing is repaired automatically.

## Migration and compatibility

Migration 19 (schema 18 → 19) adds two tables and changes none. No in-place downgrade; a binary that knows 18 refuses the vault (test). **After the upgrade the owner must run `consent allow` again** for each conversation that should write: authorizations that only exist in the adapter's files are not imported, because the vault cannot know who wrote them. Hooks and reads of those conversations go on. A restored vault starts without any consent, like it starts without credentials. New routes (user administrator only): `POST /consents`, `POST /consents/revoke`, `GET /consents`, `GET /operations/{id}` under the workspace.

## Evidence

Synthetic data, no model, no live agent.

| Where | What |
| --- | --- |
| `wp05_operations.rs` (real SQLite) | registry authority; false claims of every kind; one result per operation; identity reuse; atomicity under faults; eight concurrent attempts; withdrawals ordered before the operation inside the writer (15 combinations), and after it; batches at both moments; hidden, redacted, purged and owed results; restore |
| `retry_identity.rs` (real adapter, fake daemon) | recorded before dispatch (the file is read when the request arrives); generated ids; conflicts; corrupt, vanished, newer and full journal; compaction; format 1; recovery refusals (read, external source, other payload); calls never sent; oversized answers; scrubbing |
| `m4_e2e.rs` (real binary and daemon) | restart, lost answers, batch and checkpoint repeats, daemon down; **the adapter process killed** after its record is on disk, once before the daemon has the request and once after it committed, then recovered exactly once, also across a daemon restart; a forged local authorization; the agent token against the registry; a revoked local file put back |
| `migration.rs` | 18 → 19, row counts of every other table unchanged |

The killed process is ordinary process termination, synchronised by a gate in front of the daemon, not by waiting. It is **not** a power-loss test.

## Independent review (read-only, one pass, at `6275a42`)

No blocking or high finding; consent authority, ordering, identity, atomicity and the reserved key prefix were found sound. Every finding of medium severity was corrected, with tests:

- A recovery could be turned into a read (`action=latest` on a checkpoint) and reported success. It is refused.
- An operation refused at its first attempt and sent again kept the state `refused` and could be retired as finished. It is in doubt again until answered.
- An accepted batch was reported as committed. The owner is now shown what became of it (`committed`, `accepted`, `quarantined`, ...), and the refusal says "recorded".
- A call that failed its own validation, or never reached the daemon, stayed in doubt and used capacity. A write is now recorded only when its request is complete and nothing else can fail before it is sent; one that never left the process is settled (`outcome: not_sent`), so the same id may be tried again.
- Redaction left payload digests in the adapter's journal. A redaction or purge through the CLI now removes them for finished operations, and for operations in doubt whose digest the vault removed.
- A committed write whose answer is too large for the MCP result was answered as a plain error. It now says `RESULT_TOO_LARGE` with `outcome: committed` (a batch: `accepted`) and its id.
- One id used in two workspaces could not be recovered. `--workspace` names it.

Not changed (low):

- After a direct HTTP request with a different payload under a completed id, the answer can be `OPERATION_ALREADY_COMMITTED` instead of a conflict. The adapter refuses this before sending, and nothing extra is disclosed.
- The commit of an accepted batch may share a transaction with a later revocation. The order of commits stays serial, and it discloses nothing.

The review also named weak tests. Four were strengthened: isolation is now asserted in the other order too, restore checks digest scrubbing, recovery covers the external-source mark and a read, and the refused-then-unknown sequence is tested. Still weak: an unknown session is refused by the service before the writer is reached. The writer's own session check is tested with a session of another conversation. Journal cleaning after a CLI redaction is unit-tested, not end to end.

## Final corrections (2026-12-13)

- **F01.** A repeat whose result the service refused before the writer was reached (the record hidden since) was answered `OPERATION_ALREADY_COMMITTED` whatever its payload. The operation methods now compute the canonical digest exactly as the writer does and compare it with the stored one in one snapshot with the consent check: same → recorded, different → conflict, redacted → recorded. The digest is computed from the request alone, without validation or reading state, so a repeat stays recognisable after its project, grant or session changed, and an invalid request is a different request (a conflict). Tests over SQLite and over HTTP against the real daemon.
- **F02.** The report claimed a conflict for "another tool"; the adapter's identity includes the tool, so the same `operation_id` under another tool is a different operation. The text now says so; tested in the adapter, and the vault's refusal of a forged claim naming another tool is tested.
- **Final review** (one bounded read-only pass over everything after the first review): no blocking or high finding. Corrected: two medium findings, a repeat of a create or batch losing its answer when current state no longer validated it (the digest is now computed from the request alone), and the journals being cleaned before a purged conversation was blocked; and four low findings (a batch's oversized answer said `committed`, a batch whose session could not be found was recorded, a retried refused write that fails again was reported as unknown, cleaning held the journal lock during HTTP requests).
- **Journal `/1`:** completed, expired and pending identities stay protected after the upgrade: a pending one repeats under its authorization, and none can be repeated under a later one (tested).

## Production-readiness blocker: consent is not a universal agent-write boundary

The vault-side consent check covers the MCP operation contract only:

- An agent's HTTP credential can write outside that contract (`POST /memories`, `/relations`, `/events`, `/checkpoints` without an operation claim).
- Hook capture is authorized by the adapter's local files alone.

So the registry is **not** an agent-write authorization boundary, and nothing here is production-grade consent enforcement. **This blocks production readiness.**

Smallest correction proposed (not implemented):

1. The vault refuses every content write by an **agent** principal that carries no claim of a current consent generation. Users are not affected.
2. The hooks' events are covered by sending the claim the spool already stores (consent code and generation) with the session. The vault checks it at acceptance and again at commit, exactly as for a batch.

Dependencies:

- an agent write path for anything that is not a conversation (an SDK or scheduled agent would need a consent of its own, or a principal kind outside this rule);
- a migration window in which older adapters fail closed;
- the adapter's processes keep running as the owner's operating-system user, so a local process can still read the credential. That is the existing "security boundary improvements" item of the roadmap, and needs a separate decision.

## Limits

1. **Production blocker (above):** consent is enforced for requests of the MCP operation contract only.
2. On Windows the journal's rename is not flushed to the directory: after a power loss the newest entry can be missing. A completed operation is then still recognised by the vault; one that never arrived is simply not listed.
3. A damaged journal has no repair command: the owner restores the file. Smallest next step: rebuild it from the vault's completed identities, with everything else treated as used. The same source could replace tombstones if 50,000 are ever not enough.
4. Adapter and vault are separate files: a vault restored from an older backup has forgotten later operations. The adapter's journal, if kept, still refuses them. Lineage between copies is ADR-0053, not implemented.
5. `memory_context` records a receipt and is not a logical operation.
6. Each MCP write costs two journal rewrites and its own SQLite transaction. Not measured.
7. Not tested with a live agent client.

## Verification

Full workspace on the final version: **909 passed, 0 failed, 15 ignored** (`cargo test --workspace --locked`); `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo doc -D warnings` and the OpenAPI contract check are clean. The review corrections were not reviewed again.
