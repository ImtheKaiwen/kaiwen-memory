# M4: Production agent integrations

- Date: 2026-12-03
- Status: **`READY_FOR_LIVE_VALIDATION`**
- Branch: `feat/m4-agent-integrations` (local only; nothing pushed, merged, licensed or published)

## 1. M3 closure (Part A)

On `feat/m3-automatic-memory-context`. One disclosure gate for every operation (ADR-0027), a second leak in `commit revert` found and fixed, quotas, regression tests for pinned omission and completeness, M3 route and configuration tests. The flaky M0 test was a test-assumption race, now synchronised by an outside write lock (50 of 50 isolated runs). ADRs 0024-0027 marked accepted on the basis of the maintainer's conditional acceptance; the maintainer has since confirmed M3 closure and these decisions (not as proof of live integration).

## 2. Built

| Area | Where |
|---|---|
| MCP stdio server, ten tools | `crates/memory-agent/src/mcp.rs` |
| Claude Code and Codex hooks | `crates/memory-agent/src/hooks.rs` |
| Bounded spool (500 entries, 5 MiB) | `crates/memory-agent/src/spool.rs` |
| Installer, verification, plugin package | `crates/memory-agent/src/install.rs` |
| CLI commands | `crates/memory-cli/src/agent.rs` |
| Token expiry (migration 5), rate limit | core, storage, daemon |
| Four skills, one source | `skills/` |

Architecture and the SDK evaluation: [ADR-0028](../adr/0028-agent-integration-architecture.md). Event mapping: [INTEGRATION-SPEC](../INTEGRATION-SPEC.md).

## 3. Departures from the specification

1. **No native transcript parsers** (B3). Neither client documents a stable transcript format. Capture uses documented hook fields, so offsets, rotation and truncation do not apply to these adapters. The M3 capture of the canonical synthetic schema is unchanged. Consequence: only what hooks deliver is captured.
2. **No context deltas from hooks** (B4). Delivery cannot be confirmed, so full packages are injected.
3. **Official SDK not used in production** (B2); used as the test client.
4. **No Codex plugin package** (B5) at the time; added in [live preparation](M4-LIVE-PREPARATION-REPORT.md).
5. **Antigravity not implemented** (P1).
6. User-scope Claude Code MCP registration is printed for you to run, not written.

## 4. Client support

| | Claude Code | Codex |
|---|---|---|
| Installed here | CLI 2.1.81 | desktop app only; no CLI on PATH |
| Documentation read | current, newer than the installed CLI | current |
| Hooks, MCP, skills configuration | generated | generated |
| Plugin package | passes `claude plugin validate` (one warning: no author) | unsupported |
| Live behavior | **unverified** | **unverified** |

Unverified assumptions: field names and `source` values on 2.1.81; `last_assistant_message`; which shell Codex uses for hooks on Windows; that quoted paths with spaces work there; that Codex accepts empty hook output.

## 5. Evidence by level

| Level | Evidence |
|---|---|
| Fixture tests | hand-written hook payloads following documented fields |
| Protocol tests | `rmcp` 3.12.1 client against the real binary; raw wire tests |
| Hook execution | installed Claude command run once by hand in Git Bash against a temporary vault; not run by a client |
| Context delivery to a client | none |
| Observed model behavior | none |

No real configuration was modified, no real conversation read, no client started, no paid model turn used by tests.

## 6. Verification (local, Windows)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test --workspace --locked` | production 174 passed, 2 ignored (smoke measurements); spikes 112 passed |
| `cargo doc --workspace --no-deps --locked` with `-D warnings` | clean |
| `scripts/check-doc-links.sh` | ok |
| OpenAPI drift | none |
| `cargo audit --no-fetch` | exit 0 (local advisory database) |

Remote CI has not run. No performance measurement was taken.

## 7. Limitations and risks

- **A coding agent with shell access can read the owner token or the database.** Sharing policy holds for the authorized APIs only.
- Default capture includes prompts, replies and tool input and output; redaction is pattern based.
- Agent-written checkpoints reach only `trusted` providers.
- Agents cannot record confirmed decisions; the project profile injected at start shows decisions and verified results, so agent proposals surface through task queries.
- Each prompt creates a context receipt (quota 100000) and repeats context.
- A hook that cannot reach the daemon injects nothing; spooled events are sent by a later hook only.
- `connect` creates the principal and grants before writing client files; if writing fails, files are rolled back but the principal remains and is reused next time.
- A skill in the target directory with the same name stops installation.
- The Skills M0-C test assertion "must say Draft" was replaced because the tools now exist.
- Outstanding before release: HTTP and MCP fuzzing, independent review, cross-platform CI (ADR-0023), M7 targets.

## 8. To accept M4

Run [the live procedure](../M4-LIVE-SMOKE.md) with both clients. Status becomes `READY_FOR_REVIEW` only if it passes.

## 9. Commits

`c24c9b5`, `55620b2` and the commit adding this report (its hash is given in the completion message).
