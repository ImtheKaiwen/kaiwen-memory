# ADR-0007: Crash durability and backup strategy

> **Status:** Conditionally accepted (maintainer review of M0-A, 2026-12-02) · **Milestone:** M0-A · Conditions: final performance certification deferred to M7; power-loss durability unverified; see the M0-A report section 00.

## Status

Conditionally accepted by the maintainer after the M0-A review. Open conditions: performance targets under an explicitly defined workload (M7), power-loss durability, production authentication/permission validation.

## Context

Acknowledged commits must survive process crashes; backups must be consistent while the database is live (do not copy a live DB file alone, see [CONCURRENCY](../CONCURRENCY.md)).

## Requirements

R-15, R-17 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- `journal_mode=WAL`, `synchronous=FULL`, SQLite Online Backup API from a read connection, explicit checkpoint control (proposed).
- `synchronous=NORMAL` (in WAL mode the last commits can be lost on power loss; rejected as default).
- Copying db+wal+shm files (unsafe).
- `VACUUM INTO` (viable, snapshot-consistent; not chosen as primary).

## Proposed decision

WAL + `synchronous=FULL` + foreign keys on every connection + finite busy timeout. Acknowledge only after COMMIT returns. Idempotency records make client retries after a crash safe. Backups use the Online Backup API (single step = one read snapshot) into a new file and never overwrite; restore = open the backup as a vault, then verify (integrity_check, foreign_key_check, logical invariants). Checkpoints: default auto-checkpoint plus explicit TRUNCATE after bulk work; long readers pin WAL frames (tested), so reader lifetime must be bounded in the daemon.

## Advantages and disadvantages

+ Process-crash durability tested with an isolated child process (before/after commit, kill mid-stream).
- `FULL` costs one fsync per transaction (~3 ms here), mitigated by group commit, not by weakening durability.
- Power-loss durability depends on the drive/filesystem honouring flushes; NOT verified in M0-A.

## Security implications

Backups contain complete private memory: restrict permissions, keep outside sync roots by default, never upload by default. Erasure must account for backups (instruct the owner).

## Performance implications

See the report: diagnostic runs show where time goes (FULL vs NORMAL vs OFF rows are diagnostic only, never a default).

## Verification criteria

Crash tests, backup/restore and checkpoint tests pass; no lost acknowledged write across repeated kills; restored DB passes invariants.

## Reversal conditions

Reconsider `FULL` only with measured evidence AND an explicit durability trade-off approved by the maintainer; reconsider the backup method if the Online Backup API proves unreliable under sustained write load at larger sizes (not tested beyond 100k records).
