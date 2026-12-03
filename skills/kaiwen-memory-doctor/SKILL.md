---
name: kaiwen-memory-doctor
description: Diagnose a Kaiwen Memory integration. Use when memory context is missing, capture seems to have stopped, hooks do not fire, or the user asks whether Kaiwen Memory is working.
metadata:
  status: m4
---

# Kaiwen Memory doctor

Report facts only, never conversation content or secrets.

1. `kaiwen-memory doctor` (vault and daemon).
2. `kaiwen-memory integration doctor <claude-code|codex>`: daemon, profile, credential (it
   expires; renew with `kaiwen-memory integration rotate <client>`), configuration drift, and
   events still waiting in the local spool.
3. In the client, check that the hooks and the `kaiwen-memory` MCP server are listed, approved
   and trusted (Claude Code: `/hooks`, `/mcp`; Codex: `/hooks`).
4. `memory_status` from inside the client proves the tool path only.

Classify each item as verified, degraded, unsupported, unverified or failed. A context handed to
the client is not proof that the model used it.
