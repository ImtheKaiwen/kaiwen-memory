# ADR-0017: Installer safety: managed entries, dry run and fail-closed quoting

> **Status:** Accepted (contract level) (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted (contract level). Accepted on synthetic configuration (maintainer, M0-C). The real installer and live-client behaviour are M4.

## Context

The installer must never damage a user's existing hooks, MCP servers or settings and must not create command-injection risks.

## Requirements

R-14, R-19 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-C report](../reports/M0-C-INTEGRATION-VALIDATION-REPORT.md).

## Alternatives considered

- Dry run, managed marker, backups, conflict errors, fail-closed quoting (proposed).
- Overwrite known keys.
- Escape shell metacharacters instead of refusing them.

## Proposed decision

Parse before touching; refuse malformed or unexpected shapes; only add or update entries carrying `--managed-by=kaiwen-memory`; report conflicts instead of overwriting; idempotent install and uninstall; verified backup, change-since-plan check, atomic write and rollback; Claude uses the documented `args` array, Codex/Antigravity a safely quoted single string; refuse `cmd.exe` metacharacters and control characters for every client; version policy never reports `Supported` without runtime verification; surface user-trust steps (Codex `/hooks`). Prefer documented client CLIs (`codex mcp add`) over text patching in production.

## Advantages and disadvantages

+ User configuration is preserved byte-semantically; failures are loud and reversible.
- JSON is re-serialised (formatting normalised); the TOML patch is text-level; no live client was started with a patched configuration; how each client launches commands is unverified.

## Security implications

No privilege changes; no real configuration touched in M0-C; command strings are quoted or refused.

## Performance implications

Negligible.

## Verification criteria

tests/install_skills.rs: quoting round trips, fail-closed metacharacters, preservation, idempotency, conflicts, malformed input, backup/rollback, version policy.

## Reversal conditions

Reconsider if a client exposes an official install/registration API that makes file patching unnecessary.
