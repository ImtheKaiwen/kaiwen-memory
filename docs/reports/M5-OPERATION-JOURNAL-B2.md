# M5 Part B, slice 2: durable adapter operation journal

> **Status:** implemented on a branch, experimental. Part B is **not closed** (see "Not done").

## What changed

`crates/memory-agent/src/journal.rs` records, durably and before the first send, every write that names an `operation_id` (remember, update, link, batch). It is written to a temporary file, flushed, renamed and (on Unix) the directory flushed, under an exclusive file lock.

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

Retention: default 30 days (provisional, configurable through `Server::with_retention_days`, capped at 3650). Expiry keeps the identity (key and generation) and drops session, principal and digest, so an old id never becomes a new write and journal cleanup alone cannot invalidate an identity. Capacity is 5,000 entries; when full a new identity is refused, never an old one forgotten. Daemon operation records are untouched.

Inspection: `consent operations claude-code|codex` (read only; states and identities, no digests or principals). `journal::pending` returns minimum metadata for one workspace + principal + conversation + consent generation only; no MCP tool exposes it (not shown to be necessary).

## Verification (synthetic adapter, fake local daemon, no model)

`cargo test -p memory-agent --test retry_identity`: 20 tests (10 earlier + 10 new): journal contents without content, finished operation not pending, conflict (and reordered keys accepted), earlier authorization, other conversation, corrupt journal (nothing sent, file untouched, plain writes unaffected), expiry tombstone across conversations, eight concurrent begins (one fresh), pending view scope (four scope dimensions), owner inspection. Mutation: disabling the generation check fails the earlier-authorization test.

## Not done (Part B stays open)

- an end-to-end test against the REAL local daemon (this slice uses the fake daemon of the retry tests);
- batch retry and interruption recovery against the real daemon;
- daemon-side consent-generation scope for the key (only the adapter checks it);
- the canonical checkpoint idempotency slice;
- an `operations` recovery verb beyond read-only inspection;
- a tombstone for ids older than the journal capacity, and journal size/privacy review by a maintainer.
