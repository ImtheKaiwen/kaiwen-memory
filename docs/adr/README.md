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
| [0009](0009-fts5-lexical-baseline-with-workspace-scoped-index.md) | FTS5 as the lexical baseline with a workspace-scoped index | Accepted (baseline) |
| [0010](0010-turkish-text-normalisation.md) | Application-owned Turkish text normalisation (Turkic case mapping, ASCII fold, prefix queries) | Proposed (experimental, configurable) |
| [0011](0011-bounded-graph-and-dependency-validity.md) | Bounded SQL-backed graph traversal and explicit dependency validity | Accepted (validity + bounded traversal) |
| [0012](0012-hybrid-ranking-and-vector-search.md) | Optional hybrid ranking (RRF) and exact vector search first | Optional; ANN/extensions deferred |
| [0013](0013-canonical-event-envelope-and-lifecycle.md) | Canonical event envelope and lifecycle | Proposed |
| [0014](0014-durable-event-acceptance-and-transcript-capture.md) | Durable event acceptance and incremental transcript capture | Proposed |
| [0015](0015-context-delivery-ledger-delta-and-epochs.md) | Context delivery ledger, delta suppression and context epochs | Proposed |
| [0016](0016-single-source-skills-and-generated-client-packaging.md) | Single-source skills with generated client packaging | Proposed |
| [0017](0017-installer-safety-managed-entries-and-fail-closed-quoting.md) | Installer safety: managed entries, dry run and fail-closed quoting | Proposed |

The licence recommendation is in the M0-A report (needs a maintainer decision; no licence is applied).
