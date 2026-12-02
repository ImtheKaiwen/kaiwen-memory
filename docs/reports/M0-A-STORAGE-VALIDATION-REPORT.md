# M0-A storage validation report

> **Status:** M0-A · **Date:** 2026-12-02 · **Disposition: `READY_FOR_REVIEW`** under the revised validation strategy (section 0). M0 itself is **not** complete. **Read sections 00 and 0 first: they supersede parts of sections 1-15.**

## 00. M0-A final closure (round 3)

> **M0-A disposition: ACCEPTED under the revised scope** (architectural feasibility and correctness), by the closure gate below. Sections 0 and 1-15 are history; where they contradict this section, **this section wins**. Performance certification stays deferred to M7; power-loss durability and production security remain unvalidated.

### 00.1 Workspace isolation fix (A1)

* **Problem:** memory ids were global, so creating an id that exists in another workspace failed while a fresh id succeeded (an existence oracle).
* **Solution (smallest correct):** identity is `(workspace, memory_id)`. Composite primary keys on `memories`, `memory_revisions`, `current_state`; composite foreign keys from revisions/changes/projection to `memories` and to the exact revision; every child row references `(commit_seq, workspace)` of its commit (`UNIQUE (seq, workspace)` on `commits`), so a row cannot belong to a different workspace than its commit; `operations` is keyed by `(workspace, principal, idempotency_key)`; the reader API became `get(workspace, id)` / `history(workspace, id)`; all write-path lookups are workspace-qualified (the earlier error-masking code was removed because the problem no longer exists by construction); `snapshot_check` gained a workspace-consistency invariant; the backup verifier compares workspace columns.
* **Regression tests (all pass):** `create_collision_is_not_an_existence_oracle` (this is the formerly ignored `known_gap_create_collision_is_still_an_existence_oracle`; it was **not suppressed or deleted**: its premise (the oracle exists) became false, so it was converted into the positive assertion that the oracle is gone and the `#[ignore]` removed), `cross_workspace_probing_is_indistinguishable_from_missing_records`, `idempotency_keys_are_scoped_by_workspace_and_principal`, `database_enforces_workspace_consistency_between_related_rows`; the index-plan test now requires workspace-qualified lookups to use indexes (an unqualified `memory_id` lookup scans, which is intended).
* **Scope of the claim:** the *storage layer* no longer leaks. The spike still has no principals/authorisation; read-path authorisation, error-code mapping, timing side channels and the table-driven production test of invariant SEC-1 (section 0.6) remain M1 work.

### 00.2 Decisions recorded (A2)

Recorded in [ADR-0008](../adr/0008-m0-a-closure-decisions.md) and ADR-0003/0005/0006: durable event acceptance vs committed acknowledgement are distinct and only commit acknowledgement was validated; linear history is sufficient; workspace-scoped identity required; production authentication/credentials/permissions need dedicated security validation; performance targets need a defined workload; retry exhaustion from legitimate revision conflicts is not silent data loss. ADRs 0002, 0003, 0005, 0006, 0007 are now **conditionally accepted**; 0001 and 0004 stay Proposed.

### 00.3 Closure gate (A3), tree clean at the closure commit

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | **Passed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Passed** |
| `cargo test --workspace --locked` | **Passed**: 27 passed, 0 failed, 0 ignored (22 storage + 3 crash + 2 backup) |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | **Passed** |
| `bash scripts/check-doc-links.sh` | **Passed** |
| Benchmark matrix | **Not repeated** (per instruction); the storage tests above include the backup-at-10k test, which exercises the changed schema end to end |
| Critical correctness defects | None known |

Unresolved and **not claimed**: power-loss durability; final performance certification (write p95 < 25 ms under a defined workload is open); transitive dependency audit; remote CI; the 100k backup and the benchmark data in this report were produced before the schema change (identity model) and were **not re-run**; the schema change adds a workspace column to keys and is expected to change absolute numbers slightly, which is one more reason certification belongs to M7.

---

## 0. Review remediation (round 2) and revised validation strategy

> The maintainer reviewed the first version of this report and requested further validation, then **reduced the M0-A scope**: M0-A establishes *architectural feasibility and correctness*, not production performance certification. Sections 1-15 below are the original report; where this section contradicts them, **this section wins**.

### 0.1 Revised validation strategy (decision of the maintainer)

* The mandatory five-repetition requirement for M0-A is **removed**. The full benchmark matrix was **not** re-run to completion; the repeated run was stopped on instruction.
* Comprehensive performance repetitions, variance analysis and the cold-read investigation are **deferred to M7** (see ROADMAP). They remain *open validation items*, not M0-A gates.
* Unmet performance targets (write p95 < 25 ms under 8/32 closed-loop clients) are **explicitly open** and, on their own, do not block M0-A. They are not relaxed: no alternative target is adopted here; a workload-specific proposal is in section 0.4 for later discussion.
* All performance numbers in this report are **preliminary contention measurements**: an unrelated compute-heavy job was running on the same machine for the whole remediation (it was never stopped or interfered with; benchmarks ran at below-normal priority). They must not be used to claim isolated-machine targets. Reproducible commands for a future idle-machine run: `scripts/run-idle-benchmarks.ps1`; load sampling: `scripts/monitor-resources.ps1`. `synchronous=FULL` was preserved in every run.

### 0.2 Repository safety and reproducibility

| Item | Result |
|---|---|
| Repository location | Relocated (copy, verified, branch/HEAD/clean tree unchanged) from a synchronised folder to `C:\work\kaiwen-memory`. The original synchronised folder was **not deleted** (deletion was blocked by a permission check) and still exists as a stale duplicate; the maintainer should delete it. No synchronisation configuration was changed. |
| Scratch data | All databases, WAL/SHM, backups and benchmark scratch lived in `%TEMP%\kaiwen-bench` (outside synchronised folders) and were deleted afterwards. The repo contains only JSON results. |
| Tested code commit | `b30b6d3f1788ddf304c3bcfe3475fdffaa6fdc78` (branch `feat/m0-a-storage-validation`). All checks below were run on a clean working tree at exactly this commit; the later documentation-only commit changes no source, test, workflow or manifest file (verified with `git diff --stat`, section 0.3). The benchmark data was produced by binaries built from `03b2b96` (backup/cold-read) and `b30b6d3` (partial repeat); the only difference between them is the benchmark driver's `--narrow` flag and per-cell result files. |
| rustc / cargo | `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1 (5f94df478 2026-08-27)`, host `x86_64-pc-windows-msvc` |
| SQLite | 3.54.1 (bundled via rusqlite 0.43.0 / libsqlite3-sys 0.40.0), reported by `sqlite_version()` |
| Dependencies | rusqlite 0.43.0, libsqlite3-sys 0.40.0, sha2 0.11.3, serde_json 1.0.154, tempfile 3.27.0 (dev); exact transitive set pinned in `Cargo.lock` |
| Toolchain pin | `rust-toolchain.toml` uses `channel = "stable"` (**not** a fixed compiler version). Reproducibility rests on `Cargo.lock` and the recorded 1.99.1. No unverified pin was added. |

### 0.3 Final local check results (commit `b30b6d3`)

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | **Passed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Passed** (no warnings) |
| `cargo test --workspace --locked` | **Passed**: 24 passed, 0 failed, 1 ignored (3 crash + 19 storage + 2 backup; the ignored test documents a known gap, section 0.6) |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | **Passed** (the task asked for plain `cargo doc --workspace --locked`; the stricter variant was run, `--no-deps` avoids documenting dependencies) |
| `bash scripts/check-doc-links.sh` | **Passed** |
| Remote CI | **Not run** (not authorised; nothing pushed) |

### 0.4 Benchmark comparison before and after (preliminary, contended)

**Before** = original single-run matrix (section 7, partly contended by desktop apps). **After** = what the remediation produced, labelled by completeness:

* **Write-phase timing was added** (queue wait, `BEGIN IMMEDIATE`, transaction execution, commit/fsync, group size) and recorded per acknowledged request.
* **Repeated runs (INCOMPLETE).** A narrowed matrix (100k records, 8 and 32 clients, 90/10 and 50/50, single and 10-record batches, plus the no-group-commit ablation) was started with 5 planned repetitions and **stopped after 20 of 45 cells** (repetitions 0-2 partial) by instruction. File: `docs/reports/data/m0-a-bench-repeat-PARTIAL-contention.json`. A first, un-narrowed 5-repetition run was stopped after ~4 hours without producing a result file (its output was lost; nothing from it is used).
* Per-cell results of the incomplete run (warm phase, 5 s, 2-3 runs per cell, mean over runs, brackets = min-max across runs; write p95 in ms):

| clients | R/W | batch | group_max | runs | write p50 | write p95 (min-max) | write p99 | writes/s (min-max) | queue wait p50 | exec p50 | commit/fsync p50 | mean group | read p95 us (min-max) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 8 | 90/10 | 1 | 32 | 3 | 9.6 | 50.5 (37-62) | 151 | 450 (357-589) | 4.2 | 1.6 | 3.3 | 4.6 | 262 (186-363) |
| 8 | 90/10 | 10 | 32 | 3 | 4890 | 6542 (144-19302) | 7632 | 55 (0-101) | 3180 | 13.5 | 12.5 | 5.2 | 789100 (395-2366410) |
| 8 | 50/50 | 1 | 32 | 2 | 16.5 | 1371 (49-2693) | 1388 | 257 (1-513) | 1.8 | 2.4 | 3.3 | 3.3 | 2523456 (200-5046713) |
| 8 | 50/50 | 10 | 32 | 2 | 23.0 | 83 (71-95) | 8358 | 45 (16-75) | 7.4 | 6.5 | 6.1 | 5.6 | 400 (333-468) |
| 32 | 90/10 | 1 | 32 | 2 | 16.5 | 202 (198-206) | 942 | 557 (402-712) | 6.8 | 4.3 | 4.4 | 20.4 | 608 (566-649) |
| 32 | 90/10 | 10 | 32 | 2 | 219 | 1365 (493-2236) | 1480 | 104 (50-159) | 50.5 | 36.5 | 139.9 | 20.6 | 1234 (762-1707) |
| 32 | 50/50 | 1 | 32 | 2 | 15.9 | 139 (84-195) | 1100 | 756 (543-969) | 4.8 | 3.9 | 4.6 | 24.3 | 498 (385-612) |
| 32 | 50/50 | 10 | 32 | 2 | 99.5 | 636 (326-945) | 1170 | 157 (156-159) | 19.4 | 27.9 | 51.0 | 20.7 | 1450 (1359-1541) |
| 32 | 50/50 | 1 | **1** | 2 | 1175 | 3740 (648-6833) | 3912 | 88 (7-169) | 1163 | 0.7 | 2.6 | 1.0 | 271196 (171-542220) |

Reading these numbers: the run-to-run spread is **huge** (e.g. 8 clients / 50-50 / single: write p95 49 ms in one run and 2,693 ms in another; read p95 0.2 ms vs 5 s). That spread is itself the main finding: the machine was too contended for the numbers to mean anything about the store. Median breakdown for the healthy runs matches the earlier diagnosis: `commit/fsync` ~3-5 ms per transaction (single request), `BEGIN IMMEDIATE` ~0.02 ms (no lock contention, one writer), `exec` ~1-4 ms, and queue wait growing with client count; group commit raised the mean group to ~20 requests at 32 clients, and the no-group-commit ablation had a 1.2 s median queue wait versus 4.8 ms with group commit (same direction as in the first run). **Integrity results of this incomplete run: 20 cells, 0 lost committed updates, 0 duplicate/unacknowledged commits, 0 partial-transaction violations, 0 stale overwrites, clean integrity_check; one cell (32 clients, 50/50, batch 10) recorded `failed_ops = 1`**: one client exhausted its 6 conflict retries on the hot set and gave up. That request was never acknowledged and never committed (`commits_added` equals `acked_commits`), so this is retry-budget exhaustion, not data loss.
* **DB-only (no queue) in the partial run:** 100k, batch 1, `synchronous=FULL`: write p50 2.7 / 2.7 / 8.7 ms across runs 0-2; batch 10: p50 62 / 31 / 96 ms with p95 up to 11.9 s. A 10-change commit at 11.9 s p95 is a machine stall, not store behaviour.
* **Contention evidence** (`docs/reports/data/m0-a-load-during-bench.csv`, 2,125 samples, 15:48-19:45 UTC, every 5 s): free RAM min 0.1 GB, mean 1.9 GB; disk-busy sample mean ~20 % with extreme spikes; the CPU column is unusable (the counter stayed at 0) and the disk column contains values above 100, so this file only shows memory pressure reliably. The cold-read traces below show single `COMMIT`s taking 1-11 s.

**Target status:** exact-read p95 < 10 ms: met in the original warm run; **not demonstrated under contention**. Write p95 < 25 ms: **open** (met single-client in the first run, not met with 8/32 clients in either run). **Proposed workload-specific alternative (for discussion, not adopted):** keep < 25 ms p95 for a *single interactive agent* (1 client, think time >= 100 ms), add a separate *throughput* target for the writer (>= 500 acknowledged commits/s at group size ~20 with 32 clients) and a *queue-wait* bound (p99 < 250 ms at the declared load), because with one fsync-bound serial writer latency is `queue wait + transaction + fsync`, so p95 under N closed-loop clients scales with N by construction (Little's law). Trade-off: group commit and larger groups raise throughput but add latency to the first request of a group; per-scope parallel writers (several databases) would cut latency at the cost of cross-scope atomicity; weakening `synchronous` is rejected.

### 0.5 Cold-read investigation (reproduction attempted; cause NOT established)

`bench coldread` reran the cold phase of the original outlier cell 5 times plus 4 controlled variants (5 runs each, per-event traces; file `docs/reports/data/m0-a-coldread.json`; variants: A original = 100k/32 clients/90-10/batch 10; B reads only; C one client; D = A with the OS file cache primed by a sequential read; E = A at 10k).

| Variant | read p95 per run (ms) | reads > 10 ms per run | observation |
|---|---|---|---|
| A original | 116, 1439, 8.4, 549, 535 | 39, 14, 9, 41, 33 | reproduced in 4 of 5 runs (>=100 ms), same order or worse than the original 448 ms |
| B reads only (no writer) | 0.76, 0.52, 0.55, 1.2, 0.73 | 465, 810, 1029, 742, 251 | **no writes at all, yet reads stall** (max 31 ms-4.8 s) |
| C one client | 0.09, 0.08, 0.22, 0.19, 0.10 | 0 | never slow |
| D OS cache primed | 11152, 0.9, 0.7, 11.0, 0.6 | 29, 14, 10, 17, 6 | still slow in 2 of 5: not only file-cache misses |
| E 10k records | 36064 (once), 0.5, 0.3, 0.5, 0.5 | 29, 16, 7, 13, 9 | rare; size-dependent |

What the traces show: (1) outliers occur **without** concurrent writes (B), so a write/checkpoint path alone cannot be the cause; (2) they never occur with 1 client, so they need many threads; (3) priming the OS cache does not remove them; (4) in A/D several runs have slow reads clustered at ~1.0-1.7 s after phase start and the same runs contain single commits of 0.8-11 s (`max commit` 830 ms to 11.2 s), i.e. the whole process stalls together; (5) the machine had ~2 GB free RAM and a heavy background job. **Conclusion:** the stalls are best explained by host contention (CPU scheduling of 32 below-normal-priority threads and memory/disk pressure from the background job), not by the storage design; this is *not proven*: the OS cache cannot be dropped without extra privileges, and no idle-machine run exists. The 448 ms figure from the first run is therefore **unexplained but reproducible under contention**. Remaining work is deferred to M7 (idle machine, cache-dropping, repetitions).

### 0.6 Security review

* **Cross-workspace existence leakage (fixed in the spike where possible).** Before: updating a record of another workspace returned `ScopeMismatch`, distinguishable from a missing record. Now the update/stale-revision paths treat a foreign record exactly like a missing one (`Conflict { expected, actual: None }`) and never reveal the foreign revision; a create that collides with a foreign id returns `Conflict { None, None }`. Test: `cross_workspace_probing_is_indistinguishable_from_missing_records` (passes).
* **Known remaining gap (documented, test ignored).** The spike uses a **global id namespace**, so a create that collides with a foreign id fails while a fresh id succeeds: still an existence oracle. Test `known_gap_create_collision_is_still_an_existence_oracle` (ignored, documents the gap). The spike has no principals/authorisation, and `Reader::get` has no scope parameter; scope enforcement on reads is out of M0-A scope.
* **Required production invariant SEC-1:** for any principal and any object outside that principal's authorised scope, *every* operation (read, update, link, history, diff, revert, erase, receipts, preview/impact, idempotency lookups) must return outcomes indistinguishable from the same operation on a non-existent object: identical error code and fields, no foreign counts or revision numbers, and no distinguishable timing class beyond noise. Identifiers must be scoped by workspace (composite key `(workspace, id)`) or server-generated opaque ids so that creates cannot collide across scopes; idempotency keys stay scoped by principal (already true). **Required test (M1):** a table-driven test that runs every operation against {foreign object, missing object} for a second principal and asserts equal results, plus the currently ignored create-collision test made active and passing.
* **Dependency audit status:** only the **direct** dependencies' licences were inspected (read from their `Cargo.toml`: MIT or MIT/Apache-2.0; SQLite is public domain). The **transitive dependency set was not audited** (no `cargo deny`/`cargo audit`; `cargo metadata` hung and was abandoned), so licence and advisory auditing of transitive crates **remains outstanding**. No external service or paid dependency was added.
* Other findings S-2 to S-4 (synced-folder heuristic is not a boundary; repository was in a synchronised folder, now moved; public repo without licence) stand; S-3 is **resolved** by the relocation except for the stale synchronised-folder duplicate.

### 0.7 Backup and restore at 10,000 and 100,000 records (concurrent writes, verified)

Method: a live vault of N synthetic records; 8 clients write continuously; after 3 s the Online Backup API copies the database in one step (one read snapshot) while clients keep writing for 3 more seconds; the backup file is copied into an isolated directory (the "restore") and verified read-only against the live database. Because history tables are immutable, the restore must equal the live database **restricted to commits <= the backup's head commit (the snapshot boundary H)**; writes after H are reported separately and are never expected in the backup. Verification checks: structural invariants in one snapshot (revision/projection agreement, contiguous revisions and commits, every commit has change and operation records), `integrity_check`, `foreign_key_check`, SHA-256 of every revision and projection row against its content, row-level two-way `EXCEPT` comparison of memories, commits, revisions, change records and operation records against live `<= H`, projection equality for records untouched since H, and an idempotency probe (sampled restored keys re-submitted with a different payload must be rejected). Nothing outside `%TEMP%` was touched. Files: `m0-a-backup-10000.json`, `m0-a-backup-100000.json`.

| | 10,000 records | 100,000 records |
|---|---|---|
| Snapshot boundary H (head commit in backup) | 61 | 2,585 |
| Backup counts: memories / revisions / commits / change records / operations / current_state | 10,000 / 10,021 / 61 / 10,021 / 61 / 10,000 | 100,000 / 102,185 / 2,585 / 102,185 / 2,585 / 100,000 |
| Live counts restricted to `<= H` | identical | identical |
| Live head when verified; **commits after H (not in backup)** | 280; 219 | 6,739; 4,154 |
| Revisions after H; records whose projection moved after H | 219; 215 | 4,154; 3,985 (expected to differ, correctly excluded) |
| Mismatching rows (backup-only / live-only), content-hash failures | 0 | 0 |
| `integrity_check`, `foreign_key_check`, invariant violations | clean | clean |
| Idempotency keys probed / enforced after restore | 61 / 61 | 200 / 200 |
| Backup duration, backup size | 5.95 s (contended), 31 MB | 2.12 s, 320 MB |
| Verification duration | 0.3 s | 4.5 s |
| Live WAL size after run | 7.1 MB | 78.3 MB (readers pin WAL frames during the copy) |
| Write p95 pre / during / post backup (ms) | 2744 / 1696 / 1140 (heavily contended, 9-26 writes/s) | 30.7 / 12.0 / 28.8 (727 / 859 / 781 writes/s) |
| **Result** | **verified OK** | **verified OK** |

Automated equivalents: `backup_of_10k_records_under_concurrent_writes_restores_exactly_to_its_boundary` and `verification_detects_a_tampered_backup` (the verifier fails when a restored row is altered). Limits: the idempotency check proves records are *enforced*, not that a replay returns the original receipt at scale (replay of exact payloads is covered by the small-scale test); no interrupted-backup, no disk-full, no crash-during-backup scenario; no blob manifest (no blobs yet); backup writes did not slow in the 100k run (at one-step copy of 320 MB the writer was not blocked, WAL grew instead).

### 0.8 Documentation audit

All 24 documents are now fully read. The cross-document audit is in `docs/reports/M0-A-DOC-AUDIT.md` (19 findings across the six requested axes; none contradicts a baseline decision outright). The items needing maintainer direction: **A1** two acknowledgement semantics (durable intake vs commit) while only commit acknowledgement behind an in-memory queue was validated, **B1/SEC-1** scoped identifiers, **C1** linear-only history vs "DAG-anticipating" schema, **E1** same-user credential files do not separate agents, **F2** undefined baseline load model. No canonical document was edited.

### 0.9 Updated disposition

**M0-A: `READY_FOR_REVIEW`** under the revised gate (architectural feasibility and correctness). Correctness gates are met: transaction, concurrency, conflict, idempotency, atomicity, crash (process-level), queue, and backup/restore validation up to 100k records all pass; no critical data-integrity or security defect is known. **Open validation items (do not block M0-A by maintainer decision, deferred to M7):** write p95 target under concurrency; isolated-machine performance repetitions and variance; cold-read cause; power-loss durability; 1M+/10M records, 128 clients, 10/90 mix; transitive dependency licence/advisory audit; remote CI on Windows/Linux/macOS; durable-intake kill test (A1); SEC-1 production test. M0 itself remains incomplete.

---

## 1. Executive summary

A Rust + SQLite (WAL, `synchronous=FULL`) single-writer / multi-reader spike was built under `spikes/storage-validation/` and exercised by 21 automated tests plus a 25-cell synthetic benchmark matrix (10k and 100k records, 1/8/32 clients, 90/10 and 50/50 read/write, single and batched writes, cold and warm phases).

* **Correctness: no defect found.** Across the matrix 235,357 acknowledged changes were verified individually against the database: 0 lost committed updates, 0 duplicate/unacknowledged commits, 0 partial-transaction invariant violations, 0 stale-revision overwrites, 0 failed operations, clean `integrity_check`/`foreign_key_check`. Stale updates are rejected, retries are idempotent, injected faults at every step roll back completely, process kills lose no acknowledged write, backup taken under write load restores and verifies.
* **Read target met:** exact-read p95 < 10 ms in all warm cells (max 3.5 ms). One cold phase showed a 448 ms read p95 outlier whose cause was not established (section 7).
* **Write target NOT met under concurrency:** single-write p95 < 25 ms holds for 1 client (about 4.2 ms) but not for 8 or 32 closed-loop clients (26.8 ms to 372 ms). Durability was not weakened. The cause is a serial writer with ~2.7 ms of fsync per transaction plus queue wait (section 7).
* Seven ADRs are written as **Proposed**; none is accepted. No licence is applied.
* Not verified: power-loss durability, 1M/10M records, 128 clients, 10/90 mix, Linux/macOS, remote CI (nothing was pushed).

## 2. Implemented scope

| Item | Location |
|---|---|
| Cargo workspace (1 spike crate; no empty crates) | `Cargo.toml`, `rust-toolchain.toml` |
| Spike library: schema, store, synthetic generator, RSS shim | `spikes/storage-validation/src/` |
| Crash helper process, benchmark driver | `src/bin/crash_child.rs`, `src/bin/bench.rs` |
| Tests (storage scenarios, crash recovery) | `spikes/storage-validation/tests/` |
| Proposed ADRs 0001-0007 | `docs/adr/` |
| CI (fmt, clippy, tests, rustdoc, doc links) | `.github/workflows/ci.yml`, `scripts/check-doc-links.sh` |
| Raw benchmark data | `docs/reports/data/m0-a-bench.json` |

**Deviation from the proposed layout:** `crates/memory-core` was *not* created. The production core is an M1 deliverable, an empty crate would be a placeholder, and the spike's store is explicitly not production code (AGENTS.md: no placeholder modules, no second source of truth). `tests/` at the root was also omitted (tests live with the spike crate). `.github/workflows/` contains only the one workflow that matches existing code; no benchmark workflow exists (benchmarks are local, manual).

Out of scope and not done: MCP, hooks, Context Compiler, graph, vectors, branches/merge, UI, SDKs, sync, publishing, client config changes.

## 3. Repository inspection results

| Check | Result |
|---|---|
| Documents | 24/24 present: 8 root (`AGENTS`, `CHANGELOG`, `CONTRIBUTING`, `CURRENT-STATE`, `INSTALL`, `README`, `ROADMAP`, `SECURITY`) + 16 under `docs/`. All read; storage-relevant ones (ARCHITECTURE, DATA-MODEL, CONCURRENCY, VERSION-CONTROL, REQUIREMENTS, SECURITY-AND-PRIVACY, TESTING, DEVELOPMENT, RESEARCH, ROADMAP, CURRENT-STATE) read in full; others read in part (long lines of CONTEXT-COMPILER, DEPENDENCY-ENGINE, INTEGRATION-SPEC, MEMORY-LIFECYCLE, RETRIEVAL were truncated at 600 characters/line and UI-AND-UX was only partly read). |
| Git | The directory was **not** a git repository (no `.git`, no commits, no remote). `git init -b main` was run in place (no nested repo) and branch `feat/m0-a-storage-validation` created. No remote configured. |
| GitHub | `gh` is authenticated. `ImtheKaiwen/kaiwen-memory` exists, is **PUBLIC**, empty (no default branch), no licence. The remote was not added locally and nothing was pushed (no authorisation). |
| Toolchain | rustc/cargo 1.99.1 (stable, MSVC host `x86_64-pc-windows-msvc`); VS 2022 Community and Build Tools installed (MSVC 14.44); Git's `link.exe` precedes MSVC on the Git Bash PATH but rustc locates MSVC itself and builds work. |
| Machine | Windows 11 Home 10.0.26200; Intel Core i5-12450H (8 cores / 12 threads); 15.7 GB RAM; CT1000P3 NVMe SSD (consumer, QLC-class, no power-loss protection known); ~103 GB free of ~1 TB. Other desktop apps were running during benchmarks (not a quiesced machine). |
| Existing changes | None to preserve; the 24 documents were untouched except those listed in section 13. |

## 4. Architecture decisions

Seven ADRs, all **Proposed**: [0001 Rust core](../adr/0001-rust-memory-core.md), [0002 SQLite](../adr/0002-sqlite-canonical-persistence.md), [0003 single writer/readers](../adr/0003-single-writer-multiple-readers.md), [0004 model-independent local-first](../adr/0004-model-independent-local-first-core.md), [0005 storage location](../adr/0005-storage-location-and-sync-separation.md), [0006 version history + projection](../adr/0006-transactional-version-history-and-projection.md), [0007 durability and backup](../adr/0007-crash-durability-and-backup.md). Alternatives, trade-offs and reversal conditions are in each ADR and are not repeated here.

## 5. Dependency evaluation

| Crate | Version (Cargo.lock) | Licence (from its Cargo.toml) | Purpose |
|---|---|---|---|
| rusqlite (features `bundled`, `backup`) | 0.43.0 | MIT | SQLite binding |
| libsqlite3-sys (transitive) | 0.40.0 | MIT | bundles **SQLite 3.54.1** (reported by `sqlite_version()`) |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | request digests, content hashes |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | stored receipts, benchmark output |
| tempfile (dev only) | 3.27.0 | MIT OR Apache-2.0 | test directories |

Versions were the latest stable on crates.io on 2026-12-02. Transitive dependencies were **not** licence-audited (`cargo metadata` hung and `cargo-deny`/`cargo-audit` were not run); SQLite is public domain. `cargo tree -e normal` shows no HTTP/TLS crates. No async runtime was added: the writer is a plain OS thread (SQLite never runs on a Tokio worker). Random numbers use a 10-line SplitMix64 and percentiles are computed directly, to avoid dependencies. The only `unsafe` is a ~20-line `K32GetProcessMemoryInfo` FFI shim in `rss.rs` (spike-only; workspace default is `unsafe_code = "deny"`).

**Toolchain pinning:** `rust-toolchain.toml` uses `channel = "stable"`. Pinning `1.99.1` made rustup install a second toolchain which failed on this machine (rename error, partial install) and was rolled back. Reproducibility currently rests on the committed `Cargo.lock` (CI uses `--locked`) and the recorded version 1.99.1; a pinned channel is recommended once CI is green.

**Licence recommendation (not applied; maintainer decision):** Apache-2.0 (explicit patent grant, contributor-friendly, common for infrastructure), or the Rust-ecosystem convention MIT OR Apache-2.0. Avoid copyleft unless a hosted-service concern justifies AGPL. Note: the GitHub repository is public with no licence, which defaults to all rights reserved; add `LICENSE` and notices before inviting contributions (CONTRIBUTING.md already says this).

## 6. Experimental schema and concurrency design

Schema (user_version 1; see `src/schema.rs`): `memories`, `commits` (linear: `UNIQUE parent_seq`, `CHECK parent = seq-1`), `memory_revisions` (immutable, PK `(memory_id, rev)`), `commit_changes` (create/update with before/after revision CHECKs and FK to the exact revision), `current_state` (projection with FK to its revision; index `(workspace, commit_seq)`), `operations` (idempotency: PK `(principal, idempotency_key)`, digest, stored receipt). Triggers forbid UPDATE/DELETE on revisions, commits, commit_changes and operations.

Write protocol (one transaction, `BEGIN IMMEDIATE`, one SAVEPOINT per request): replay check by `(principal, key)` (same digest returns stored receipt, different digest = `IdempotencyMismatch`) → validate every expected revision (`Conflict`/`ScopeMismatch`) → commit row → revisions → change records → projection → operation record → outer COMMIT → only then acknowledge. Fault points exist after each step; two crash points sit before and after COMMIT.

Concurrency: dedicated writer thread; bounded `sync_channel` (capacity 256 in benchmarks); `QueueFull`/`EnqueueTimeout` = not admitted, `AckTimeout` = unknown outcome, retry with the same key; group commit up to 32 requests per transaction; per-thread read-only connections (`query_only`, FK on, `trusted_schema=OFF`); `PRAGMA journal_mode=WAL`, `synchronous=FULL`, 5 s busy timeout; checkpoints executed on the writer thread; online backup through a separate read connection.

## 7. Benchmark methodology and actual results

Method: synthetic records (deterministic SplitMix64, seed `0xC0FFEE`, ~1 KiB median content: 25% 256-512 B, 50% 768-1280 B, 20% 1280-2048 B, 5% 2048-4096 B); 4 workspaces; closed-loop clients with **no think time**; reads are exact lookups by id; a write first reads the current revision (that read is not counted in the read metrics) then sends an expected-revision update; 5% of write targets come from a 100-record hot set to provoke genuine conflicts (retried up to 6 times, each counted). Batched = 10 distinct records in one commit. **Release build**, one child process per cell (so peak memory is per cell), database copied from a freshly populated base file in `%TEMP%\kaiwen-bench` (outside synchronised folders). **Cold** = fresh process and fresh SQLite connections, 3 s measured; the OS file cache was **not** dropped, so "cold" is process-cold only. Then 1 s unreported warm-up, then **warm** = 5 s measured. One run per cell: **no repetitions, so run-to-run variance is unknown**; several results (e.g. 100k/1 client/50-50/single reading 2.2 ms p95 versus 0.12 ms at 10k) are likely to include OS-cache and checkpoint effects and should be treated as indicative. Total runtime 439 s. Environment: section 3; SQLite 3.54.1; rusqlite 0.43.0; machine not quiesced. Raw data: `docs/reports/data/m0-a-bench.json` (includes per-phase counts, memory, sizes, verification).

### 7.1 Database-only (no queue, one thread, 5 s)

`NORMAL`/`OFF` rows are **diagnostic only** (they show how much latency is fsync) and are not options.

| synchronous | records | batch | write p50 ms | p95 | p99 | writes/s (requests) | exact read p50 us | p95 us | p99 us | db MB | WAL MB |
|---|---|---|---|---|---|---|---|---|---|---|---|
| FULL | 10000 | 1 | 2.74 | 4.20 | 16.04 | 305.2 | 7 | 16 | 32 | 36 | 4.2 |
| FULL | 10000 | 10 | 4.69 | 22.90 | 28.46 | 153.6 | 7 | 14 | 25 | 49 | 4.4 |
| NORMAL (diagnostic) | 10000 | 1 | 0.17 | 1.30 | 78.76 | 500.2 | 7 | 14 | 27 | 38 | 4.2 |
| NORMAL (diagnostic) | 10000 | 10 | 2.15 | 93.13 | 118.94 | 99.6 | 7 | 14 | 25 | 43 | 4.4 |
| OFF (diagnostic) | 10000 | 1 | 0.15 | 1.08 | 2.87 | 1786.2 | 7 | 14 | 25 | 55 | 4.2 |
| OFF (diagnostic) | 10000 | 10 | 1.94 | 5.37 | 7.39 | 366.8 | 7 | 15 | 26 | 73 | 4.4 |
| FULL | 100000 | 1 | 8.77 | 34.38 | 51.14 | 70.6 | 10 | 22 | 32 | 316 | 4.2 |
| FULL | 100000 | 10 | 4.80 | 28.83 | 31.67 | 144.4 | 10 | 22 | 30 | 331 | 4.4 |
| NORMAL (diagnostic) | 100000 | 1 | 0.18 | 0.98 | 17.62 | 1303.6 | 10 | 23 | 46 | 334 | 4.2 |
| NORMAL (diagnostic) | 100000 | 10 | 2.13 | 110.05 | 125.00 | 95.0 | 10 | 22 | 30 | 326 | 4.4 |
| OFF (diagnostic) | 100000 | 1 | 0.18 | 0.97 | 3.00 | 1772.6 | 10 | 22 | 33 | 338 | 4.2 |
| OFF (diagnostic) | 100000 | 10 | 2.05 | 6.80 | 7.72 | 326.4 | 10 | 22 | 32 | 358 | 4.4 |

### 7.2 Queue path, warm phase (reads: exact lookups; writes: acknowledged commit latency including queue wait)

| records | clients | R/W | batch | group_max | read p50 us | read p95 us | read p99 us | reads/s | write p50 ms | p95 ms | p99 ms | write req/s | changes/s | conflicts | retries | failed | peak WS MB | db MB | WAL MB |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 10000 | 1 | 90/10 | 1 | 32 | 14 | 94 | 125 | 2521.1 | 2.83 | 4.24 | 16.11 | 285.3 | 285.0 | 0 | 0 | 0 | 11 | 37 | 4.2 |
| 10000 | 1 | 90/10 | 10 | 32 | 15 | 95 | 126 | 1196.0 | 4.90 | 25.10 | 28.34 | 146.9 | 1469.0 | 0 | 0 | 0 | 13 | 57 | 4.4 |
| 10000 | 1 | 50/50 | 1 | 32 | 44 | 118 | 178 | 316.9 | 2.84 | 4.25 | 15.94 | 296.3 | 296.0 | 0 | 0 | 0 | 10 | 38 | 4.2 |
| 10000 | 1 | 50/50 | 10 | 32 | 80 | 326 | 5822 | 42.7 | 14.59 | 54.61 | 104.79 | 45.3 | 453.0 | 0 | 0 | 0 | 11 | 46 | 4.4 |
| 10000 | 8 | 90/10 | 1 | 32 | 20 | 133 | 219 | 2688.2 | 23.09 | 62.13 | 77.49 | 291.1 | 291.0 | 0 | 0 | 0 | 14 | 37 | 4.4 |
| 10000 | 8 | 90/10 | 10 | 32 | 28 | 213 | 1446 | 943.6 | 55.39 | 113.50 | 129.91 | 107.1 | 1071.0 | 40 | 40 | 0 | 16 | 51 | 5.3 |
| 10000 | 8 | 50/50 | 1 | 32 | 63 | 232 | 407 | 774.8 | 8.05 | 26.84 | 38.61 | 789.6 | 790.0 | 3 | 3 | 0 | 15 | 47 | 4.4 |
| 10000 | 8 | 50/50 | 10 | 32 | 87 | 246 | 430 | 278.4 | 17.49 | 44.90 | 52.21 | 289.7 | 2897.0 | 93 | 93 | 0 | 20 | 81 | 5.3 |
| 10000 | 32 | 90/10 | 1 | 32 | 51 | 317 | 540 | 5705.8 | 38.27 | 93.75 | 104.02 | 631.8 | 632.0 | 9 | 9 | 0 | 25 | 52 | 4.9 |
| 10000 | 32 | 90/10 | 10 | 32 | 57 | 411 | 1130 | 1429.9 | 158.54 | 192.04 | 215.85 | 171.1 | 1711.0 | 222 | 222 | 0 | 26 | 61 | 7.0 |
| 10000 | 32 | 50/50 | 1 | 32 | 93 | 376 | 586 | 688.9 | 36.42 | 93.29 | 125.41 | 699.1 | 699.0 | 7 | 7 | 0 | 19 | 45 | 5.0 |
| 10000 | 32 | 50/50 | 10 | 32 | 157 | 623 | 1326 | 379.3 | 67.11 | 75.40 | 85.84 | 396.2 | 3962.0 | 518 | 518 | 0 | 30 | 100 | 7.1 |
| 100000 | 1 | 90/10 | 1 | 32 | 18 | 102 | 164 | 2437.8 | 2.87 | 4.38 | 18.55 | 276.7 | 277.0 | 0 | 0 | 0 | 11 | 321 | 4.2 |
| 100000 | 1 | 90/10 | 10 | 32 | 22 | 760 | 5966 | 338.6 | 14.21 | 65.91 | 93.16 | 44.5 | 445.0 | 0 | 0 | 0 | 11 | 324 | 4.4 |
| 100000 | 1 | 50/50 | 1 | 32 | 81 | 2234 | 5865 | 101.2 | 8.46 | 17.00 | 44.25 | 90.6 | 91.0 | 0 | 0 | 0 | 9 | 316 | 4.2 |
| 100000 | 1 | 50/50 | 10 | 32 | 70 | 194 | 415 | 129.2 | 5.15 | 32.02 | 34.98 | 127.0 | 1270.0 | 0 | 0 | 0 | 12 | 341 | 4.4 |
| 100000 | 8 | 90/10 | 1 | 32 | 40 | 234 | 1781 | 6849.4 | 7.85 | 29.45 | 32.88 | 745.3 | 745.0 | 0 | 0 | 0 | 16 | 331 | 4.5 |
| 100000 | 8 | 90/10 | 10 | 32 | 38 | 374 | 5575 | 699.5 | 66.00 | 149.02 | 184.44 | 83.2 | 832.0 | 6 | 6 | 0 | 16 | 336 | 5.7 |
| 100000 | 8 | 50/50 | 1 | 32 | 101 | 2238 | 6363 | 254.8 | 25.73 | 68.17 | 84.59 | 262.4 | 262.0 | 0 | 0 | 0 | 12 | 320 | 4.4 |
| 100000 | 8 | 50/50 | 10 | 32 | 122 | 393 | 1039 | 198.9 | 22.73 | 60.41 | 68.74 | 216.6 | 2166.0 | 19 | 19 | 0 | 18 | 359 | 5.7 |
| 100000 | 32 | 90/10 | 1 | 32 | 60 | 551 | 5369 | 4068.0 | 50.00 | 164.43 | 208.80 | 446.2 | 446.0 | 3 | 3 | 0 | 26 | 329 | 4.8 |
| 100000 | 32 | 90/10 | 10 | 32 | 119 | 653 | 1141 | 956.7 | 247.97 | 338.44 | 339.85 | 112.6 | 1126.0 | 42 | 42 | 0 | 26 | 332 | 7.5 |
| 100000 | 32 | 50/50 | 1 | 32 | 151 | 500 | 727 | 1366.1 | 15.34 | 46.24 | 49.79 | 1393.1 | 1393.0 | 5 | 5 | 0 | 21 | 347 | 4.8 |
| 100000 | 32 | 50/50 | 10 | 32 | 176 | 3460 | 13098 | 105.5 | 274.96 | 327.62 | 350.56 | 104.0 | 1040.0 | 37 | 37 | 0 | 25 | 342 | 7.2 |
| 100000 | 32 | 50/50 | 1 | 1 | 80 | 1044 | 11763 | 103.8 | 295.52 | 371.62 | 409.23 | 112.4 | 112.0 | 1 | 1 | 0 | 17 | 317 | 4.2 |

Peak working set is the per-cell process peak (all cells 9-30 MB; idle working set after open about 6 MB; working set, not exact RSS; the 50 MB idle-RSS target relates to the future daemon and is not validated). Database size after run is ~316-359 MB for 100k records (~3.2 KB/record including revisions and the content-duplicating projection).

### 7.3 Cold versus warm (read p95 us, write p95 ms)

| records | clients | R/W | batch | cold read p95 | warm read p95 | cold write p95 | warm write p95 |
|---|---|---|---|---|---|---|---|
| 10000 | 1 | 90/10 | 1 | 95 | 94 | 4.33 | 4.24 |
| 10000 | 1 | 90/10 | 10 | 95 | 95 | 22.11 | 25.10 |
| 10000 | 1 | 50/50 | 1 | 118 | 118 | 4.38 | 4.25 |
| 10000 | 1 | 50/50 | 10 | 154 | 326 | 22.83 | 54.61 |
| 10000 | 8 | 90/10 | 1 | 143 | 133 | 62.78 | 62.13 |
| 10000 | 8 | 90/10 | 10 | 194 | 213 | 130.22 | 113.50 |
| 10000 | 8 | 50/50 | 1 | 204 | 232 | 25.55 | 26.84 |
| 10000 | 8 | 50/50 | 10 | 220 | 246 | 42.96 | 44.90 |
| 10000 | 32 | 90/10 | 1 | 293 | 317 | 35.50 | 93.75 |
| 10000 | 32 | 90/10 | 10 | 646 | 411 | 491.66 | 192.04 |
| 10000 | 32 | 50/50 | 1 | 363 | 376 | 93.36 | 93.29 |
| 10000 | 32 | 50/50 | 10 | 567 | 623 | 68.46 | 75.40 |
| 100000 | 1 | 90/10 | 1 | 94 | 102 | 4.19 | 4.38 |
| 100000 | 1 | 90/10 | 10 | 384 | 760 | 85.86 | 65.91 |
| 100000 | 1 | 50/50 | 1 | 5447 | 2234 | 74.13 | 17.00 |
| 100000 | 1 | 50/50 | 10 | 268 | 194 | 31.40 | 32.02 |
| 100000 | 8 | 90/10 | 1 | 269 | 234 | 30.41 | 29.45 |
| 100000 | 8 | 90/10 | 10 | 290 | 374 | 146.04 | 149.02 |
| 100000 | 8 | 50/50 | 1 | 3349 | 2238 | 97.51 | 68.17 |
| 100000 | 8 | 50/50 | 10 | 373 | 393 | 59.45 | 60.41 |
| 100000 | 32 | 90/10 | 1 | 399 | 551 | 86.36 | 164.43 |
| 100000 | 32 | 90/10 | 10 | 448027 | 653 | 2043.77 | 338.44 |
| 100000 | 32 | 50/50 | 1 | 405 | 500 | 47.23 | 46.24 |
| 100000 | 32 | 50/50 | 10 | 1322 | 3460 | 280.56 | 327.62 |
| 100000 | 32 | 50/50 | 1 | 10475 | 1044 | 1760.81 | 371.62 |

### 7.4 Interpretation (measured facts first, then explanation)

* Reads: warm exact-read p95 ranges 94 us to 3.5 ms (target < 10 ms). **Met** in all warm cells. The cold phase of `100000/32/90-10/batch 10` shows a 448 ms read p95 (and the `100000/32/50-50/group_max=1` cold phase 10 ms): the cause is **not established** (candidates: OS file-cache misses at process start, checkpoint/IO contention, other desktop activity); the same cells are fast when warm. It should be investigated before any read-latency claim for cold start.
* Writes: target p95 < 25 ms **met** only for 1 client with single writes (4.2-4.4 ms at both sizes; 17 ms at 100k/50-50). **Missed** with 8/32 clients (26.8-371 ms) and for 10-change batches (22-338 ms).
* Where time goes (measured): with `synchronous=FULL` one transaction costs ~2.7 ms median at 10k (db-only batch 1); the same code with `NORMAL` costs 0.17 ms and with `OFF` 0.15 ms. So single-write latency is dominated by the durable flush. Tail latencies (p95 4-35 ms) are larger than the median and likely reflect WAL checkpoint/flush stalls on a consumer SSD (not isolated). A 10-change commit costs ~4.7 ms median under `FULL` but ~2 ms even with `OFF`, i.e. roughly 0.2 ms of CPU/page work per change.
* Why concurrency hurts (explanation, consistent with but not separately proven by the data): there is one serial writer, clients are closed-loop with zero think time, so write latency grows with the number of waiting clients (queue wait), not with individual transaction cost. This workload is harsher than a realistic agent workload; the "declared baseline load" in TESTING-AND-BENCHMARKS needs to be defined (think time, request mix) before the target can be judged fairly.
* Group commit (measured ablation, 100k records, 32 clients, 50/50, single writes): `group_max=32` gave 1,393 write requests/s, p95 46 ms; `group_max=1` gave 112 requests/s, p95 372 ms (about 12x throughput). Each request still has its own commit, receipt and fsync-before-ack, so durability is unchanged.
* Conflicts: with the 5% hot set, conflicts occurred (up to 518 in a 5 s window with 32 clients, 10-record batches), were all retried successfully; `failed_ops` = 0 everywhere.
* Zero-tolerance targets (lost committed updates, duplicate operations, partial transactions, stale overwrites): **0 in all 25 cells** (235,357 acknowledged changes checked row by row against `memory_revisions` by `(id, rev, commit_seq, SHA-256)`).

## 8. Test results

Commands run on 2026-12-02 (Windows, debug profile for tests):

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | **Passed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Passed** (no warnings) |
| `cargo test --workspace --locked` | **Passed**: 18 storage tests + 3 crash tests, 0 failed |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | **Passed** (after fixing a failing doc comment) |
| `bash scripts/check-doc-links.sh` | **Passed** |
| `target/release/bench.exe matrix` | **Passed** (benchmark; see section 7) |

Scenario coverage (`spikes/storage-validation/tests/`):

| Scenario | Tests | Result |
|---|---|---|
| Pragmas/schema, synced-folder refusal | `pragmas_and_schema_are_applied`, `refuses_synchronised_folders` | Passed |
| Commit contract, immutability, linear history | `commit_contract_*`, `history_is_immutable_and_linear` | Passed |
| A concurrent readers | `concurrent_readers_see_consistent_snapshots_during_writes` (4 readers running invariant checks in one snapshot while 4 writers commit 600 requests) | Passed |
| B independent writes | `concurrent_independent_writes_lose_no_acknowledged_operation` (16 agents x 50) | Passed |
| C lost update | `stale_update_is_rejected_*`, `racing_writers_on_one_record_*` (16 racers: 1 win, 15 conflicts) | Passed |
| D idempotency | `idempotency_replay_mismatch_and_principal_isolation` (incl. 16 concurrent identical retries = 1 commit) | Passed |
| E atomicity | `every_fault_point_rolls_back_atomically` (5 fault points), `group_commit_isolates_failures_per_request`, `invalid_requests_*` | Passed |
| F crash recovery | `crash_before_commit_*` (child exits before COMMIT), `crash_after_commit_*` (exits after COMMIT before ack; retry is a replay), `killed_mid_stream_*` (child killed 3 times mid-load; every ACKed write present) | Passed |
| G queue saturation | `queue_saturation_*`, `ack_timeout_outcome_*` | Passed |
| H backup/restore | `online_backup_during_writes_*` (400 records, concurrent writer; restored copy passes invariants, history is a prefix of the live history, operation records survive, restored vault accepts writes) | Passed |
| Checkpoint behaviour | `checkpoint_is_blocked_by_a_long_reader_and_truncates_after` | Passed |
| Indexes | `composite_indexes_serve_the_hot_queries` (EXPLAIN QUERY PLAN) | Passed |
| Defence in depth | `a_second_writer_process_handle_is_still_safe` (two stores on one file, OCC holds) | Passed |

Crash tests terminate only the child process spawned by the test (process exit/kill; **not** power loss).

## 9. Security findings

* No critical defect found. Cross-workspace update is refused (`ScopeMismatch`), identifiers/sizes/batch counts bounded, queue bounded, no network code, no telemetry, synthetic data only, no secrets.
* Finding S-1 (design): `ScopeMismatch` and `Conflict` responses can reveal the existence of an id in another workspace; the production API must make errors non-enumerating (INTEGRATION-SPEC already asks for it).
* Finding S-2: the synced-folder guard is a name heuristic; it is defence in depth, not a security boundary.
* Finding S-3 (environment): the repository itself, including `.git/` and `target/`, lives in a synchronised folder. Git object stores and thousands of build files under sync can be corrupted or conflict-copied. Recommend moving the working copy (or at least `CARGO_TARGET_DIR`) outside synchronised folders. No user configuration was changed.
* Finding S-4: the GitHub repository is public and empty with no licence and no private vulnerability reporting configured (SECURITY.md notes this). Nothing private was added.
* Not assessed: permission revocation during queued writes, secret redaction, import parser, authentication (all out of M0-A scope).

## 10. Known limitations

* Single run per benchmark cell, machine not quiesced, OS cache not dropped: variance unquantified; numbers are not statistically established.
* Sizes: 10k and 100k only; 1M/10M deferred. 1/8/32 clients only; 10/90 mix and 128 clients not run (TESTING lists them).
* In-process measurements: no daemon, HTTP or MCP overhead; targets say "local daemon".
* Durability proven for process crashes only; power-loss behaviour unverified on this consumer SSD.
* Backup/restore verified at 400 records under write load only (not at 100k, not interrupted mid-backup, no blob manifest); restore comparison relies on immutability (prefix check).
* Migrations: only schema v1 creation; no migration or old-vault upgrade tests (none exist yet).
* Disk full, long-reader WAL growth under production load, second-daemon startup, permission revocation, rotated transcripts, crash during indexing: not tested (not applicable yet or out of scope).
* Linux and macOS not run locally; CI is untested remotely because nothing was pushed.
* Workspace used as a scope placeholder; no per-agent authorisation.
* Projection duplicates content (2x storage); erasure exception to immutability not designed.

## 11. Failed or unexecuted checks

Failed during development (all fixed, none outstanding): module named `gen` (reserved keyword in edition 2024) renamed `synth`; crash test reused idempotency keys across restarts (correctly rejected as `IdempotencyMismatch`; test fixed); three assertion bugs in tests; rustdoc errors in a binary's doc comment. Pinned toolchain attempt rolled back (section 5). **Not run:** `cargo audit`/`cargo deny`, remote CI, Linux/macOS, 1M/10M, power-loss, repeat/variance runs, the 10/90 mix, 128 clients.

## 12. Contradictions and documentation corrections proposed

1. CONCURRENCY.md asks for a process-level ownership lock. The spike shows SQLite locking plus optimistic revisions already keep two writers consistent, so the lock is about daemon identity and queue semantics, not data safety; a wording change to CONCURRENCY.md is suggested but left for maintainer review (recorded in ADR-0003).
2. TESTING-AND-BENCHMARKS defines p95 targets "under declared baseline load" but no load model; define think time and request mix. The closed-loop zero-think benchmark is not the same as that target.
3. DEVELOPMENT.md lists `cargo clippy --workspace --all-targets`; CI/AGENTS use `--locked -- -D warnings` (this report's command); DEVELOPMENT.md was not changed and could be aligned.
4. Roadmap says M0 spikes A/B/C; only A is covered here.
5. The prompt's proposed `crates/memory-core` and `tests/` were deliberately not created (section 2).

## 13. Documentation changes made

`CURRENT-STATE.md`, `CHANGELOG.md` updated; `ROADMAP.md` gets a short M0-A status note; `docs/adr/` and this report added. No canonical design document was rewritten.

## 14. Recommended next steps

1. Maintainer review of this report and the seven ADRs; decide licence; consider moving the working copy out of a synchronised folder; authorise (or not) adding the `origin` remote and pushing the branch/PR so CI can run on Windows/Linux/macOS.
2. Define the baseline load model for the p95 write target, then re-run with repetitions (>= 5) on a quiesced machine and drop OS caches for a true cold test; investigate the cold read outlier and the tail latencies (checkpoint tuning, `wal_autocheckpoint`, writer-side prepared-statement and page-touch cost; batch-10 cost).
3. Spikes B (FTS5/graph/vector) and C (client capabilities) from the roadmap remain; M0 is complete only after those and maintainer acceptance.
4. Then M1: production `memory-core` with migrations, daemon ownership lock, read pool, non-enumerating errors.

## 15. Final milestone disposition

**M0-A: `READY_FOR_REVIEW`.** Gate check: repository foundation established; proposed ADRs exist; experimental storage implemented; concurrency/transaction tests pass; revision conflicts handled; idempotency verified; crash recovery tested (process level); backup/restore verified (small scale); actual benchmark results recorded; documentation matches implementation; no critical integrity or security defect known. **Open for the reviewer:** the write-latency target is not met under 8/32 closed-loop clients, remote CI has not run, and power-loss durability is unverified. M0 overall remains incomplete.
