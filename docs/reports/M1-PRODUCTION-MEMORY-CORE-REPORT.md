# M1 production memory core: report

> **Status:** `READY_FOR_REVIEW` · **Date:** 2026-12-03 · **Branch:** `feat/m1-production-core` (local only; nothing pushed, merged, licensed or published) · **Base:** `6fed974` (M0 closure)
>
> User/operator reference: [M1-GUIDE](../M1-GUIDE.md). Contract: [`contracts/openapi.json`](../../contracts/openapi.json).

## Closure addendum (2026-12-03)

The maintainer accepted M1 conditionally, subject to remediation. The remediation (HTTP deadlines and limits through a replacement transport after evaluating `tiny_http`, graceful shutdown, Windows token-file ACL, token rotation and revocation, authentication throttling, encapsulated `unsafe`, pre-migration backup and all-or-nothing migration) was implemented and tested on branch `feat/m2-version-dependency`; see [M2 report](M2-VERSION-EVIDENCE-DEPENDENCY-REPORT.md) section 2 and ADRs 0019-0022. **M1 is closed.** Statements below about `tiny_http`, missing read timeouts, no token rotation and the unspecified token-file ACL describe the M1 state and are superseded by that remediation. Remote CI is still outstanding.

## 1. M0 closure status

M0 is **closed and accepted under the revised architectural validation scope** ([M0-D baseline](M0-D-ARCHITECTURE-BASELINE.md), commit `6fed974`). M0-C is accepted at contract and fixture level only: no client hook is runtime-verified, the one Claude Code hook smoke test failure stays documented, real capture and context injection are mandatory M4 gates, Antigravity needs fallbacks, and same-OS-user isolation is not a strong boundary. No licence was applied (recommendation: Apache-2.0, see the baseline).

## 2. Accepted decisions applied in M1

ADR-0001 to ADR-0007 (Rust, SQLite WAL, single dedicated writer, workspace-scoped identity, idempotency, revisions), ADR-0008 (storage closure decisions), ADR-0009 to ADR-0012 (FTS5 baseline; Turkish normalisation experimental and configurable; no vectors/graph by default), ADR-0018 (production workspace and dependency policy: new production crates, spikes are reference only, no empty future crates). New in M1 without a new ADR: JSON generated from Rust types as the contract (the baseline's suggested `openapi.yaml` was replaced by a generated `openapi.json`; `DEVELOPMENT.md` updated), `tiny_http` as the HTTP server, hand-written CLI argument parser and HTTP client (zero extra dependencies). If the maintainer wants these recorded as ADRs they are small to write; none contradicts an accepted ADR.

## 3. Production architecture and files

```text
memory-core      domain model, MemoryService (all business rules), Store port      (no SQLite, no HTTP)
memory-storage   SQLite Store: migrations, writer thread, read pool, FTS5, backup/restore, doctor
memory-protocol  v1 DTOs, error mapping, utoipa OpenAPI, gen-openapi binary
memory-daemon    tiny_http loopback adapter + minimal HTTP client (used by the CLI and tests)
memory-cli       kaiwen-memory binary (thin client of the daemon; admin paths use the exclusive lock)
```

Adapters never write to the database; the CLI never opens it for memory operations. A test enforces: no production crate depends on a spike, `memory-core` has no SQLite/HTTP/OpenAPI dependency, `memory-protocol` has no storage dependency, `memory-cli` has no `rusqlite`.

Commits on the branch: `26e3cc9` (core + storage), `d23e54c` (protocol + daemon), `b916ab1` (CLI, e2e, lint clean-up); the documentation commit is the final SHA in section 11. About 11,000 lines including tests.

Notable design points: every mutation is one transaction with an in-transaction expected-revision compare-and-set; idempotent replay is decided inside the same transaction (principal- and workspace-scoped keys, request-digest mismatch detection); a failed or rejected request leaves no commit and consumes no sequence number; `QueueFull` and `Timeout` are distinct (the latter means "outcome unknown, retry with the same key"). Deviation from the plan worth knowing: the **only `unsafe` code** is two Win32 calls in `crates/memory-cli/src/detach.rs` (workspace default stays `deny`; the module opts out with a safety comment). Without it, on Windows the detached daemon inherits the caller's captured stdout pipe and any script that captures `kaiwen-memory start` output hangs until the daemon exits (found by the e2e test run).

## 4. Working CLI commands

`init`, `start`, `stop`, `status`, `serve`, `doctor`, `workspace create|list`, `project create|list`, `remember`, `get`, `list`, `update`, `archive`, `recall`, `history`, `principal create`, `grant`, `backup`, `restore`, `reindex`; global `--dir`, `--json`, `--token-file`. All exercised by the e2e tests below (`serve` implicitly, as `start` spawns it).

## 5. API endpoints (v1)

`GET /v1/health`, `GET /v1/status`, `POST|GET /v1/workspaces`, `POST|GET /v1/workspaces/{ws}/projects`, `POST|GET /v1/workspaces/{ws}/memories`, `GET|PATCH /v1/workspaces/{ws}/memories/{id}`, `POST .../archive`, `GET .../history`, `POST /v1/workspaces/{ws}/search`, `POST /v1/principals`, `PUT /v1/workspaces/{ws}/grants/{principal}`, `POST /v1/admin/backup`, `POST /v1/admin/shutdown`. 17 operations, all documented in the generated OpenAPI 3.1 document with auth, error bodies, idempotency header, pagination parameters and size limits.

## 6. Storage schema and migrations

One migration (`0001_initial.sql`, checksummed, atomic, newer-schema and tampering refused): tables `meta`, `principals`, `workspaces`, `grants`, `projects`, `commits`, `memories`, `memory_revisions`, `commit_changes`, `current_state`, `operations`, FTS5 `memory_fts`; 8 immutability triggers; workspace-scoped composite keys; per-workspace linear commit chain with parent check. Pragmas: WAL, `synchronous=FULL`, `foreign_keys=ON`, `trusted_schema=OFF`. `PRAGMA integrity_check` and `foreign_key_check` are part of `doctor`.

## 7. Test counts: production versus spike

`cargo test --workspace --locked` passes (exit 0): **184 tests, 0 failed** (plus 1 `#[ignore]` smoke measurement in the daemon, run separately).

| Group | Tests |
|---|---|
| **Production** | **72** |
| memory-core unit | 9 |
| memory-storage unit (migrations) | 2 |
| memory-storage integration (`tests/service.rs`, service over real SQLite) | 30 |
| memory-protocol unit (errors, strict requests, contract drift, contract content) | 5 |
| memory-daemon integration (`tests/http.rs`) | 14 |
| memory-cli unit (argument parser) | 3 |
| memory-cli end-to-end (`tests/e2e.rs`, real binary and detached daemon) | 9 |
| Spikes (reference only) | 112 (storage 28, retrieval 20, integration 64) |

Coverage of the required areas: init/migration, CRUD, workspace isolation (service, HTTP, CLI; foreign workspace response bodies are byte-identical to missing-workspace bodies), revision conflicts (including a 16-thread race with exactly one winner), idempotency (sequential, concurrent, cross-scope, replay after the record moved on, durable across restart), concurrency (12 writers x 25 memories: 300 commits, contiguous chain, FTS count equal), rollback by fault injection at five points of the transaction (nothing partial visible, retry commits once with the next sequence number), FTS ranking/ties/pagination/injection-shaped queries/archive filtering/Turkish experimental mode/reindex requirement, authentication failures (missing, malformed, wrong, wrong scheme, token in the query string), invalid inputs and size limits, queue backpressure over the service and over HTTP (`503`, no lost acknowledged write), daemon start/stop/single-owner/restart persistence, backup under concurrent writes then restore (fresh credentials, old token invalid, corrupt/missing-manifest rejection, never overwrites), CLI-to-daemon behaviour, terminal-escape sanitisation, secrets never on the command line or in logs.

## 8. End-to-end result

`complete_end_to_end_flow_with_daemon_restart` (temporary synthetic vault, real `kaiwen-memory` binary and detached daemon process): init, start, create workspace and project, remember, get, update (expected revision), stale update (exit code 3, nothing changed), recall (new text found, replaced text gone), list, history (original content preserved), **stop, start**, verify revision, history and search after restart, update continues the commit chain (`seq 3`), archive (hidden from recall and listing, visible on request, history keeps 4 entries), status shows `synchronous=FULL`, stop removes `runtime.json`. **Passes.**

Smoke measurement (not a benchmark; one machine, an unrelated compute-heavy job may have been running, so treat as preliminary): 300 sequential HTTP creates, `synchronous=FULL`: p50 5.2 ms, p95 7.1 ms, p99 11.6 ms (186 writes/s); 300 searches p50 2.7 ms, p95 3.1 ms. No matrix, no concurrency sweep, no claim against the M7 targets.

## 9. Security findings

Local checks: `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets --locked -- -D warnings` clean; `cargo test --workspace --locked` pass; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` clean; `scripts/check-doc-links.sh` (see section 12); `cargo audit --no-fetch` over 67 locked crates: no vulnerabilities and no warnings in the local advisory database (loaded 2026-12-03; database freshness not verified, no network fetch was made). New production dependencies since the M0-D inventory: `tiny_http 0.12.0` (HTTP server), `utoipa 5.5.0` and `utoipa-gen` (OpenAPI generation; build-time macros), `serde` derive/`serde_json` (already present); dev-only `tempfile`. A licence-text audit and `cargo deny` remain open (tool unavailable).

Design review findings and how they are handled:

| Finding | Severity | Status |
|---|---|---|
| Foreign workspace probing (existence oracle) | high | closed: non-enumerating `NOT_FOUND`, tested at three layers |
| Browser/DNS-rebinding access to the loopback API | high | closed: `Origin` and `Host` checks, no CORS, tested |
| Token or content in logs, URLs, arguments | high | closed: header-only tokens, search in POST body, templated route logging, tests inspect the log |
| Agent forging user authority or verification | high | closed in the service, tested at service, HTTP and CLI level |
| Terminal escape injection through stored content | medium | closed in human output; `--json` is byte-exact |
| Detached daemon holding the caller's stdout pipe (Windows) | medium (usability/hang) | fixed (`detach.rs`), covered by the e2e suite |
| Same-OS-user access to token file and database | accepted limitation | documented; not a strong boundary |
| No read timeout on the HTTP server (slow-body worker hold) | low (local DoS) | open, documented |
| Token file ACL on Windows relies on `%LOCALAPPDATA%` defaults | low | open, documented |
| No token rotation/revocation command, no rate limiting, no read audit log | low | open, documented (M4/M7) |

No critical defect is known.

## 10. Remaining limitations

Not implemented by design (out of M1 scope): Dependency Engine, diff/revert/branch/merge, Context Compiler and receipts, transcript capture and the durable event inbox (M3), hook adapters, MCP, client installation, vectors, advanced graph, UI, SDKs, cloud sync, permanent erasure. Unverified: Linux/macOS (the CI workflow targets all three but has not run; tests that use Windows-style example paths and the Unix-only `0600`/`process_group` branches are untested), power-loss durability, 1M+ records, performance targets, concurrent multi-daemon behaviour across machines. Operational: no automatic schema backup before a future migration (M2 must add one), `Ctrl+C` on a foreground daemon does not drain, runtime-selected port is not remembered across restarts. Details: [M1-GUIDE](../M1-GUIDE.md) section 7.

## 11. Final commit SHA

The code is at `b916ab1`; the commit that adds this report, the guide and the status updates is the branch tip, so its own SHA cannot be written inside it: read it with `git rev-parse HEAD` on `feat/m1-production-core` (it is also given in the hand-off message). No CI status is reported: nothing was pushed, so no remote CI ran.

## 12. Recommended M2 scope

1. **Version engine basics**: `diff` between revisions and commits, `revert` as a new commit (never history rewrite), commit listing per workspace; all through the existing service and API, keeping the linear chain.
2. **Evidence and dependency relations v1** (ADR-0011/0012): explicit evidence records with `tool_verified` unlocked only by a validated evidence reference, explicit dependency edges with validity filtering and stale propagation limited to depth 1, per the M0-B findings.
3. **Pre-migration safety**: automatic backup before applying a migration, migration upgrade tests from the M1 vault, token rotation/revocation command and an explicit Windows ACL for the token file.
4. **Hardening carried from M1**: HTTP read timeouts (or a small vetted server swap), graceful Ctrl+C, CI run on all three operating systems before M2 acceptance.
5. Keep deferred: event inbox and Context Compiler (M3), adapters and MCP (M4), vectors/graph (M5).
