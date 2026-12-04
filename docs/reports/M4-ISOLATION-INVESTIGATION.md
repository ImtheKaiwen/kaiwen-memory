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
