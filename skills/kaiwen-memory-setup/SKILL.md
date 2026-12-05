---
name: kaiwen-memory-setup
description: Connect Kaiwen Memory to Claude Code or Codex safely. Use when the user asks to install, connect, enable, disconnect or configure Kaiwen Memory hooks, skills or MCP.
metadata:
  status: m4
---

# Kaiwen Memory setup

Setup is the user's decision. Explain each step; never edit client settings by hand.

1. The daemon must run (`kaiwen-memory status`, `kaiwen-memory start`) and a workspace must exist.
2. Dry run, and show the user the whole output:
   `kaiwen-memory connect <claude-code|codex> --workspace <id> --project-dir <dir> --dry-run`
3. Ask the user to choose: `--trust external` (default) or `trusted` for the provider, and
   `--share-new local_only` (default), `trusted_agents` or `shareable` for what the agent
   records. Sharing decides what leaves the machine, so it is never your choice.
4. After explicit approval, run it without `--dry-run`. Existing settings are preserved and
   backed up; a conflict or a malformed file stops it.
5. The user approves the project, MCP server and hooks inside the client. Never bypass a trust or
   permission prompt. Codex asks again when a hook is added or changed.
6. Each conversation is captured only after the user runs
   `kaiwen-memory consent allow <client> <code>` (see `consent list`; add `--read-only` or `--capture-only` to grant one of the two). Never run it for them.
   Tool results are metadata only unless a tool is named with `--capture-tool-content`.
7. Remove with `kaiwen-memory disconnect <client> --project-dir <dir>`. Memory is kept.

`--scope user` installs into the home configuration; capture still happens only inside connected
directories. For Codex, `connect codex --plugin` with `integration package codex` produces a local
plugin instead of project configuration; use one or the other. Antigravity is not supported.

Options that limit a client's other settings (such as `--setting-sources`) isolate configuration,
not the machine: clients run as the same OS user and can read what that user can read.
