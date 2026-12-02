# Concurrency, durability and recovery

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Ownership model

A single daemon owns a vault on a local filesystem. Use a process-level ownership lock with OS release semantics; verify identity on startup. SQLite WAL allows concurrent readers and a single writer, not parallel write transactions. Do not put a live WAL database on an unsupported network filesystem. All adapters use the daemon. Embedded core mode requires exclusive ownership.

```mermaid
flowchart TD
  A[Agent A] --> Q[Bounded durable intake]
  B[Agent B] --> Q
  U[Human] --> Q
  Q --> W[Dedicated writer worker]
  W --> T[Short SQLite transaction]
  T --> D[(SQLite WAL)]
  D --> R[Read connection pool / snapshots]
  T --> J[Durable derived jobs]
```

## Acknowledgment and write protocol

Authenticate and validate request before admission. Bound queue size, payload size and per-principal rates. Persist accepted request with `(principal, operation, idempotency_key, digest)` in a transaction. `accepted` means durable intake, not memory commit. `committed` means the authoritative mutation and its result were atomically saved. Duplicate keys with the same digest return the existing result; mismatched digest is conflict. Queue-full responses are retryable with backoff; do not silently drop events. Hook spool uses durable, permission-restricted local files or equivalent; ack only after safe persistence.

Writer opens short transaction (BEGIN IMMEDIATE candidate), rechecks permission, scope, expected revision/ref and invariants, persists revisions/commit/current projection/critical validity markers/job outbox/idempotency result, then commits. No network, inference or long graph traversal inside a write lock. If dependency invalidation cannot finish under budget, atomically set a fail-closed dirty scope/epoch barrier and queue recomputation; reads exclude or label affected claims until validated. This prevents a stale-index visibility window.

## Concurrent updates and conflict handling

Read returns revision and branch head. Compare-and-swap expected revision for every edited object; branch head changes alone need not reject independent object edits, but commit parents must reflect the actual head under transaction. If record is changed, return conflict with authorized base/current/incoming data; never blindly retry stale semantic edits. For v0.1 conservatively reject same-object stale writes; later three-way merge can combine proven independent fields after revalidation. Record conflict inbox separately if authorized. UI and CLI follow identical rules.

## Durability and operations

Initial `journal_mode=WAL`, `synchronous=FULL`, foreign keys, finite busy timeout; evaluate checkpoint frequency and WAL growth under long readers. SQLite work is blocking: dedicated writer and bounded blocking read pool, not Tokio reactor threads. Jobs have leases, retry budget, exponential backoff and dead-letter state; recovering a lease may duplicate work, so handlers must be idempotent. Blob writes stage and sync content before authoritative reference; orphan cleanup must not remove live refs. Use SQLite Online Backup API with a coherent blob manifest and verify restore. Do not copy a live DB file alone.

## Required failure tests

Two clients update one revision; 32 concurrent writers/readers; repeated event and idempotency payload mismatch; kill before/after intake and commit; crash while indexing; exhausted disk; queue saturation; rotated transcript; permission revoke during queued write; long reader/WAL growth; second daemon startup; interrupted backup/restore. Zero lost acknowledged commits under tested process crash conditions. Power-loss claims require hardware/filesystem-specific verification. See TESTING-AND-BENCHMARKS.
