# M5 — ADR-0052 part C: redaction durability and protected restoration (implementation design)

> **Status:** Proposed — for approval (design only; part A is merged). **No production code is changed by this document.** It applies the accepted requirements of [ADR-0052](../adr/0052-atomic-write-and-retry-contract.md) part C to the code as it is today. Application-level only: **no forensic erasure is claimed** (file-system blocks, earlier backups and copies outside the vault are untouched).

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
4. A sequence number is **not** freshness. Freshness needs a reference the stale copy cannot forge: the live vault, or an owner-held receipt that the ledger's hash chain must contain. **Without a reference, protection is not claimed** and the protected path refuses.
5. No unverifiable-ledger bypass on the protected path.

## 3. Identity and ledger format `/2`

* **Redaction id** `red_` + hex of the first 16 bytes of `sha256(workspace_id ‖ confirmation_token)` (the existing `derived(...)` helper). The same confirmation yields the same id: a retry after any outcome finds the entry or the row. The id carries no content.
* **Ledger `kaiwen-purge-ledger/2`:** `{format, vault_id, seq, head, entries[]}`. Each entry: `{id, workspace_id, by, at_us, spec, state: "prepared"|"applied", prev}`. `prev`/`head` form a sha256 chain over canonical entry bytes (`sha256` already exists in the vault code; no new dependency). `seq` increases by one on every write. Entries only move `prepared → applied`; they are never removed. A `/1` ledger is read as **unverifiable** (no chain).
* **Receipt:** every redaction (and `ledger status`) prints `{seq, head}`. This is the owner-held freshness reference. It contains no content.
* `ledger_durability` is reported with each redaction: `file_and_directory_synced` or `file_synced` (see §8).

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
| 7 | mark the ledger entry `applied` (seq+1, chain), release the ledger lock | yes | failure: row authoritative; start-up rewrites (`finish_redactions`) |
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
| F11 power loss after rename without directory durability | entry may be absent | none | no commit happened after an absent entry, or the row exists and F9 applies |

**Not claimed:** that process termination was tested (faults are injected at the points above; real kill/power-loss is not exercised).

## 6. Start-up reconciliation (before the writer accepts work)

Under the daemon ownership lock and `purge-ledger.lock`:

1. Read the ledger (`/1` accepted, `/2` verified for chain and `vault_id`). Refuse start on corruption (F10).
2. For each `prepared` entry: row exists → mark `applied`. No row → check the workspace exists, then apply the same spec (`plan(spec, strict=false)`, the code path `replay` already uses) in one transaction and mark `applied`. A spec that cannot be applied (workspace missing: another lineage) → refuse start with `LEDGER_UNRECONCILED`; never skipped silently.
3. Rows missing from the ledger → ledger rewritten from rows (today's `finish_redactions`).
4. Rows with `derived_cleaned_at_us IS NULL` → run the cleanup, set the column.
5. `wal_checkpoint(TRUNCATE)` best effort. All steps are idempotent; running them twice changes nothing.

## 7. Protected restoration

```
inputs: backup, target, [ledger file], [freshness reference: live vault | receipt {seq,head}]
P1  verify the backup (manifest, sha256, integrity_check, schema)           — as today
P2  read the ledger COPY under purge-ledger.lock (copy bytes, verify format, vault_id, chain)
P3  freshness: require ONE authoritative reference
      a. live vault of the same vault_id readable → ledger must contain every redaction row, and seq/head must be ≥ the vault's
      b. owner receipt {seq, head} → ledger.seq ≥ receipt.seq and the chain contains receipt.head
      c. neither → REFUSE: FRESHNESS_UNVERIFIED (never reported as protected)
P4  every backup redaction row must be in the ledger (require_recorded, kept)
P5  copy the backup into the NEW target, replay `applied` AND `prepared` entries (prepared ones: more redaction, reported as `applied_prepared`)
P6  write the restored vault's ledger `/2` with the same chain (sync as §8)
P7  report purge_safety: "verified", basis: "live_vault" | "receipt", ledger seq/head
```

* **Missing reference is never "verified".** The explicit stale-ledger acceptance is removed from the protected path; there is no flag that turns an unverifiable ledger into a protected restore.
* **Unprotected recovery** is a separate, named workflow (`restore-unprotected`, `purge_safety: "unprotected"`), cannot be combined with a ledger argument, and is **designed and reviewed separately before implementation**. `restore_vault` (library, applies no ledger) is renamed/gated (`restore_vault_unprotected`, not re-exported at the top of the crate) so it cannot be reached by accident; the CLI `--no-purge-ledger` is removed from the protected command.
* **Concurrency:** restore holds `purge-ledger.lock` only to copy the ledger (never the database write lock of a live vault, per ADR lock order). Two restores into different targets are independent; into the same target the existing "new empty directory" check serializes them. A redaction committed in the live vault **after** P2 is not in the restored vault: freshness is as of verification, exactly like an older backup; `ledger status` of the live vault and `predates_redaction` show it, and the restore is repeated.
* **Ledger `/1`:** readable, unverifiable: protected restore needs reference (a); to continue without the live vault the owner first runs `ledger upgrade` on a live vault (writes `/2` with the chain computed from the rows).
* Entry points reviewed: `restore_vault`, `restore_with_ledger`, `ledger_for_restore`, CLI `restore`, `managed_backups`, daemon (does not restore).

## 8. Filesystem synchronization and platform limits

* Write: temp file in the same directory, `File::sync_all`, `rename` (atomic replace), then **directory sync where the platform allows**: Unix `fsync` on the directory handle.
* **Windows:** `std` offers no directory flush and `rename` is not write-through; with no new dependencies the guarantee is *file contents flushed, directory entry not guaranteed*. The report says `ledger_durability: "file_synced"`. The point-of-no-return rule therefore holds for process termination, not for power loss on such systems; F11 above is the consequence and is safe (an absent prepared entry means nothing was committed after it).
* Network, synced and removable folders give no guarantee; `check_location` already refuses synced folders unless allowed, and the report states the limit.
* `fsync` can return before a drive's volatile cache is flushed; nothing here weakens SQLite's `synchronous` setting, and nothing claims erasure.

## 9. Migration 14 (needed; upgrade only)

```sql
-- 0014_redaction_completion.sql
ALTER TABLE redactions ADD COLUMN ledger_marked_at_us   INTEGER;   -- NULL = not yet recorded as applied in the ledger
ALTER TABLE redactions ADD COLUMN derived_cleaned_at_us INTEGER;   -- NULL = derived-data cleanup not yet done
DROP TRIGGER redactions_only_finish;
CREATE TRIGGER redactions_only_finish BEFORE UPDATE ON redactions
WHEN NOT (NEW.id = OLD.id AND NEW.workspace_id = OLD.workspace_id AND NEW.redacted_by = OLD.redacted_by
          AND NEW.at_us = OLD.at_us AND NEW.spec_json = OLD.spec_json
          AND (OLD.state = NEW.state OR (OLD.state = 'applying' AND NEW.state = 'applied'))
          AND (OLD.ledger_marked_at_us   IS NULL OR NEW.ledger_marked_at_us   IS OLD.ledger_marked_at_us)
          AND (OLD.derived_cleaned_at_us IS NULL OR NEW.derived_cleaned_at_us IS OLD.derived_cleaned_at_us))
BEGIN SELECT RAISE(ABORT, 'redaction records are immutable'); END;
-- the delete trigger is kept; ledger seq/head live in the existing `meta` table (no new table)
```

Existing rows keep NULL and are completed by the next start (idempotent, §6). A migration test (13→14 with existing redactions) and the immutability tests are part of the scope. An older binary refuses a v14 vault (existing newer-schema rule). If the maintainer prefers **no schema change**, step 8 can derive "cleanup pending" from the derived-data purge obligations and the ledger mark from the file; this costs an extra start-up scan and loses the audit columns — a trade-off for the review, not a recommendation.

## 10. Fault-injection and test matrix (synthetic vaults, deterministic)

Reuse the existing fault points (`BeforeRedactionCommit`, `DuringRedaction`) and add ledger-write faults (before temp write, after temp write, after rename). Tests: F1–F11 above, each asserting row, entry, derived state and that the retry produces one redaction; concurrent redaction × restore (ledger lock), same-confirmation retry after unknown outcome, restore with live vault / with receipt / with neither (refuses) / with a stale `/2` copy and a newer receipt (refuses) / `/1` without live vault (refuses), prepared entry applied by restore and reported, chain tamper detected, migration 13→14, `diagnose` reports. The characterisation tests in `redaction_completion.rs` are converted to the corrected behaviour in the same PR; `retry_identity.rs` (part B) stays untouched.

## 11. Implementation scope for approval (staged, two PRs)

* **C-1 — protected restoration (closes C6; no redaction-path change):** ledger `/2` with chain and receipt, `ledger status`/`upgrade`, freshness verification, removal of the stale-ledger acceptance, gating of the unprotected entry point, CLI/report changes, tests. Files: `vault.rs`, `memory-cli` restore commands, tests.
* **C-2 — redaction durability (closes C1):** deterministic id, prepared entry, point of no return, lock order, `REDACTION_PENDING`, start-up reconciliation, migration 14, derived-cleanup state, tests. Files: `redact.rs`, `inbox.rs` (writer command), `vault.rs`, `service_m3.rs`, migration.
* **Out of scope:** the unprotected-recovery workflow (separate review), part B, forensic erasure, retrieval or ranking work, new dependencies, production timeout or durability changes.
* Both PRs follow the AGENTS.md contract: ADR status Proposed → maintainer acceptance, requirement IDs, negative and failure tests, CHANGELOG and CURRENT-STATE, no merge without approval.

## 12. Questions for the maintainer

1. Accept the hash-chain **receipt** as the offline freshness reference (the alternative is "live vault only", which is simpler but refuses every restore after the live vault is lost)?
2. Accept that a failed commit after the point of no return leaves an authorized redaction pending (`REDACTION_PENDING`) rather than rolling it back?
3. Accept `file_synced` as the stated Windows limit, or require a platform-specific directory flush (which would need a new dependency)?
4. Migration 14 with audit columns, or the no-schema variant?
