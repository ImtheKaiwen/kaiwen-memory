# Shared SDK conformance cases (`kaiwen-conformance/1`)

Language-neutral cases every SDK (and the reference runner `crates/memory-daemon/tests/conformance.rs`) runs against a **real local daemon** on a **fresh synthetic vault per case**. No real data, no network beyond loopback, no model. Error codes used here must exist in [`../api-catalogue.json`](../api-catalogue.json) (the runner checks it).

## Format

```json
{ "format": "kaiwen-conformance/1", "id": "04-memory-revisions", "covers": ["..."],
  "steps": [ { "as": "owner", "method": "PATCH", "path": "/v1/workspaces/{ws}/memories/{m}",
               "headers": {"Idempotency-Key": "k1"}, "body": {"expected_revision": 1},
               "expect": {"status": 409, "code": "CONFLICT", "equals": {"/error/current_revision": 2}},
               "save": {"rev": "/memory/revision"} } ] }
```

| Field | Meaning |
| --- | --- |
| `as` | `owner` (the vault's initial owner token), `anonymous` (no credential), `invalid` (a well-formed unknown token) or `{name}` (a token saved earlier) |
| `method`, `path`, `headers`, `body` | the request; `{name}` is replaced by a saved value (a string that is exactly `{name}` keeps the value's JSON type); a header value that is an object is sent as its JSON text |
| `raw_body`, `content_type` | send bytes as they are / with another media type (error mapping) |
| `expect.status`, `expect.code` | HTTP status; `error.code` |
| `expect.equals` / `present` / `absent` / `null` / `length` | JSON-pointer checks on the response body (`absent`: missing or null; `null`: the key is present and its value is `null`) |
| `expect.contains` / `expect.not_contains` | a text that must / must not occur in the response (redaction and its positive control) |
| (runner rules) | unknown expectation keys are refused; every checked step states its status |
| `expect.transport: "unavailable"` | the connection must fail (daemon stopped): never an empty result |
| `save` | name → JSON pointer, for later steps |
| `eventually: true` | a READ step that may be repeated (bounded) until it passes, after an unobserved write |
| `action: "send_and_drop"` | send the request and close the connection without reading: a cancelled call or a lost response |
| `action: "stop_daemon"` | stop the daemon (SDK runners: stop the process they started) |

## Cases and what they establish

| Case | Establishes |
| --- | --- |
| 01 health and compatibility | `health` needs no credential; `api_version` `v1`, `version`, `schema_version` present |
| 02 authentication | missing and unknown credentials are `401 UNAUTHENTICATED`, also on unknown workspaces (no probing) |
| 03 isolation and permissions | another workspace is `404 NOT_FOUND` (not distinguishable from absent); a read grant cannot write (`403 FORBIDDEN`); only administrators create workspaces |
| 04 memory revisions | `expected_revision` is mandatory (`400`); a stale one is `409 CONFLICT` with `expected_revision`/`current_revision`; nothing is overwritten |
| 05 pagination bounds | keyset cursor; the last page carries `next_cursor: null` (present, null; never absent); `limit` 0 and 201 are `400` |
| 06 idempotency | same key + same body → the first outcome, **`200` with `replayed: true`**; same key + other body → `422 IDEMPOTENCY_MISMATCH`; no key → a duplicate |
| 07 lost response retry | a write whose response was lost is applied once; repeating it with the same key returns it (`replayed`) |
| 08 cancellation is not rollback | a cancelled call whose request reached the daemon is applied: cancellation never means "not written" |
| 09 error mapping | unknown route `404`, wrong method `405`, wrong media type `415`, malformed JSON and unknown fields `400` |
| 10 redaction | positive control first (search and history contain the marker); after a confirmed redaction the record reads `[redacted]` and history and search no longer contain it; a repeated confirmation is harmless |
| 11 revoked credential | a revoked principal's token is `401` at once |
| 12 daemon unavailable | a stopped daemon is a transport failure, never an empty vault |
| 13 consent revoked | an agent write under the MCP operation contract needs a configured sharing policy and current consent; after revocation it is `403 CONSENT_NOT_CURRENT` and nothing is written |

**Not covered (NOT_RUN), with reason:** `504 TIMEOUT` and `503 QUEUE_FULL` (need a deterministic slow or full writer; the service-level tests cover them), `429 RATE_LIMITED` (timing-dependent tarpit), client-side cache invalidation (an SDK/UI behaviour; the server side of redaction is case 10). Retry rules per operation are in the catalogue (`retry`): only `same_idempotency_key` and `natural_key` operations may be repeated automatically.
