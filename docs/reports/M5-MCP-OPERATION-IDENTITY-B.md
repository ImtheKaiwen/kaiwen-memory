# ADR-0052 part B: MCP logical operation identity (slice 1)

> Historical. Continued and partly replaced by [WP-05A](M5-OPERATION-IDENTITY-WP05A.md).

> **Status:** implemented as a first vertical slice, 2026-12-10; independent review pending. Requirements: ADR-0052 B.

## What exists now

Write tools of the MCP adapter (`memory_remember`, `memory_update`, `memory_link`, `memory_batch`; not checkpoints) accept an optional **`operation_id`** (1–64 characters of `A-Za-z0-9._:-`), chosen by the caller before the first attempt.

- The idempotency key sent to the daemon is `mcpop-` + the first 32 hex characters of `sha256("kaiwen-mcp-operation/2
{tool}
{session}
{operation_id}")` (`mcp::operation_key`): scoped by tool and by the **authorized conversation** (its session). It does **not** depend on the JSON-RPC request id, the native tool-call id (`claudecode/toolUseId`), the process or the time. The same id in another conversation is another write (ADR B3).
- A retry after a lost response, a timeout or a restart that repeats the same `operation_id` and arguments reaches the daemon under the same key, so the existing daemon behaviour applies: same payload → the stored result (`replayed`), different payload → `IDEMPOTENCY_MISMATCH` (422). The daemon already scopes keys by workspace and authenticated principal (`idempotency_keys_make_retries_safe_over_http`).
- `memory_batch`: the event's `idempotency_key` is the same key, so the daemon deduplicates the event.
- **Without `operation_id` nothing changes**: a fresh key per call, no implicit retry and no deduplication ("two identical calls are two writes").
- Validation happens before anything is sent. `operation_id` on a read tool is an unknown argument. **`memory_checkpoint` does not take one** (review finding: the daemon's `POST /checkpoints` has no idempotency-key handling, only a best-effort digest check, so a promise there would be false).
- A key conflict (`IDEMPOTENCY_MISMATCH`) names `operation_id` in its message so the model knows to choose a new one.
- The identifier is a header-level identity: it is not put in the request body, so it is not stored with the record and the journal-free design leaks no content.

## Authorization is never bypassed (tests)

Every attempt, including a retry, goes through the unchanged path: native call id bound and consumed once, consent guard, `permits`, external-source taint. Tested: redelivery of a consumed call id is `CAPTURE_NOT_AUTHORIZED` and never reaches the daemon; after the conversation is revoked a retry with a fresh call id and the same `operation_id` is refused and nothing is sent.

## Independent review

Read-only Opus review (2026-12-10) found: checkpoint save has no daemon idempotency (removed from scope), create/update digests ignore the origin session (session added to the key), no hint on conflicts, and overclaims in this report (corrected). `memory_batch` relies on the event's own `idempotency_key` (the header is ignored on `/events`). Tests use the synthetic adapter harness with a fake daemon; daemon replay/mismatch is covered by `idempotency_keys_make_retries_safe_over_http`; no end-to-end MCP-over-real-daemon test exists yet.

## Tests

`crates/memory-agent/tests/retry_identity.rs`: 4 characterizations of the no-identity behaviour (kept) and 6 new (same key across call ids/processes; different id or tool is a different write; invalid ids refused before sending; writes only; batch event identity; authorization/revocation). Mutation check: ignoring the identity fails 2 of them.

## Not done, and why — maintainer decisions

1. **Adapter-generated identity recorded durably before dispatch (journal)** when the caller names none. The ADR's recovery path ("list pending operations from the journal and re-send under the recorded identity") needs a new tool surface or CLI command, a retention and size bound, file layout under `Layout`, and a privacy decision on what the journal may contain (only identifier, tool, payload hash). A journal cannot infer intent, so by itself it removes no duplicate. **Decision needed:** is the journal in scope, and which recovery surface (model-visible tool, CLI, none)?
2. **Reliance on the model.** Safe retry works only if the model chooses an id before the first attempt and repeats it; the tool descriptions say so, nothing enforces it. A client that retries on its own without an id still produces a second write.
3. **Session scope (changed after review).** The daemon's create/update digests do not include the origin session, so without the session in the key a retry from another conversation would be *replayed*, not refused; the session is therefore part of the key. Consequence: if a conversation is resumed under a **different session id**, a retry is a new write, not a replay (a duplicate is possible there). Whether resumed conversations keep their session is not verified.
4. **Retention and expiry.** A revoked conversation never reaches the daemon (tested), but after consent is granted again the same `operation_id` replays the stored result instead of requiring a new id (ADR B5 only partly met). The daemon never deletes a used key (review found no `DELETE FROM operations`), so an id cannot be reused for a different write; expiry is unexamined.
5. **Consent generation** is not part of the key (the key is workspace/principal-scoped by the daemon and authorized per attempt).
6. Not tested against a live agent client (forbidden by the execution rules); only the synthetic adapter harness.
