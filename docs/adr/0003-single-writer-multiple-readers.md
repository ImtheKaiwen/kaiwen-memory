# ADR-0003: Single writer, multiple readers, bounded intake

> **Status:** Accepted (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted. Approved baseline (maintainer, M0-D): single writer / multiple readers with a bounded queue. Remaining validation: daemon ownership lock and backpressure in production (M1), p95 targets under a defined workload (M7). Durable event acceptance and committed-memory acknowledgement are separate (ADR-0008); the production durable inbox is M3.

## Context

SQLite allows concurrent readers and one writer transaction. Agents, hooks and humans write concurrently and must never lose an acknowledged write; blocking SQLite calls must not run on async runtime workers.

## Requirements

R-15, R-03 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- Dedicated writer thread fed by a bounded queue; readers on their own read-only connections (proposed).
- Every client writes directly with `BEGIN IMMEDIATE` and `busy_timeout` (no queue; lock convoy, unbounded waiting, no group commit).
- Custom filesystem/advisory locks (rejected: SQLite locking already guarantees safety; no demonstrated need).
- Multi-process writers (rejected for v0.1).

## Proposed decision

One OS thread owns the only write connection. Intake is a bounded `sync_channel`; `QueueFull`/`EnqueueTimeout` mean not admitted and are retryable; `AckTimeout` means unknown outcome and is resolved by retrying the same idempotency key. The writer drains queued requests into one transaction (group commit) using one SAVEPOINT per request so a failing request rolls back alone; acknowledgements are sent only after the outer COMMIT. Optimistic concurrency: every update carries an expected revision; same-object stale writes conflict (v0.1 policy). Readers: read-only connections with `query_only`, one per client thread (pool in M1). The async adapter calls `submit` through `spawn_blocking`/oneshot so SQLite never runs on Tokio workers (the spike itself has no async runtime).

Acknowledgement semantics: a **committed** acknowledgement (returned after the SQLite COMMIT) is the only semantics validated in M0-A. A separate **durable event acceptance** (hook spool / durable intake, as in CONCURRENCY.md) is a distinct level that is *not* implemented or validated here.

## Advantages and disadvantages

+ No lost acknowledged writes, bounded memory, natural backpressure, amortised fsync.
+ Even if the ownership rule were violated, SQLite locking plus optimistic checks kept two writer handles consistent (tested).
- The writer is the throughput ceiling; group commit adds latency to the first request of a group.
- The process-level daemon ownership lock in [CONCURRENCY](../CONCURRENCY.md) is still to be implemented in M1; the spike did not need it for correctness.

## Security implications

Bounded queue and request limits (changes, bytes, id charset) mitigate DoS; per-principal rate limits are M1. The idempotency key is scoped by principal.

## Performance implications

Group commit improved write throughput roughly 2-3x over group_max=1 in the smoke run; see the report ablation. Latency under many clients is queue-wait dominated.

## Verification criteria

Scenarios A-H pass; no lost/duplicate/partial/stale outcomes in any benchmark cell; queue saturation yields QueueFull without dropped acks.

## Reversal conditions

Reconsider if measured p95 targets cannot be met under realistic concurrency, or if per-scope parallel writers (several databases) become necessary.
