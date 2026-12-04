# M4 final preflight

Date: 2026-12-04. Base `f3b7289`. Offline, synthetic data, disposable vaults. No client session or model turn. **M4 remains NO_GO.**

## Observations

| Observation | Verdict | Evidence | State |
|---|---|---|---|
| A1 shared temporary ledger file | CONFIRMED | `concurrent_ledger_writers_neither_fail_nor_corrupt_the_file`: 191 of 400 concurrent writes failed | Fixed: exclusive lock from database read to rename, unique temporary name |
| A1 an older snapshot replacing a newer ledger, a lost entry | UNRESOLVED as an observed event | possible by reading the code; 5 rounds of 12 concurrent redactions in two workspaces lost none | Closed by the same lock |
| A1 interrupted replacement, startup recovery | DISPROVEN as a defect | a leftover temporary file does not stop opening; the ledger is rebuilt at open | leftovers now removed |
| A1 a busy log prevents the ledger write | CONFIRMED | `a_busy_write_ahead_log_does_not_keep_the_ledger_from_being_written` failed | Fixed: ledger first; `cleaned` stays false |
| A2 legacy session purge does not block its conversation | CONFIRMED | `a_session_without_a_conversation_is_reported_and_can_be_named_by_the_owner` | Remediation: identity from adapter state or `--conversation`, warning otherwise; nothing guessed |
| A3 restore silently runs without a ledger when the file is missing | CONFIRMED (by source) | the CLI dropped a nonexistent default path | Fixed |
| A3 older ledger accepted | CONFIRMED (by source) | no completeness check | Fixed where it can be known (backup or current vault) |
| A3 truncated or foreign ledger accepted | DISPROVEN | refused before anything is created | tests added |
| A3 restore leaves redacted bytes in the new vault | DISPROVEN for the tested case | `a_restore_with_a_ledger_leaves_no_redacted_bytes_in_the_new_vault` | not a general guarantee; run `compact` |
| A4 residue scan skips unreadable files | CONFIRMED (test code) | | a scan now fails on any unread file; lock files excluded by name |
| A4 temporary files of a killed writer keep captured text | CONFIRMED (by source) | spool code only handled `.json` | removed after 60 seconds |
| A4 processor racing a purge | CONFIRMED | the whole batch failed with `EVENT_STATE_CONFLICT` | Fixed |
| A4 residue in adapter state, spool, logs | DISPROVEN for the tested path | `after_purge_and_compaction_no_managed_file_holds_the_text` | one scenario only |

## Behaviour changes

`RedactionRequest` and the purge and redaction endpoints accept `conversations`; results carry `unidentified_sessions`. `restore` output carries `purge_safety` and refuses stale ledgers. No migration.

## Limits

- A lost ledger together with a lost vault cannot be detected; an old backup then restores the text. Backups outside `<vault>/backups` are unknown.
- A legacy session whose adapter state is gone and that the owner does not name stays unblocked.
- A temporary file younger than 60 seconds survives a purge until a later hook.
- A memory processed from a purged session is removed only if named; the plan lists it.
- No process kill or power loss was tested.

## Live acceptance

Prepared in [M4-LIVE-ACCEPTANCE](../M4-LIVE-ACCEPTANCE.md); not run. Claude Code: blocked until its isolation gate passes. Codex Desktop: blocked. Codex CLI: blocked until approved and gated.

## Verification

Windows, local; counts and remote CI are in the pull request.

## Earlier unexplained observations

Unchanged and open: one spool-count failure, one rlib format error, one failed documentation step, one macOS reassembly timeout, one stalled documentation job.

New, open: remote Windows CI on `64bfbc8` ([run](https://github.com/ImtheKaiwen/kaiwen-memory/actions/runs/47402679979)) failed `m2::concurrent_dependency_changes_never_leave_a_stale_dependent_marked_current` at its last assertion (no dependency edge existed). The test and that code were not changed in this work. 200 isolated and 20 full-suite local runs passed. Reading the test, every writer can give up after five conflicts, which would produce exactly this; that is a hypothesis, not observed. Neither the test nor the product was changed.
