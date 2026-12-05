# M4: Live validation preparation

- Date: 2026-12-03
- Status: **`READY_FOR_LIVE_VALIDATION`** (live validation has not been run)
- Branch: `feat/m4-agent-integrations`, from `e225b5b`
- Installed clients: Claude Code 2.1.81; Codex Desktop 26.1120.6357.0 (bundled `codex-cli 0.167.0-alpha.4.1`)
- Procedure: [M4-LIVE-SMOKE](../M4-LIVE-SMOKE.md)

> Updated by [M4 consolidation](M4-CONSOLIDATION-REPORT.md): the statements below that hooks never create memory or checkpoints, that no transcript is read and that context is not deduplicated describe the state before it. After maintainer corrections, statement extraction is off by default and context is again sent whole.

## Changes

- `integration package codex`: local marketplace and plugin (skills, MCP server, hooks).
- `connect --plugin`: credential and directory registration without client files.
- Claude Code `PostToolUseFailure` captured; before this, failed tool calls were lost.

## Capture coverage

Field names come from current vendor documentation. Event names were found in the installed Claude Code binary; Codex listed the seven configured hooks. **No payload from a real client has been observed.**

| Content | Claude Code | Codex |
|---|---|---|
| User prompts | `UserPromptSubmit.prompt` | same |
| Final reply of a turn | `Stop.last_assistant_message` | same |
| Text between tool calls, reasoning | **missing** | **missing** |
| Successful tool calls and results | `PostToolUse` (clipped to 4 KiB each) | same; which tools fire it is unverified |
| Failed tool calls | `PostToolUseFailure` | unverified |
| Interrupted turns, denied permissions | **missing** | **missing** |
| Subagent replies | **missing** (`SubagentStop` not registered) | **missing** |
| Compaction summary | **missing** (start and completion only) | start and completion only |
| Session identity | Kaiwen session per native session; the native id stays in a local state file | same |
| Project identity | connected directory to workspace and project | same |
| Checkpoint boundaries | `PreCompact`, `SessionEnd` recorded as events; **no checkpoint is created** | same, plus `PostCompact` |

**Hooks store raw events. They never create structured memory or checkpoints.** Only `memory_remember`, `memory_batch`, `memory_checkpoint` (model calls) or the owner do. A decision mentioned in ordinary conversation is therefore recalled later only if the model chose to record it. Step A/B2 of the procedure measures this; it may well fail. Raw events are never injected as context.

### Transcript parser: proposal only, not built

The gaps above are intermediate and subagent text; prompts and final replies are available, so a parser is not needed for the smoke test. If wanted later: opt in per project; read only the `transcript_path` a hook supplies, inside the client's own session directory, with the existing path and link checks; one parser per client version with synthetic fixtures; unknown version or shape reads nothing. It needs its own ADR. A parser would not by itself turn conversation into structured memory.

## Codex plugin

Verified with the bundled binary and a temporary, empty `CODEX_HOME` (no model turn, no sign-in, global configuration untouched):

| Check | Result |
|---|---|
| `plugin marketplace add`, `plugin add` | installed and enabled |
| Hooks | seven discovered, all `untrusted` (native trust applies) |
| Skills | four discovered |
| MCP server launch directory (probe server) | the project directory |

Not verified: the Desktop UI, hook execution, and the plugin with a real daemon behind it. The package uses the `.codex-plugin` layout that the installed vendor plugins use; current documentation recommends a newer portable layout for new packages.

## Client checks without model turns

| Check | Result |
|---|---|
| Codex app-server with project configuration | seven untrusted hooks, four skills, ten MCP tools |
| MCP calls made through Codex | `memory_recall`, `memory_get` return the shared record; the local-only record is not returned, and `get`/`history` of its id give `NOT_FOUND` |
| `claude mcp list` (temporary config directory) | `Connected` |
| Hand-fed hook payloads, both adapters | events accepted and processed |
| Owner update of a decision with a dependent record | old revision kept; dependent `needs_review` |
| PowerShell setup, update and cleanup commands of the procedure | ran in a temporary directory (client launch and plugin lines excluded) |

This supports protocol compatibility for these two clients. It is not a security review of the MCP server.

## Context size (one short matching record; characters / 4)

| Hook | Characters | About tokens |
|---|---|---|
| `SessionStart` | 277 | 69 |
| Prompt matching the record | 404 | 101 |
| Unrelated prompt ("Write a haiku about rain.", "ok thanks") | 0 | 0 |

Sizes grow with matching records up to the 800-token budget per package; a checkpoint handoff at start can add up to 4500 characters (not measured). **There is no deduplication**: a matching record is injected again on every matching prompt.

## Security

The same-user limitation stands: authorization covers the API and MCP tools, not files. The procedure removes Claude Code's file and shell tools; Codex Desktop offers no equivalent here, so the maintainer must refuse commands and discard turns that ran one. Token expiry, rate limit and authorization rules are unchanged. Existing user-level hooks of both clients were listed by event name; Codex Desktop will run the user's `Stop` hook during the test.

## Verification

Local, Windows: `fmt`, `clippy -D warnings`, rustdoc `-D warnings`, doc links and `cargo audit --no-fetch` clean. `cargo test --workspace --locked`: production 175 passed, 2 ignored (smoke measurements); spikes 112 passed. Remote CI has not run.

## Remaining blockers

1. Live runs need the maintainer: client launch, trust prompts, 6 to 8 paid turns.
2. Automatic structured capture depends on model behavior (above). If B2 fails, accepting M4 needs either model-initiated recording through stronger instructions or a deliberate extraction design.
3. Unverified: hook field names on these versions; Codex hook execution on Windows; the Desktop UI path; `--setting-sources` and `--disallowedTools` behavior in an interactive 2.1.81 session.
4. ADR-0028 is Proposed.
