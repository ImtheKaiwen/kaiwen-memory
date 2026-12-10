# ADR-0053: Restore lineage identity and ledger-head anchoring

> **Status:** **Proposed** (2026-12-10). Design only: nothing here is implemented, accepted or authorized. Acceptance needs maintainer review. Implementation, when authorized, is a separate change with its own tests.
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

- A restored copy is **not authoritative** because it shares a `vault_id`. Authority for a protected restore or an adoption is a lineage whose chain contains the other's `source_checkpoint` (or is contained in it), checked on the chain, never by a name.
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
| anchor missing, ledger present | first start after upgrade, or anchor lost | state `anchor_unestablished`; written from the ledger on the first start of the new version; protected restore requires an established anchor |
| anchor not writable at step 2 | environment problem | the redaction is **not blocked** (a privacy action must not be withheld), the vault is marked `anchor_degraded`, and protected restore refuses until the anchor is re-established by the owner |
| anchor and vault directory rolled back **together** (a whole-disk snapshot, a VM restore, a copy of the user profile) | not detectable locally | **not claimed**: only an independent trusted reference (an owner receipt, a second location on another volume) can detect it |

Why this closes the prepared-tail case: because the anchor advances before the database commit, a committed redaction is always anchored; a prepared tail that was never committed and never anchored is the same as an unprepared redaction (nothing was authorized), and one that was anchored but lost from the ledger is detected by the prefix rule.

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

## Open questions for the maintainer

1. Default anchor location per platform and whether a second default location (another volume) should be offered during `init`.
2. Whether `anchor_degraded` should also refuse other operations (for example backup export) or only protected restore.
3. Whether the owner receipt should be mandatory at `backup` time.
