# ADR-0006: Transactional version history with current-state projection

> **Status:** Conditionally accepted (maintainer review of M0-A, 2026-12-02) · **Milestone:** M0-A · Conditions: final performance certification deferred to M7; power-loss durability unverified; see the M0-A report section 00.

## Status

Conditionally accepted by the maintainer after the M0-A review. Open conditions: performance targets under an explicitly defined workload (M7), power-loss durability, production authentication/permission validation.

## Context

[VERSION-CONTROL](../VERSION-CONTROL.md) requires atomic semantic commits with stable identities, immutable revisions, linear history in v0.1, expected-revision checks and fast current reads.

## Requirements

R-03, R-04, R-15 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- Immutable revisions + commits + change records + a transactionally maintained current_state projection (proposed).
- Event sourcing only, rebuilding state on read (slow reads).
- Mutable rows with an audit log (history can diverge from state).
- Hash-chained commits (deferred: needs canonical serialisation and privacy-erasure rules).

## Proposed decision

Per commit, in ONE transaction: check idempotency and every expected revision; insert the commit row (parent = head, linear); insert immutable revisions; insert change records; update the projection; insert the operation record with its stored result. Database constraints enforce linear history (UNIQUE parent, CHECK parent = seq-1), contiguous revisions and immutability (triggers). Memory identity is **`(workspace, memory_id)`** (composite primary and foreign keys; commits carry one workspace and child rows must reference `(commit_seq, workspace)`), so identifiers are workspace-scoped. Linear history is sufficient for this milestone. Branches/merge are not implemented; the schema is a spike schema, not the production migration.

## Advantages and disadvantages

+ Atomicity and invariants checkable in SQL (`snapshot_check`); cheap exact reads (one PK lookup).
+ Immutability makes restored backups prefix-comparable.
- Projection duplicates content; privacy erasure must be a privileged exception to the immutability triggers (design needed in M2).
- A single global commit sequence serialises commits (inherent to ADR-0003).

## Security implications

Immutability triggers protect history from adapter bugs, not from a privileged local user. The erasure path and erasure ledger are not implemented in M0-A.

## Performance implications

Spike: exact reads take microseconds in-process; write cost is dominated by fsync plus roughly ten B-tree page touches per change.

## Verification criteria

Atomicity at every injected fault point; stale write -> conflict with intact content; idempotent replay returns the original receipt; restored backups pass the same invariant checks.

## Reversal conditions

Reconsider the global linear sequence if v0.2 branching needs per-branch heads (refs table), or if hash chaining is required.
