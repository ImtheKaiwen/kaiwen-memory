# ADR-0022: Migration protection, credential-file protection and token lifecycle

> **Status:** Accepted (M1 review remediation, 2026-12-03) · Verification: `memory-storage/tests/migration.rs`, `memory-daemon/tests/http.rs`, `memory-cli/tests/m2_e2e.rs`

## Context

The M1 review required, before M2 migrations: a safe pre-migration backup, recoverable migration failure, preserved checksums, a verified token-file ACL on Windows, safe token rotation/invalidation and authentication rate limiting, without presenting a file ACL as isolation from another process of the same user.

## Decisions

**Migrations**
1. Migrations are `(version, name, sql)` with a SHA-256 of the line-ending-normalised text recorded on apply. Every open verifies every applied checksum; an edited shipped migration, or a vault newer than the binary, is refused. Nothing rewrites an applied migration.
2. For an **existing** vault (schema > 0) with pending migrations, `upgrade_schema` first takes an online backup into `<dir>/backups/pre-migration-vN-to-vM-<ts>.kwbackup` (+ manifest), then **verifies** it (manifest checksum and size, `integrity_check`, schema version, and the row count of ten core tables equal to the live vault). If the backup cannot be created or verified, migration is **refused** and the vault is untouched.
3. All pending migrations run in **one immediate transaction**: success reaches the final version, any failure rolls everything back. The error names the verified backup and the `restore` command. The fixture test migrates a real M1 vault (created by the M1 build) and restores the pre-migration backup.
4. Pre-migration backups are never deleted automatically (retention is the operator's decision) and contain memory content but no credentials; the `backups/` directory has the default per-user permissions.

**Credential files**
5. On Windows the credentials directory is created with an explicit ACL (`icacls /inheritance:r /grant:r <user>:(OI)(CI)F`) **before** any secret is written; token files are restricted the same way; failure to restrict **fails closed** (the secret file is removed). On Unix: 0700/0600. `doctor` re-reads the ACL and warns about inherited entries or other principals (tested with an `Everyone:R` grant).
6. **This is not isolation.** A process running as the same OS user can read the token and the database regardless of any ACL (SECURITY-AND-PRIVACY keeps this limit); the ACL protects against other OS accounts and accidental exposure, and `doctor` says so. Implementation uses `icacls.exe` by absolute path (no `unsafe`, no Windows API crate).

**Tokens**
7. `POST /v1/principals/{id}/rotate-token` replaces the stored hash (old token dead at once; the principal itself or an administrator; a non-admin cannot probe other principals). `POST /v1/principals/{id}/revoke` disables a principal (history stays; no self-revoke). Migration 2 adds `disabled_at_us`/`token_rotated_at_us`.
8. The CLI writes a rotated token only to a file (never to arguments, normal output or logs), decides and probes the destination **before** rotating, replaces the owner token file atomically (write-protected sibling, rename), and never overwrites an existing `--token-out`. A last-resort path prints the token to the terminal only if the file write fails after rotation. `token reset-owner` is the **offline** recovery (exclusive vault lock, no daemon) when every token is lost.
9. **Authentication throttling**: after `auth_max_failures` (10) failed attempts within `auth_window_secs` (60), further failed attempts are delayed (`auth_tarpit_ms`, 250) and answered `429 RATE_LIMITED` with `Retry-After`. Requests with a valid token are never blocked, so a local process cannot lock the owner out; throttling is global because every client is loopback.

**Unsafe code**
10. The single `unsafe` module is `memory-cli/src/detach.rs` (three Win32 calls on this process's own standard handles, so a detached daemon does not inherit a caller's captured output pipe). It exposes a safe API, documents every call's safety argument, reports failures, and has a test that reads the handle flags back. No other first-party `unsafe` exists (the workspace default stays `deny`).

## Alternatives considered

- Windows ACL through `windows-sys` (an `unsafe` API surface plus a dependency): rejected for `icacls`.
- Backup only, no verification: rejected (an unverified backup is not a safety net).
- One transaction per migration: rejected (a vault left at an intermediate version is harder to reason about).
- Keyed/global lockout on failed authentication: rejected (turns an attacker's request flood into the owner's denial of service).

## Open items

Per-principal rate limits, token expiry, OS keychain/DPAPI storage, encrypted backups, and automatic pruning of old pre-migration backups.
