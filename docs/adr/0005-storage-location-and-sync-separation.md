# ADR-0005: Storage location and separation from synchronised directories

> **Status:** Conditionally accepted (maintainer review of M0-A, 2026-12-02) · **Milestone:** M0-A · Conditions: final performance certification deferred to M7; power-loss durability unverified; see the M0-A report section 00.

## Status

Conditionally accepted by the maintainer after the M0-A review. Open conditions: performance targets under an explicitly defined workload (M7), power-loss durability, production authentication/permission validation.

## Context

The source repository lives in a synchronised folder. SQLite WAL uses `-wal`/`-shm` side files and byte-range locks; file-sync clients may lock, rename, partially upload or conflict-copy these files, which can corrupt or leak a live database and private memory.

## Requirements

R-01, R-17, R-18 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- Per-user local app-data directory outside any sync root (proposed).
- Vault inside the project directory (convenient, unsafe with sync, risks committing private data).
- User-chosen path with warnings only.

## Proposed decision

Default Windows vault: `%LOCALAPPDATA%\Kaiwen\Memory\` (separate subfolders for database, spool, backups, logs, config); Linux/macOS locations to be verified in M1. The path is configurable. The store refuses paths whose components look like OneDrive/Dropbox/Google Drive/iCloud unless explicitly overridden (heuristic, spike-tested); network filesystems are unsupported. Backups default to a local directory outside sync roots. The repository `.gitignore` excludes databases, WAL/SHM, backups, local config and scratch data.

## Advantages and disadvantages

+ Prevents the most likely Windows corruption/privacy failure for this setup.
- The heuristic can mis-detect; folder redirection must be re-checked per machine (OneDrive folder backup can redirect Desktop/Documents; LocalAppData is not redirected by default).

## Security implications

Production invariant SEC-1: objects outside a principal's scope must be indistinguishable from missing objects in every operation. **Implemented in the spike (closure round):** identity is `(workspace, memory_id)` with composite keys and foreign keys, idempotency keys are scoped by `(workspace, principal, key)`, and every lookup is workspace-qualified. Regression tests: `cross_workspace_probing_is_indistinguishable_from_missing_records`, `create_collision_is_not_an_existence_oracle`, `idempotency_keys_are_scoped_by_workspace_and_principal`, `database_enforces_workspace_consistency_between_related_rows`.


App-data directory ACLs are per-user by default; M1 must set restrictive permissions on credentials and the runtime descriptor. Backups hold full private memory and need the same protection.

## Performance implications

Local NVMe path; no sync-client I/O interference.

## Verification criteria

Test `refuses_synchronised_folders` passes; benchmarks and tests use only the OS temp dir; the repository contains no database or WAL files.

## Reversal conditions

Reconsider if a supported sync-safe replication design (single-writer export, not live-file sync) is added, or if OS conventions differ on a verified platform.
