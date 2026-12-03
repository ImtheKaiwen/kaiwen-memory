# M4: Consolidation, checkpoints, transcripts, context efficiency

- Date: 2026-12-03
- Status: **`READY_FOR_LIVE_VALIDATION`** (offline work only; no client was run for this work)
- Design: [ADR-0029](../adr/0029-consolidation-checkpoints-transcripts.md) (Proposed)

## State after maintainer corrections

| Area | Automatic | Best effort, opt-in or unverified |
|---|---|---|
| Capture | raw hook events | whether each client runs the hooks |
| Memory from conversation | none guaranteed | the model records it, from ordinary language in any language |
| Marked statements | off | per project; unverified, `local_only` |
| Checkpoints | recovery points: activity count only | summaries exist only if an agent or user saved one |
| Transcripts | off | experimental; **formats assumed**, synthetic fixtures only |
| Context | full content every time | filler prompts not looked up |

Corrections to the first version (`1ed4b72`): extraction was on for all projects and its records took the client's sharing default; automatic checkpoints carried the older task forward; unchanged records were replaced by a pointer (removed, so repeated context is **not** reduced); the transcript flag is now `--experimental-transcripts`.

## Not done

- No real client was run; no transcript format was verified.
- Model-initiated recording from ordinary conversation, including Turkish, is unmeasured.
- Search is literal by default: inflected Turkish questions can miss. The test shows retrieval only where words match.
- No deduplication by meaning; no recovery checkpoint for sessions only marked interrupted by the idle timer.
- Earlier Codex client checks (MCP tools, plugin discovery) were not repeated after these changes.

## Tests

`m4_consolidation.rs`: extraction off by default with a Turkish question; per-project opt-in, local-only, pasted lines; recovery checkpoint fields and the older-summary warning; full content on repeats; transcript fixtures. Extractor unit test.

## Verification

Local, Windows: fmt, clippy (`-D warnings`), rustdoc (`-D warnings`), documentation links and OpenAPI drift clean; `cargo audit --no-fetch` exit 0.

- Production tests: 181 passed, 2 ignored (smoke measurements).
- Spike tests: 112 passed.

The documented `config.json` edit was run once on a temporary vault and the daemon started with it. Remote CI has not run. No performance or token measurement was taken.

## For the maintainer, when available

1. Review ADR-0029.
2. Run [the live procedure](../M4-LIVE-SMOKE.md).
