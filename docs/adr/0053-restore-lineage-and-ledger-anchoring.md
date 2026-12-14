> **Status:** **Technically accepted for internal experimental development** (maintainer, 2026-12-14, on merge of WP-05B PR #67), **not production-accepted**. Proposed 2026-12-10; direction approved 2026-12-13. See "Implemented contract" below and the [report](../reports/M5-RESTORE-LINEAGE-WP05B.md).
>
> Context: ADR-0052 part C (C-1 protected restore with a required live-vault freshness reference, C-2 redaction durability), merged and still experimental. The maintainer decisions of 2026-12-10 ([record](../MAINTAINER-DECISIONS-2026-12-10.md)) ask for restore lineage identities and a ledger anchor that does not live only in the ledger file or the database.

## Problem

1. A restored copy keeps the original's `vault_id`. Two directories with the same `vault_id` are indistinguishable by identity, so an OLDER copy given as the live reference satisfies every check while missing redactions the real vault made (the code reports this only as `reference_is_restored_copy`, a hint).
2. The purge ledger is an append-only hash chain. Tampering inside the chain is detected, but removing records from its END or deleting the file is not detectable from the file alone, and a head stored only in the database cannot prove the loss of a prepared tail that was never committed. A hash chain proves integrity, not freshness.

## Decision (proposed)

### 1. Lineage identity

Four identifiers, kept apart:

| Identifier | Meaning | Changes when |
| --- | --- | --- |
| `vault_id` | the identity of the original vault (unchanged, for compatibility) | never |
| `instance_id` | one random id per vault directory incarnation | `init` and every restore |
| `lineage_id` | the line of history a directory continues | `init` (new) and every restore (new child lineage) |
| `parent_lineage_id` + `source_checkpoint` | for a restored directory: the lineage it was restored from and the verified `(ledger_seq, ledger_head)` of the reference at the restore boundary | recorded once, at restore |

The restore already appends a `restored` ledger record; it gains these fields (a new record version, so old files stay readable). `instance_id` and `lineage_id` live in `meta` and in the first ledger record of the incarnation.

Rules:

- A restored copy is **not authoritative** because it shares a `vault_id`. A chain relation (one head contains the other, or contains its `source_checkpoint`) proves **ancestry only, never current authority**: an older restored lineage is a prefix of the live one and is exactly what must not be mistaken for it. Which lineage is the one in use is chosen explicitly and verifiably: by an owner command that names the lineage and is checked against an independent reference (an established anchor, a second anchor location or an owner receipt that carries that lineage's id). With no such reference the state is `authority_unresolved` and every protected operation stays fail-closed; the system never picks a lineage by prefix relation, file age or name.
- Two directories whose ledger heads are not both on one chain (neither contains the other's head) are **diverged**. Diverged lineages are never silently interchangeable: a restore against a diverged reference is refused (`LINEAGE_DIVERGED`), and no flag overrides it.
- **Adoption** (making a restored lineage the one in use, or merging knowledge of redactions between lineages) is an explicit owner command that verifies the chain relation, applies every redaction either side knows (more redaction, never less), and appends an `adopted` record naming both lineages. It never widens access and never un-redacts.
- A reference that is itself a restored copy still works, but the protection report states the lineage path and which `source_checkpoint` it was verified against; "confirm that this is the vault in use" becomes a checked fact where the chain allows it and stays a stated limitation where it does not.

### 2. Anchoring the ledger head outside the ledger and the database

Goal: detect truncation or deletion of the ledger tail, and rollback of the vault directory, **without** a mandatory external service, cloud or telemetry.

An **anchor** is a small record `(vault_id, lineage_id, ledger_seq, ledger_head, written_at)` kept in a place that a copy or restore of the vault directory does not carry along:

- **Default:** a file in a per-user state directory outside the vault directory (for example `<user data dir>/kaiwen/anchors/<vault_id>.<lineage_id>.json`), written atomically with fsync, mode 0600.
- **Optional, owner-configured:** additional anchor locations (another volume, a synced folder, a path the owner prints or commits elsewhere). No network client is added by the project.
- **Owner receipt (optional):** the CLI can print `(seq, head)` for the owner to keep outside the machine. It is only ever compared, never trusted over the live chain.

Ordering for a redaction, which closes the crash window between the prepared obligation and the database commit:

1. append `prepared` to the ledger (fsync, rename, directory sync where supported) — C-2 point of no return;
2. **advance the anchor** to the head that includes `prepared`;
3. commit the database;
4. append `applied`; advance the anchor again (best effort; failing to advance here is harmless, the anchor stays a prefix).

Invariant: **the anchor head is always a member of the ledger chain** (anchor is a prefix of the ledger). Start-up and protected restore check it:

| Observation | Meaning | Result |
| --- | --- | --- |
| ledger head equals anchor head | consistent | proceed |
| anchor head is a strict prefix of the ledger | normal after a crash between steps 1 and 2, or an unwritten `applied` | proceed, advance anchor |
| anchor head is **not** in the ledger chain | the ledger was truncated, replaced, deleted or rolled back | refuse with `LEDGER_ROLLED_BACK`; protected restore refuses; recovery is a separate reviewed workflow |
| ledger file missing, anchor present | deleted ledger | refuse (`LEDGER_ROLLED_BACK`), never treat as empty |
| anchor missing, ledger present, **no establishment marker** | first start after upgrade: the anchor has never existed | state `anchor_unestablished`; established once from the ledger on the first start of the new version (a one-time, recorded migration step that writes an `anchor_established` ledger record and an establishment marker with a random `anchor_id` into `meta`); protected restore requires an established anchor |
| anchor missing, ledger present, **establishment marker present** | a previously established anchor was lost or removed | `ANCHOR_LOST`, fail-closed: the existing ledger is **not** re-declared authoritative and no anchor is silently rewritten from it. Re-establishing is an explicit owner command that must name the authoritative lineage and be verified against an independent reference (see the authority rule above); until then protected restore refuses. The marker itself lives in the database and in the ledger, so a rollback of only one of them is visible; a rollback of all of them together is the undetectable case below |
| anchor not writable at step 2 | environment problem | the redaction is **not blocked** (a privacy action must not be withheld) and completes; the vault enters `anchor_degraded`, recorded durably in the ledger (an `anchor_degraded` record) and in `meta`, so a restart, a restore of one of them or a later successful write does not clear it. It is **fail-closed**: protected restore refuses until the owner re-establishes the anchor with the explicit command; a later successful anchor write never silently clears it |
| anchor, ledger and vault directory (and the user profile that holds the default anchor) rolled back **together** (a whole-disk snapshot, a VM restore, a copy of the user profile) | not detectable locally, in any case | **not claimed and not claimed for any combination of local references**: only an independent trusted reference kept outside the rolled-back state (an owner receipt held elsewhere, a second location on another volume that was not rolled back) can detect it |

**What the anchor is not.** The durable `prepared` ledger record is the irreversible redaction obligation (ADR-0052 C-2): once it is durable it is owed and recovery completes it, **whether or not the anchor has advanced**. The anchor does not authorize it and its absence never turns a durable `prepared` record into an unprepared or unauthorized one. A crash between steps 1 and 2 leaves a durable prepared obligation with an anchor that is a strict prefix: recovery applies the redaction and then advances the anchor. The anchor adds one protection only: a durable record that was later lost from the ledger (truncation, deletion, rollback of the ledger alone) is detected because the anchor, written before the database commit, is no longer a member of the chain.

### 3. What is not claimed

- Hash-chain integrity is not freshness. A receipt proves historical coverage, not that nothing newer exists.
- No claim to detect simultaneous rollback of every local copy of the vault, the ledger and the anchor.
- No forensic erasure claim. A protected restore stays fail-closed; no unprotected-recovery bypass is introduced here (that remains a separate, reviewed workflow for the maintainer).
- No mandatory external service, cloud, telemetry or new dependency.

## Alternatives considered

| Alternative | Why not (or not alone) |
| --- | --- |
| head only in `meta` of the database | the same rollback that restores the database restores the head; cannot prove a lost uncommitted prepared tail |
| head only in the ledger file | what is to be protected |
| mandatory external timestamping or notary service | violates "no mandatory external service"; kept only as an owner-chosen option outside the project |
| new `vault_id` per restore | breaks existing backups, manifests and the reference check; a separate lineage id carries the same information without a break |
| anchor inside the vault directory (another file) | restored and copied together with the vault, adds no independence |
| blocking redaction when the anchor cannot be written | withholds a privacy action; a degraded state plus a refused protected restore is safer in the right direction |

## Consequences and trade-offs

- A new schema element (`instance_id`, `lineage_id`) and a ledger record version: a migration with an upgrade test; old ledgers stay readable and are anchored on first start.
- One extra small fsync per redaction (not per write).
- The default anchor location is outside the vault directory: it must be documented, listed in backup guidance (it should NOT be restored with the vault) and handled when the user profile moves.
- A false `LEDGER_ROLLED_BACK` is possible if the owner restores the user profile but not the vault, or the reverse; the message names which side is behind, and recovery is the owner's explicit, reviewed decision.

## Verification plan

1. Lineage: restore creates a new `instance_id` and `lineage_id` with the recorded `source_checkpoint`; an older restored copy as reference is detected as not on the live chain (the case the `reference_is_restored_copy` hint only warns about); diverged ledgers are refused, no flag; adoption applies the union of redactions, never widens access, is idempotent.
2. Anchor, each row of the table above as a test; crash injection (the existing ledger fault seam) between steps 1/2, 2/3, 3/4; truncation of the ledger tail to before the anchor; deletion of the ledger; anchor unwritable (read-only directory) leaves the vault usable and protected restore refused; a rollback of both vault and anchor documented as undetected by a test that asserts the limitation, not hides it.
3. Migration test from the current schema and ledger version; old `/2` ledgers anchored on first start.
4. Platform: Windows and Unix file semantics for the atomic write and directory sync; no new dependency; synthetic data only.
5. Independent review (privacy and integrity) before any implementation merges; the maintainer accepts or rejects this ADR.

## Corrections of 2026-12-11 (maintainer directions)

The prepared obligation is irreversible and is not reclassified because the anchor has not advanced; anchor loss is distinct from first establishment (`anchor_unestablished` versus `ANCHOR_LOST`), and a lost anchor never re-authorizes the existing ledger; a prefix relation is ancestry, not authority, and the authoritative lineage is selected explicitly and verifiably (`authority_unresolved` fails closed); an anchor write failure leaves a durable, fail-closed `anchor_degraded` state while the redaction completes; a joint rollback of every local copy is not claimed to be detectable in any case. Wide lineage migration and adoption implementation do not start until these points are reviewed.

## Open questions for the maintainer

1. Default anchor location per platform and whether a second default location (another volume) should be offered during `init`.
2. Whether `anchor_degraded` should also refuse other operations (for example backup export) or only protected restore.
3. Whether the owner receipt should be mandatory at `backup` time.

## Implemented contract (WP-05B, 2026-12-13)

Reconciled with the code; where it differs from the proposal above, this section governs.

* **Identity:** as proposed; stored in `vault_lineage` (migration 20) and meta, and in an `established` ledger record (a new record kind; `restored` is unchanged so old hashes stay valid). A vault made before schema 20 gets a `legacy` lineage at its first start.
* **Authority:** a vault-level reference `<anchor root>/<vault_id>/authority.json` naming one lineage, written only by `init`, by an explicit owner `lineage select` (a vault without one; evidence needed when other lineages are known) and by adoption. A protected restore requires the reference vault to be that lineage (`LINEAGE_NOT_AUTHORITATIVE`, `AUTHORITY_UNRESOLVED`).
* **Anchor:** per lineage, `<anchor root>/<vault_id>/<lineage_id>.anchor.json`, plus optional owner locations (`lineage add-anchor`). A missing ledger is `LEDGER_ROLLED_BACK` (never rebuilt from the database), `ANCHOR_INVALID` is added for a file of another establishment or a database/ledger identity mismatch. Lost and degraded do **not** refuse the start (privacy actions stay available); rolled back and invalid do.
* **Open questions answered (direction of 2026-12-13):** (1) per-user default location, owner-configured extra locations optional, not offered by `init`; (2) `anchor_degraded` refuses protected restore **and** protected backup export; inspection, redaction and recovery stay available; (3) the owner receipt is optional, never mandatory at backup time.
* **Adoption:** direct verified children only; obligations recorded as `prepared` and anchored before they are applied; authority switched last; diverged histories are not merged.
* **Operation identities:** restore and adoption retire the reference's logical operation identities in `operation_tombstones`; the purge-ledger anchor is not an anchor of the canonical operation history.
* **Final corrections (2026-12-14, F01–F04):** (F01) a lost reference is re-selected only for a lineage whose ledger records that it held the authority and of which every other anchored lineage is a recorded ancestor, with an owner receipt; otherwise `AUTHORITY_UNRESOLVED` (fail closed, no force flag); receipts name a lineage only while the anchor is consistent and a reference exists. (F02) locations are validated and written at their physical destination, re-checked at every advancement; network/device paths, non-private existing anchor directories and anchors inside or around a vault or backup directory are refused. (F03) the reference changes only by compare-and-swap under the vault-level `anchor.lock` (expected lineage **and** instance; adoption also verifies the vault in use's anchor under that lock); authority requires the instance; an adoption interrupted after the switch is completed by a repeat. (F04) a degradation neither the ledger nor the database could record is held by the process and recorded by the next advancement; a failed directory flush is a degradation.
* **Not claimed:** joint rollback of every local reference, an unanchored prepared tail lost with all its evidence, physical independence of distinct paths, power-loss durability, freshness from a receipt, recovery of a lost reference when several lineages are plausible, protection against a same-user process changing paths between check and write.
