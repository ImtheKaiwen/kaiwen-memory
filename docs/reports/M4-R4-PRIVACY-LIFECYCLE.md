# M4-R4: privacy lifecycle and integrity

Date: 2026-12-04. Offline, synthetic data, disposable vaults. No live client, paid API, model download or real user backup was used. **M4 remains NO_GO.**

## Administrative

- PR #2 (head `8de4792`) was merged into `main` by fast-forward and merged into the M4 branch without rewriting history.
- Apache-2.0 applied: `LICENSE`, `NOTICE` ("Copyright 2026 Kaiwen"), Cargo metadata. A third-party licence bundle for binary releases is **not** generated.
- PR #1 is not merged. Nothing was released or published as a package.

## Follow-up review findings

| Finding | Verdict | Evidence | State |
|---|---|---|---|
| B1 hook authorization races | CONFIRMED | `memory-agent/tests/races.rs` failed before the fix: a revoked conversation still received context and sent checkpoints | Fixed. Linearization point: authorization re-read under the shared lock, held until the hook's output or the MCP response is written |
| B2 external-content marker fail-open | CONFIRMED | a failing marker write left authorization in place; MCP did not check the marker; the `PreToolUse` matcher hid external tools | Fixed for recognised sources. Missed hooks, shell output and pasted text are **not** detected; Codex's handling of the deny answer is UNVERIFIED |
| B3 direct API purge | CONFIRMED (by source) | a direct purge did not block the conversation | Fixed: enforced by service and database; `m4_e2e::a_purge_through_the_api_alone_blocks_the_conversation_for_good` |

## Stages

| Stage | Implemented | Verified | Open |
|---|---|---|---|
| R4-A inventory and contract | yes | marker inventory over every database table | capture cursors, logs, temporary files and adapter files have no marker inventory |
| R4-B planning | yes | owner only, cross-workspace, stale plan, dry run changes nothing | none known |
| R4-C redaction | yes | every marker gone, history structure kept, replay and revert refused, other updates still refused | large vaults not measured |
| R4-D re-ingestion and recovery | yes | two injected faults inside the transaction, ledger recovery at open, concurrent reads and writes, queued event and daemon restart | no process kill or power loss; processor and redaction concurrency not tested separately |
| R4-E backups | yes | restore with and without ledger, listing, confirmed delete, path escape refused | ledger loss resurrects text; external backups unmanaged |
| R4-F physical cleanup | yes | no marker bytes in a disposable vault after compaction and backup deletion | not forensic erasure |
| R4-G derived-index contract | contract only | none: no derived index exists | |

R4-A to R4-F are one implementation commit: they share the migration and files.

## Defect found during this work

A hook or spool flush that learned a conversation was purged waited for an exclusive lock while holding the shared one, and hung. Found by the new end-to-end tests, fixed before the commit was made.

## Limits

- Records without a traceable link (free text that quotes content, writes without a session) are not found; the owner must name them.
- Sessions created before migration 7 or without a conversation reference are purged but their conversation is not blocked by the service.
- A direct API purge cannot clear another process's spool until that process next handles it.
- An agent can write quoted text again as a new record with no link to its origin.
- Enforcement in the adapter uses files of the same OS user. It is not a sandbox.

## Verification (Windows, local)

`cargo test --workspace --locked --no-fail-fast`: 328 passed, 0 failed, 4 ignored. `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean. Other gates and remote CI: see the pull request.

## Observations kept open

Not explained, carried from earlier stages: one `m4_e2e` spool-count failure, one `memory_core` rlib format error, one failed documentation step, one macOS reassembly timeout, one stalled documentation CI job.

## Not done

Isolated live integration acceptance, live call-id verification, M5.
