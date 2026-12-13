# M5 Part B, slice 2: durable adapter operation journal

> Historical. Continued and partly replaced by [WP-05A](M5-OPERATION-IDENTITY-WP05A.md).

> **Status:** implemented on a branch, experimental. Part B is **not closed** (see "Not done").

## What changed

`crates/memory-agent/src/journal.rs` records, durably and before the first send, every write that names an `operation_id` (remember, update, link, batch, context, checkpoint save). It is written to a temporary file, flushed, renamed and (on Unix) the directory flushed, under an exclusive file lock.

An entry holds: operation key, a family digest (tool + id), tool, workspace, principal, conversation (session), consent generation, a digest of the canonical payload (key order does not matter), state, timestamps. It never holds the operation id, content, results, transcripts, credentials or tokens. A payload digest is not an anonymisation guarantee: a guessable payload can be confirmed against it.

Decisions made before anything is sent (stable error codes):

| Situation | Result |
|---|---|
| first use | recorded `pending`, sent |
| same id, same request, same authorization | sent again under the same key (the daemon replays or completes) |
| same id, different request | `OPERATION_ID_CONFLICT` |
| same id after revoke and a new allow (new consent generation) | `OPERATION_ID_EARLIER_AUTHORIZATION` |
| same id and tool in another conversation | `OPERATION_ID_OTHER_CONVERSATION` |
| record older than retention | tombstone; `OPERATION_ID_EXPIRED` forever, in every conversation |
| journal unreadable or full | `OPERATION_JOURNAL_UNAVAILABLE`; nothing is sent, nothing is repaired automatically |

A write without `operation_id` does not use the journal. After a send, 2xx marks `done`, a 4xx marks `refused`; anything else (timeout, 5xx, transport) stays `pending` (unknown outcome). The journal never recovers a payload: the authorized caller must resubmit.

Retention: default 30 days (provisional, configurable through `Server::with_retention_days`, capped at 3650). Expiry keeps the identity (key and generation) and drops session, principal and digest, so an old id never becomes a new write and journal cleanup alone cannot invalidate an identity. Minimum retention is 1 day. Capacity: 5,000 live entries and 20,000 tombstones; when either is full a new identity is refused (status 503), never an old one forgotten. **Residual:** there is no prune command, so a journal that fills up locks `operation_id` writes until the maintainer decides how tombstones may be compacted; deleting the file is refused too, because a marker (`operations.initialized`) turns a vanished journal into `OPERATION_JOURNAL_UNAVAILABLE` rather than an empty one. Daemon operation records are untouched.

Inspection: `consent operations claude-code|codex` (read only; states and identities, no digests or principals). `journal::pending` returns minimum metadata for one workspace + principal + conversation + consent generation only; no MCP tool exposes it (not shown to be necessary).

## Verification (synthetic adapter, fake local daemon, no model)

`cargo test -p memory-agent --test retry_identity`: 20 tests (10 earlier + 10 new): journal contents without content, finished operation not pending, conflict (and reordered keys accepted), earlier authorization, other conversation, corrupt journal (nothing sent, file untouched, plain writes unaffected), expiry tombstone across conversations, eight concurrent begins (one fresh), pending view scope (four scope dimensions), owner inspection. Mutation: disabling the generation check fails the earlier-authorization test.

## Review (read-only, Opus) and what was fixed

Fixed: floor of one day retention; a vanished journal fails closed; tombstones counted apart from live entries; `done` is never downgraded; 408/409/425/429 are not recorded as refused; unavailable journal answers 503. Tests now use an injected clock. Documented residuals: on Windows the rename is not written through, so a power loss right after a write can lose the newest entry (the daemon still catches same-conversation reuse); a forward clock jump turns live entries into tombstones permanently (the safe direction); the journal files hold raw session and principal ids (local owner only, default file permissions); temporary files from a crash are not cleaned; no lock timeout; every `begin` rewrites the file.

## Not done (Part B stays open)

- (covered since 2026-12-10, see the next section: lost response, batch retry, daemon down at the first attempt) a killed adapter process in mid-send; (the real-daemon test below covers the repeated request, restart, conflict, identical content under different ids, other conversation, re-authorization, damaged and vanished journal, with the real MCP server and the real binary; it needs no model);
- daemon-side consent-generation scope for the key (only the adapter checks it);
- the canonical checkpoint idempotency slice;
- an `operations` recovery verb beyond read-only inspection;
- a tombstone for ids older than the journal capacity, and journal size/privacy review by a maintainer.

## End-to-end (real daemon, 2026-12-10)

`crates/memory-cli/tests/m4_e2e.rs::operation_ids_hold_end_to_end_against_the_real_daemon`: the real `kaiwen-memory` binary, a real local daemon, a synthetic vault, the real MCP server driven by the official Rust client and hand-written hook payloads (no live client, no model). It shows: an identical retry stores one memory; a daemon restart between attempts does not make the retry a new write; the same id with another payload is refused before sending; identical content under two ids is two writes; another conversation and a new authorization cannot reuse the id; `consent operations` shows no content or ids; a damaged journal stops operation-id writes only (it is not repaired) and a vanished one fails closed, and restoring the file restores the identities.

## Unknown outcome, batch retry and interrupted dispatch (real daemon, 2026-12-10)

`a_lost_response_a_retried_batch_and_a_down_daemon_never_double_write` puts a forwarding proxy (test only, loopback) between the real MCP server and the real daemon. It lets the daemon handle a request and then closes the connection without answering:

1. `memory_remember` with an `operation_id`: the caller gets an error, the daemon DID store the memory, the journal lists one pending operation; the same request again is answered and **not** stored again; the operation is no longer pending.
2. `memory_batch` (two candidates) with a lost answer, retried: one captured event; the same id with a different batch is refused before sending (`OPERATION_ID_CONFLICT`).
3. The daemon is stopped at the first attempt: the call fails, nothing reached the daemon, the operation is pending; after the daemon starts the retry stores it once.

Not covered: the adapter process killed in the middle of a send (the journal entry is written before the send, so the retry finds it pending; not simulated end to end), daemon-side consent-generation scope (needs a stored generation on the daemon's idempotency record: a schema change and a design decision, to be proposed as an ADR amendment), checkpoint idempotency, an authorized recovery verb.

### Checkpoint save (2026-12-11)

`memory_checkpoint` takes no `operation_id`. The daemon identifies a checkpoint by its content, so repeating a save whose answer was lost returns the same checkpoint (`created: false`); the lost-response test above has a fourth step for this against the real daemon. A checkpoint is therefore not journaled by the adapter, and the journal never lists one as pending. If a later change makes two saves with the same content distinct (for example a timestamp in the body), this assumption and the test must be revisited.
