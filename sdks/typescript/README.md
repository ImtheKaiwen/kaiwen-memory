# @kaiwen-technologies/memory (TypeScript / JavaScript SDK)

> **EXPERIMENTAL, UNRELEASED.** Version `0.1.0-dev.0`. Not published to any registry; the `@kaiwen-technologies` npm organisation
> has not been created. The API may change without notice. Install it from a local tarball only (below).

A Node.js client for the **local** Kaiwen Memory daemon (loopback HTTP API `v1`). Written by hand over types generated from
`contracts/openapi.json`; zero runtime dependencies; no telemetry; no network access beyond the loopback daemon you point it at.

## Node.js only. Browsers and web views cannot use it

The daemon rejects **every request that carries an `Origin` header** (`403 FORBIDDEN`) and sends no CORS headers, so a browser page
or a web view (including a Tauri/Electron renderer) cannot call it, and a bearer token must never be placed in page-reachable code
or browser storage. Browser access is only a design proposal (ADR-0055, status *Proposed*) and is **not implemented**.

Consequently this package:

- refuses to construct a client in a browser window, web worker, React Native or an Electron renderer
  (`UnsupportedEnvironmentError`);
- never reads or writes browser storage, cookies or the environment unless you call `tokenFromEnv` yourself;
- ships exactly one transport, `NodeFetchTransport`. The small `Transport` interface exists so that a future, security-reviewed
  platform adapter (for example a Tauri-side Rust bridge) can be plugged in; no such adapter is provided.

## Install from a local tarball

```sh
# in the repository
pnpm install
pnpm --filter @kaiwen-technologies/memory run pack:tarball     # builds, then writes sdks/typescript/kaiwen-technologies-memory-0.1.0-dev.0.tgz
# in your project
npm install /path/to/kaiwen-technologies-memory-0.1.0-dev.0.tgz
```

ESM only (`"type": "module"`, one `exports` entry with `types` and `import`). TypeScript users also need `@types/node`
(optional peer dependency).

## Compatibility

| | |
| --- | --- |
| Node.js | tested on **22.16.0** only; `engines` is `>=22.16.0`. Node 20 is not claimed. |
| API generation | `SUPPORTED_API = "v1"`. `health()` throws `IncompatibleDaemonError` unless `api_version === "v1"`. |
| Contract | generated from contract `1.1.0` (`CONTRACT_VERSION`). |

The daemon does **not** expose its contract version over HTTP (only the offline CLI `kaiwen-memory version` prints it), so the SDK
cannot check it and does not pretend to. The policy is conservative: the SDK refuses a different API generation, tolerates unknown
response fields and unknown error codes, and treats a missing route as an ordinary `404`/`405` error. Unless `compatibility: 'manual'`
is passed, the first call after construction performs one unauthenticated `health` request and verifies `api_version` (once; a
failed check is repeated by the next call).

## Quick start (JavaScript, synthetic data)

```js
import { KaiwenMemory, tokenFromFile, ConflictError } from '@kaiwen-technologies/memory';

// `kaiwen-memory init --json` prints token_file; `kaiwen-memory start --port 7878` starts the daemon.
const client = new KaiwenMemory({
  baseUrl: 'http://127.0.0.1:7878',
  tokenProvider: tokenFromFile('/path/to/vault/credentials/owner.token'), // re-read on every request
});

console.log(await client.health()); // { status: 'ok', api_version: 'v1', ... }

const ws = await client.workspaces.create({ name: 'synthetic-demo' }); // needs an administrator principal
const { memory } = await client.memories.create(ws.id, { title: 'Synthetic fact', content: 'The synthetic sky is teal.' });

try {
  // the revision this change is based on is a mandatory argument; there is no blind overwrite
  await client.memories.update(ws.id, memory.id, memory.revision, { content: 'The synthetic sky is violet.' });
} catch (e) {
  if (e instanceof ConflictError) console.log('stale: expected', e.expectedRevision, 'current', e.currentRevision); // reconcile, then send a NEW request
  else throw e;
}

for await (const hit of client.search.iterate(ws.id, { query: 'synthetic' }, { maxItems: 20 })) console.log(hit.memory.title, hit.score);
```

## Quick start (TypeScript)

```ts
import { KaiwenMemory, UnknownOutcomeError, type Memory } from '@kaiwen-technologies/memory';

const client = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:7878', token: process.env.KAIWEN_MEMORY_TOKEN! });

async function remember(ws: string): Promise<Memory> {
  try {
    return (await client.memories.create(ws, { title: 'Synthetic', content: 'Synthetic text' }, { idempotencyKey: 'demo-1' })).memory;
  } catch (e) {
    if (e instanceof UnknownOutcomeError && e.resolvableByRepeat) {
      // may or may not have been written: repeating with the SAME key returns the first outcome (replayed: true) or applies it once
      return (await client.memories.create(ws, { title: 'Synthetic', content: 'Synthetic text' }, { idempotencyKey: e.idempotencyKey! })).memory;
    }
    throw e;
  }
}
```

## Conventions

- Request bodies, query parameters and results use the **wire names** of the contract (`snake_case`: `memory_id`, `next_cursor`, `include_content`).
  Types are aliases of the generated schema (`Memory`, `MemoryWriteResult`, ...). Only SDK options are camelCase.
- Every call takes an options object last: `{ signal, timeoutMs, idempotencyKey }` (`idempotencyKey` only where the operation honours it).
- `workspaceId` is the first argument of everything workspace-scoped.
- Contract 1.2.0: a cursor page is `{ items, next_cursor }` where `next_cursor` is always present and `null` on the last page (the iterators stop on
  `null`). Only `memories.iterate`, `commits.iterate` and `search.iterate` walk pages. The catalogue's `unbounded_lists` (`list_consents`, `list_evidence`,
  `list_projects`, `list_relations`, `list_spaces`, `list_tags`, `list_workspaces`) have neither `cursor` nor `limit`: one response holds everything the
  caller may see, with no bound the SDK can rely on, so the SDK offers no iterator for them (a drift test pins this against `contracts/api-catalogue.json`).
- Evidence `kind` is the closed enum `EvidenceKindDto` (`user_decision`, `agent_assertion`, `tool_result`, `test_result`, `file_content`, `git_commit`,
  `external_source`) on `evidence.add` and on evidence records; the `kind` of the inline `memory.evidence[]` stays a string.
- Writes that carry a `Kaiwen-Operation` identity (`operation` option) need no `Idempotency-Key`: the SDK sends the required `mcpop-<operation id>`.
- `429`/`503` answers carry an integer `Retry-After`, which the retry engine honours.

### Surface

| Namespace | Methods |
| --- | --- |
| `client` | `health()`, `me()` |
| `workspaces` / `projects` | `list`, `create` |
| `memories` | `list` (one page), `iterate` (async iterator, **`maxItems` mandatory**), `get`, `create`, `update(ws, id, expectedRevision, changes)`, `archive(ws, id, expectedRevision)`, `revert(ws, id, expectedRevision, toRevision)`, `history` |
| `search` | `page`, `iterate` (lexical BM25) |
| `evidence` | `add`, `list`, `verify` (users only; an agent gets `ForbiddenError`) |
| `relations` | `add`, `list`, `remove` (versioned removal) |
| `commits` | `list`, `iterate`, `show`, `diff` (read only) |
| `sessions` | `create`, `list`, `get`, `end`, `planPurge` then `confirmPurge` |
| `checkpoints` | `create`, `list`, `get` |
| `context` | `compile`, `receipt` |
| `consent` | `list`, `grant`, `revoke` |
| `operations` | `status` |
| `redactions` | `plan` then `confirm` |
| `admin` | `status`, `createPrincipal` (token returned inside a `Secret`), `revokePrincipal`, `setGrant` |

**Redaction and session purge are irreversible and exist only as two explicit steps**: `plan` changes nothing and returns a
single-use token; `confirm` takes that plan. There is no one-call form. Neither step is retried automatically; after an
`UnknownOutcomeError` repeat the confirmation with the same plan (a repeated confirmation is harmless).

**Deliberately not exposed** (not in this SDK, not reachable through it): branches and merge, historical retrieval, dense and hybrid
search, restore / lineage / ledger, agent integration (`connect`), operation-journal recovery, owner-token reset and model install
(the `not_exposed` list of the catalogue); and, as a design choice for this first version: `revert_commit`, tags, blame, revision diff,
impact/revalidate, events/capture/candidates, sharing configuration, handoff, context replay/delivery, `shutdown`, `backup`, token
rotation/expiry and indexing administration. Use the CLI for those.

## Credentials

The credential is explicit: `token` or `tokenProvider` (a function called before every attempt, so rotation works).
`tokenFromFile(path)` and `tokenFromEnv(name)` are helpers you call yourself; the SDK never scans for a token. The token is
held in a private field and appears in no `toString`, `JSON.stringify`, `util.inspect`, error message, `cause` chain or URL, and the SDK logs nothing (tested by scanning errors and the client).
`health()` is sent without it. A call that needs a credential and has none fails before anything is sent.

The base URL must be **loopback** (`localhost`, `127.0.0.0/8`, `[::1]`), without credentials, path, query or fragment, unless you set
`allowNonLoopback: true` (then the token crosses the network: you accept that). Redirects are never followed.

## Errors

| Class | When |
| --- | --- |
| `KaiwenError` and subclasses `InvalidArgumentError`, `UnauthenticatedError`, `ForbiddenError`, `NotFoundError`, `ConflictError`, `AlreadyExistsError`, `IdempotencyMismatchError`, `PayloadTooLargeError`, `QueueFullError`, `RateLimitedError`, `ServerTimeoutError`, `InternalServerError` | the daemon answered with an error. Fields: `code`, `status`, `message`, `field`, `items`, `expectedRevision`, `currentRevision`, `retryAfterMs`. Domain codes (`STALE_PLAN`, `CONSENT_NOT_CURRENT`, ...) and codes this SDK does not know are a plain `KaiwenError` with the code kept verbatim (`known`, `catalogue` tell you what the contract says). |
| `DaemonUnavailableError` | the connection could not be opened (daemon stopped) and **no earlier attempt of the same call may have been delivered**; nothing was sent; **not** a `NotFoundError`, never an empty result. |
| `UnknownOutcomeError` | a write may or may not have been applied (see below). |
| `RequestTimeoutError`, `RequestAbortedError`, `ConnectionLostError`, `ProtocolError` | the same failures for reads, where no outcome is at stake. |
| `ConfigurationError`, `UnsupportedEnvironmentError`, `IncompatibleDaemonError` | client-side misuse or an unsupported peer. |

## Retry, idempotency and unknown outcomes

Retry rules are not guessed: `src/generated/catalogue.ts` is generated from `contracts/api-catalogue.json`
(`pnpm run generate`; `pnpm run check:generated` and a drift test fail when the committed file differs).

- Only operations whose catalogue rule is `safe`, `same_idempotency_key` or `natural_key` are ever repeated automatically
  (default 3 attempts, exponential backoff with full jitter; `retry: false` disables it). Every other mutation (checkpoint create,
  context compile, redaction, consent, ...) is sent once.
- Writes that honour `Idempotency-Key` get one random key per **logical call**; every automatic retry sends the **same** key and the
  same body. Pass your own `idempotencyKey` to resolve a failure later. Replays answer `200` with `replayed: true`; the same key with a
  different body is `IdempotencyMismatchError`. Agent writes carrying a `Kaiwen-Operation` identity use the key `mcpop-<operation id>`
  that the daemon requires.
- Retried (only when the operation's class permits it, never for `never`): connection failures and timeouts; `RATE_LIMITED` and `QUEUE_FULL`
  (`Retry-After` honoured, capped by `retry.maxRetryAfterMs`, default 10 s; bounded attempts and backoff); `TIMEOUT` and `INTERNAL`
  only for `safe` reads, `same_idempotency_key` writes (the same key) and `natural_key` writes. The decision comes from the catalogue's error
  table (code, status, retry rule), never from the HTTP status alone.
  **Never** retried: `QUOTA_EXCEEDED`, `EVENT_QUOTA_EXCEEDED`, `CONFLICT`, `FORBIDDEN`, `INVALID_ARGUMENT`, any other catalogued
  `never`/`after_change` code, codes the SDK does not know (whatever the status), a catalogued code on a status other than the
  catalogue's, a missing or malformed error body, and 3xx.
- No automatic "fetch the latest and overwrite" on `CONFLICT`: you get `ConflictError` with `currentRevision`.

**Unknown outcome.** For a write, only a catalogued code on its catalogued status with `outcome_unknown=false` (for example `QUEUE_FULL`,
`QUOTA_EXCEEDED`, `CONFLICT`) proves that nothing was applied. Everything else that reaches the SDK after the request may have left is an
`UnknownOutcomeError` (`reason`, `operationId`, `idempotencyKey`, `resolvableByRepeat`, `apiError`): a timeout, a reset, an unreadable
answer, a 3xx, `TIMEOUT`/`INTERNAL`/any other `5xx`, an uncatalogued code on any status, a catalogued code on the wrong status
(`reason: 'unrecognised_response'` for the 4xx cases), or an `AbortSignal` that fires after the request left. Once any attempt of a write may
have been delivered, every later failure of that call (refused connection, `503`, `429`, a definite `409`, ...) is still an
`UnknownOutcomeError`, with the prior reason kept (a cancellation or a failing wait while backing off does not replace it). `DaemonUnavailableError`
means that nothing could have been sent. Aborting a call is **never a rollback**; the SDK never tries to undo anything. If `resolvableByRepeat`
is true, repeating the same call with the same key returns the first outcome or applies it once; otherwise read the state back before acting.
An abort that fires before anything was sent is a plain `RequestAbortedError`.

**Credential continuity.** A logical write is never retried under a different credential. The SDK keeps a non-reversible in-memory fingerprint
(HMAC under a random per-process key) of the credential of the first attempt. If `tokenProvider` returns another token, throws or does not
answer within `timeoutMs` before a retry, the call stops and nothing more is sent: you get the prior `UnknownOutcomeError` (when an attempt may have been
delivered; its `cause` is a `CredentialContinuityError`) or a `CredentialContinuityError` (`prior` is the last daemon error). Their causes are
sanitized descriptions, never the token or the provider's own error. Reads may re-read the credential between retries (a failing provider is a
`ConfigurationError`), but the iterators (`iterate`) read all pages under one principal and stop with `CredentialContinuityError` when it changes.
A provider is also bounded by `timeoutMs` on every call.

The cases above are pinned by the language-neutral fixtures in [`sdks/fixtures/retry`](../fixtures/retry/README.md) (`kaiwen-sdk-retry/1`),
which the Python SDK runs through its own retry engine as well.

## Development

```sh
pnpm install                       # lifecycle scripts of dependencies are disabled (.npmrc, pnpm-workspace.yaml)
pnpm --filter @kaiwen-technologies/memory run generate          # regenerate src/generated from ../../contracts (never edit them)
pnpm --filter @kaiwen-technologies/memory run check             # check:generated, build, typecheck, all tests (works from a clean checkout without dist/; the daemon tests need KAIWEN_MEMORY_BIN)
pnpm --filter @kaiwen-technologies/memory run test:unit         # mock + fake-peer tests, no daemon needed
pnpm --filter @kaiwen-technologies/memory run test:daemon       # real daemon: KAIWEN_MEMORY_BIN=<path to a prebuilt kaiwen-memory binary>
pnpm --filter @kaiwen-technologies/memory run pack:tarball && pnpm --filter @kaiwen-technologies/memory run consumer-smoke
```

Daemon tests create a temp vault (`KAIWEN_MEMORY_DIR`, `KAIWEN_ANCHOR_DIR` in a temp dir), run `init`/`start --port <free>`, always `stop`
it in teardown, and use synthetic data only. They run the shared `contracts/conformance/cases/*.json` through `HttpCore.execute` (the SDK's retry, error mapping, credential and transport)
against the real daemon (`test/helpers/conformance.ts`); the resource layer is covered by `test/daemon/sdk.test.ts`. The `send_and_drop` steps use a
`DropTransport` (raw socket, request sent then dropped unread): a mock-level stand-in for a lost response, not a real reset after send. Tests that use a scripted transport are labelled **(mock)**.
