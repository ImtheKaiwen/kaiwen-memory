# ADR-0008: M0-A closure decisions

> **Status:** Accepted (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Context

The M0-A review ended with open design questions (see `docs/reports/M0-A-DOC-AUDIT.md`: A1, B1, C1, E1, F2). The maintainer directed that the following decisions be recorded.

## Decisions

1. **Acknowledgement semantics are distinct.** *Durable event acceptance* (an event is safely spooled/queued and will be processed) and *committed memory update* (the authoritative mutation and its result are atomically stored) are different acknowledgements. **Only committed acknowledgement was validated in M0-A** (in-memory bounded queue; ack after COMMIT). Durable intake needs its own kill/restart validation before it is relied on.
2. **Linear commit history is sufficient for this milestone.** The spike schema enforces it; moving to branches (v0.2) replaces the UNIQUE/CHECK linearity with a refs model and needs a migration test (ADR-0006).
3. **Workspace-scoped identity is required.** Identity is `(workspace, id)`; idempotency keys are scoped by `(workspace, principal, key)`; every lookup is workspace-qualified; error responses never distinguish foreign from missing records (SEC-1).
4. **Production authentication, credential storage and permission enforcement need dedicated security validation.** The spike has no principals or authorisation; same-user credential files do not separate agents (audit E1).
5. **Performance targets require an explicitly defined workload.** The p95 write target is meaningful only with a declared request mix, client count and think time; closed-loop zero-think-time clients scale latency with client count by construction. Certification is deferred to M7.
6. **Retry exhaustion caused by legitimate revision conflicts is not silent data loss.** A request that gives up after repeated `Conflict` is neither acknowledged nor committed; the caller is told. (Observed once as `failed_ops = 1` in the contended repeat run, with `commits_added == acked_commits`.)

## Not claimed

Power-loss durability; final performance certification; production security.
