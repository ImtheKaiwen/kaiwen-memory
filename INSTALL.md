# Installation and integration (planned)

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

> No installer or release is available. The M1 core can be built from source (see the [M1 guide](docs/M1-GUIDE.md)); every command below that is not part of that guide (for example `connect`) is not implemented. This document specifies the intended installation experience. Do not ask an agent to download or execute an unverified binary or run the examples today.

## Distribution strategy

Windows-first user-level installation; Linux/macOS compatibility tested before their release. Provide a signed or verifiably attested archive with checksums and a CLI/daemon pair; a Tauri installer follows. No administrator access should be required for ordinary per-user operation. Rust library and HTTP SDKs are separate consumption surfaces, not independent databases.

## Planned quickstart

```sh
# Illustrative only; commands are not implemented.
kaiwen-memory init
kaiwen-memory start
kaiwen-memory connect claude-code --dry-run
kaiwen-memory connect codex --dry-run
kaiwen-memory connect claude-code
kaiwen-memory connect codex
kaiwen-memory doctor
kaiwen-memory status
```

The user must approve the config changes before the non-dry-run commands. Download only a pinned release from the official repository; verify SHA-256 and release provenance, platform and architecture. Never pipe an unreviewed network script into a shell. Detect unsupported client versions and offer MCP-only/manual setup instead of installing broken hooks.

## Agent-assisted installation contract

Read this file and the release-specific install guide, inspect OS/client versions, list planned files and permissions, request approval, preserve existing configuration, install only managed entries, and run doctor. Report each integration as verified, degraded, unsupported or failed; do not equate process startup with working context injection.

## Paths and services

Use OS-appropriate per-user application data directories, not the source repository. Separate private database, spool, backups, configuration and logs. Protect local credentials with OS permissions/credential storage. Default loopback endpoint is discovered via a protected runtime descriptor; no fixed public port or public bind. Starting a second daemon for the same vault must fail safely or connect to the existing service.

## Upgrade, removal and migration

Planned `update`, `backup`, `restore`, `disconnect`, `uninstall`, and `export` commands must be dry-run capable where destructive changes are involved. Verify releases; back up before schema migration. Do not downgrade an incompatible database in place. Disconnect removes only managed entries and preserves unrelated settings. Uninstall keeps data by default. Permanent erase requires a separate explicit operation; see [security policy](docs/SECURITY-AND-PRIVACY.md).

## Verification

Doctor checks daemon identity, schema compatibility, local permissions, database health, event spool, registered adapters, tool handshake, capture fixture, and supported context delivery. A successful doctor run must not expose secrets or include real conversation contents. See [integration specification](docs/INTEGRATION-SPEC.md).
