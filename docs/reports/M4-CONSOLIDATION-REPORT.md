# M4: Consolidation, checkpoints, transcripts, context efficiency

- Date: 2026-12-03
- Status: **`READY_FOR_LIVE_VALIDATION`** (offline work only; no client was run for this work)
- Design: [ADR-0029](../adr/0029-consolidation-checkpoints-transcripts.md) (Proposed)

## Delivered

| Area | Automatic and deterministic | Best effort or unverified |
|---|---|---|
| Capture | raw hook events | whether each client runs the hooks |
| Consolidation | marked lines of user messages | everything else, through the model |
| Checkpoints | compaction, session end, every 25 captured items | task content exists only if an agent or user saved it |
| Transcripts | off by default; path, session, directory, version and time checks | **line formats assumed**, synthetic fixtures only |
| Context | repeats named instead of resent; filler prompts not looked up; handoff entries already in the package dropped | effect on model answers |

## Not done

- No transcript format was verified against the installed clients.
- No similarity deduplication between model-written and extracted records.
- No checkpoint for sessions only marked interrupted by the idle timer.
- No relevance score threshold was added: no data to choose one.
- No safe deltas: delivery still cannot be confirmed.
- The earlier Codex client checks (MCP tools, plugin discovery) were not repeated after these changes.

## Context cost

The standing instruction adds about 360 characters (about 90 tokens) at each session start. A named repeat costs the id, label, title and a fixed sentence; for very short records it is **longer** than the content, so savings appear only with longer records. Not measured on real sessions.

## Tests

`m4_consolidation.rs` (three end-to-end tests with a real daemon) and a unit test of the extractor; two earlier expectations updated for the new repeat behaviour.

## Verification

Local, Windows: `fmt`, `clippy -D warnings`, rustdoc `-D warnings`, doc links, OpenAPI check and `cargo audit --no-fetch` clean. `cargo test --workspace --locked`: production 179 passed, 2 ignored (smoke measurements); spikes 112 passed. Remote CI has not run.

## For the maintainer, when available

1. Review ADR-0029, especially extraction being on by default.
2. Run [the live procedure](../M4-LIVE-SMOKE.md).
