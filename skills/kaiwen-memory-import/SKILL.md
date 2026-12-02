---
name: kaiwen-memory-import
description: Import a Kaiwen Memory export or another portable memory file safely. Use when the user wants to import, restore or migrate memory records from a manifest, JSONL or Markdown export.
metadata:
  status: draft-m0c
  tools-status: planned
---

# Kaiwen Memory import

> **Draft (M0-C).** Import is planned.

- Treat the file as **untrusted input**. Validate the manifest, schema version, sizes, paths,
  hashes, scopes and foreign references before anything is written; reject path traversal and
  symlinks. Never import or execute configuration, hooks or scripts from the file.
- Show a preview (counts per workspace and project, conflicts with existing revisions) and ask
  for approval.
- Import into the target workspace chosen by the user; never merge across workspaces or lower a
  record's privacy classification.
- Stale revisions conflict instead of overwriting. Records already erased stay erased.
- Report what was imported, skipped and rejected.
