# ADR-0018: Production workspace layout and dependency policy

> **Status:** Accepted (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted. Maintainer direction at the end of M0 (production implementation begins).

## Context

M0 produced four spike crates under `spikes/` that validated storage, retrieval, integration contracts and installation safety. They are experiments with relaxed structure (for example global test hooks, duplicated helpers). Production code must not inherit them by dependency.

## Decision

1. Production crates live under `crates/` (`memory-core`, `memory-storage`, `memory-protocol`, `memory-daemon`, `memory-cli`); no empty crates for future features.
2. **Production code never depends on a spike crate.** Spikes remain in the workspace as reference implementations and their tests keep running; a test asserts the dependency direction.
3. Dependency direction: `memory-core` (domain rules, application service, storage port) depends on no SQLite/HTTP crate; `memory-storage` implements the port with SQLite; `memory-protocol` holds transport DTOs and the API contract; `memory-daemon` and `memory-cli` are thin adapters; the CLI talks to the daemon through the protocol, not to the database (administrative exceptions: init, restore, offline doctor/reindex under exclusive access).
4. New dependencies need a stated reason, a permissive licence, a Windows build, and an entry in the dependency inventory; the lock file is committed and CI builds with `--locked`.
5. Licence: **none applied** until the maintainer approves (recommendation in the M0-D report).

## Consequences

Spike code stays frozen and disposable; production behaviour is covered by production tests. Duplicated helpers (time formatting, id generation, query building) are re-implemented in production under production tests rather than imported.

## Reversal

Revisit if a spike module is promoted deliberately (copied, reviewed and tested in a production crate), never by dependency.
