# SDK retry, outcome and credential-continuity fixtures (`kaiwen-sdk-retry/1`)

Language-neutral regression cases that both SDKs (`sdks/typescript`, `sdks/python`) run through their **real** retry engine
with a mocked transport. Parity means both suites pass the same files. The files are synthetic: no network, no daemon, no real
credential. The expectations are derived from the canonical catalogue (`contracts/api-catalogue.json`: operation retry class
`safe | same_idempotency_key | natural_key | never`; error code to status, retry rule, `outcome_unknown`), not from either implementation.

Operations used: `get_memory` (safe), `create_memory` (same_idempotency_key), `submit_events` (natural_key), `create_checkpoint` (never),
and `list_memories` (safe, paginated). A harness fills every path parameter with a synthetic id and sends `{}` as body.

## File

```json
{ "format": "kaiwen-sdk-retry/1",
  "config": { "max_attempts": 3, "max_retry_after_ms": 10000, "timeout_ms": 100 },
  "cases": [ { "id": "...", "description": "...", "operation": "create_memory", "mode": "call", "steps": [ ... ], "expect": { ... } } ] }
```

`config`: total attempts including the first; the `Retry-After` cap; the per-attempt timeout (also the token-provider deadline).
The harness uses zero jitter (random = 0.5), a recording sleep that never waits, and the initial credential `A`.

## `mode`

- `call`: one logical call of `operation` through the SDK's core (no compatibility `health` check).
- `paginate`: walk `list_memories` pages (`next_cursor` in the body) with a bound large enough for all pages; the walk is one logical read.

## `steps` (consumed in order)

Attempt results (each is one send attempt; the harness stops feeding when the SDK stops):

| `kind` | meaning |
| --- | --- |
| `http` | `status`, optional `headers` (lower-case names), optional `body`: an object (sent as JSON) or a string (sent as is; `""` is an empty body). |
| `transport_error_before_send` | the connection could not be opened; nothing was sent (a "connect failed" transport error). |
| `transport_error_after_send` | the request may have been delivered but no complete answer arrived; `detail` is `connection_lost` or `timeout`. |
| `cancel_during_attempt` | the caller cancels (AbortSignal / task cancellation) while this attempt is in flight. |

Modifiers (apply to the **next** attempt; they consume no attempt):

| `kind` | meaning |
| --- | --- |
| `token_change` | `to`: label. The token provider returns the credential of that label before the next attempt (`A` is the initial one, so `to: "A"` means unchanged). |
| `token_provider_failure` | `mode`: `raise` (the provider raises) or `timeout` (it does not answer within `timeout_ms`) before the next attempt. |
| `cancel_during_backoff` | the wait before the next attempt ends with cancellation (the signal is cancelled). |
| `backoff_error` | the wait before the next attempt fails with a generic error. |

A token label `X` stands for the synthetic credential `kwn_synthetic_fixture_token_X`.

## `expect`

| field | meaning |
| --- | --- |
| `attempts_sent` | number of requests that reached the transport. |
| `outcome` | `Done`; `Error` (the daemon's error, with `code`); `UnknownOutcome` (a write that may or may not have been applied); `DaemonUnavailable` (nothing could have been sent); `TransportError` (any other transport failure of a read, including a cancelled read or an unreadable answer); `CredentialContinuity` (stopped without any unknown outcome); `CredentialError` (a read could not read its credential). |
| `code` | for `Error`: the code kept verbatim. |
| `continuity_stopped` | true when credential continuity stopped the call: the error, or its `cause` chain, is the SDK's credential-continuity error. |
| `sleeps_ms` | optional: the exact backoff waits (only given where `Retry-After` makes them deterministic). |

## Invariants every harness also checks

- A `never` operation is sent at most once, for any reason.
- A write that carries `Idempotency-Key` carries the same key in every attempt; every attempt of a write carries the same credential.
- No error, `cause` chain, string form or JSON form contains a credential.

## Semantics encoded here

- Retried: `RATE_LIMITED`/`QUEUE_FULL` (`Retry-After` honoured up to the cap) for any operation whose class is not `never`; `TIMEOUT`/`INTERNAL` for `safe`, `same_idempotency_key` (same key) and `natural_key`. Never: `QUOTA_EXCEEDED`, `EVENT_QUOTA_EXCEEDED`, every other code, an uncatalogued code, a code on a status other than the catalogue's, a malformed or missing error body, 3xx.
- A write that may have been delivered ends as `UnknownOutcome` unless the answer is a catalogued code on its catalogued status with `outcome_unknown=false` **and** no earlier attempt may have been delivered. Uncatalogued, mismatched, malformed, 3xx and 5xx-without-proof answers to a write are `UnknownOutcome`; `DaemonUnavailable` only if nothing could have been sent.
- A logical write is never repeated under another credential: if the provider returns another token, fails or times out before a retry, the call stops, surfacing the prior `UnknownOutcome` (if any) with the stop as its cause. A read may re-read its credential, except within one pagination (stop).
- Cancellation or a failing wait after possible delivery keeps the prior unknown outcome.

## Notes for harness authors

- Cancellation: where cancellation is an exception that must propagate unchanged (Python `KeyboardInterrupt`, `asyncio.CancelledError`),
  the outcome class of a cancelled call is `UnknownOutcome` when the exception carries the unknown outcome as its `__cause__`, else `TransportError`.
- The Python SDK accepts a `token_provider` for the token changes and failures above (a synchronous provider is bounded by a helper thread).
- `reason` of an unknown outcome is not part of the fixtures (the vocabularies differ). Mapping: TypeScript `timeout` / `connection_lost` / `malformed_response` /
  `server_timeout` (daemon `TIMEOUT`) / `server_internal` (other 5xx) / `unrecognised_response` (4xx with an uncatalogued or status-mismatched code) / `aborted`
  (cancelled in flight); Python `timeout` / `connection_lost` / `malformed_response` / `server_<http status>` / `cancelled`, and `after_possible_delivery` when a
  later, otherwise definite error follows a possibly delivered attempt (the earlier reason is kept for backoff and cancellation failures).
  The `UnknownOutcome` class itself, and whether credential continuity stopped the call, are what the fixtures pin.
- The provider deadline is the client's per-attempt timeout in both SDKs (TypeScript: `timeoutMs`, also overridable per call; Python: the client-wide `timeout`).
