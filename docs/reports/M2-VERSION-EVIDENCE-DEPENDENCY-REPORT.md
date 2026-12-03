# M2 report: M1 closure, version engine, evidence registry, relations and dependency engine

> **Status:** `READY_FOR_REVIEW` · **Date:** 2026-12-03 · **Branch:** `feat/m2-version-dependency` (local only; base `8ba083f` = M1 tip, M1 history preserved; nothing pushed, merged, licensed or published) · **Remote CI: not run** (nothing was pushed), so no CI result is reported.
>
> Reference: [guide](../M1-GUIDE.md), [DEPENDENCY-ENGINE](../DEPENDENCY-ENGINE.md), [VERSION-CONTROL](../VERSION-CONTROL.md), ADRs [0019](../adr/0019-generated-openapi-json-as-the-canonical-api-artifact.md), [0020](../adr/0020-local-http-transport-and-tiny-http-evaluation.md), [0021](../adr/0021-version-evidence-relation-and-validity-model.md), [0022](../adr/0022-migration-protection-credential-files-and-token-lifecycle.md), contract [`openapi.json`](../../contracts/openapi.json).

## 1. Summary of results

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test --workspace --locked` | **242 passed, 0 failed** (+2 `#[ignore]` smoke measurements run separately) |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | clean |
| OpenAPI drift (`gen-openapi --check` and the drift test) | up to date |
| `scripts/check-doc-links.sh` | ok |
| `cargo audit --no-fetch` (69 locked crates) | no vulnerabilities or warnings **in the local advisory database loaded 2026-12-03; no fresh advisories were fetched** |
| Production end-to-end scenario (real binary, detached daemon, restart) | passes |

**Test counts.** Production **130**: memory-core 20 (engine, diff, model), memory-storage 63 (2 migration unit + 30 service + 25 M2 service + 6 migration/ACL), memory-protocol 5, memory-daemon 27 (3 transport + 19 HTTP + 5 M2 HTTP), memory-cli 15 (4 unit incl. the Win32 handle test + 9 M1 e2e + 2 M2 e2e). Spikes (reference only) **112**: storage 28, retrieval 20, integration 64. M1 had 72 production tests; all still pass.

## 2. Part A: M1 closure

### A1 Decisions (ADRs)

- **ADR-0019**: generated `contracts/openapi.json` is the canonical published artifact; Rust DTOs/annotations are the single source; drift is a failing test.
- **ADR-0020 (`tiny_http`)**: evaluated against its source. It **cannot** provide the required guarantees: it never sets a socket read timeout (`recv_timeout` only bounds how long our worker waits for a request to be handed over, not network reads), spawns an unbounded thread per busy connection, exposes no header limit and tracks no in-flight connections. Wrapping it is impossible (it owns the sockets). Axum/Hyper+Tokio was evaluated (about 40-60 extra crates, an async runtime in a deliberately synchronous daemon) and **not** chosen. Decision: a small strict transport on `std::net` (`memory-daemon/src/transport.rs`), one request per connection, real re-armed deadlines, hard limits, smuggling shapes rejected. Domain, service, storage and protocol crates were not touched; `tiny_http` is removed. Fallback if keep-alive/TLS/HTTP-2 is ever needed: Hyper behind the same `route()` function.
- ADR-0021 (M2 model) and ADR-0022 (migration, credentials, tokens) record the remaining decisions.

### A2 Remediation, each with focused regression tests

| Item | Result |
|---|---|
| Bounded header/body reads | 16 KiB header block, 64 headers, body size checked against `Content-Length` before reading; tested with a 20 KB header (431), chunked (501), duplicate length (400), oversized body (413) |
| Slow/incomplete requests | absolute deadlines: a one-byte-per-10 ms header drip ends at the deadline (408), a half-sent body is refused and nothing is created |
| Connection/resource limits | `max_connections` (default 64): excess connections get `503 QUEUE_FULL` without a thread; capacity returns after idle sockets time out (tested with a cap of 3) |
| Graceful shutdown | API, `StopHandle`, Ctrl+C/SIGTERM (foreground `serve`, `ctrlc`): accept stops, in-flight requests finish, queued writes drain, lock released. Test: writes in flight at stop are answered, every acknowledged one exists after restart. **Ctrl+C signal delivery itself is not automatically tested on Windows** (the handler calls the tested `StopHandle`) |
| Windows token-file ACL | credentials directory restricted **before** the token is written; token restricted; failure removes the file (fail closed); `doctor` re-reads the ACL (tested incl. a deliberate `Everyone:R` which is reported). **Stated plainly: this is not isolation from another process running as the same user** (message in `doctor`, ADR, docs) |
| Token rotation/invalidation | rotate (self or admin; old token dead immediately), revoke principal, offline `token reset-owner`, atomic token-file replacement, destination probed before rotating, never overwrites `--token-out`, tokens never printed (except the documented last-resort when a file write fails after rotation) |
| Authentication throttling | after 10 failures/60 s, failed attempts are delayed and answered `429`+`Retry-After`; valid tokens never blocked (tested) |
| Windows `unsafe` | one module (`memory-cli/src/detach.rs`), safe API, every call's safety argument written down, errors reported, test reads the handle flags back; no other first-party `unsafe` |
| Secrets | tests inspect logs for tokens; `doctor`, status and rotation output carry no secrets |

### A3 Migration protection

Existing vault + pending migrations: online backup into `backups/pre-migration-vN-to-vM-<ts>.kwbackup`, **verified** (manifest checksum, `integrity_check`, schema version, row counts of ten tables) or the migration is refused with the vault untouched. All pending migrations run in one transaction (a failing migration rolls back everything; the error names the backup and the restore command); applied migrations are checksum-immutable (tampered recorded checksum, edited shipped file and newer-schema vaults are refused; CRLF checkouts keep their checksum). Tested on a real M1 vault created by the M1 build (committed as a synthetic fixture): data, history, tokens and archived memories survive, the pre-migration backup restores into a working vault, and a re-open does not back up or migrate again.

### A4 Closure

All local gates and targeted regression tests pass; no critical blocker remains. **M1 is closed (accepted with remediation).** Remote CI remains outstanding and is not reported as passed. Limitations carried forward: same-OS-user isolation (unchanged), no token expiry or per-principal rate limit, no keychain/DPAPI, HTTP parser not fuzzed or externally reviewed, Ctrl+C delivery untested on Windows, Linux/macOS untested.

## 3. Part B: what was built

### Version engine
`log`, `show`, structured `diff` (fields plus bounded line diff; revision and commit forms), `blame`, immutable `tag`, safe **revert** of a memory or a commit as a **new** commit (expected-revision CAS, idempotency, structured `REVERT_CONFLICT` with nothing applied, same authorization/trust/dependency rules, never re-verifies). Branch/merge/cherry-pick/bisect/as-of retrieval are **not** implemented (M5).

### Evidence registry
Revision-bound records with kinds `user_decision`, `agent_assertion`, `tool_result`, `test_result`, `file_content`, `git_commit`, `external_source`; states `asserted`, `integrity_checked`, `verified`, `user_approved`, `rejected`; supplier (`author`, `source_kind`) and verifier (`state_by`) are separate facts. Only a **user** principal with the verify grant verifies; agents (even with a verify grant) cannot verify, approve, reject or record `user_decision`; `tool_verified` is derived from a verified tool/test result on the current revision. No URL is fetched and no tool is run. A digest or SHA alone stays `asserted`; `integrity_checked` means only that supplied bytes hash to the digest. Workspace-scoped like memories.

### Relations and dependency engine
Six relation kinds (`src KIND dst`), versioned through commits, composite-key isolation, cycles rejected, only `depends_on`/`derived_from` propagate. Deterministic, model-free engine on the indexed reverse adjacency, run **inside the write transaction**: transitive, visited-set cycle safe, bounds 500 memories / depth 16 (exceeding them **refuses the write**; the preview reports truncation). Revision-bound vs identity-level dependency semantics, semantic vs metadata-only changes, independent support and unrelated records preserved, archived dependents treated as history, protected user decisions flagged and never rewritten, evidence loss flags only when the last authorised evidence is rejected. Revalidation and rebinding as new relation revisions.

### Validity model
`status` (lifecycle), `verification`+evidence (trust) and derived `validity` (`current`/`needs_review`/`disputed`/`superseded`) are separate; the concrete rules and examples are in [DEPENDENCY-ENGINE](../DEPENDENCY-ENGINE.md) (for example: a test that passed at commit X stays a verified statement about X, is not evidence about Y, and flags what depends on X).

### Atomicity
Memory revision, evidence, relation revisions, marks, projection, FTS and the idempotency record commit in one SQLite transaction under `synchronous=FULL`; fault injection after every step (revision, index, dependency processing, operation record) leaves no trace and a retry commits exactly once. Concurrent dependency additions racing with support edits end with the invariant intact (no current dependent relies on a changed revision-bound support).

### Impact analyzer
Read-only, same engine and seed derivation as the write path, on one read snapshot; reports revisions, diff, direct/transitive dependents (reason, path, protected flag), proposed validity changes, evidence, independent support kept, unaffected edges, conflicts and limits. `state_token` is re-validated **inside** the commit: a changed closure, or a different kind of change, fails with `STALE_PREVIEW`.

### Retrieval
Default recall/list: active **and** `current`; `needs_review`/`disputed`/`superseded`/`any` explicit; direct reads and history never hidden; results carry validity marks and an evidence summary. FTS re-indexing is not needed when validity changes.

### API and CLI
36 API operations (M1: 17). New CLI: `log show diff blame revert revalidate tag evidence relation impact token`, `principal revoke`, `--impact-token`, `--validity`; JSON output everywhere; no business logic in the CLI.

## 4. End-to-end scenario

`m2_e2e::complete_version_evidence_dependency_scenario_with_daemon_restart` (real binary, detached daemon, synthetic vault): confirmed decision; dependents (token format, benchmark, plus an unrelated fact and a related neighbour); evidence (user approval, a verified test result; a bare digest stays `asserted`); impact preview (1 direct, 1 transitive, nothing written, human output checked); a stale token is refused after a late dependent is added, the fresh token is accepted; the update flags exactly the three dependents with the full path in the marks, confirmation of the decision is withdrawn, unrelated records stay current; default recall omits the flagged records while `--validity any` shows them; commit, diff (content lines), blame, tag; revert as a new commit (history intact, `unverified`); reverting the old commit conflicts (`REVERT_CONFLICT`); revalidation of a dependent; **daemon restart** and verification of head, revisions, validity, evidence, relation revisions and tags; a stale revert gives exit code 3. Also: token rotation/revocation/offline reset scenario through the CLI.

## 5. Smoke measurements (preliminary, not benchmarks)

One machine, a background job may have been running, `synchronous=FULL`: plain memory update p50 10.4 ms / p95 17.7 ms (100 sequential, in-process service); one update flagging **200 dependents**: 471 ms (about 2.4 ms per flagged memory: per-mark validity refresh and event writes); impact preview of that closure: 548 ms (per-node lookups: an N+1 pattern); chain of depth 12: 64 ms. No matrix, no repetitions, no claim against M7 targets; optimisation of the per-mark path and the preview is queued for before M7 certification.

## 6. Security findings and review notes

| Finding | Severity | Status |
|---|---|---|
| Unbounded threads / no read deadline in `tiny_http` (local DoS) | medium | closed (own transport, tests) |
| Token file ACL not explicit on Windows | low | closed (explicit ACL, doctor, fail closed); same-user limit documented |
| No token rotation/revocation | medium | closed (+ offline reset) |
| No authentication throttling | low | closed |
| Migration could run without a safety net | medium | closed |
| Agent could forge authority through relations or revert | high | closed and tested (relations, revert, evidence, revalidation) |
| Stale preview authorising a write | medium | closed (token revalidated in the transaction) |
| Hand-written HTTP parser is new code on a security boundary | medium | open: unit/integration tested, **not fuzzed/externally reviewed** (M7) |
| Pre-migration backups contain memory content in `backups/` with default permissions | low | open, documented |
| TOCTOU between service checks and the write (for example a protected record changing authority between check and commit) | low | mitigated by expected revisions on memories and relation endpoints; evidence/trust checks run on the pre-commit state |
| Same-OS-user access to token and database | accepted | unchanged |

No critical defect is known. `cargo audit` was run against the local advisory database only.

## 7. Dependencies

Removed: `tiny_http`. Added: `ctrlc 3.5.3` (memory-cli only; MIT/Apache-2.0; uses `unsafe` internally; Windows and Unix). Production dependency set otherwise unchanged (`rusqlite` bundled, `serde`, `serde_json`, `sha2`, `getrandom`, `utoipa`). 69 locked crates in the workspace.

## 8. Limitations and deferred work

Implemented-vs-deferred is listed per feature above. Not implemented by design: branches/merge/cherry-pick/bisect/as-of retrieval, transcript capture and event inbox, Context Compiler/receipts, MCP, live hooks, UI, SDKs, vectors/ANN, cloud sync, permanent erasure. Known gaps: no dirty-epoch barrier (oversized changes are refused instead), one `needs_review` mark per memory (second triggers are not recorded), no OR-groups of alternative support, no per-branch validity, evidence content is never stored (only digests), no token expiry, performance of the per-mark path, Linux/macOS and remote CI unverified, HTTP parser unfuzzed, Ctrl+C untested on Windows.

## 9. Final commit

Correction (M2 closure): the M2 branch tip reviewed by the maintainer is `b5c0828951c2f67ed8e7fcb6af7d6287284628e0`, which added this report, the ADRs and the offline `token reset-owner`. The earlier statement that the code was at `1340c05` was wrong: `1340c05` is the previous commit. The commits since the M1 base `8ba083f` are `f9dbb1b`, `1340c05`, `b5c0828`. The M2 closure commit is recorded in the CHANGELOG and the hand-off message.

## 9a. Conditional acceptance and closure items

The maintainer accepted M2 conditionally (see [ADR-0023](../adr/0023-m2-closure-conditions-and-credential-backup-policy.md)): the custom `std::net` transport is retained only under its documented limits; OR groups of alternative support are **not implemented**; oversized dependency changes stay fail-closed; propagation and preview performance (per-mark cost, preview per-node lookups) are M7 optimisation items; fuzzing, independent security review and cross-platform CI are mandatory pre-release validation.

## 10. Recommended M3 scope

1. **Durable event inbox** (separate durable acceptance from committed memory), idempotent producers, quarantine and retention (design ADR-0013/0014).
2. **Checkpoints and handoff** built on tags and commits (`checkpoint` = tag + summary), restart-safe.
3. **Deterministic Context Compiler and receipts** using validity (never emit `needs_review`/`disputed`/`superseded` as current), evidence summaries and the impact/closure queries; explicit budgets; no LLM.
4. Carry-over hardening: fuzz the HTTP parser, add the dirty-epoch barrier or batch-optimise flagging (per-mark path), run CI on Windows/Linux/macOS before acceptance, token expiry and per-principal limits, pruning policy for pre-migration backups.
5. Keep deferred: adapters and MCP (M4), branches/merge/time travel and graph expansion (M5).
