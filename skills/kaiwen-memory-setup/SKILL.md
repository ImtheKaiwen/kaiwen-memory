---
name: kaiwen-memory-setup
description: Connect Kaiwen Memory to an AI client safely. Use when the user asks to install, connect, enable or configure Kaiwen Memory hooks, skills or MCP for Claude Code, Codex or Antigravity.
metadata:
  status: draft-m0c
  tools-status: planned
---

# Kaiwen Memory setup

> **Draft (M0-C).** No installer exists yet; commands shown are illustrative.

1. Inspect first: client name and version, operating system, existing configuration files. Do
   not edit anything yet.
2. Run the planned dry run (`kaiwen-memory connect <client> --dry-run`) and show the user the
   exact files, entries and permissions it would change. **Get explicit approval** before the
   non-dry-run command.
3. Only managed entries (marked `--managed-by=kaiwen-memory`) are added. Existing hooks, MCP
   servers and settings must be preserved. If a name conflicts or the file is malformed, stop and
   report instead of overwriting.
4. A backup is written before any change; tell the user where it is and how to roll back
   (`kaiwen-memory disconnect <client>`).
5. Some clients need the user to review and trust new hooks themselves (Codex: `/hooks`).
   Report that step as pending until the user confirms.
6. Finish with `kaiwen-memory doctor` and report each integration as verified, degraded,
   unsupported or failed. A started process is not a working integration.
