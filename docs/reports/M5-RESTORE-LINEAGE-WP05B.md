# M5 — WP-05B: restore lineage identity and ledger-head anchoring (implementation report)

> **Status:** implemented in a draft PR, **not merged**, not reviewed by the maintainer. Implements [ADR-0053](../adr/0053-restore-lineage-and-ledger-anchoring.md) (approved as the direction for WP-05B; still not production-accepted). Synthetic data and real SQLite vaults only. Crashes are **ordinary process termination** at named points (injected faults, or the files an interrupted process leaves). **Power loss was not exercised.** No forensic erasure is claimed.

## What exists now

| Element | Where | What it is |
| --- | --- | --- |
| Lineage identity | migration 20 `vault_lineage`, meta `lineage_id`/`instance_id`; ledger record `established` | `vault_id` (unchanged), `instance_id` (new per `init` and per restore), `lineage_id` (new per `init`, per restore, and `legacy` for a vault made before schema 20), `parent_lineage_id` + `source_seq`/`source_head` (the verified ledger position of the reference at the restore boundary). Immutable rows; the database and the ledger must agree (`ANCHOR_INVALID` otherwise). |
| Anchor | `<anchor root>/<vault_id>/<lineage_id>.anchor.json` | `{format: kaiwen-ledger-anchor/1, vault_id, lineage_id, instance_id, anchor_id, ledger_seq, ledger_head, written_at_us}`. Written atomically (temporary file, `sync_all`, rename, directory sync on Unix; Windows: `file_synced` only). The directory is restricted to the current user (`acl::protect`). One advancement at a time (`anchor.lock`, bounded wait). |
| Authority reference | `<anchor root>/<vault_id>/authority.json` | `{format: kaiwen-lineage-authority/1, vault_id, lineage_id, instance_id, basis: init|select|adopt, previous_lineage_id}`: the ONE lineage that is the vault in use. |
| Anchor events | migration 20 `anchor_events` (append-only) | Database mirror of the ledger records `established`, `reestablished`, `anchor_degraded`, `anchor_location`, `adopted`, `selected`. |
| Retired operation identities | migration 20 `operation_tombstones` (permanent) | Logical operation identities of another lineage (a restore's reference, an adoption's superseded authority) unknown to this database. |

**Anchor root.** Default `%LOCALAPPDATA%\Kaiwen\Anchors` (Windows), `~/Library/Application Support/Kaiwen/Anchors` (macOS), `$XDG_STATE_HOME/kaiwen/anchors` or `~/.local/state/kaiwen/anchors`; `KAIWEN_ANCHOR_DIR` (absolute) overrides it. Recorded in the ledger as `default` (no user path is stored); extra locations are recorded as absolute paths. The repository's `.cargo/config.toml` sets `KAIWEN_ANCHOR_DIR=target/test-anchors` for `cargo test`/`cargo run`, so the test suite never writes into a real profile. **Do not restore the anchor directory together with a vault**; back it up separately or keep an extra location elsewhere.

**Location safety.** An anchor location inside the vault directory (or containing it) is refused (`ANCHOR_LOCATION_UNSAFE`) after resolving every existing prefix of both paths (symbolic links, Windows junctions, `..`; case-insensitive on Windows); relative paths are refused. Not normalised: a UNC alias of a local drive (`\\localhost\C$\...`). The anchor directory is restricted only when this code creates it (a pre-existing or shared `KAIWEN_ANCHOR_DIR` is not checked). **Distinct paths are not distinct devices**: nothing here claims physical independence.

## Threat boundary

A process of the **same operating-system user** can rewrite the vault, the ledger, every anchor and the authority file. What this protects against is a rollback, truncation, deletion or replacement of the **vault directory or its ledger** while an anchor location stays current, and the use of an older or restored copy as if it were the vault in use. It does not protect against an attacker who rewrites all of them consistently.

## State machine of the anchor

| State | Meaning | Start | Protected restore (as reference), protected backup, adoption |
| --- | --- | --- | --- |
| `unestablished` | never established (schema 20 not started yet) | first start establishes it once (baseline) | refused (`ANCHOR_UNESTABLISHED`); backup allowed (nothing to protect yet) |
| `consistent` | every anchor is a member of the ledger chain (equal or prefix) | proceeds; a prefix is advanced | allowed (restore also needs authority) |
| `degraded` | an anchor write failed since the last (re-)establishment | proceeds | refused (`ANCHOR_DEGRADED`) until `lineage reestablish` |
| `lost` | established, a location's file is missing | proceeds (privacy actions stay available); the file is never re-created silently | refused (`ANCHOR_LOST`) |
| `invalid` | a file names another vault/lineage/establishment, or the database and ledger disagree about the identity | **refused** (`ANCHOR_INVALID`) | refused |
| `rolled_back` | the ledger does not contain an anchored position, lacks a record the database mirrors, or is missing | **refused** (`LEDGER_ROLLED_BACK`) | refused |

Authority: `authoritative`, `not_authoritative(other)` → `LINEAGE_NOT_AUTHORITATIVE`, `unresolved` (never selected) and `lost` (selected before, or other lineages anchored, and no reference) → `AUTHORITY_UNRESOLVED`. A protected restore needs the reference to be `consistent` **and** `authoritative`.

**Establishment** (one-time, recorded): (1) the anchor file at the current head, (2) with `init`, the authority reference, (3) the ledger `established` (+ `selected`) record, (4) the anchor advanced over it, (5) the database mirror. An interruption after (1) is completed by the next start (the file is reused when its position is on the chain; otherwise `LEDGER_ROLLED_BACK`); after (3) the ledger record is mirrored. An establishment marker without its anchor is `lost`, **never** a new installation. A ledger missing while the database records an establishment is never re-created from the database (`LEDGER_ROLLED_BACK`): this **replaces** C-1's "a lost ledger file is rebuilt from the vault".

**Legacy vaults** (made before schema 20): the migration only adds tables; the first start records a `legacy` lineage and establishes a **baseline** anchor (it proves nothing about rollbacks before it) and does **not** select authority. Owner action after upgrading: `kaiwen-memory lineage select --dir <vault in use>` (with the daemon stopped). If another lineage of the same vault is already anchored or selected, `select` needs a receipt naming this lineage (`--receipt`), and an existing authority is never overridden (`AUTHORITY_CONFLICT`).

## Redaction order and degradation

1. plan and token validated; 2. `prepared` record durable in the ledger (C-2 point of no return); 3. **the anchor advanced to include it**; 4. the canonical transaction commits; 5. finalization and derived-data purge unchanged; 6. the anchor advanced to the final head.

A failure at 3 or 6 never withholds the redaction: an `anchor_degraded` record is appended to the ledger **and** a `degraded` row inserted in the writer's transaction; either one keeps the state degraded across restarts, and a later successful anchor write (the anchor keeps moving) does not clear it. If **both** cannot be persisted, nothing is claimed: the anchor stays a valid prefix and the next start advances it; the unanchored tail is then the residual window below. The degraded state is cleared only by `lineage reestablish` (the existing anchor, still on the chain, is the evidence).

## Protected restore

`restore_protected` stays the only path. In one boundary under the reference's ledger lock: the ledger is brought up to the reference's records, the reference's anchor and authority are assessed (`consistent` + `authoritative` required), its lineage rows and every logical operation identity are read. A backup manifest now records `lineage_id`, `ledger_seq`, `ledger_head` (taken under the ledger lock before the copy); a backup whose position is not on the reference's chain is `LINEAGE_DIVERGED` (no flag). Backups made before schema 20 have no position (`backup_relation: unrecorded`) and restore under the earlier checks. The restored directory gets a new instance of a new child lineage (`origin: restore`, parent = the reference, source checkpoint = the verified boundary), the reference's ancestry rows, the retired operation identities, its ledger (`restored` + `established`) and then its anchor, **before** the restore marker is removed. It is **not** authoritative (`authority: unchanged`). Every verified obligation (prepared, imported, ledger-only) is applied as before; redactions after the verified boundary are not in the restore (unchanged).

## Adoption

`kaiwen-memory lineage adopt --dir <restored> --from <vault in use>` (both daemons stopped). Verified first: `--from` is the authority with a consistent anchor; the candidate has a consistent anchor, is a **direct child** of it, and its restore boundary is on the authority's chain; the two ledgers do not disagree about any redaction. Otherwise `LINEAGE_DIVERGED` (grandchildren, siblings and independently diverged histories are not merged; no general merge). Then: (1) every obligation only the authority knows is recorded in the candidate's ledger as `prepared` and anchored; (2) in one transaction every candidate obligation without a row is applied with its exact recorded scope and the authority's operation identities are retired; (3) completions recorded, an `adopted` record anchored; (4) **last**, `authority.json` names the candidate (`selected{basis: adopt}`). Interrupted anywhere, the authority is unchanged; the candidate's own start completes any recorded obligation; a repeat finishes it once; a repeat after success answers `already: true`. Nothing is un-redacted, no access is widened. The superseded lineage then refuses to serve as a reference and cannot adopt back.

## Lock order and crash boundaries

daemon ownership lock → database write lock (writer transaction) → `purge-ledger.lock` → `anchor.lock` (bounded 5 s). The redaction path takes `purge-ledger.lock` with a bounded 5 s wait; start-up, status, backup, restore and the owner transitions take it with a blocking wait (as C-1/C-2 did). Owner transitions and adoption write their database mirror while holding the ledger lock; this cannot deadlock (they hold the daemon lock, so no writer runs, and SQLite's busy timeout bounds a concurrent reader), but it is not a strict "never wait for an earlier lock" order. Restore takes the reference's ledger lock only for the snapshot. Adoption takes both daemon locks with `try_lock` (no wait), then the authority's ledger lock (read, released) and the candidate's. Owner transitions (`select`, `reestablish`, `add-anchor`, `adopt`) need the daemon lock and have no HTTP route: an agent credential cannot reach them.

## Rollback scenarios

| Detected (tested) | Result |
| --- | --- |
| ledger tail truncated behind the anchor; ledger deleted; ledger replaced by an older copy | start refused, `LEDGER_ROLLED_BACK`; the anchor is not moved back; `reestablish` refused |
| the whole vault directory rolled back (an older copy opened) while the anchor is current | `LEDGER_ROLLED_BACK` |
| two copies of one lineage: one advances, the other is then refused | `LEDGER_ROLLED_BACK` (a stale copy can never advance the anchor) |
| an older restored lineage, or the superseded authority, given as the restore reference | `LINEAGE_NOT_AUTHORITATIVE` |
| a backup of a diverged lineage | `LINEAGE_DIVERGED` |
| an optional anchor location with a position not on the chain / missing | `LEDGER_ROLLED_BACK` / `lost` |
| the database alone rolled back while the ledger and anchor are current | every ledger obligation without a row is applied again at start; if a **settled** one was missing, every consent generation is revoked (code path; the consent revocation itself is not covered by a test) |

| **Not detected** (documented; tests named `limitation_*`) |
| --- |
| a joint rollback of the vault directory **and** every anchor location (a whole-disk, VM or profile snapshot): only a reference kept outside the rolled-back state shows it |
| a `prepared` record that was never anchored (process stopped between steps 2 and 3, or the anchor and the degraded marker both failed) and whose every trace is later lost: the loss is not detectable |
| an exact copy of the directory at the anchored head: indistinguishable from the original until one of them advances |
| a rollback of the database alone after which no redaction was ever made (the purge ledger is not an anchor of the full canonical history) |
| a historical receipt proves coverage at its position, never current freshness (`current_freshness: not_established`) |

## WP-05A compatibility

* A restored vault starts without consent (unchanged); an earlier generation stays `CONSENT_NOT_CURRENT`; a new generation must be granted by the restored vault's owner.
* **New:** operation identities the reference completed after the backup (and those it had retired) are copied into the restored vault's `operation_tombstones`; `admit` answers such an identity `OPERATION_ID_EARLIER_AUTHORIZATION` and writes nothing (tested for a remember after the backup, a remember in the backup and a checkpoint). Adoption retires the superseded authority's identities in the same way. This closes the WP-05A limitation "a vault restored from an old backup forgets later operations" **for restores and adoptions verified against the live reference**; it does not cover a vault whose database is rolled back in place (above), nor journal-only (never sent, refused) identities, which the adapter journal keeps protecting.
* Adapter journals and their tombstones are not changed; their consent generation no longer matches after a restore, so their recorded identities stay refused.
* Operation digests are unaffected (`operation_tombstones` hold identifiers only).

## Migration and compatibility

* **Migration 20** (additive, transactional, checksum pinned; checksums of 1–19 unchanged). An older binary refuses a schema-20 vault (existing rule) and a ledger with the new record kinds (unknown kind): no downgrade path.
* Ledger format stays `kaiwen-purge-ledger/2`; existing records, hashes and receipts are unchanged (record kinds are only added). Receipts gain an optional `lineage_id`.
* Backup format stays `kaiwen-backup/1` with optional fields.
* **Behaviour changes:** a deleted or truncated ledger no longer gets rebuilt from the database (refused); a restored copy can be a restore reference only after adoption; a vault from before schema 20 needs `lineage select` before it can be a restore reference; protected backup is refused while the anchor is degraded, lost, invalid or rolled back.

## Owner workflow

```
kaiwen-memory lineage status --dir <vault>                 # read-only, safe while the daemon runs
kaiwen-memory ledger status --dir <vault> --json > receipt.json   # keep it outside this machine
kaiwen-memory lineage select --dir <vault in use>          # once, after upgrading a vault
kaiwen-memory lineage add-anchor <dir on another volume> --dir <vault>
kaiwen-memory restore <backup> --to <new dir> --dir <vault in use>
kaiwen-memory lineage adopt --dir <restored dir> --from <vault in use>
kaiwen-memory lineage reestablish --lineage <id> --dir <vault> [--receipt F | --anchor-copy F]
```

## Independent review (read-only, 2026-12-13) and dispositions

No blocking or high finding. Medium, all fixed with regression tests: (1) start-up re-created a deleted authority reference without evidence: removed, a lost reference stays `AUTHORITY_UNRESOLVED` until `lineage select --receipt` (test `a_lost_authority_reference_is_never_recreated_by_a_start_and_needs_evidence`); (2) stripping the optional lineage fields from a backup manifest bypassed `LINEAGE_DIVERGED`: the backup's own database lineage now decides and must be the reference or a recorded ancestor (test extended); (3) a receipt produced from a rolled-back or lost state could be used as "independent" evidence: `ledger status` names the lineage in a receipt only while the anchor is consistent (test `a_receipt_made_while_the_anchor_is_lost_is_not_evidence`). A receipt is only as independent as the place the owner kept it. Low, fixed: lineage-scoped cross-check of `adopted`/`selected` records; case-insensitive path comparison on Windows; lock-order text corrected. Low, documented, not changed: an unrecorded degraded marker (`Advance::Failed { recorded: false }`) is not surfaced to the caller; absolute owner paths and OS error texts (which may contain the profile path) are stored in ledger/database records of extra locations and degraded reasons; the anchor directory is not re-checked for permissions; a failed late restore step can leave an orphan child anchor (fails closed, makes a later authority loss need evidence); a vault in use that is destroyed leaves no path for a restored child to become authoritative except a manual edit of `authority.json` (no recovery workflow is authorized). The fixes were not reviewed again.

## Verification

`crates/memory-storage/tests/wp05b_lineage.rs` (25 tests), `memory-cli/tests/e2e.rs::lineage_owner_workflow_through_the_cli` (real binary: unsafe anchor root refused at `init`, restore, adoption refused while the vault is held, adoption), `wp05_operations.rs::a_restored_vault_never_writes_an_identity_its_reference_completed`, `migration.rs::a_schema_19_vault_gets_a_legacy_lineage_a_baseline_anchor_and_no_authority_by_itself` (interrupted establishment at both durable boundaries, explicit selection, a second legacy copy cannot override). Adapted existing tests (behaviour change above): `preflight.rs` (2), `protected_restore.rs` (4), `purge_inventory.rs` (1), `migration.rs` (4), `redaction_completion.rs` (helper). Commands and counts: see the PR.

## Not done / remaining production limitations

* Power-loss durability (Windows `file_synced`, as for the ledger); real process kill at the anchor boundaries (the states are produced by injected faults and written files).
* The consent revocation after a detected database rollback has no dedicated test.
* No unprotected recovery for a vault refused as `LEDGER_ROLLED_BACK` when the newer ledger is gone for good (separate reviewed workflow, not authorized).
* Moving the user profile or changing `KAIWEN_ANCHOR_DIR` makes the anchor `lost`; recovery is `reestablish` with evidence.
* The WP-05A consent production blocker, the Windows writer stall and the other ADR-0052 limits are unchanged.
