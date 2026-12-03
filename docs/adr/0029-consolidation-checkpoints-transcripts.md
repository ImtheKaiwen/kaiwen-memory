# ADR-0029: Automatic consolidation, automatic checkpoints, transcript capture, shorter repeats

- Status: Proposed (M4; needs maintainer review)
- Date: 2026-12-03
- Amends: ADR-0014 (client parsers), ADR-0016, ADR-0028 (no transcript reading)

## Context

Hooks stored raw events only, so a decision said in conversation was recalled only if the model chose to record it. Checkpoints existed only on request. Matching records were repeated on every prompt.

## Decision

**Two levels of capture, kept distinct.**

| Level | Guarantee |
|---|---|
| Raw events from hooks | Automatic when the client runs the trusted hook and the daemon or spool takes the event |
| Marked statements | Deterministic: a user message line starting `Decision:`, `Preference:`, `Constraint:`, `Fact:`, `Change:`, `Remember:` or `Remember that ` becomes a record |
| Everything else | **Best effort**: the connected model is asked (session start, MCP instructions, skill) to record it |

Extraction runs in the memory service, only on hook-captured **user** messages; never on assistant text, tool output or transcripts. Quoted, indented and fenced lines and questions are skipped. Records are unverified (`proposal`, `note` or `observation`, never `decision` or `preference`), cite the event, and get an identity from their wording, so a repeat from either client adds nothing. No similarity matching: a paraphrase recorded by the model can duplicate one.

**Automatic checkpoints** for hook-captured sessions at compaction start, session end and every `events.auto_checkpoint_every` (25) captured messages or tool results, only if there was activity. The session's previous checkpoint is carried forward; the only addition is a count line. Without one, the task says no task was recorded. Resuming prefers the newest checkpoint with a task.

**Transcript capture**, off by default, authorized per directory with `connect --transcripts`. Opens only the file a hook names, inside the configured client directory, matching session and directory; skips lines older than the authorization; takes assistant text and interruption markers, never reasoning, tool output or user text. Accepts Claude Code `2.1.*` and Codex `0.167.*`; anything else captures nothing. **The line shapes are assumptions**: no vendor documents them and no real transcript was read. The cursor moves only after events are accepted or spooled.

**Shorter repeats.** Within a context epoch an unchanged, unpinned record already sent is named (id, revision, title) with a pointer to `memory_get`, and sent in full again after three such mentions, after compaction, restart or a new revision. This is not a delta and claims no delivery: the content is one call away. Turn off with `repeat_references: false` in the client profile.

## Alternatives

- Pattern-match free prose ("we decided"): false records with no way to tell.
- Block the `Stop` hook to force the model to record: costs paid turns and interferes with the user.
- Summarise sessions with an external model: a mandatory paid dependency.
- Omit already sent records entirely: assumes delivery.

## Consequences and risks

- Marked text pasted without quoting is recorded; with `--share-new`, it can reach the other client as untrusted data. Disable with `events.extract_statements: false`.
- A model without the `memory_get` tool cannot expand a named record.
- Automatic checkpoints count against the checkpoint quota.
- A format change silently yields no transcript capture (or, within an accepted version, missing content).

## Verification

`crates/memory-cli/tests/m4_consolidation.rs`, `memory-core` `consolidate` tests. Synthetic data only.

## Reversal

The three `events` settings, `repeat_references`, and reconnecting without `--transcripts` after disconnect. Records already created stay and can be archived.
