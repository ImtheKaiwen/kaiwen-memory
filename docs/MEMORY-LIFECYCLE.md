# Memory lifecycle and automatic capture

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Separation of concerns

Raw events preserve permitted observations; structured candidates represent extracted information; accepted knowledge represents reviewed or policy-authorized claims; checkpoints preserve a resumable project/task state. Capture must not depend on a model voluntarily invoking a tool. Extraction quality is not guaranteed: without a model, deterministic rules and structured tool results can identify only known patterns. Attached agents MAY submit claims through the tool API; no paid summarizer is required.

```mermaid
flowchart LR
  E[Approved event] --> F[Redaction / policy]
  F --> L[Durable event log]
  L --> C[Candidate or structured observation]
  C --> V[Evidence and authorization]
  V --> M[Versioned memory]
  M --> R[Scoped recall]
  M --> K[Checkpoint when useful]
  M --> D[Needs review / superseded / archived]
```

## Lifecycle rules

- Session start: determine workspace/project using explicit mapping and canonical repository identity, not folder name alone. A resumed session receives a delta or minimal refresh only when supported; an unknown session gets bounded bootstrap. Never inject the entire personal profile.
- Prompt submitted: capture permitted message, optionally retrieve task-relevant additions using a bounded deadline. Skip redundant context and unrelated queries; do not block on embedding or summary jobs.
- Tool result: capture structured milestones/test/commit references, redact secrets and truncate by configured limits. Raw tool bodies are opt-in and subject to retention.
- Response completed: ingest only new transcript records; if the agent supplied a decision or verified outcome, commit it separately. No forced model call per response.
- Pre-compaction: persist the cursor and pending eligible checkpoint, with a strict deadline. Post-compaction increments context epoch; reload only required context if supported.
- End: final incremental capture and checkpoint if meaningful state changed. Abrupt exit is recovered on next start; absence of a close event is normal.

## Incremental transcript ingestion

Cursor key: adapter, client session, file identity, offset/sequence, parser version. Read only complete records in a bounded chunk. Verify path allowlist, detect rotation/truncation/replacement, preserve a partial trailing line, use stable source IDs or record fingerprints. Commit events and cursor together. Replaying a chunk must be safe. No broad filesystem scanning. Report incomplete transcript access as degraded, not successful.

## Checkpoint policy

Proposed triggers: material decision, test outcome or milestone; pre-compaction; every 10 new turns or 15 minutes if meaningful changes occurred; close only if dirty. Thresholds are configurable. Store previous checkpoint, event range, active commit, current task, completed/remaining, blockers, next action and evidence. Do not claim completion solely from an agent's summary. If extraction is missing, keep raw captured events and label checkpoint incomplete. Never schedule additional model calls by default.

## Retention and promotion

Raw capture defaults to opt-in per workspace and limited retention (30 days proposed); sensitive tool outputs are off by default. Durable claims remain until user/policy archive or erase. Promotion requires type-specific evidence and permissions. Repetition or AI confidence alone never promotes. Changes are commits; disputed or stale records remain historical but excluded from current recall. Erasure overrides historical replay. See VERSION-CONTROL and SECURITY-AND-PRIVACY.

## Evidence from M0-C (proposed amendments, pending maintainer acceptance)

- Canonical lifecycle names: SESSION_STARTED, SESSION_RESUMED, USER_MESSAGE_CAPTURED, ASSISTANT_MESSAGE_CAPTURED, TOOL_RESULT_CAPTURED, CHECKPOINT_REQUESTED, CONTEXT_COMPACTION_STARTED, CONTEXT_COMPACTION_COMPLETED, SESSION_ENDED. `CHECKPOINT_REQUESTED` is policy-derived (before compaction, at session end, after material turns), never a native client event.
- **Durable event acceptance is not a memory commit and not semantic extraction** (ADR-0008, ADR-0014): offsets advance only with the same transaction that stores the events.
- Transcript ingestion contract validated on synthetic files: complete-record reads, partial tails, dedupe by (source, offset, line hash), truncation/replacement detection, durable quarantine, redaction before storage.
- Clients without a native event need the documented fallbacks (for example Antigravity SESSION_ENDED inferred from Stop `fullyIdle` plus transcript quiescence).

## Implemented behaviour (M3)

Authoritative detail: [ADR-0024](adr/0024-durable-event-inbox-and-deterministic-consolidation.md).

- **Acknowledgement:** `accepted` (committed to the inbox), `processed` and a memory commit (`processed_commit_seq`) are separate facts. The daemon processes accepted events every `events.auto_process_ms` (default 500 ms; 0 = only on `event process`).
- **Consolidation:** only explicit `payload.candidates` (`key`, `kind`, `title`, `content`, `importance`, `depends_on`; at most 20) become memory, always `unverified`, with evidence `event:<id>`. Plain messages and tool results are stored as events and nothing else. No summaries are generated.
- **Capture:** `kaiwen-memory capture <file> --session S`; synthetic neutral JSONL schema only; disabled until `capture.allowed_roots` is set. Partial lines wait; truncation or replacement restarts from zero (duplicates are recognised); malformed lines are stored quarantined. Raw tool output is not retained. Nothing is discovered or watched.
- **Sessions:** `active`, `completed`, `interrupted`; resume, compaction completion and explicit reset start a new context epoch; idle sessions are marked interrupted.
- **Checkpoints:** immutable, client-supplied; identical state with the same memory head returns the previous one. `checkpoint_recommended` is only a hint (`events.checkpoint_every`, or a `CHECKPOINT_REQUESTED` event). Hook-captured sessions also get automatic **recovery** checkpoints, which are not summaries (`events.auto_checkpoint`, `events.auto_checkpoint_every`, [ADR-0029](adr/0029-consolidation-checkpoints-transcripts.md)).
- **Retention:** after `events.retention_days` payloads of processed and rejected events are removed; rows remain so retries are still recognised.
