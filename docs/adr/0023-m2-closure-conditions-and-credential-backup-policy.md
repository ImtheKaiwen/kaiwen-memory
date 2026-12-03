# ADR-0023: M2 closure conditions, token expiry, per-principal limits and backup retention policy

> **Status:** Accepted (maintainer M2 conditional acceptance, 2026-12-03) · Verification: transport unit tests, `memory-daemon/tests/http.rs`, `memory-storage/tests/migration.rs`

## Context

The maintainer conditionally accepted M2. The conditions concern the custom `std::net` transport of ADR-0020, and three policies that M2 left open: token expiry, per-principal resource limits, and retention of pre-migration backups.

## Decisions

### 1. The custom transport is accepted conditionally

It is retained because the required properties (absolute deadlines, bounded headers/bodies, connection cap, graceful drain) hold and are tested (see below), and it stays a minimal one-request-per-connection parser. It must **not** grow into a general HTTP framework: no keep-alive, chunked bodies, TLS, HTTP/2 or upgrades. If any of those becomes necessary, move to a vetted server behind `route()` (ADR-0020 reversal).

Mandatory **pre-release (M7) validation**, none of it done yet:

1. a fuzzing campaign of `transport::read_request` (structure-aware, including header/body split points);
2. an independent security review of the transport and the authentication path;
3. CI on Windows, Linux and macOS (the transport has only been run on Windows).

Remote CI has not run for any milestone.

The request lifetime is bounded by `header_deadline + body_deadline` (both absolute, each re-armed read gets only the remaining time), so a client sending small amounts of data cannot extend it. This is covered by `slow_headers_and_slow_bodies_hit_a_real_deadline` and `a_dribbling_body_cannot_extend_the_deadline`.

### 2. Token expiry: not implemented, required before release

Tokens are currently valid until rotated or revoked. Rotation and revocation are immediate (ADR-0022). Policy for the release: principal tokens carry an optional `expires_at`; the owner token has none by default but `doctor` warns when it is older than a configurable age; expiry is checked in authentication in the same query as `disabled_at_us IS NULL`; an expired token returns the same `UNAUTHENTICATED` as an unknown one. This needs a schema migration and a rotation UX, so it is a pre-release requirement, not an M2/M3 change. Expiry does not change the same-OS-user limitation: a same-user process can read the token file regardless.

### 3. Per-principal resource limits: required before release

Today limits are global (connections, body size, queue depth, dependency bounds, failed-authentication throttle per source). Per-principal quotas (request rate, stored bytes, event inbox rows from M3) are a pre-release requirement. M3 introduces its own explicit per-workspace and per-principal caps for the event inbox, as those are new unbounded-growth surfaces.

### 4. Pre-migration backup retention: never silently deleted

Backups taken before a migration live in `backups/` and are verified at creation (ADR-0022). Policy:

- the daemon and CLI **never delete a backup automatically**;
- any pruning is an explicit, owner-confirmed command (future `backup prune --keep N --dry-run` listing what would go) and refuses to remove the newest verified backup taken before the most recent migration;
- `doctor` should report the count and total size of backups (reporting only);
- backups contain memory content in clear text; they inherit the vault credential ACL and are not encrypted (encryption at rest is a release item).

## Alternatives considered

- Auto-prune old backups: rejected (silent loss of recovery points).
- Implement expiry now: deferred (needs a migration and UX; no M3 dependency).

## Consequences

M2 is closed with these items recorded as explicit pre-release requirements in ROADMAP and SECURITY-AND-PRIVACY.
