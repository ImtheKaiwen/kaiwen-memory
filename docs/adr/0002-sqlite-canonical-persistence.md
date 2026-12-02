# ADR-0002: SQLite as the canonical persistence layer

> **Status:** Conditionally accepted (maintainer review of M0-A, 2026-12-02) · **Milestone:** M0-A · Conditions: final performance certification deferred to M7; power-loss durability unverified; see the M0-A report section 00.

## Status

Conditionally accepted by the maintainer after the M0-A review. Open conditions: performance targets under an explicitly defined workload (M7), power-loss durability, production authentication/permission validation.

## Context

Memory, revisions, commits, evidence, idempotency records and jobs need ACID transactions, one portable file, online backup and a queryable index (FTS5 later) without a server process.

## Requirements

R-03, R-04, R-15, R-17 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- SQLite (WAL) via `rusqlite` with bundled SQLite.
- Embedded KV store (RocksDB/redb) plus hand-built indexes.
- DuckDB (analytical; weaker OLTP write path).
- PostgreSQL/Dolt (server process; conflicts with local-first simplicity).
- Plain files + Git (no multi-object transactions, poor concurrency).

## Proposed decision

Use SQLite as the single authoritative store. Current-state and (later) FTS are transactionally maintained projections; vectors and caches are rebuildable. Use `rusqlite` with `bundled` so the SQLite version is pinned by the lockfile and independent of OS packages. The production schema is owned by append-only migrations in M1 (the spike schema is not a migration).

## Advantages and disadvantages

+ Atomic multi-table commits; FKs, CHECK constraints and triggers enforce invariants in the database itself (spike: immutable-history triggers, linear-commit CHECK + UNIQUE parent).
+ Online Backup API, huge deployment base, FTS5 in the same engine.
- One writer at a time (see ADR-0003). Large blobs need a separate content-addressed store.
- Bundled build needs a C compiler.

## Security implications

Not encrypted at rest; rely on full-disk encryption (see [SECURITY-AND-PRIVACY](../SECURITY-AND-PRIVACY.md)). `trusted_schema=OFF` is set. Logical erasure does not guarantee forensic erasure (WAL/free pages).

## Performance implications

Spike: a durable single write is fsync-bound (about 3 ms median on the test NVMe SSD with synchronous=FULL; see report). The projection duplicates content (~2x row storage) in exchange for one-lookup reads.

## Verification criteria

All storage scenarios A-H in the M0-A report pass; `integrity_check` and `foreign_key_check` are clean after crash, kill and restore; restore verified.

## Reversal conditions

Reconsider if write contention, database size or multi-writer needs exceed measured SQLite limits, or if encryption-at-rest becomes mandatory (a SQLCipher evaluation would be a new ADR).
