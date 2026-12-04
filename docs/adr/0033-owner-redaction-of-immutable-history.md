# ADR-0033: Owner redaction of immutable history (completing purge)

- Status: Proposed. Implemented offline on the M4 branch (M4-R4); awaiting maintainer review.
- Date: 2026-12-04

## Context

Session purge leaves derived memories, revision history and backups. Revisions are immutable by trigger.

## Operations

| Operation | Effect | Who |
|---|---|---|
| Delete (`archive`) | Removes nothing. The memory leaves the active set and keeps all text and history. | per grant |
| Session purge | Removes the text of the session's events and checkpoints, and of memories only if named. Blocks the client conversation. Memories derived from the session are reported, not changed. | owner |
| Redaction | Replaces the text of named memories (all revisions), events, checkpoints, tags and their linked copies with `[redacted]`. | owner |

## Decision

Redaction is the single exception to immutability: it removes text, never rows, order, identity or relations.

1. **Plan, then confirm.** Both purge and redaction are dry runs unless a token is given. The token covers the workspace commit head and every affected identifier; any change gives `STALE_PLAN`. Only linked records are included. Records that only may be derived are listed as candidates; the owner names them.
2. **Ledger** (migration 7): `redactions` (`applying` then `applied`) and `redaction_targets`. Triggers allow an update only of the marker columns and only for a targeted row while the entry is `applying`. The agent API cannot write it.
3. **One transaction** replaces revisions, the current projection, evidence, validity marks, commit messages and details, stored operation results, tags, event payloads and checkpoints, and rebuilds the search index. Redacted memories and their transitive dependants become `needs_review`. A crash leaves either nothing or all of it; the log truncation and the ledger file are finished at the next open.
4. **No resurrection.** New revisions, revert and new evidence on a redacted memory are refused. A purged session or conversation is refused by the service and the database, whichever client calls. The adapter blocks it locally and destroys its queued events.
5. **Replay.** A replayed event key is reported as a duplicate and stores nothing. A replayed write operation is refused.
6. **Digests.** Original content, request and payload digests are not kept: a digest of short text can be guessed.

Changes from the earlier proposal: replay is refused instead of returning a redacted result; no original digest is kept; no checkpoint is blanked merely because it mentions a record (it is a candidate).

## Inventory and boundaries

| Surface | Handled by |
|---|---|
| Revisions, current projection, evidence, marks, commit messages and details, operation results, tags | redaction; `purge_inventory` asserts no marker remains |
| Event payloads, checkpoints | session purge or redaction |
| FTS tables | rebuilt on redaction; free pages need `compact` |
| Context receipts | hold no copied text in the tested path; replay shows the marker |
| Relations | identifiers only, no free text |
| Adapter state and spool | purged conversation blocked, message hashes dropped, queued entries destroyed when next handled |
| Managed backups (`<vault>/backups`) | listed; deleted only by explicit command |
| Not redactable | workspace, project, principal and client names |
| Not inventoried by a test | capture cursors (file hashes), process output and logs, temporary files |
| Unmanaged | client transcripts, copies and backups elsewhere, exports, operating-system and storage-level copies, text already sent to a provider |

## Backups

- `backups list` marks those older than the latest redaction. `backups delete <name> --confirm <name>` removes one backup and its manifest.
- `<vault>/purge-ledger.json` holds identifiers only. `restore` applies it: `--purge-ledger <file>`, or the ledger of the current vault. Without one, restore fails unless `--no-purge-ledger` is given.
- The ledger lives beside the vault. If the vault directory is lost, an older backup restored without a copy of the ledger **brings the text back**. Keep a copy with the backups.

## Physical cleanup

Stop the daemon, run `kaiwen-memory compact` (rebuild index, `VACUUM`, truncate the write-ahead log), then delete old managed backups. This is not forensic erasure: file systems, SSDs, snapshots and external copies may keep old blocks.

## Derived-index contract (future; nothing implemented)

For embedding caches, vector indexes and retrieval artifacts ([ADR-0034](0034-derived-index-and-embedding-spaces.md)):

1. Every entry is keyed by workspace, memory identifier and revision, and is rebuildable from canonical data.
2. A redaction invalidates all entries of its targeted memories before it is reported clean; an index that cannot confirm this is dropped and rebuilt.
3. A restore applies the purge ledger before any derived index is built or loaded.
4. Retrieval checks eligibility against canonical state, so a stale entry never supplies text.
5. Derived artifacts are not backed up as canonical data.

## Alternatives

Delete rows (breaks history and references); encrypt per memory and destroy keys (large change, key backups); delete the whole vault.

## Trade-offs

History is no longer a faithful copy of what was written, and says so. A client cannot tell a refused replay of a redacted write from a key conflict. Redaction rebuilds the whole search index, which grows with vault size and is not measured.

## Verification

`crates/memory-storage/tests/purge_inventory.rs`, `m3.rs`, migration tests and `crates/memory-cli/tests/m4_e2e.rs` ([report](../reports/M4-R4-PRIVACY-LIFECYCLE.md)). Not verified: process kill or power loss during redaction, large vaults, forensic recovery.
