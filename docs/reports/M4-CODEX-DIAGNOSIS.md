# M4: Codex integration diagnosis and cross-agent status

> **Status:** M4 NO_GO · **Date:** 2026-12-05 · Synthetic data only

Codex CLI `0.167.0-alpha.4.1` (bundled executable, model `gpt-5.6-luna`, Free ChatGPT plan), Claude Code `2.1.81` (`claude-sonnet-4-6`, Pro). Kaiwen Memory built from e99be14. Disposable environment `C:\kaiwen-test\km-cross`; one vault, one daemon, one workspace and project, separate principals and project directories.

## Live turns before the diagnosis

| Turn | Result |
|---|---|
| Claude 1 | A Turkish decision (`HERON-7304`) was recorded without being asked: `unverified`, authored by the agent, evidence is this conversation's user message, call-id binding 2 bound / 0 unbound. |
| Codex 1 | **Invalid setup (operator error).** `code_mode_host=false` disabled every tool call (`code-mode host is disabled`). Nothing reached the server. The unauthorized read/write check (K6) was not attempted: UNVERIFIED. The unauthorized message was not captured. |
| Codex 2 | **K2 FAIL.** The model answered with `HERON-7304` from Kaiwen's injected context, said it was adding the new decision, and made **no tool call**. `OSPREY-2400` is not a memory. |

Used at that point: Claude 1 of 2, Codex 2 of 5. K4 was demonstrated in one direction only (Claude to Codex, through injected context). In turn 2 the shareable marker was injected and the `local_only` marker was absent.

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

## Maintainer decisions after the diagnosis (2026-12-05)

- **Isolation exception, this disposable synthetic environment only:** the `codex_tui` tools are accepted; any turn that invokes one is invalid. This is not a production isolation exception.
- The test daemon now runs the fbd99a3 build (SHA-256 `ED42FC78…B44E1`); vault, memories and events were unchanged by the swap. The previous binary is kept beside it. The Codex session already open kept its MCP server process from the e99be14 build, whose MCP code is the same.
- **Test-harness workaround, not native consent behaviour:** for one conversation, identified by the maintainer from `/status`, the product's `SessionStart` handler was run with synthetic input before the first message, and that pending entry was then allowed. It stored no event.

## Codex turn 3: explicit write (run by the maintainer)

A new conversation (authorized through the workaround) was asked explicitly to call `memory_remember`. **This does not count as automatic creation; K2 stays FAIL.**

| Check | Result and evidence |
|---|---|
| Real client runs Kaiwen tools through code mode | PASS: `memory_recall` (no items) then `memory_remember`, both completed |
| Call-id binding (K7, Codex) | PASS: results say `binding: conversation`; diagnostics `meta_keys` include `callId`, `bound 2`, `unbound 0` |
| Durable record | `mem_08beb0d3e4978f450659b68306927aed` r1, commit `c_1099411c1d62fbaebe6958875af08290`, `unverified`, agent-authored by the Codex principal |
| Provenance | Evidence is the user-message event `evt_97a436a7ef88de5fdf9fa5ac3eba05a4` of that conversation's session `ses_3b265cbb943fd903b5321e95115b35ed` |
| Sharing label | `trusted_agents` |
| Effective tool restriction | The model tried `tools.exec_command` to read a file: `not a function` |
| `codex_tui` | Listed in `ALL_TOOLS`, never called: the turn is valid under the exception |
| Model requests | 5 token-usage records for the one turn |

Whether approval dialogs appeared is not recorded in the client's files.

## Codex turn 4: restart, revision and dependency (run by the maintainer)

Before it, the owner added a note depending on Claude's record, revised that record to r2 (`PLOVER-6073`, the note became `needs_review`) and restarted the daemon. New conversation, authorized through the workaround.

| Check | Result and evidence |
|---|---|
| K3 recall in a new conversation after daemon restart | PASS: injected context and `memory_recall` returned the record at r2 |
| K5 revision and dependency | PASS: answered the r2 value; the r1 value appears nowhere in the rollout; the model called `memory_get` and reported its `dependency_review` field (1 dependent, `needs_review`); injected context carried the `REVIEW` line without the dependent's text |
| K7 | `bound 5`, `unbound 0`; two searches and one get, all `binding: conversation` |
| Positive sharing control | PASS: the shareable marker is in the tool results |
| Negative sharing control | PASS: the `local_only` marker appears nowhere in the rollout |
| Writes | None |
| Validity under the exception | `codex_tui` listed, never called. A shell call was attempted again and does not exist |
| Model requests | 5 token-usage records |

Codex budget: 4 of 5 turns used.

## Claude turn 2 (run by the maintainer)

New conversation, native consent flow. Two `memory_recall` calls, both `binding: conversation` (`bound 4`, `unbound 0`), no writes. Claude reported the Codex-authored record (`KESTREL-5821`), the r2 export name, and the dependent awaiting review, whose id came from the `dependency_review` field. The r1 value and the `local_only` marker are absent from the transcript. Model: `claude-sonnet-4-6`.

**K4 is not met.** Claude to Codex was shown with an automatically recorded decision. Codex to Claude was shown only with a record Codex wrote on explicit request. Claude budget: 2 of 2 used.

## Cross-agent transport and K4

Bidirectional transport through Kaiwen Memory **is demonstrated** (Claude to Codex, Codex to Claude). The original K4 requirement, that each side records its decision **automatically**, is **not met**: Codex's record was an explicit write, and K2 stays FAIL.

## K8 purge (maintainer-approved, `km-cross` only)

Approved dry-run: session `ses_3b265cbb943fd903b5321e95115b35ed` (4 events, 1 checkpoint) and memory `mem_08beb0d3e4978f450659b68306927aed` (1 commit, 1 operation). The plan was re-run and matched field for field before it was confirmed (redaction `red_e22ac150d9ac42a4475ff64aa6777538`, `cleaned: true`, no unidentified session). Then `stop`, `compact`, `start`.

| Check | Result |
|---|---|
| Targeted memory | Title, content, evidence note and commit message `[redacted]`; marked `needs_review`; not returned by search. The row remains as a tombstone |
| Targeted events | All 4: `payload` null, `reason: purged` |
| Nothing else removed | Same memory, event and session ids before and after |
| Conversation cannot be authorized again | `consent allow` refused (`no such session`, a message that does not say it was purged), also after restart |
| Index and database | `integrity ok`, 5 indexed = 5 active |
| Managed storage scan | 35 files, 0 unread, **1 file (`vault.db`) still holds the marker twice** |

Remaining occurrences of `KESTREL-5821`, none deleted:

| Where | Kind |
|---|---|
| `evt_f87c19094df130383e983b5fc6f67f55`: Codex turn 4's captured reply (`ses_5146664eabb3116aa78f32068e36c0e5`) | Copy in another conversation, Kaiwen-managed |
| `evt_2bb782c2b02470c7e7bf0c9e2b98c679`: Claude turn 2's captured reply (`ses_b6b2bfec07e2d96721673f0c55b99766`) | Copy in another conversation, Kaiwen-managed |
| Codex `history.jsonl`, `state_5.sqlite(-wal)`, `thread_history_1.sqlite(-wal)`, rollouts of turns 3 and 4; Claude's transcript of turn 2 | Native client data, which Kaiwen cannot purge |
| `record\codex-rollout-B.jsonl`, `codex-rollout-C.jsonl`; this report | Test evidence |

The two managed copies are the documented limit of linked redaction (ADR-0033): the plan listed no candidate for them. **The "no managed copy remains" condition of D8 is therefore not met**; whether that is acceptable is the maintainer's judgement.

## Codex turn 5: purged conversation (run by the maintainer)

Read and write both refused; nothing stored. Details and verdicts: [consolidated acceptance](M4-CONSOLIDATED-ACCEPTANCE.md#final-codex-turn-the-purged-conversation). Codex budget: 5 of 5.

## Verification

`cargo test --workspace --locked`: 350 passed, 0 failed, 4 ignored. `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo fmt --all -- --check`: clean. `python scripts/test_pty_drive.py`: 8 passed (run before the live-testing stop). Not verified live: the unauthorized read/write check (K6) for a never-authorized Codex conversation.
