# M4: isolation investigation with the existing account

Date: 2026-12-04. Client: Claude Code 2.1.81, Windows. Gate G1 stays **BLOCKED**. No model turn, sign-in or connector call was made for this investigation.

## Cleanup

- Deleted `claude-home\.credentials.json` of the test environment without opening it. `claude auth logout` was not used: whether it revokes anything server-side is not documented in the pages read.
- Removed `oauthAccount`, `userID` and `claudeCodeFirstTokenDate` from the isolated `.claude.json` and its backups. A scan found no e-mail address or token left (plugin clone and changelog cache not scanned).
- The isolated client reports signed out. The everyday credential file kept its modification time and `settings.json` its hash. The everyday client was not started.
- The server-side grant of the test sign-in was **not** revoked.
- Test evidence, the transcript of the accidental turn and the vault are kept. The daemon is stopped.

## Offline probe

[`scripts/m4-offline-probe.py`](../../scripts/m4-offline-probe.py): `claude -p` against a fake API on 127.0.0.1, placeholder key, throwaway home, configuration and project, canary files, stand-in MCP servers.

| Observed in the outgoing request or on disk | No isolation flags | Launcher flags |
|---|---|---|
| Tools offered | 24, including shell, file, web, agent and the user-level MCP server | `Skill` and the one MCP tool from `--mcp-config` |
| User instruction file | sent | not sent |
| User skill | sent | not sent |
| User-level hook | ran | did not run |
| Project hook | ran | ran |
| Auto-memory section | sent | not sent |
| Instruction file in a **parent directory** | sent | **still sent** |

Limits: print mode with an API key, not the interactive subscription session; no installed plugin or managed policy was planted; skills built into the client were not enumerated; says nothing about account connectors. The probe did not clone a plugin marketplace in any run, so it proves nothing about that; the earlier interactive session had cloned the official one into the isolated directory. The launcher now sets `CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL=1` (effect in an interactive session unverified at the time of the probe).

## Account connectors

Read from the 2.1.81 binary (static reading, not observed at run time):

1. `ENABLE_CLAUDEAI_MCP_SERVERS` set to `0`, `false`, `no` or `off` makes the connector fetch return nothing before any request.
2. In the interactive connection manager the fetch is not called at all under `--strict-mcp-config`.
3. `disableClaudeAiConnectors` does not occur in this binary. It is documented for settings, so it needs a newer client.

Documentation (read 2026-12-04 by a research agent; long pages partly summarized, so unverified wording): `ENABLE_CLAUDEAI_MCP_SERVERS`, the auto-memory and marketplace variables, `--setting-sources` and `--strict-mcp-config` are described; no page read says `--strict-mcp-config` excludes claude.ai connectors; `--tools` does not limit MCP tools; credential separation by `CLAUDE_CONFIG_DIR` on Windows is not stated.

## Status of each isolation property

| Property | Evidence | Status |
|---|---|---|
| Separate configuration and credential file | observed: signed out before sign-in, file created inside the directory, everyday file unchanged | observed on this machine |
| Tool restriction, user hooks, user instructions and skills, native memory | offline probe | verified for print mode only |
| Only the configured MCP server | offline probe | verified for local configuration, not for account connectors |
| Account connectors excluded | two gates in the binary | **not demonstrated** |
| Plugins | none installed in the isolated directory | **not verified** |
| Background capture of other conversations | Kaiwen hooks are project-level; capture needs per-conversation consent (offline tests) | not verified live |
| Server side: usage quota, stored history, account settings | shared with the everyday account | **cannot be isolated** with one account |

## Safest path to live acceptance (proposed)

A second subscription is not a product requirement, and not necessary for the local properties. With one account the gate could be met like this, with pass criteria unchanged:

1. The maintainer states which connectors the account has (read in the browser, nothing changed). With none, there is nothing to leak through that route. With some, their absence in the session is a meaningful check.
2. Authorize one sign-in into a new isolated directory. No model turn.
3. Run `-Check`, then `/status`, `/mcp`, `/hooks`, `/memory`, `/context`, `/plugin` through `pty_drive.py`, with a debug log; the log must show no connector fetch.
4. Pass only if every row of G1 passes. Anything unreadable stays unverified and G1 stays BLOCKED.
5. Keep the test project free of parent instruction files; check before each launch.
6. Delete the isolated credentials afterwards.

Accepted risk if approved: connector isolation rests on client-side settings of one client version, and the test uses the everyday account's quota and history. If that is not acceptable, a separate account is the alternative; whether a free one can run this client was not checked. API-key use is excluded (paid).

Turn budget: four Claude Code turns remain, equal to the planned rows, with no reserve.

## Terminal automation

`pty_drive.py` runs the client in a ConPTY with no shell in the input path, accepts only seven command names (and confirms a dialog only on an exactly matching choice), sends Enter only after the input line reads back exactly, otherwise kills the process, and refuses to run under MSYS. `python scripts/test_pty_drive.py` (PowerShell, needs pywinpty): 5 tests passed against a mock program, including rewritten, truncated and pre-filled input. Not part of CI. Not yet run against the real client, whose prompt rendering may differ; the driver then refuses rather than submits.

## Live G1 attempt with the existing account (2026-12-05, commit 4b75700)

Result: **BLOCKED**. No natural-language prompt was sent; the session transcript has no assistant entry.

| Requirement | Live evidence | Status |
|---|---|---|
| Account and subscription | `/status`: Claude Pro account, the maintainer's own address | shown |
| MCP servers | `/status`, `/mcp`, debug log: only `kaiwen-memory`, connected | shown |
| Account connectors excluded | none listed; no connector fetch line in the debug log. Which connectors the account has is unknown, so absence may be trivial | **not demonstrated** |
| Hooks | `/hooks`: eight events with one hook each, matching the project file; source label `Local` opened for one | shown |
| Native memory | `/memory`: auto-memory off; no instruction file in the isolated directory or project; log: no CLAUDE.md or rules files | shown |
| Plugins | `/plugin`: no marketplace; only the project MCP server under "Built-in"; log: 0 plugins, auto-install skipped. Four project skills and eight bundled skills load | shown |
| Shell, file, external tools | `/context` **not run**: its token counting can fall back to a real Haiku request | **not verified live** |
| Other conversations, durable capture | 0 events, 0 sessions, 2 memories before and after; one new pending consent entry | shown for this session |
| Inherited instructions and configuration | none above the project; no managed policy; setting sources: project local and command line | shown |

**Unplanned model request, likely.** In 2.1.81 an interactive subscription session sends a `max_tokens: 1` "quota" request at startup unless `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` is set (static reading; the launcher does not set it; the debug log shows a client being created at that point but not the request). It carries no conversation text. It would apply to the interactive session starts of 2026-12-04 and 2026-12-05. Not noticed in earlier reports. Add the variable before any further launch and confirm its effect.

Afterwards: session closed, daemon stopped, isolated credential file deleted and account fields removed, debug log deleted after a sanitized excerpt was saved in the test environment. Everyday credential file and settings unchanged. The server-side grants of both test sign-ins were not revoked.

Open before live acceptance: the account's connector list; a safe live reading of the tool list; the startup request.

**Update, same day:** confirmed offline with [`scripts/m4-offline-startup-probe.py`](../../scripts/m4-offline-startup-probe.py) (interactive start, placeholder subscription token, fake API, nothing typed): variable unset, one model request with `max_tokens: 1`; variable set, none. The launcher now sets it. The maintainer authorized `/context` including its possible token-counting request; diagnostic requests are counted apart from the conversational turns.

## G1 on commit 9637761: PASS for this account (client-side)

| Requirement | Live evidence |
|---|---|
| Account | `/status`: the maintainer's Claude Pro account |
| MCP servers | `/mcp`, `/status`: only `kaiwen-memory` |
| Tools | `/context`: ten `kaiwen-memory` MCP tools and no other MCP tool; system tools 423 tokens; log: tool search unavailable. Built-in tool names are not listed by `/context`; that only `Skill` remains is inferred from that size and the offline probe |
| Hooks | `/hooks`: eight, the project's |
| Native memory, instructions | `/memory`: auto-memory off; log: no CLAUDE.md or rules files |
| Plugins | none; four project and eight bundled skills load |
| Durable capture | no consent given; nothing captured |

`/context` ran with authorization. The log shows no token-count fallback, so no diagnostic model request was observed. No conversational turn; four remain.

**Not proven:** that connectors are excluded on an account that has connected applications. The maintainer's connector list was not received. The session itself held no connector, which is what safety on this account needs. Quota, server-side history and account settings are shared.

**Correction:** in the sessions of 2026-12-04 and 2026-12-05 the automation accepted first-run dialogs, including folder trust and (2026-12-04) use of the project MCP server. Those are permission prompts that a person should answer. This run showed none. Acceptance turns need tool approvals, so the maintainer drives them.

