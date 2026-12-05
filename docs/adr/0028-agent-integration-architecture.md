# ADR-0028: Agent integration architecture (MCP, hooks, installer)

- Status: Accepted (architecture; not production). Accepted by the maintainer 2026-12-06 at M4 closure. **Open condition:** independent security validation of the MCP server, mandatory before any production release
- Amended by: [ADR-0029](0029-consolidation-checkpoints-transcripts.md) (transcript capture), [ADR-0030](0030-session-binding-and-checkpoint-freshness.md) and [ADR-0031](0031-capture-authorization-and-session-purge.md) (conversation binding, consent), [ADR-0039](0039-hook-generated-memory-candidates.md), [ADR-0040](0040-one-policy-for-agent-writes.md)
- Date: 2026-12-03
- Builds on: ADR-0013, ADR-0016, ADR-0017, ADR-0027

## Decision

**One adapter crate, one binary.** `memory-agent` holds the MCP server, hook adapters, spool and installer; `kaiwen-memory` exposes them. The crate reaches the vault only through the daemon API.

**Credentials.** Each client gets its own agent principal with read and write only, bound by the owner to a sharing provider (`anthropic`, `openai`), with an expiring token (default 90 days) in an owner-restricted file. Client configuration contains paths, never tokens. Agent requests are rate limited.

**MCP: a small in-house tools-only stdio server** using the `initialize` handshake (revisions 2024-11-05 to 2025-11-25). The official Rust SDK (`rmcp` 3.12.1, Apache-2.0) was evaluated. It brings an async runtime and a large dependency set into a synchronous, std-only codebase for ten tools. It is used as a **test-only** dependency, as an independent protocol client. The 2026-07-28 stateless protocol is not implemented.

**Hooks use documented stdin fields only.** By default no transcript file is opened (experimental exception: ADR-0029): Claude Code does not document a transcript schema and Codex documents its format as unstable. Events are redacted, then submitted; if the daemon cannot take them they go to a bounded spool and are not reported as accepted.

**No deltas from hooks.** Neither client gives evidence that injected context reached the model, so hooks report `dispatched`, never `confirmed`, and always inject full packages.

**Installer.** Plan, then apply all or nothing with backups. Only marked entries are touched. Trust and permission settings are never written.

**Codex plugin (added during live preparation).** A local marketplace in the `.codex-plugin` layout, generated from the same sources; `connect --plugin` then writes no client files. Installation and hook trust stay user actions.

Maintainer review: the in-house MCP server was conditionally accepted pending protocol compatibility and security validation. At M4 closure the architecture is accepted and that requirement **remains**: compatibility was observed with one version of each of two clients; no independent security validation has been done.

Binding a call to its conversation also relies on client `_meta` call-id fields that neither client publishes as a contract (ADR-0031).

## Alternatives

- `rmcp` in production: full protocol coverage, at the cost above. Revisit if a client requires the stateless protocol or non-tool features.
- Parse native transcripts: richer capture, built on undocumented formats.
- Let hooks confirm delivery: enables deltas on an unproven premise.
- Give the MCP server the owner token: removes the permission boundary.

## Consequences

Protocol maintenance is ours. Capture is limited to what hooks deliver. Repeated full injection costs context and receipts. **A coding agent with shell access runs as the same OS user as the vault: it can read the owner token or the database. The sharing policy protects the authorized APIs, not the machine.**

## Verification

`crates/memory-cli/tests/m4_e2e.rs`, `crates/memory-agent/tests/offline.rs`, `crates/memory-daemon/tests/m3_http.rs`. Live behavior on Windows with Claude Code `2.1.81` and Codex CLI `0.167.0-alpha.4.1` is recorded in the [final assessment](../reports/M4-FINAL-ASSESSMENT.md); the Codex plugin path and Linux and macOS clients are not validated live.

## Reversal

`kaiwen-memory disconnect`; the crate can be removed without touching stored memory. Migration 5 (token expiry column) is forward only.
