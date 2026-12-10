# ADR-0052 part B: MCP logical operation identity (slice 1)

> **Status:** implemented as a first vertical slice, 2026-12-10; independent review pending. Requirements: ADR-0052 B.

## What exists now

Write tools of the MCP adapter (`memory_remember`, `memory_update`, `memory_link`, `memory_checkpoint` with `action=save`, `memory_batch`) accept an optional **`operation_id`** (1–64 characters of `A-Za-z0-9._:-`), chosen by the caller before the first attempt.

- The idempotency key sent to the daemon is `mcpop-` + the first 32 hex characters of `sha256("kaiwen-mcp-operation/1\n{tool}\n{operation_id}")` (`mcp::operation_key`). It does **not** depend on the JSON-RPC request id, the native tool-call id (`claudecode/toolUseId`), the process, the time or the session.
- A retry after a lost response, a timeout or a restart that repeats the same `operation_id` and arguments reaches the daemon under the same key, so the existing daemon behaviour applies: same payload → the stored result (`replayed`), different payload → `IDEMPOTENCY_MISMATCH` (422). The daemon already scopes keys by workspace and authenticated principal (`idempotency_keys_make_retries_safe_over_http`).
- `memory_batch`: the event's `idempotency_key` is the same key, so the daemon deduplicates the event.
- **Without `operation_id` nothing changes**: a fresh key per call, no implicit retry and no deduplication ("two identical calls are two writes").
- Validation happens before anything is sent. `operation_id` on a read tool is an unknown argument; on `memory_checkpoint action=latest` it is refused (`operation_id applies to writes only`).
- The identifier is a header-level identity: it is not put in the request body, so it is not stored with the record and the journal-free design leaks no content.

## Authorization is never bypassed (tests)

Every attempt, including a retry, goes through the unchanged path: native call id bound and consumed once, consent guard, `permits`, external-source taint. Tested: redelivery of a consumed call id is `CAPTURE_NOT_AUTHORIZED` and never reaches the daemon; after the conversation is revoked a retry with a fresh call id and the same `operation_id` is refused and nothing is sent.

## Tests

`crates/memory-agent/tests/retry_identity.rs`: 4 characterizations of the no-identity behaviour (kept) and 6 new (same key across call ids/processes; different id or tool is a different write; invalid ids refused before sending; writes only; batch event identity; authorization/revocation). Mutation check: ignoring the identity fails 2 of them.

## Not done, and why — maintainer decisions

1. **Adapter-generated identity recorded durably before dispatch (journal)** when the caller names none. The ADR's recovery path ("list pending operations from the journal and re-send under the recorded identity") needs a new tool surface or CLI command, a retention and size bound, file layout under `Layout`, and a privacy decision on what the journal may contain (only identifier, tool, payload hash). A journal cannot infer intent, so by itself it removes no duplicate. **Decision needed:** is the journal in scope, and which recovery surface (model-visible tool, CLI, none)?
2. **Reliance on the model.** Safe retry works only if the model chooses an id before the first attempt and repeats it; the tool descriptions say so, nothing enforces it. A client that retries on its own without an id still produces a second write.
3. **Session in the body.** `memory_remember`/`memory_update`/`memory_checkpoint` bodies contain the conversation's session id. A retry from a different session with the same `operation_id` gets `IDEMPOTENCY_MISMATCH` rather than a duplicate: the safe failure, but a caller must pick a new id deliberately (matches ADR item 5).
4. **Retention and expiry of the daemon's stored keys** was not verified in this slice; the ADR's "revoked or expired identity never becomes a fresh write" is satisfied for revocation (consent guard) but expiry of the daemon-side record is unexamined.
5. **Consent generation** is not part of the key (the key is workspace/principal-scoped by the daemon and authorized per attempt).
6. Not tested against a live agent client (forbidden by the execution rules); only the synthetic adapter harness.
