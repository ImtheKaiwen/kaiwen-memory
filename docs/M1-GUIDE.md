# Production core (M1 + M2): build, run and reference

> **Status:** M1 `READY_FOR_REVIEW` · **Date:** 2026-12-03. Describes only what exists on branch `feat/m1-production-core`. Features of later milestones (Dependency Engine, diff/revert/branches, Context Compiler, transcript capture, hook adapters, MCP, vectors, UI, SDKs, cloud sync, permanent erasure) are **not implemented**; see [ROADMAP](../ROADMAP.md).

## 1. Build and test

Requirements: Rust stable (1.99.1 was used; `rust-toolchain.toml` selects `stable`), no other tools. SQLite is compiled in (`rusqlite` `bundled`).

```powershell
cargo build --release -p memory-cli          # produces target\release\kaiwen-memory.exe
cargo test --workspace --locked              # production + spike tests
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all -- --check
cargo run -p memory-protocol --bin gen-openapi   # regenerate contracts/openapi.json (a test fails if it is stale)
```

Production crates: `memory-core` (domain model, application service, storage port), `memory-storage` (SQLite, migrations, backup/restore), `memory-protocol` (v1 DTOs, error mapping, generated OpenAPI), `memory-daemon` (loopback HTTP adapter on a strict `std::net` transport, ADR-0020), `memory-cli` (`kaiwen-memory`). The experimental crates in `spikes/` are reference material only; production never depends on them (enforced by a test).

## 2. First run

```powershell
kaiwen-memory init                  # creates the vault in %LOCALAPPDATA%\Kaiwen\Memory\ and the owner token file
kaiwen-memory start                 # detached loopback daemon; prints http://127.0.0.1:<port>
kaiwen-memory workspace create "Project Alpha"
kaiwen-memory project create backend --workspace <workspace-id>
kaiwen-memory remember --workspace <workspace-id> --title "Use SQLite" --content "WAL, synchronous FULL" --kind decision
kaiwen-memory recall sqlite --workspace <workspace-id>
kaiwen-memory stop
```

`--dir <path>` (or `KAIWEN_MEMORY_DIR`) selects another data directory. `init` refuses a directory inside a synchronised folder (OneDrive, Dropbox, iCloud, Google Drive) or a source repository unless `--allow-synced-dir` / `--allow-in-repository` is given: a live SQLite WAL database must not be synchronised file by file, and live memory must never live in the source repository.

### Data directory layout

| Path | Content |
|---|---|
| `vault.db` (+ `-wal`, `-shm`) | the SQLite vault |
| `config.json` | search normalisation and daemon limits (validated on load) |
| `credentials/owner.token` | the owner token (created exclusively; `0600` on Unix; on Windows protected by the per-user `%LOCALAPPDATA%` ACL) |
| `daemon.lock` | OS lock: one daemon or exclusive admin command per vault |
| `runtime.json` | pid and loopback address of the running daemon (no secrets), removed on shutdown |
| `logs/daemon.log` | structured JSON request log (no tokens, bodies, queries or memory content) |

## 3. CLI reference

All memory commands call the authenticated local daemon; they never open the database. Add `--json` for machine-readable output (the daemon's JSON, unmodified). Exit codes: `0` ok, `1` error, `2` usage, `3` revision conflict.

| Command | Purpose |
|---|---|
| `init [--normalization none\|turkic\|turkic_ascii] [--prefix-len N] [--port N]` | create a new vault; never overwrites one |
| `start [--port N]` / `stop` / `status` | daemon lifecycle (`stop` drains queued writes) |
| `serve` | run the daemon in the foreground |
| `doctor` | offline, read-only diagnosis: data directory and location, configuration, database, schema version, `journal_mode`, `integrity_check`, `foreign_key_check`, search index consistency, owner credential file, daemon ownership; never prints secrets or memory content |
| `workspace create <name>` / `workspace list` | |
| `project create <name> --workspace W` / `project list --workspace W` | |
| `remember --workspace W --title T [--content C \| --content-file F \| --stdin] [--project P] [--kind K] [--importance N] [--pin] [--confirmed] [--idempotency-key K]` | create a memory (one atomic commit) |
| `get <id> --workspace W` | current revision (archived included) |
| `list --workspace W [--project P] [--archived] [--limit N] [--cursor C]` | newest first, keyset pagination |
| `update <id> --workspace W --expected-revision N [--title ..] [--content ..] [--importance N] [--pin\|--unpin] ...` | updates are never blind |
| `archive <id> --workspace W --expected-revision N` | hides from default listing/recall; history kept; **not erasure** |
| `recall <query...> --workspace W [--project P] [--limit N]` | FTS5/BM25 search |
| `history <id> --workspace W [--content]` | immutable revisions, oldest first |
| `principal create <name> --kind user\|agent [--admin] [--token-out FILE]` | new principal; token shown once or written to a new file |
| `grant --workspace W --principal ID [--read] [--write] [--verify] [--admin]` | per-workspace grants |
| `backup <file>` | online backup through the daemon, or offline under the exclusive lock |
| `restore <file> --to <new dir> [--purge-ledger <file>]` | protected restore into a NEW directory with fresh credentials; the vault given by `--dir` is the required freshness reference; never overwrites a vault; applies recorded redactions; refuses a stale, diverged or unverifiable ledger |
| `session purge <id> --dry-run \| --confirm <token>` (with `--workspace`) | owner only: remove a session's events and checkpoints and block its conversation |
| `redact --workspace W [--session ID] [--memories ..] [--events ..] [--checkpoints ..] [--tags ..] --dry-run \| --confirm <token>` | owner only: replace named text everywhere it is linked ([ADR-0033](adr/0033-owner-redaction-of-immutable-history.md)) |
| `compact` | after a redaction: rebuild index and database file; refuses while a daemon runs; not forensic erasure |
| `backups list \| delete <name> --confirm <name>` | backups in the vault's own directory only |
| `--conversation <ref>` on `session purge` and `redact` | block a client conversation the session did not record (see `consent list --json`) |
| `reindex` | rebuild the search index (after changing `search.*` in `config.json`); refuses while a daemon runs |

Tokens are read from the token file (`--token-file`, default `credentials/owner.token`) or `KAIWEN_MEMORY_TOKEN`; **no option accepts a secret**. Output of stored text is sanitised: control characters, including ANSI escape sequences, are replaced so a memory cannot drive the terminal (`--json` returns exact bytes).

`remember`, `update` and `archive` always send an idempotency key (generated unless given). On `QUEUE_FULL` or `TIMEOUT` the CLI retries with the **same** key, so a retry cannot duplicate a commit.

## 4. HTTP API (v1)

Authoritative contract: [`contracts/openapi.json`](../contracts/openapi.json), generated from the Rust DTOs in `memory-protocol` (`gen-openapi`); a test fails if the checked-in file drifts. Loopback only, `Authorization: Bearer <token>` on every route except `GET /v1/health`. Errors share one body: `{"error": {"code", "message", "field"?, "expected_revision"?, "current_revision"?}}`.

| Method and path | Purpose | Notable statuses |
|---|---|---|
| `GET /v1/health` | liveness, schema version (no auth, no data) | 200 |
| `GET /v1/status` | storage status (admin) | 401, 403 |
| `POST /v1/workspaces`, `GET /v1/workspaces` | create (admin) / list granted | 201, 409 |
| `POST/GET /v1/workspaces/{ws}/projects` | | 201, 404, 409 |
| `POST /v1/workspaces/{ws}/memories` | create; `Idempotency-Key` header | 201 (200 on replay), 413, 422 |
| `GET /v1/workspaces/{ws}/memories?project_id&status&limit&cursor` | list | 400 on bad input |
| `GET/PATCH /v1/workspaces/{ws}/memories/{id}` | read / update with `expected_revision` | **409 CONFLICT** on stale revision |
| `POST /v1/workspaces/{ws}/memories/{id}/archive` | archive | |
| `GET /v1/workspaces/{ws}/memories/{id}/history?include_content` | revisions | |
| `POST /v1/workspaces/{ws}/search` | recall; the query travels in the body, never in the URL | |
| `POST /v1/principals`, `PUT /v1/workspaces/{ws}/grants/{principal}` | administration | 403 |
| `POST /v1/admin/backup`, `POST /v1/admin/shutdown` | admin | 202 on shutdown |

Other codes: `401 UNAUTHENTICATED`, `403 FORBIDDEN`, `404 NOT_FOUND` (also for workspaces the caller cannot see: indistinguishable from missing), `413 PAYLOAD_TOO_LARGE`, `415`, `422 IDEMPOTENCY_MISMATCH`, `503 QUEUE_FULL` (retry with backoff), `504 TIMEOUT` (outcome unknown: retry with the same key). Limits: body 1 MiB (configurable 1 KiB to 16 MiB), content 64 KiB, title 200 characters, query 500 characters, page size 1 to 200, 20 evidence references.

## 5. Memory model

A memory has a `kind` (`decision`, `preference`, `observation`, `proposal`, `verified_result`, `note`, `reference`), `status` (`active`/`archived`), `importance` (0-100, a retrieval hint), `pinned`, validity bounds, evidence references, and `source_kind` (who asserted it: `user` or `agent`). **Trust is separate from relevance**: `verification` is `unverified` by default; `user_confirmed` requires a user with the `verify` grant; `tool_verified` is reserved for M2 and rejected. Agent principals can only author `observation`, `proposal`, `note` and `reference`, can never confirm anything, and cannot modify or archive user-authority or confirmed records. Changing the substance of a confirmed memory withdraws the confirmation. Original content is stored byte-exact and every revision is preserved.

## 6. Storage

Schema `0001_initial.sql` (checksummed, applied in a transaction; a vault from a newer build is refused, a modified migration is refused): `meta`, `principals`, `workspaces`, `grants`, `projects`, `commits`, `memories`, `memory_revisions`, `commit_changes`, `current_state`, `operations` (idempotency/replay records), and the derived FTS5 table `memory_fts`. Identities are workspace-scoped `(workspace_id, id)`; each workspace has a linear commit chain (`seq`, `parent`); `memory_revisions`, `commits`, `commit_changes` and `operations` are immutable (triggers). `current_state` is a rebuildable projection; `memory_fts` indexes active memories only and is rebuilt by `reindex`.

Every mutation is one transaction: idempotent-replay check, expected-revision check, commit row, revision, change row, projection, index, operation record. One dedicated writer thread owns the only write connection behind a bounded queue (group commit, a SAVEPOINT per command, `synchronous=FULL`); a full queue returns `QUEUE_FULL` instead of buffering. Reads use a pool of read-only connections.

Search: FTS5 with `bm25(title weight 4, content weight 1)`, over the records the caller may receive (ADR-0041), equal scores newest revision first and then by id, parameterised and tokenised (user text is never interpreted as FTS syntax). Experimental Turkish normalisation (`search.normalization`, `search.prefix_len` in `config.json`) is off by default and requires `reindex` to change.

Backup uses the SQLite Online Backup API (consistent under concurrent writes) plus a checksummed manifest; credentials are not part of a backup. Restore creates a new vault directory with a fresh owner token and invalidates all old tokens.

## 7. Security model and limits

Enforced and tested: loopback bind only (not configurable); bearer tokens (`kwn_` + 256 random bits, stored only as SHA-256, constant-time comparison); per-principal workspace grants checked inside the shared service; non-enumerating `NOT_FOUND`; `Origin` header and foreign `Host` header refused (no CORS, no DNS rebinding); body-size limit before reading; bounded write queue and acknowledgement timeout; logs without tokens, bodies, queries or memory content; single-owner vault lock; no secrets in arguments, fixtures or output; synchronised-folder and repository location checks.

Limits you must know:

* **Same-OS-user isolation is not a strong boundary.** Any process running as your OS user can read the token file and the database. Tokens separate principals and defend against other machines, other OS users and web pages, not against local code running as you. Stronger separation (OS-protected service account, or an OS keychain/DPAPI) is future work.
* Credential files get an explicit Windows ACL (current user only; `doctor` verifies it) or 0600/0700 on Unix. **This does not isolate you from other processes running as your user**: they can read the token and the database regardless.
* The transport enforces real read deadlines and limits (a slow client holds one of at most `max_connections` threads until its deadline). The hand-written parser has not been fuzzed or externally reviewed (M7).
* No TLS (loopback HTTP only), no token expiry, no per-principal rate limit (failed authentication is throttled globally), no audit log of reads.
* Power-loss durability, Linux/macOS behaviour (CI is configured, not yet run), 1M+ records and performance certification remain unverified (M7).
* Archive is reversible history, not erasure; permanent erasure is intentionally not exposed until it can be implemented completely.
* Foreground `serve` handles Ctrl+C and SIGTERM as a graceful stop (in-flight requests finish, queued writes commit); the signal delivery itself is not automatically tested on Windows.

## 8. Tests

Production tests live in `crates/*/tests` and unit-test modules; they create temporary synthetic vaults only and never touch a real vault. Run `cargo test --workspace --locked`. The ignored smoke measurement is `cargo test -p memory-daemon --test http smoke -- --ignored --nocapture` (preliminary, not a benchmark).

## 9. M2 additions: versions, evidence, relations, validity

Design: [ADR-0021](adr/0021-version-evidence-relation-and-validity-model.md), [DEPENDENCY-ENGINE](DEPENDENCY-ENGINE.md), [VERSION-CONTROL](VERSION-CONTROL.md). Report: [M2](reports/M2-VERSION-EVIDENCE-DEPENDENCY-REPORT.md). Contract: [`contracts/openapi.json`](../contracts/openapi.json) (36 operations).

### CLI

| Command | Purpose |
|---|---|
| `log --workspace W [--memory ID] [--limit N] [--cursor C]` | commit log, newest first, with changes and events |
| `show <commit>` | one commit (reference: sequence, id, tag or `head`) |
| `diff <id> [--from N] [--to N]` / `diff --commit REF` | structured field diff with a line diff of the content |
| `blame <id>` | which revision/commit/author gave each field its current value |
| `revert <id> --to N --expected-revision R [--confirm]` / `revert --commit REF` | restore as a **new** revision / undo a commit as a new commit; `REVERT_CONFLICT` (exit 1, nothing applied) if later changes conflict |
| `revalidate <id> --expected-revision N` | confirm a `needs_review` memory is still correct |
| `tag create <name> [--commit REF]` / `tag list` | immutable named commit references |
| `evidence add <id> --kind K --reference R [--revision N] [--digest H] [--content-file F]` | attach evidence to a revision (`asserted`; `integrity_checked` if the bytes match the digest) |
| `evidence list <id> [--revision N]` | |
| `evidence verify <evidence> --state verified\|user_approved\|rejected` | user principals with the verify grant only |
| `relation add --kind K --from SRC --to DST [--track revision\|identity]` / `relation list [--memory ID] [--removed]` / `relation remove <rel>` | typed relations (`src KIND dst`; `depends_on` = src needs dst) |
| `impact <id> --proposal update\|archive\|revert\|revalidate\|revert_commit ...` | read-only preview; prints a state token |
| `update/archive/revert ... --impact-token T` | refuse with `STALE_PREVIEW` if the dependency closure moved since the preview |
| `list/recall --validity current\|needs_review\|disputed\|superseded\|any` | default `current` |
| `token rotate [--principal ID] [--token-out FILE]` / `token reset-owner` (offline) / `principal revoke <id>` | token lifecycle |

All accept `--json`. Exit codes: `0` ok, `1` error (including structured refusals), `2` usage, `3` revision conflict.

### API (additions to section 4)

`GET /v1/me`; `GET .../commits`, `GET .../commits/{ref}`, `GET .../commits/{ref}/diff`, `POST .../commits/{ref}/revert`; `GET .../memories/{id}/diff|blame|evidence`, `POST .../memories/{id}/revert|revalidate|impact|evidence`; `POST|GET .../tags`; `POST .../evidence/{id}/verify`; `POST|GET .../relations`, `DELETE .../relations/{id}`; `POST /v1/principals/{id}/rotate-token|revoke`; `validity` parameter on list and search. New error codes: `STALE_PREVIEW`, `REVERT_CONFLICT`, `SUPPORT_NOT_VALID`, `RELATION_CYCLE` (409, with an `items` list), `DEPENDENCY_LIMIT_EXCEEDED` (422), `RATE_LIMITED` (429, `Retry-After`).

### Example

```powershell
kaiwen-memory remember --workspace $W --title "Codec" --content "Use X" --kind decision --confirmed
kaiwen-memory relation add --workspace $W --kind depends_on --from $TOKEN_FORMAT --to $CODEC
kaiwen-memory impact $CODEC --workspace $W --proposal update --expected-revision 1 --content "Use Y"
kaiwen-memory update $CODEC --workspace $W --expected-revision 1 --content "Use Y" --impact-token <token>
kaiwen-memory list --workspace $W --validity needs_review      # the flagged dependents
kaiwen-memory revert $CODEC --workspace $W --to 1 --expected-revision 2   # a new revision, history intact
```

### Operating notes

* Upgrading an existing vault: the first start of a newer build backs the vault up into `backups/` (verified), then migrates in one transaction; on failure nothing changes and the error names the backup (`kaiwen-memory restore <backup> --to <new dir>`). Backups hold memory content: keep `backups/` private; they are never deleted automatically.
* Lost tokens: `kaiwen-memory stop`, then `kaiwen-memory token reset-owner`.
* Limits: 500 affected memories / depth 16 per change (larger changes are refused, previews report it); ids, evidence references (500 characters) and digests are validated; evidence content for an integrity check is capped at the memory content limit and is never stored.

## 10. M3 additions: events, sessions, context

```
event submit (--file F | --stdin) | status <id> | list | process | resolve <id> --action retry|reject
capture <file> --session S
session create [--project P] [--client-type T] | list | get|resume|reset <id> | end <id> [--interrupted]
checkpoint create --session S (--file F | --stdin) | get <id> | list
handoff <checkpoint> [--destination D]
context compile --session S [--query Q] [--profile NAME] [--budget-tokens N] [--max-bytes N]
context delta --base <context> --session S | receipt <id> | replay <id> | delivery <id> --state S
sharing show | provider <name> trusted|external|none | bind <principal> <destination> | label <memory> <label> | default <principal> <label>
```

All need `--workspace W`; add `--json` for machine output. Sessions belong to the principal that created them.

API: under `/v1/workspaces/{workspace_id}/`: `events`, `capture`, `sessions`, `checkpoints`, `sharing`, `context` (see `contracts/openapi.json`).

Event file (one object, an array, or `{"events": [...]}`):

```json
{"protocol": "kaiwen.event/0.1", "idempotency_key": "example-1",
 "event_type": "TOOL_RESULT_CAPTURED", "client": {"type": "example"},
 "source": {"kind": "manual", "ref": "example"},
 "payload": {"candidates": [{"key": "a", "title": "Synthetic fact", "content": "Example only."}]}}
```

`config.json` (all optional): `"events": {"auto_process_ms": 500, "max_pending_per_principal": 2000, "max_retained_per_workspace": 50000, "max_attempts": 3, "retention_days": 30, "checkpoint_every": 10, "idle_session_hours": 24}` and `"capture": {"allowed_roots": [], "assistant_messages": true, "tool_results": true}`. Restart the daemon after editing.

**Agents need a binding (changed at M3 closure).** An agent principal reads nothing until the owner runs `sharing bind <principal> local|<provider>`. `sharing default <principal> <label>` labels what that agent creates; without it new records stay `local_only`. `config.json` section `quotas`: `max_active_sessions_per_principal` (200), `max_sessions_per_workspace` (10000), `max_checkpoints_per_workspace` (20000), `max_receipts_per_workspace` (100000).
