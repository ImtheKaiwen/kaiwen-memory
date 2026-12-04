# ADR-0033: Owner redaction of immutable history (completing purge)

- Status: Proposed. Not implemented.
- Date: 2026-12-04

## Context

Session purge leaves derived memories, revision history and backups. Revisions are immutable by trigger.

## Decision (proposed)

Redaction is the single, explicit exception to immutability: it removes text, never rows, order or identity.

1. `redaction` ledger (migration): who, when, which memory revisions, original content digest, reason code. Append-only, no content.
2. Revision triggers permit an update only of title, content, evidence note and reference, only to the fixed redaction marker, and only for a revision listed in the ledger in the same transaction. All other columns stay immutable. The stored digest is replaced and the original kept in the ledger, so integrity checks distinguish redaction from tampering.
3. Plan first (dry run): memories found by cited events, by processing commit and by origin session; dependants; checkpoints naming them. Memories without a traceable link are listed for the owner to choose, never guessed.
4. Apply in one commit: redact all chosen revisions, drop their search rows, mark dependants `needs_review`, blank checkpoints that quote them.
5. Purge revokes the session's consent and records the client conversation so it cannot be allowed again.
6. Backups: list those older than the redaction. Deleting them is a separate confirmed command; restoring one warns and replays the ledger.
7. Then truncate the log and run `VACUUM` with the daemon stopped.

## Alternatives

Delete rows (breaks history and references); encrypt per memory and destroy keys (large change, key backups); delete the whole vault (current only complete option).

## Trade-offs

History is no longer a faithful copy of what was written, and says so. Ledger digests of short texts could be guessed.

## Verification plan

Migration test; trigger tests that any other update still fails; marker absent from database, log and index after redaction; dependency and replay behaviour; restore-then-replay. Still not forensic erasure.

## Review (2026-12-04): implementation steps

Gaps found on review; the decision above is not sufficient without them.

- Revision text is also copied elsewhere: operation results stored for replay, commit messages, commit event payloads, relation and mark fields, receipts, checkpoints, tags. Operations and commits are immutable by trigger too, so step 2 needs the same ledgered exception for them, or the redaction is incomplete.
- "Replaced digest" must be consistent with every place that compares the revision digest.
- The agent API must not be able to write the ledger; redaction is owner only.
- Replaying a redacted operation must return the redacted result and must not recreate text.
- A trigger exception keyed to "same transaction" is not expressible directly in SQLite; use a ledger row state (`applying` then `applied`) set inside the one write transaction.

Order of work:

1. Inventory: a test that writes a marker through every write path and finds every table and file holding it. This list drives the rest.
2. Dry-run plan command (read only).
3. Migration: ledger and narrowed triggers; tests that all other updates still fail.
4. Apply in one transaction, including search rows and stored operation results.
5. Dependants `needs_review`, checkpoints blanked, receipts checked.
6. Consent revocation and refusal to re-allow the client conversation; spool.
7. Daemon-stopped truncate and `VACUUM`; byte search for the marker.
8. Backups: list, confirmed delete, restore warning and ledger replay (a backup predates the ledger, so the ledger must also be kept outside the vault copy or exported).
9. Derived vector indexes ([ADR-0034](0034-derived-index-and-embedding-spaces.md)) when they exist.

## Inventory and partial implementation (2026-12-04, M4-R3)

`crates/memory-storage/tests/purge_inventory.rs` writes synthetic markers and searches every table. Session purge removes only `events.payload_json` and `checkpoints.body_json`. These survive: `current_state` (title, content, evidence), `memory_revisions` (title, content, evidence), the search index, `operations.result_json`, `commits.message`, `evidence.note`, `tags` (name, message). The compile query is not stored.

Not covered by that test: relation and mark text, context receipts' own fields, spools and backups. Spooled events of a blocked conversation are discarded; backups are untouched and restoring one brings purged text back.

Implemented: only blocking re-ingestion from the same client conversation. The redaction ledger, trigger exception, replay handling and backup handling are **not** implemented.

## Remaining order of work

1. Extend the inventory to relations, marks, receipts and backups.
2. Migration: ledger and the narrow trigger exception, with tests that every other update still fails.
3. Dry-run plan, then apply in one transaction (revisions, projections, search rows, operation results, commit messages, tags).
4. Move re-ingestion blocking into the service so a direct API purge also blocks.
5. Backup listing, restore replay, log truncation and `VACUUM`.
