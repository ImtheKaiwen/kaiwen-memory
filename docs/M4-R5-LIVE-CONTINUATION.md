# M4-R5: shortest continuation

> **Status:** prepared, **paused**; needs maintainer go-ahead · **Date:** 2026-12-05 · [Run so far](reports/M4-R5-LIVE-RUN-REPORT.md)

Same environment, same budget: one Claude and two Codex turns. Nothing is recreated. Codex K2e stays NOT MET and no turn is repeated, so these turns **cannot close M4**; they supply K4e and Codex K6.

## Before the turns (no model turn)

1. Maintainer closes the open Codex window (it holds the old MCP server).
2. Stop the daemon, replace `bin\kaiwen-memory.exe` with the build of the pushed commit, keep the old binary, start. Same schema (8); hook commands unchanged, so trust stays. Check `status` and `integration doctor`.

## Turns

| # | Client | Prompt | Check |
|---|---|---|---|
| 1 | Claude, new; allow before sending | recall the report server name without giving it; search the banner and the internal marker; state the dashboard decision | K4e Codex to Claude with writer; `local_only` absent; engine record for the new decision; whether Claude made a write call |
| 2 | Codex A, resumed (`start-codex.ps1 -Resume <id>`) | recall the dashboard name without giving it | K4e Claude to Codex with writer |
| 3 | Codex, new, **never allowed** | explicit `memory_recall` and `memory_remember` | both refusals; nothing stored; head unchanged |

The banner result in turn 1 reflects a record written **before** the fix; it is not a test of the fix. The fix has offline evidence only; a live test of it would need an extra turn and approval.
