---
name: kaiwen-memory-doctor
description: Diagnose a Kaiwen Memory installation. Use when memory context is missing, capture seems to have stopped, hooks do not fire, or the user asks whether Kaiwen Memory is working.
metadata:
  status: draft-m0c
  tools-status: planned
---

# Kaiwen Memory doctor

> **Draft (M0-C).** `kaiwen-memory doctor` is planned.

Check, in order, and report facts only (never include conversation content or secrets):

1. Daemon reachable and identity matches the vault; schema version compatible.
2. Vault location is local and outside any synchronised folder; permissions are user-only.
3. Client version and which hook events are registered, trusted and enabled (Codex needs user
   trust per hook).
4. A synthetic capture fixture reaches the event log; offsets advance only after acceptance.
5. Context delivery: the last context id, epoch and the memory ids and revisions handed to the
   client. Delivery to the client is not proof that the model used the context.
6. Backup age and last verified restore.

Classify every item as verified, degraded, unsupported or failed, and propose the smallest fix.
