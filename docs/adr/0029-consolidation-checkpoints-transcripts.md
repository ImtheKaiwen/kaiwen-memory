# ADR-0029: Consolidation, recovery checkpoints, experimental transcript capture

- Status: Accepted (architecture; not production), as amended by later decisions. Accepted by the maintainer 2026-12-06 at M4 closure
- Amended by: [ADR-0031](0031-capture-authorization-and-session-purge.md) (nothing is captured without consent), [ADR-0039](0039-hook-generated-memory-candidates.md) (deterministic extraction), [ADR-0040](0040-one-policy-for-agent-writes.md) (agent writes)
- Date: 2026-12-03 (revised after maintainer review: extraction off by default, no context pointers, recovery checkpoints without carried state)
- Amends: ADR-0014 (client parsers), ADR-0016, ADR-0028 (no transcript reading)

## Context

Hooks stored raw events only, so a decision said in conversation was recalled only if the model chose to record it. Checkpoints existed only on request. Matching records were repeated on every prompt.

## Decision

**Ordinary language is the primary experience.** Users need no prefix or command, in any language. The connected model is asked (session start, MCP instructions, skill) to record decisions, preferences, facts and changes itself, in the user's language. This is **best effort**.

| Level | Guarantee |
|---|---|
| Raw events from hooks | Automatic when the client runs the trusted hook and the daemon or spool takes the event |
| Memory from conversation | Best effort, by the model |
| Marked statements | **Off by default.** Opt-in per project |

**Marked statements** (`events.extract_statements_projects`: project ids). In a listed project, a hook-captured **user** message line starting `Decision:`, `Preference:`, `Constraint:`, `Fact:`, `Change:`, `Remember:` or `Remember that ` becomes an unverified candidate (`proposal`, `note` or `observation`; never `decision` or `preference`) citing its event. It is **always `local_only`**, whatever the client's default label: only the owner shares it. Quoted, indented, fenced and `<pasted_content>` lines and questions are skipped; other pasted text cannot be recognised. Identity comes from the wording, so a repeat adds nothing. The markers are an English convenience, not the way to use memory.

**Recovery checkpoints, not summaries.** For hook-captured sessions at compaction start, session end and every `events.auto_checkpoint_every` (25) captured messages or tool results: a fixed task text saying it is not a summary, a count of unsummarised activity, and the id of the session's last summary if any. No task, progress, decisions or next action is copied. Resuming returns the newest summary and says so when later activity exists that it does not describe.

**Transcript capture is experimental**, off by default, authorized per directory with `connect --experimental-transcripts`. It opens only the file a hook names, inside the configured client directory, matching session and directory; skips older lines; takes assistant text and interruption markers, never reasoning, tool output or user text. It accepts Claude Code `2.1.*` and Codex `0.167.*` and `0.171.*`. **The line shapes are assumptions** and stay experimental until validated against actual, authorized client payloads.

**Context is sent whole.** Delivery from hooks cannot be confirmed, so a record is never replaced by a pointer or left out because it was sent before. Only filler prompts are not looked up, and a handoff entry already present in the same injection is not repeated.

## Later changes

- Capture needs per-conversation consent (ADR-0031).
- In a project with an `events.extraction` policy, ADR-0039 extraction replaces the marked-statement list, and a statement matching a rule yields a record or a candidate whatever the model does. Elsewhere memory from conversation remains best effort. The guidance text given to models still says a decision becomes memory only if someone records it.
- Agent writes in installations with an extraction policy follow ADR-0040.

- 2026-12-06: transcript lines are compared with the authorization as complete instants, including fraction and offset (the earlier code compared whole seconds). A missing or invalid time, no offset, or a leap second is left out. Capture stays experimental and off by default.

## Alternatives

- Extraction on by default: pasted text would become records without anyone asking.
- Pattern-match free prose: false records with no way to tell.
- Carry the last task into automatic checkpoints: reads as current progress.
- Name already sent records instead of repeating them: assumes they arrived.
- Summarise with an external model, or force it by blocking `Stop`: paid dependency or interference.

## Consequences and risks

- Without model initiative, ordinary conversation produces raw events only. This is the main thing live validation must measure.
- Repeated context costs tokens on every matching prompt.
- In an opted-in project, unmarked pasted text with a marker still becomes a local candidate.
- Recovery checkpoints count against the checkpoint quota.
- A client format change silently yields no transcript capture.

## Verification

`crates/memory-cli/tests/m4_consolidation.rs`, `memory-core` `consolidate` tests. Synthetic data only.

## Reversal

Remove the project from the list; `events.auto_checkpoint: false`; reconnect without the transcript flag after disconnect. Records already created stay and can be archived.
