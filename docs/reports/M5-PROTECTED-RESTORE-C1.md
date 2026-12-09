# M5 — ADR-0052 part C-1: protected restoration (implementation report)

> **Status:** Implemented in a draft PR, not merged. Scope: C-1 only (maintainer, 2026-12-10). **C-2 (redaction durability) and part B are not implemented.** Design and decisions: [M5-REDACTION-DURABILITY-DESIGN](M5-REDACTION-DURABILITY-DESIGN.md) (DEC-C-01…04). Application-level protection: **no forensic erasure is claimed**, and real process termination or power loss was not exercised.

## The restore contract

`restore_protected(RestoreRequest { backup, target, live_vault, ledger }, opts)` is the **only** public restore entry point. CLI: `restore <file> --to <new dir> [--purge-ledger <file>]`, with the vault given by `--dir` as the reference.

1. **Atomic target reservation.** A missing target is created with `create_dir` (fails if it exists); an existing empty one is claimed by creating the marker `restore.incomplete` with `create_new`. Exactly one of several simultaneous restores wins; the others get `AlreadyExists`. A directory holding the marker is not a vault: `SqliteStore::open` and `acquire_daemon_lock` refuse it.
2. **Backup validation unchanged:** manifest, SHA-256, `integrity_check`, foreign keys, schema version.
3. **One consistent boundary.** Under `purge-ledger.lock` the live vault's redaction records are read in a single read transaction, its ledger is read and verified, and the ledger is brought up to those records by *appending*. The ledger and the reference come from the same boundary; the lock is released before the (long) copy.
4. **Freshness: the live vault is required.** It must be readable and have the backup's `vault_id` (equality is necessary, not sufficient). Missing, unreadable or foreign reference: **`FRESHNESS_UNVERIFIED`**. An explicit `--purge-ledger` file never replaces the reference. It is checked against it: `LEDGER_STALE` (it lacks a redaction the live vault made), `LEDGER_DIVERGED` (each knows something the other lacks, or they disagree about one), or accepted when it only knows *more* (those obligations are kept in the restored vault's ledger). A backup that records a redaction the live vault and ledger lack is `LEDGER_STALE`.
5. **Replay** of every obligation the backup lacks, then the restored vault's own ledger is written: the verified chain, what only an explicit ledger knew, and a `restored{backup_sha256, source_seq, source_head, at_us}` record.
6. **The marker is removed last.** Any failure removes everything this restore created (including the directory, if it made it).
7. **Report** (`Protection`): `purge_safety: "verified_against_live_vault"`, `ledger_seq`/`ledger_head`/`live_redaction_count`/`snapshot_at_us` (the exact point through which protection was verified), `applied_from_ledger`, `explicit_ledger_extras`, `restored_ledger_seq`/`head`, `ledger_durability`, and `not_covered`: **redactions made after `snapshot_at_us` are not included in the restore.** A restored snapshot does not automatically include future redactions.

There is **no unprotected path**: `restore_vault`, `restore_with_ledger` and `ledger_for_restore` are removed from the library, `--no-purge-ledger` is removed from the CLI (it fails with an explanation), and no test-only feature or flag re-exposes one. An unprotected recovery would be a separate, reviewed workflow.

## Ledger `/2`

`purge-ledger.jsonl`: header line, then one record per line `{seq, prev, kind, body, hash}`. `hash = sha256("kaiwen-ledger-record/2\n" + prev + "\n" + seq + "\n" + kind + "\n" + canonical(body))`, genesis `sha256("kaiwen-ledger-genesis/2\n" + vault_id)`. The canonical body is the typed struct serialised compactly in declaration order; verification re-serialises it, so edits, extra fields, reorderings, gaps, truncation, trailing bytes, unknown kinds and another vault's file all fail with a named error and the file is never rewritten or deleted. Updates replace the file atomically with a file whose prefix is the old bytes (temporary file, `sync_all`, rename, directory sync where the platform allows). Kinds: `applied`, `imported`, `restored` (written now) and `prepared`, `finalized` (read now, reserved for C-2: finalization is an appended transition, so issued receipts stay valid). Hashes and sequence numbers are compared for equality and chain membership only.

* **Receipts** (`ledger status`) `{vault_id, seq, head}` are historical lower bounds. `ledger verify <file> --receipt <file>` answers chain integrity and coverage and always reports `current_freshness: "not_established"`; a receipt is not an input of any restore.
* **Legacy `/1`** (`purge-ledger.json`): read as an unverifiable list of obligations, imported by `ledger upgrade` and at every start (`imported` then `applied` records), never written, never deleted. Every obligation survives upgrade, refresh and restore.
* **`ledger status | upgrade`** operate on the vault given by `--dir` and are safe with the daemon running (they only read the database).

## Durability

`ledger_durability` is `file_and_directory_synced` (Unix: the directory is synced), `file_synced` (**Windows: no directory flush with the standard library; power-loss safety is not claimed from file synchronization alone**) or `directory_sync_failed` (the file was replaced but the directory sync failed: possibly durable, never reported as "nothing durable"). Full cross-platform power-loss durability remains an explicit pre-release requirement.

## Compatibility

* **Breaking:** `restore` requires the live vault (`--dir`) as the freshness reference. With the live vault gone, a protected restore is refused until the separately reviewed unprotected-recovery workflow exists. `--no-purge-ledger` is removed. The library functions `restore_vault`, `restore_with_ledger`, `ledger_for_restore` are removed (`restore_protected`, `RestoreRequest`, `Protection` added; `purge_ledger_path` now names the `/2` file, `legacy_purge_ledger_path` the `/1` file).
* **Files:** vaults now maintain `purge-ledger.jsonl`; a `/1` file is left in place and imported. An older binary keeps writing `/1` from the database; the next start imports the difference. No schema change (version 13), no migration, no new dependency.
* **Output:** `restore --json` reports `purge_safety` (`verified_against_live_vault`) and `protection`.

## Verification

`crates/memory-storage/tests/protected_restore.rs` (14 tests, disposable synthetic vaults): valid protected restore and its report; stale ledger with a current reference; old ledger with an equally old receipt (agree, prove nothing, restore refused without the live vault); missing, absent and wrong-vault references; 11 forms of tampering/malformation (each fails verification, refuses the restore, leaves the file untouched and the target empty); another vault's and a diverged ledger; a newer explicit ledger preserved; legacy `/1` upgrade (append-only prefix, `/1` untouched, idempotent, stale legacy refused); reconciliation preserving ledger-only obligations; concurrent redaction and restore (6 restores while 6 redactions run: everything counted at the snapshot is redacted in the restore); four simultaneous restores into one target, five rounds, new and existing directory (exactly one winner, openable vault); failure during ledger replacement before the temporary file and before the rename, on the live and on the restored ledger (nothing changed, no vault left, retry succeeds); an error after the rename (`directory_sync_failed`, ledger present); late failure leaves no partial vault, marker refusal, checksum validation unchanged. Mutation checks (stale-ledger refusal, vault-id check, cleanup, hash verification disabled) fail 8 tests as they must. The existing restore, backup, migration and CLI tests were moved to the protected API; the C6 characterisation in `redaction_completion.rs` is now a regression test (refusal). Faults are **injected at named points**; actual process termination was not tested.

## Remaining for C-2 (not implemented)

Deterministic redaction id, durable `prepared` record before the database commit and the point of no return, lock order, `REDACTION_PENDING` (confirmed pending completion, distinct from an unknown acknowledgement), start-up reconciliation of prepared records, migration 14 with explicit audit columns and report reconstruction, the interval between a redaction commit and its ledger record (still characterised in `redaction_completion.rs`), power-loss behaviour on platforms without directory durability, and the separate unprotected-recovery workflow.
