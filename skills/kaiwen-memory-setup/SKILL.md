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
   permission prompt.
6. Remove with `kaiwen-memory disconnect <client> --project-dir <dir>`. Memory is kept.

`--scope user` installs into the home configuration; capture still happens only inside connected
directories. Codex has no generated plugin package; Antigravity is not supported.
