# ADR-0039: Hook-generated memory candidates

- Status: Proposed. Not implemented; needs maintainer review.
- Date: 2026-12-05
- Builds on: ADR-0024, ADR-0029, ADR-0031. Related: ADR-0035.

## Context

Hooks capture the user's messages of an authorized conversation deterministically. Turning them into memory is left to the model calling `memory_remember`. In a live Codex turn the model said it was saving a decision and made no call ([acceptance](../reports/M4-CONSOLIDATED-ACCEPTANCE.md)); the cause is unknown. The raw message was captured. Opt-in marked statements (ADR-0029) need a fixed English prefix.

## Decision (proposed)

1. **A candidate is not a memory.** A separate record holds: source event id, character span, **verbatim** text, generator name and version, state (`pending`, `accepted`, `rejected`, `expired`). Candidates are never searched, injected, handed off or shared across conversations. They count against quotas, expire, and are destroyed by purge and redaction of their source.
2. **Generation runs in the application service** when a user-message event is consolidated, not in an adapter and not in the model. It reads only `USER_MESSAGE_CAPTURED` of a conversation allowed to capture. Assistant text, tool output, quoted, fenced and pasted material are never sources.
3. **Generator A, deterministic (first).** The ADR-0029 markers, plus a small versioned cue list per language (for example "I decided", "karar verdim") that selects a whole sentence. Questions, negated and hypothetical forms are skipped where a rule can tell. No rewriting.
4. **Generator B, local semantic (later, optional).** A local model, installed only with approval under ADR-0035's package rules, may only *select* spans of the message. A span not found verbatim is discarded. Off by default; no network; nothing breaks without it. ADR-0035 covers embeddings only, so a selector needs its own evaluation and decision.
5. **Promotion goes through the existing write path** and yields an `unverified` record citing the event. Default: the owner accepts or rejects (CLI first). A project may opt in to automatic promotion for explicit markers only; such records stay `local_only` as today.
6. **Model tool calls stay** as the best-effort primary path. An identical statement already recorded by the model closes the candidate.
7. **Visible outcome.** When a captured message produced candidates, the hook says how many are pending, without their text.

## What this guarantees, and what it does not

- Given a hook that ran and a message matching a rule, a candidate exists regardless of model behaviour.
- A statement no rule or selector recognises produces nothing. No extraction here is complete.
- A candidate is not available to another agent until accepted. So this **does not by itself meet K4 as written**. Meeting it would need either automatic promotion with a sharing label beyond `local_only`, or a revised criterion. Both are maintainer decisions and neither is assumed here.

## Alternatives

| Option | Benefit | Cost | Verdict |
|---|---|---|---|
| Stronger instructions and tool descriptions | trivial | still voluntary | keep, not sufficient |
| Block `Stop` until the model records | more calls | interferes, spends turns, still cannot check content; rejected in ADR-0029 | rejected |
| Deterministic extraction straight into memory | fully automatic | false and pasted statements become shared memory | rejected as default |
| Deterministic candidates with review | predictable, model-free, testable | low recall, review effort | **first step** |
| Local semantic selection | catches free phrasing, multilingual | size, hardware, evaluation, false positives | optional second step |
| Paid or hosted extraction | quality | mandatory-service and privacy rules | rejected |
| Client transcript parsing | sees more | unvalidated formats; adds no decision about what to keep | not a substitute |

## Trade-offs

A new table, states and migration; review adds friction and unreviewed candidates may simply expire; cue lists are language-specific and need upkeep; stored candidate text is one more copy that purge must cover.

## Verification plan

- A synthetic labelled set (English and Turkish) with decisions, questions, negations, pasted and injected text: report precision and recall per generator; set the acceptance thresholds before measuring.
- Tests: candidates never appear in search, context, handoff or MCP results; purge and redaction remove them; unauthorized and purged conversations create none; replay adds none; quotas hold.
- Migration and rollback tests.
- Generator B: network-disabled run; non-verbatim output refused.
- A later live check, separately authorized, in each client with a model that makes no tool call.

## Reversal

Disable generation per project; pending candidates expire or are deleted. Promoted records are ordinary memories and can be archived.
