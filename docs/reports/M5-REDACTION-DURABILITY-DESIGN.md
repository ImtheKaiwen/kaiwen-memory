# M5 — ADR-0052 part C: redaction durability and protected restoration (implementation design)

> **Status:** Design accepted with the corrections of DEC-C-01…04 (maintainer, 2026-12-10); part A is merged. **C-1 (protected restoration) is authorized; C-2 (redaction durability) and part B are not.** **No production code is changed by this document.** It applies the accepted requirements of [ADR-0052](../adr/0052-atomic-write-and-retry-contract.md) part C to the code as it is today. Application-level only: **no forensic erasure is claimed** (file-system blocks, earlier backups and copies outside the vault are untouched).

## 1. Facts about the current code (read, not assumed)

| Item | Today |
| --- | --- |
| Redaction commit | `M3Command::Redact` → `redact::request`: plan + token check (`STALE_PLAN`), then `apply` inserts the `redactions` row (`applying`) and every target in **one** writer transaction. The id is `new_id("red")` generated **inside** the transaction, so a retry after an unknown outcome cannot find it. |
| Ledger | `purge-ledger.json` (`kaiwen-purge-ledger/1`, identifiers only) is written **after** the commit by `MemoryService::redact` (`write_purge_ledger`) and again at every open by `finish_redactions`; the database row is authoritative. Written under `purge-ledger.lock`, tmp file + `sync_all` + `rename`; **no directory sync**. |
| Gap C1 | Between the commit and the ledger write a restore of an older backup with a ledger that lacks the redaction restores the redacted text (characterised in `redaction_completion.rs`). |
| Restore entry points | `restore_vault` (applies **no** ledger; unprotected), `restore_with_ledger`, `ledger_for_restore`, CLI `restore` (`--purge-ledger`, `--no-purge-ledger`), `managed_backups` (`predates_redaction`). |
| Gap C6 | With the live vault unavailable, an explicit ledger is accepted without any freshness check (`ledger_for_restore` → `read_ledger` only); a stale copy cannot be told from a current one. Demonstrated only under that explicit condition; not a default-path failure. |
| Schema | version 13; `redactions(id, workspace_id, redacted_by, at_us, state IN ('applying','applied'), spec_json)` with triggers that forbid delete and any update except `applying→applied`. |

## 2. Principles

1. The ledger is **authorization to redact**, written only after the exact plan is validated and confirmed; it is never written for a request that was not confirmed or became stale.
2. Once the prepared entry is durable the redaction is **irrevocable and will be completed** by start-up, restore or retry.
3. The database row stays authoritative for *what happened*; the ledger is authoritative for *what was authorized* and what a restore must apply.
4. **A hash-chain receipt is a verified historical lower bound, never proof of current freshness** (DEC-C-01). An old receipt and an equally old ledger agree while omitting later redactions. Protected restoration therefore requires an **authoritative current reference** (C-1: the live vault's own redaction records, read in a consistent snapshot). A receipt may establish chain integrity and historical coverage; it never authorizes a protected restore by itself, and receipt-only verification is never reported as current purge safety. **When freshness cannot be established the protected path refuses.** No mandatory external service or cloud dependency is introduced.
5. No unverifiable-ledger bypass on the protected path, and no library helper that bypasses it.
6. A sequence number or a hash is compared only for **equality and chain membership**, never numerically, and never as a proxy for "newer".

## 3. Identity and ledger format `/2`

* **Redaction id** `red_` + hex of the first 16 bytes of `sha256(workspace_id ‖ confirmation_token)` (the existing `derived(...)` helper). The same confirmation yields the same id: a retry after any outcome finds the entry or the row. The id carries no content.
* **Ledger `kaiwen-purge-ledger/2` is an append-only hash chain** (DEC-C-01). It is a UTF-8 file `purge-ledger.jsonl`: one header line, then one record per line. Nothing already written is ever modified or removed.
  * Header: `{"format":"kaiwen-purge-ledger/2","vault_id":"…"}`.
  * Record: `{"seq":N,"prev":"<hex>","kind":"…","body":{…},"hash":"<hex>"}`; `seq` starts at 1 and increases by exactly one; `prev` of record 1 is `sha256("kaiwen-ledger-genesis/2\n" + vault_id)`; `hash = sha256("kaiwen-ledger-record/2\n" + prev + "\n" + seq + "\n" + kind + "\n" + canonical(body))` (lower-case hex).
  * **Canonical encoding:** `body` is a fixed typed struct serialised compactly by `serde_json` in declaration order (no maps, no whitespace); verification re-serialises the parsed typed body and compares the hash, so unknown or reordered fields, whitespace tricks and malformed records fail verification.
  * **Kinds:** `applied{id, workspace_id, by, at_us, spec}` (a committed redaction; C-1 writes this); `prepared{…}` and `finalized{id}` (reserved for C-2: finalization is an **appended transition**, so an already issued receipt stays valid); `imported{source: "ledger/1", source_sha256, count}` followed by the imported `applied` records (upgrade); `restored{backup_sha256, source_seq, source_head, at_us}` (written into a restored vault's ledger). A redaction id's state is derived from its records (`prepared` without `finalized`, or `applied`); obligations are the union of all ids ever recorded and are **never discarded** by upgrade, reconciliation or restore.
  * **Verification** recomputes the chain from the genesis, requires consecutive `seq`, the vault id of the header, a known kind and a valid body, and rejects trailing garbage. Any failure is a named error; the file is never deleted or rewritten ("do not delete it").
* **Receipt** `{vault_id, seq, head}` (head = `hash` of record `seq`), printed by `ledger status`; contains no content. Verification of a receipt against a ledger answers **only**: the chain is intact, and the record at `seq` has this `head` (historical coverage through `seq`). Its result field is `current_freshness: "not_established"`.
* **Ledger `/1`** (`purge-ledger.json`) is read compatibly as an **unverifiable list of obligations**. `ledger upgrade` (run in the vault that owns it) appends them as `imported` + `applied` records to `/2`, keeps the `/1` file untouched, and later starts import any redaction only a `/1` file knows. A `/1` file is never an authoritative reference.
* **Restored-vault divergence:** `vault_id` equality is **not** authority. A vault restored from a backup shares the `vault_id` and diverges from its source as soon as either redacts. A reference is accepted only when the ledger and the reference are *consistent*: every redaction record of the reference appears in the ledger **with an identical spec**, and the reference's ledger is a prefix-compatible chain or contains no record the ledger lacks. A reference that knows a redaction the ledger lacks, or a ledger that knows redactions the reference lacks while the lineages cannot be ordered, is refused as `LEDGER_DIVERGED` or `LEDGER_STALE`, never merged silently. The restored vault's own ledger records its origin (`restored`), so a later restore can see the lineage.
* **Redaction id** (C-2) `red_` + hex of the first 16 bytes of `sha256(workspace_id ‖ confirmation_token)`; the same confirmation yields the same id.
* `ledger_durability` is reported with each ledger write: `file_and_directory_synced`, `file_synced` (platform gives no directory flush) or `directory_sync_failed` (replaced, directory entry durability unknown) — see §8.

## 4. Redaction state machine

States of one redaction id, with where each lives:

```
REQUESTED ──validate+confirm──▶ PREPARED ──commit──▶ COMMITTED ──ledger mark──▶ APPLIED ──derived cleanup──▶ COMPLETE
   │ (no trace)                (ledger: prepared)    (row: applied)        (ledger: applied)             (row: cleaned)
   └─ STALE_PLAN / invalid / unconfirmed → nothing durable
```

Order of operations on the writer thread for a confirmed request (lock order: daemon ownership lock → `purge-ledger.lock` → database write lock):

| # | Step | Durable? | Failure → |
| --- | --- | --- | --- |
| 1 | take `purge-ledger.lock` (before the database lock: the existing order, now explicit) | no | `Busy`/`Timeout`, nothing written |
| 2 | `BEGIN IMMEDIATE` (single writer: nothing can change the plan from here) | no | as 1 |
| 3 | **replay check:** row with this id exists → return the stored report, run the missing steps (6–8); a prepared entry exists → continue at 5 | — | — |
| 4 | validate the exact plan and the confirmation token against the current records | no | `STALE_PLAN`; nothing durable |
| 5 | write the `prepared` entry: tmp file, `sync_all`, `rename`, directory sync where supported | **yes — point of no return** | I/O error: roll back, nothing durable, request may be repeated |
| 6 | apply the plan, insert row (`applying`→`applied`), `COMMIT` | yes | rollback or unknown outcome: entry stays `prepared` → §5 |
| 7 | **append** a `finalized` record to the ledger (the prepared record is never modified), release the ledger lock | yes | failure: row authoritative; start-up appends it |
| 8 | derived-data cleanup (vectors, segments: ADR-0045 purge obligations), WAL truncate (best effort), set `derived_cleaned_at_us` | yes | repeated at start-up until set |

Reports distinguish the layers: `committed` (row), `ledger` (`prepared|applied`), `derived_cleanup` (`done|pending`), `wal_truncated`. After step 5 an error is never reported as "not redacted": it is `REDACTION_PENDING` (authorized, completion pending, repeat the same confirmation or restart).

## 5. Recovery matrix

| Fault point | Durable state after | Caller sees | Recovery |
| --- | --- | --- | --- |
| F0 before step 1/2 (busy, queue full) | none | error, no trace | repeat |
| F1 step 4 `STALE_PLAN`/invalid | none | `STALE_PLAN` | new plan |
| F2 step 5 fails or is torn (tmp file only) | none (tmp removed at next ledger write) | error | repeat |
| F3 crash after rename, before commit | entry `prepared`, no row | none / `REDACTION_PENDING` | start-up (§6) applies it: **more redaction the owner confirmed**, reported |
| F4 step 6 rolls back (disk full, constraint) | entry `prepared`, no row | `REDACTION_PENDING` | retry with the same token finds the entry and completes; or start-up |
| F5 step 6 unknown outcome (ack timeout, writer in COMMIT) | row or not | `Timeout` (unknown) | retry: finds the row (return stored report) or the entry (complete); never `STALE_PLAN` for a committed operation |
| F6 crash after commit, before step 7 | row applied, entry `prepared` | none | start-up marks `applied` |
| F7 step 7 fails | row applied, entry `prepared` | `committed`, `ledger: prepared` | start-up; a restore applies `prepared` entries either way |
| F8 crash/failure in step 8 | row applied, `derived_cleaned_at_us` NULL | `derived_cleanup: pending` | start-up repeats cleanup |
| F9 ledger file lost or truncated | rows authoritative | — | start-up rewrites from rows; entries only the file knew (restored vault) are lost with it: reported by `diagnose`; owner restores the ledger copy |
| F10 ledger corrupt or from another vault | — | start refused with a named error, file untouched ("do not delete") | owner action; never silently replaced |
| F11 power loss after the rename without a confirmed directory sync (always on Windows) | **the prepared entry may be lost even if the database commit survives**; the redaction row exists, the ledger may lack it | none | start-up compares rows with the ledger and **appends** the missing record (the row is authoritative); a ledger that cannot be reconciled with the rows (corrupt, other vault, rows unknown to a ledger that also has unknown entries) **fails closed**: start refused with a named error. Power-loss safety is not claimed from file synchronization alone |
| F11b error after `rename` but before the directory sync | the new ledger file **is in place** | `directory_sync_failed` (durability unknown), never "nothing durable" | the ledger is re-read and verified at the next start; the state is treated as possibly durable |

**Not claimed:** that process termination was tested (faults are injected at the points above; real kill/power-loss is not exercised).

## 6. Start-up reconciliation (before the writer accepts work)

Under the daemon ownership lock and `purge-ledger.lock`:

1. Read the ledger (`/1` accepted, `/2` verified for chain and `vault_id`). Refuse start on corruption (F10).
2. For each `prepared` record without `finalized`: row exists → append `finalized`. No row → check the workspace exists, then apply the same spec (`plan(spec, strict=false)`, the code path `replay` already uses) in one transaction and mark `applied`. A spec that cannot be applied (workspace missing: another lineage) → refuse start with `LEDGER_UNRECONCILED`; never skipped silently.
3. Rows missing from the ledger → `applied` records appended from the rows (today's `finish_redactions`, append-only). Records only the ledger knows are kept.
4. Rows with `derived_cleaned_at_us IS NULL` → run the cleanup, set the column.
5. `wal_checkpoint(TRUNCATE)` best effort. All steps are idempotent; running them twice changes nothing.

## 7. Protected restoration (C-1)

```
inputs: backup, target, [ledger file]       -- the reference is the live vault the owner works with
P0  reserve the target ATOMICALLY: create the directory with create_dir (fails if it exists) or, for an existing empty
    directory, create the marker `restore.incomplete` with create_new(true). A second restore into the same target fails.
    Until the very last step the marker exists and the directory is not an openable vault.
P1  verify the backup (manifest, sha256, integrity_check, foreign keys, schema)  — as today
P2  CONSISTENT SNAPSHOT: take purge-ledger.lock, begin a read transaction on the live vault (same vault_id as the backup),
    read its redaction records, read and verify the ledger (explicit file, else the live vault's own), append the live
    records the ledger lacks, copy the resulting verified ledger into memory, release the lock.
    The reference rows and the ledger bytes come from the same boundary.
P3  freshness: REQUIRE the live-vault reference
      · missing/unreadable/other vault_id → REFUSE FRESHNESS_UNVERIFIED (an explicit ledger alone is never enough)
      · every live redaction is in the ledger with an identical spec; every redaction of the backup is in the ledger
      · otherwise LEDGER_STALE (ledger lacks something) or LEDGER_DIVERGED (both lack something the other has)
P4  copy the backup into the reserved target, replay every ledger obligation the backup lacks (applied and, later, prepared)
P5  write the restored vault's ledger /2: the verified chain plus a `restored` record; atomic replace, file sync, directory sync where supported
P6  remove the marker last; report
any failure at any step removes everything this restore created, including the directory if it created it
```

* **Structured report:** `purge_safety: "verified_against_live_vault"`, `verified_through: {ledger_seq, ledger_head, live_redaction_count, snapshot_at_us}`, `applied_from_ledger: n`, `ledger_durability`. **A redaction committed in the live vault after `snapshot_at_us` is not covered**; a restored snapshot does not include future redactions, and the report says so. Receipt-only protection is never reported.
* **No bypass:** the stale-ledger acceptance and `--no-purge-ledger` are removed; the library's `restore_vault` (which applied no ledger) and `restore_with_ledger` are no longer public; the only public entry point is the protected `restore_protected`. **Compatibility:** with the live vault gone, a restore is refused until a separately reviewed **unprotected recovery** workflow exists (a named command, never `verified`, no ledger argument). That workflow is **not** part of C-1.
* **Concurrency:** the lock is held only for P2. A redaction that commits in the live vault during P2 either is in the snapshot (and in the ledger) or is after it (reported as not covered); the current redaction path commits the row first and writes the ledger afterwards, so the live records read in the snapshot are the reference and the ledger is brought up to them inside the same boundary.
* Entry points reviewed: `restore_vault`, `restore_with_ledger`, `ledger_for_restore`, CLI `restore`, `managed_backups`, daemon (does not restore).

## 8. Filesystem synchronization and platform limits

* Write: temp file in the same directory, `File::sync_all`, `rename` (atomic replace), then **directory sync where the platform allows**: Unix `fsync` on the directory handle.
* **Windows:** `std` offers no directory flush and `rename` is not write-through; with no new dependencies the guarantee is *file contents flushed, directory entry not guaranteed*, reported as `ledger_durability: "file_synced"` (DEC-C-03). **Power-loss safety is not claimed from file synchronization alone**: a prepared record may be lost after a power failure even if the database commit survives (F11). The design therefore treats the database rows as authoritative for what happened and fails closed when ledger and rows cannot be reconciled. Full cross-platform power-loss durability remains an explicit **pre-release requirement**.
* Network, synced and removable folders give no guarantee; `check_location` already refuses synced folders unless allowed, and the report states the limit.
* `fsync` can return before a drive's volatile cache is flushed; nothing here weakens SQLite's `synchronous` setting, and nothing claims erasure.

## 9. Migration 14 (C-2 only; not part of C-1)

Approved for C-2 with explicit completion audit columns (DEC-C-04), not the no-schema alternative. C-1 introduces **no migration** (the ledger, `meta` and the restore reservation need none).

```sql
-- 0014_redaction_completion.sql   (C-2)
ALTER TABLE redactions ADD COLUMN ledger_marked_at_us   INTEGER;   -- NULL = no finalized record appended yet
ALTER TABLE redactions ADD COLUMN derived_cleaned_at_us INTEGER;   -- NULL = derived-data cleanup not yet done
DROP TRIGGER redactions_only_finish;
CREATE TRIGGER redactions_only_finish BEFORE UPDATE ON redactions
WHEN NOT (NEW.id = OLD.id AND NEW.workspace_id = OLD.workspace_id AND NEW.redacted_by = OLD.redacted_by
          AND NEW.at_us = OLD.at_us AND NEW.spec_json = OLD.spec_json
          AND (OLD.state = NEW.state OR (OLD.state = 'applying' AND NEW.state = 'applied'))
          AND (OLD.ledger_marked_at_us   IS NULL OR NEW.ledger_marked_at_us   IS OLD.ledger_marked_at_us)
          AND (OLD.derived_cleaned_at_us IS NULL OR NEW.derived_cleaned_at_us IS OLD.derived_cleaned_at_us))
BEGIN SELECT RAISE(ABORT, 'redaction records are immutable'); END;
```

Required of the migration: existing migration checksums and immutable history untouched; transactional upgrade; an older binary refuses a v14 vault (existing newer-schema rule); migration test 13→14 with existing redactions; existing rows keep NULL and are completed by the next start.

**Original report for idempotent completion.** No report is stored. It is reconstructed deterministically from `redactions.spec_json` and the `redaction_targets` rows of the id (counts and identifiers per kind); fields that exist only for a dry run (the confirmation token, `dry_run`) are fixed values. C-2 must test that the reconstructed report equals the one the first call returned.

## 10. Fault-injection and test matrix (synthetic vaults, deterministic)

Reuse the existing fault points (`BeforeRedactionCommit`, `DuringRedaction`) and add ledger-write faults (before temp write, after temp write, after rename). Tests: F1–F11 above, each asserting row, entry, derived state and that the retry produces one redaction; concurrent redaction × restore (ledger lock), same-confirmation retry after unknown outcome, restore with live vault / with receipt / with neither (refuses) / with a stale `/2` copy and a newer receipt (refuses) / `/1` without live vault (refuses), prepared entry applied by restore and reported, chain tamper detected, migration 13→14, `diagnose` reports. The characterisation tests in `redaction_completion.rs` are converted to the corrected behaviour in the same PR; `retry_identity.rs` (part B) stays untouched.

## 11. Implementation scope (staged)

* **C-1 — protected restoration (authorized; closes C6; no redaction-path change, no migration):** ledger `/2` append-only chain with canonical encoding and verification; `ledger status`, `ledger upgrade`, receipt generation and verification (historical only); live-vault freshness verification in a consistent snapshot; atomic target reservation and cleanup of failed restores; refusal of stale, diverged and unverifiable ledgers; removal of the unprotected library entry points and of `--no-purge-ledger`; structured protection and durability reporting; compatible reading of `/1`; tests. The current redaction path keeps committing the row and then refreshing the ledger, now by appending.
* **C-2 — redaction durability (not authorized):** deterministic id, prepared record, point of no return, lock order, `REDACTION_PENDING` (confirmed pending completion, never confused with an unknown acknowledgement outcome), start-up reconciliation, migration 14, derived-cleanup state, report reconstruction, F-matrix tests.
* **Added by the C-1 review (C-2 requirements):** anchor the ledger head (seq and hash) outside the file, in the database, updated after each ledger write, so that removal of trailing records or of the whole file is detected (C-1 documents this as undetectable by the file alone); a per-instance lineage identity for restored copies so that an older copy cannot pass as the live reference (maintainer decision: it changes what a backup/restore identity means); durability results of every ledger writer.
* **Out of scope:** the unprotected-recovery workflow (separate review), part B, forensic erasure, new dependencies, production timeout or durability changes.


## 12. Decisions recorded (maintainer, 2026-12-10)

| ID | Decision |
| --- | --- |
| DEC-C-01 | Receipt freshness **approved with corrections**: a receipt is a historical lower bound; protected restore requires an authoritative current reference (C-1: the live vault); receipt-only verification never authorizes it and is never reported as current purge safety. |
| DEC-C-02 | Pending redaction **approved**: after durable preparation completion is obligatory; a later commit failure does not cancel it; stable identity and idempotent completion; unknown acknowledgement outcomes are distinguished from confirmed pending completion; an uncertain operation is never reported as definitely rolled back. (C-2) |
| DEC-C-03 | Windows durability **approved with conditions**: dependency-free, `file_synced` reported; no power-loss claim from file sync alone; a prepared record may be lost while the commit survives (F11 corrected); an error after rename is not "nothing durable" (F11b); fail closed when evidence cannot be reconciled; full cross-platform power-loss durability is an explicit pre-release requirement. |
| DEC-C-04 | Migration 14 **approved for C-2** with explicit audit columns; checksums, immutable history, transactional upgrade and older-binary refusal preserved; the report is reconstructed (§9). Not part of C-1. |
