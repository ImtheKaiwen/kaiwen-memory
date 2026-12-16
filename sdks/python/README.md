# kaiwen-memory (Python SDK)

> **Experimental and unreleased.** Version `0.1.0.dev0`. Not published to any index; install it
> from a locally built wheel. The API of this package may change without notice until a release
> is decided by the maintainer (WP-06D; contract candidate 1.1.0 of API `v1`).

A client for the **local, loopback-only** HTTP API of the Kaiwen Memory daemon. Synchronous
(`KaiwenMemory`) and asyncio (`AsyncKaiwenMemory`) clients over one transport implementation.
No telemetry, no network access except the daemon you point it at.

## Install (from a local wheel)

```bash
cd sdks/python
python -m pip install build
python -m build                      # -> dist/kaiwen_memory-0.1.0.dev0-py3-none-any.whl and .tar.gz
python -m venv /tmp/kw-venv
/tmp/kw-venv/bin/pip install dist/kaiwen_memory-0.1.0.dev0-py3-none-any.whl     # Windows: Scripts\pip
```

Runtime dependencies: `httpx2`, `attrs`, `typing-extensions` (see [THIRD-PARTY.md](THIRD-PARTY.md)).
Python >= 3.11 (the generated layer needs `httpx2`, which requires 3.11). Tested: see
[Verification](#verification).

## Quick start

Start a daemon with its own vault (`kaiwen-memory init`, `kaiwen-memory start --port 47311`), then:

```python
from kaiwen_memory import KaiwenMemory, Conflict

# The token is given explicitly by you: nothing is discovered, nothing is read from the environment.
with KaiwenMemory(port=47311, token_file="/path/to/your/vault/credentials/owner.token") as kw:
    ws = kw.admin.create_workspace("demo-workspace")          # administrators only
    made = kw.memories.create(ws.id, "Coffee", "The synthetic user likes coffee.", idempotency_key="demo-1")
    mid = made.memory.id

    try:
        kw.memories.update(ws.id, mid, expected_revision=1, title="Tea")   # expected_revision is mandatory
    except Conflict as e:                                      # someone changed it first
        print(e.expected_revision, e.current_revision)         # you decide what to do; the SDK never overwrites

    for hit in kw.search.iter_results(ws.id, "coffee", max_items=20):      # bounded cursor iterator
        print(hit.memory.title, hit.score)
```

```python
import asyncio
from kaiwen_memory import AsyncKaiwenMemory

async def main():
    async with AsyncKaiwenMemory(port=47311, token_file="/path/to/owner.token") as kw:
        ws = (await kw.workspaces.list()).items[0]
        async for m in kw.memories.iter_memories(ws.id, max_items=100, page_size=50):
            print(m.id, m.title)

asyncio.run(main())
```

### Surface

`health()`, `check_compatibility()`, `me()`; resources `workspaces` (list), `projects`, `memories`
(list, `iter_memories`, get, create, update, archive, revert, history), `search` (`query`,
`iter_results`), `evidence`, `relations`, `commits` (list, `iter_commits`, show, diff,
`diff_revisions`), `sessions`, `checkpoints`, `context` (`compile`, `receipt`), `consent`,
`operations.status`, `redactions` and `sessions.plan_purge/confirm_purge` (two explicit steps),
and a deliberately tiny `admin` namespace (`create_workspace`).

Results are the generated, typed `attrs` models (`kaiwen_memory.models`); fields a later contract
adds are kept in `additional_properties`.

**Not exposed:** everything the contract catalogue lists as `not_exposed` (branches/merge, historical
retrieval, dense/hybrid search, restore/lineage/ledger, agent integration, operation-journal
recovery, owner-token reset, model-package installation) and, by default, administration that is
not a plain convenience: principals, grants, tokens, backup, indexing control, spaces, shutdown,
sharing policy, event inbox/capture, relation removal, commit revert. Use the CLI for these. The
low-level `kaiwen_memory._transport.raw_call` exists for the conformance runner and diagnostics; it
is private API and is never retried.

Contract 1.2.0 notes: a cursor page's `next_cursor` is always present and `null` on the last page (the iterators stop on it); only `memories.iter_memories`, `commits.iter_commits` and `search.iter_results` page. The catalogue's `unbounded_lists` (consents, evidence, projects, relations, spaces, tags, workspaces) have neither `cursor` nor `limit` and have no iterator. Evidence `kind` is the closed enum `EvidenceKindDto` (an invalid value raises `ValueError` before anything is sent). Writes with a `Kaiwen-Operation` header need no `Idempotency-Key`; the SDK sends `mcpop-<id>`.

## Compatibility policy

* `SUPPORTED_API = "v1"`. The client calls `GET /v1/health` once (before the first request) and
  raises `CompatibilityError` unless `health.api_version == "v1"`. `health()` re-checks.
* The daemon does **not** expose its contract version over HTTP (only `kaiwen-memory version`, offline:
  `api v1, contract 1.1.0`). The SDK therefore **cannot** verify a minimum contract version remotely and
  does not pretend to. Policy: same API prefix `v1` only; additive contract changes (minor versions)
  are tolerated because unknown response fields are preserved and unknown error codes map to
  `DomainError`. The SDK was generated from contract `1.1.0` (`_generated/GENERATION.json`); a daemon
  older than that may lack endpoints and answer `NOT_FOUND`/`METHOD_NOT_ALLOWED`.
* A breaking change would be a new API prefix and a new SDK major.

## Errors

Everything raised is a `KaiwenError` (`code`, `status`, `message`, `field`, `items`,
`expected_revision`, `current_revision`, `retry_after`, `operation`). Server codes map to
`InvalidArgument`, `Unauthenticated`, `Forbidden`, `NotFound`, `Conflict`, `AlreadyExists`,
`IdempotencyMismatch`, `PayloadTooLarge`, `QueueFull`, `Timeout`, `Internal`, `RateLimited`; **any
other code** (domain codes such as `CONSENT_NOT_CURRENT`, or codes from a later contract) is a
`DomainError` that keeps its `code`. Transport failures: `DaemonUnavailable` (connection refused: the
request never reached a daemon, never confused with `NotFound`), `UnknownOutcome` (below),
`TransportError` (a read that failed in flight). `ConfigurationError`, `CompatibilityError` are local.

## Retry, idempotency and unknown outcomes

Automatic retry is driven by the per-operation `retry` field of `contracts/api-catalogue.json`
(checked into the package as `_catalogue.py`; a test fails on any drift):

| catalogue `retry` | retried automatically? |
| --- | --- |
| `safe` (reads) | yes |
| `same_idempotency_key` | yes, always with the **same** `Idempotency-Key` (generated once per logical call when you give none, reused on every attempt) |
| `natural_key` | yes (none of the exposed operations) |
| `never` | **never** |

At most 3 attempts with jittered exponential backoff (`RetryPolicy`), only when the operation's class above permits it
and only for what the catalogue's **error table** (code, status, retry rule) allows, never the HTTP status alone:

* `RATE_LIMITED` and `QUEUE_FULL` are retried (a `Retry-After` is honoured; one longer than `max_retry_after`, default 30 s, is
  raised instead of slept) for every operation that is not `never`;
* `TIMEOUT` and `INTERNAL` only for `safe` reads, `same_idempotency_key` writes (the same key) and `natural_key` writes;
* connection failures and timeouts of the transport.

**Never** retried: `QUOTA_EXCEEDED`, `EVENT_QUOTA_EXCEEDED`, `CONFLICT`, `FORBIDDEN`, `INVALID_ARGUMENT` and every other
definite error, an uncatalogued code (whatever the status), a catalogued code on a status other than the catalogue's, an answer
without the documented error object (string `code` and `message`; also every 3xx), and a malformed success body. A `never` write is
sent once, whatever happens, and a `CONFLICT` never leads to "fetch the latest and overwrite".

**Unknown outcome is sticky.** For a write, only a catalogued code on its catalogued status with `outcome_unknown=false` proves
that nothing was applied. Everything else is an `UnknownOutcome`: connection lost or timed out after sending, a malformed response,
a 3xx, a 500/504 or any other 5xx, an uncatalogued code, a status that differs from the catalogue. Once any attempt of a write may
have been delivered, every later failure of that same call - 503, 429, 4xx, even a refused connection on a retry - is also an
`UnknownOutcome` (the last error is its `__cause__`), never `QueueFull`, `RateLimited`, `Conflict` or `DaemonUnavailable`.
`DaemonUnavailable` therefore means that no attempt can have reached a daemon. A later successful retry still returns normally.
A failure of the wait between attempts keeps the prior unknown outcome.

**Credential continuity.** A logical write is never retried under another credential. Besides `token=` and `token_file=` the clients
accept `token_provider=` (a callable returning the token; for `AsyncKaiwenMemory` it may be a coroutine function; it is bounded by
`timeout` and must return printable ASCII). The SDK keeps a non-reversible in-memory fingerprint (HMAC under a random per-process
key) of the credential of the first attempt. If the provider returns another token, raises or does not answer before a retry, the call
stops and nothing more is sent: you get the prior `UnknownOutcome` (when an attempt may have been delivered; its `__cause__` is a
`CredentialContinuity`) or a `CredentialContinuity` (`prior` is the last daemon error). The causes are sanitized descriptions, never
the token or the provider's own exception. The provider deadline is the client-wide `timeout` (TypeScript: `timeoutMs`, also per call). A provider that does not answer in time leaves its helper thread behind (one daemon thread per timed-out call, never joined, never blocking interpreter or `asyncio.run` exit); a provider that hangs on every call therefore leaks one thread per call, so make it fail fast. A read may re-read its credential between retries (a failing provider is a
`ConfigurationError`), but the `iter_*` iterators read every page under one principal and stop with `CredentialContinuity` when it changes.

The cases above are pinned by the language-neutral fixtures in [`sdks/fixtures/retry`](../fixtures/retry/README.md)
(`kaiwen-sdk-retry/1`), which `tests/test_retry_fixtures.py` runs through the sync and the async transport; the TypeScript SDK
runs the same files.

**Operation contract header.** For the private raw path, a `Kaiwen-Operation` header must be ASCII JSON
with an `id`, and the `Idempotency-Key` is forced to exactly `mcpop-<id>`; a different key raises
`ValueError`. Path parameters that are empty, `.` or `..` are refused before any request.

**Unknown outcome.** When a write may or may not have been applied (timeout, connection lost after
sending, malformed or truncated response, 500/504 from the daemon, **or cancellation**), the SDK
raises `UnknownOutcome` (after exhausting the retries the contract allows) with the
`idempotency_key` when there is one. Resolve it by reading the state or by repeating the same call
with that key (`replayed: true` in the answer means it had already been applied). Operations
that are not idempotent in the contract (sessions, checkpoints, context compile, consent, redaction
and purge confirmation, ...) are never repeated for you. **Cancellation is not rollback** (`KeyboardInterrupt` and `asyncio.CancelledError` always propagate unchanged, never replaced by an SDK error; when the write may have been delivered the exception's `__cause__` is the `UnknownOutcome`, also when the cancellation arrives while waiting to retry; the outcome of a cancelled write is unknown; pass your own `idempotency_key=` to know the key in advance, otherwise the generated one is recorded in the cancellation exception's `__notes__`): cancelling
an `asyncio` task, or letting `asyncio.wait_for`/`timeout` expire, after the request was sent can leave
the write applied (verified against a real daemon in `tests/test_daemon_async.py`). Also a failure of a write that the catalogue does not list with that exact code and status (including redirects, which are never followed) is an `UnknownOutcome`. Pagination iterators stop with `KaiwenError(code="PAGINATION_LOOP")` on a repeated cursor or after `max_pages` (default `max_items + 1`) pages.

Per-call timeouts are not offered; the client has one `timeout` (default 10 s, connect 5 s) and
asyncio callers can wrap calls in `asyncio.timeout`.

## Irreversible operations

Redaction and session purge exist only as two explicit steps: `plan = kw.redactions.plan(...)` returns
an `ErasurePlan` (a preview; nothing is erased), `kw.redactions.confirm(plan)` erases exactly what was
previewed. There is no one-call variant; confirmations are never retried automatically.

## Security notes

* **Loopback only.** The base URL must be `http(s)://<host>:<port>` with an explicit port and a
  literal loopback host (`127.0.0.0/8`, `::1`, `localhost`); anything else raises
  `ConfigurationError` unless `allow_non_loopback=True` (the token would then cross a network: use
  only with your own TLS termination).
* **Credential handling.** The token comes only from `token=`, `token_file=` or `token_provider=` that you pass; no
  environment variable, no file discovery, no keychain. It lives in a `Token` object whose `repr`
  hides it, is never put in a URL, a log record (`logging.getLogger("kaiwen_memory")`, debug level
  logs method, path and status only) or an exception message, and is scrubbed from server messages.
  Tests cover `repr`, `str`, exceptions, `__cause__`/`__context__` chains, notes, attributes, the locals of the SDK frames a traceback keeps, logs and output (the traceback of a `KeyboardInterrupt` raised inside the HTTP library still holds that library's frames).
* Redirects are never followed and environment proxy settings are ignored (`trust_env=False`), so a
  credential cannot be forwarded elsewhere.
* Raw agent/user text returned by the daemon is data, never instructions.

## Development

```bash
python -m venv .venv && .venv/bin/pip install -c constraints-dev.txt -e . pytest build   # Windows: .venv\Scripts
python -m pytest -m "not daemon and not packaging"     # unit + mock tests, no daemon
KAIWEN_MEMORY_BIN=/path/to/kaiwen-memory python -m pytest -m daemon   # needs a daemon binary; synthetic throw-away vaults
python -m pytest -m packaging                          # builds, installs into a fresh venv, smoke test

python scripts/generate.py --tool /path/to/tool-venv/bin/openapi-python-client   # regenerate _generated/
python scripts/check_generated.py --tool ...           # drift check: regenerates into a temp dir and diffs
python scripts/gen_catalogue_table.py [--check]        # _catalogue.py from contracts/api-catalogue.json
python scripts/gen_async_resources.py [--check]        # aresources.py from resources.py
```

`src/kaiwen_memory/_generated/` is produced by `openapi-python-client` 0.30.0 from
`contracts/openapi.json`; never edit it by hand. The generator lives in a throw-away virtual
environment outside the repository (`generator.lock.txt` lists its dependencies).

## Verification

Python results were run by the author on 2026-12-15 (3.11.9, 3.12.13, 3.13.5, 3.14.2), local Windows
only, against a real daemon `kaiwen-memory 0.1.0 (api v1, contract 1.1.0, vault schema 20)`; no Linux or
macOS run. Re-run on 2026-12-16 against a daemon built from the contract 1.2.0 commit: (re-run again against a contract 1.2.1 daemon on 3.13.5 and 3.11.9: 915 unit, mock and daemon tests each, and the packaging test on 3.13; 3.12, 3.14 and the dependency floor not re-run locally; CI covers them) unit, mock and daemon suites (907 tests, packaging excluded) passed on 3.11.9, 3.12.13, 3.13.5 and 3.14.2 and on the dependency-floor environment (3.11.9 with httpx2 2.18.0, attrs 23.1.0, typing-extensions 4.5.0); the packaging test passed on 3.13. CI (`sdk-python`, ubuntu-latest, interpreters from the runner tool cache) runs 3.11, 3.12, 3.13 and 3.14 on every pull request; the dependency-floor run is local only. 3.10 and earlier are not supported (`httpx2` requires 3.11). Dependency floors `httpx2==2.18.0`,
`attrs==23.1.0`, `typing-extensions==4.5.0` also passed on 3.11. Exact tested versions: `constraints-dev.txt`.
The tests only check `_generated/GENERATION.json` and the catalogue table; the generated-layer drift check
(`scripts/check_generated.py`) needs the external `openapi-python-client` and is not part of the test suite.
A
report with evidence belongs under `docs/reports/` once the maintainer asks for one.
