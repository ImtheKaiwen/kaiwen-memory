# Architecture Decision Records

ADRs 0002, 0003, 0005, 0006 and 0007 are **conditionally accepted** by the maintainer (M0-A review); 0001 and 0004 remain **Proposed**; 0008 records closure decisions. Accepting one requires maintainer review; a working spike is evidence, not acceptance. Sections: Status, Context, Requirements, Alternatives, Decision, Advantages/Disadvantages, Security, Performance, Verification, Reversal.

| ADR | Title | Status |
|---|---|---|
| [0001](0001-rust-memory-core.md) | Rust-based memory core | Proposed |
| [0002](0002-sqlite-canonical-persistence.md) | SQLite as the canonical persistence layer | Conditionally accepted |
| [0003](0003-single-writer-multiple-readers.md) | Single writer, multiple readers, bounded intake | Conditionally accepted |
| [0004](0004-model-independent-local-first-core.md) | Model-independent, local-first core | Proposed |
| [0005](0005-storage-location-and-sync-separation.md) | Storage location and separation from synchronised directories | Conditionally accepted |
| [0006](0006-transactional-version-history-and-projection.md) | Transactional version history with current-state projection | Conditionally accepted |
| [0007](0007-crash-durability-and-backup.md) | Crash durability and backup strategy | Conditionally accepted |
| [0008](0008-m0-a-closure-decisions.md) | M0-A closure decisions | Recorded |

The licence recommendation is in the M0-A report (needs a maintainer decision; no licence is applied).
