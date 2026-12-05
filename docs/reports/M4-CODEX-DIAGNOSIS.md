# M4: Codex integration diagnosis and cross-agent status

> **Status:** M4 NO_GO · **Date:** 2026-12-05 · Synthetic data only

Codex CLI `0.167.0-alpha.4.1` (bundled executable, model `gpt-5.6-luna`, Free ChatGPT plan), Claude Code `2.1.81` (`claude-sonnet-4-6`, Pro). Kaiwen Memory built from e99be14. Disposable environment `C:\kaiwen-test\km-cross`; one vault, one daemon, one workspace and project, separate principals and project directories.

## Live turns so far

| Turn | Result |
|---|---|
| Claude 1 | A Turkish decision (`HERON-7304`) was recorded without being asked: `unverified`, authored by the agent, evidence is this conversation's user message, call-id binding 2 bound / 0 unbound. |
| Codex 1 | **Invalid setup (operator error).** `code_mode_host=false` disabled every tool call (`code-mode host is disabled`). Nothing reached the server. The unauthorized read/write check (K6) was not attempted: UNVERIFIED. The unauthorized message was not captured. |
| Codex 2 | **K2 FAIL.** The model answered with `HERON-7304` from Kaiwen's injected context, said it was adding the new decision, and made **no tool call**. `OSPREY-2400` is not a memory. |

Used: Claude 1 of 2, Codex 2 of 5. K4 is demonstrated in one direction only (Claude to Codex, through injected context). In turn 2 the shareable marker was injected and the `local_only` marker was absent.

## Isolation

Passed for both clients: only the `kaiwen-memory` MCP server in `/mcp`, no plugins or apps, no inherited instructions, no capture while idle, 8 project hooks. Codex's native memory database is initialised and empty. Limits: non-admin Windows sandbox; `unified_exec=false` is not honoured (no shell tool is offered); isolation of the account's server-side data is not demonstrated.

**Gap.** The Codex rollout shows six model-visible `codex_tui` tools that `/mcp` and `codex debug prompt-input` do not show: `list_threads`, `list_archived_threads`, `read_thread`, `wait_threads`, `set_thread_title`, `set_thread_archived`. An earlier statement that they were disabled was wrong. None was called.

From the public source at tag `rust-v0.167.0-alpha.4.1` (`tui/src/dynamic_tools.rs`, `dynamic_tools_mcp.rs`, `app_server_session.rs`):

- The interactive client always adds thread tools for a local app server. No feature or configuration key turns them off. A `mcp_servers.codex_tui` entry of the user's only changes the variant: the six above instead of twelve (which include creating and messaging threads).
- Listing uses the local state database only and the current account; the thread store is local (a remote endpoint is no longer supported). The launcher removes inherited `CODEX*` variables, so the store is the test `CODEX_HOME`. It holds one thread, the test conversation. The everyday Codex home was not read or probed.
- The handler runs inside the client. No approval step was found in it, and the sandbox does not apply: the title and archive tools can change test threads, and `read_thread` can show one test conversation to another without Kaiwen.

Not verified live: the behaviour of any of these tools. **Proposed exception (needs maintainer approval):** accept the six tools, local to the disposable home; a counted turn whose rollout contains any `codex_tui` call is invalid.

## MCP path

| Capability | State |
|---|---|
| Server initialisation, 10 tools, instructions to record without being asked | Proven offline; the real client listed 10 tools (`/mcp`) |
| Standing instruction and skill present in the conversation | Seen in the rollout |
| Consent for the conversation | Proven live (turn 2 was captured) |
| 8 hooks installed and trusted | Proven live (`/hooks`, capture) |
| `_meta.callId` equals the hook's `tool_use_id` | Read in Codex source (`core/src/mcp_tool_call.rs`, `tools/handlers/mcp.rs`); **not verified live** |
| Hook tool name (`mcp__kaiwen_memory__…`) accepted, call bound, record stored with evidence | Proven offline with synthetic hook input and MCP requests (`bound 1`, `binding: conversation`; an unannounced call is refused) |
| Code-mode host runs a nested Kaiwen call; hooks fire for it; arguments digest identically | **Needs a live model** |

Why turn 2 made no call is **not known**. Kaiwen's context and standing note were present. Possible factors, none demonstrated: the resumed conversation contained turn 1's "I couldn't access the tools"; in code mode the Kaiwen tools are deferred and must be looked up first; model behaviour.

## `memory_fts` checksum warning

`status` reported `fts5: checksum mismatch` after any write. Cause: it ran `PRAGMA quick_check` on a pooled read connection. With the bundled SQLite 3.54.1, a connection that has already checked an FTS5 index reports a false mismatch after another connection writes. A fresh connection, the writer, `doctor`, another SQLite build (3.49.1) and the same connection after a search report no problem. **False positive, not corruption.** Fix: `status` checks on a fresh read-only connection. Regression test `status_integrity_stays_ok_after_writes_and_still_reports_a_damaged_index` failed before the fix and also confirms a deliberately damaged index is still reported. The `km-cross` daemon still runs the build without this fix.

## Other findings

- Codex's `SessionStart` hook runs only with the first message, so that message of a new conversation cannot be authorized in advance.
- ADR-0033 accepted (architecture only); the dependency-review ADR is now ADR-0038, accepted likewise.

## Verification

`cargo test --workspace --locked`: 350 passed, 0 failed, 4 ignored. `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo fmt --all -- --check`: clean. `python scripts/test_pty_drive.py`: 8 passed (run before the live-testing stop). Not verified: everything marked above, K3, K5, K6, K7 and K8 for Codex, and K4 from Codex to Claude.
