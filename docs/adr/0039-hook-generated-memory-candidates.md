# ADR-0039: Hook-generated memory candidates with controlled automatic promotion

- Status: Accepted (architecture; not production). Approved by the maintainer 2026-12-05. Deterministic phase implemented offline; **no live client has run it**.
- Date: 2026-12-05
- Builds on: ADR-0024, ADR-0029, ADR-0031, ADR-0033. Related: ADR-0035.

## Context

Hooks capture the user's messages of an authorized conversation deterministically, but turning them into memory depended on the model calling `memory_remember`. In a live Codex turn the model said it was saving a decision and made no call ([acceptance](../reports/M4-CONSOLIDATED-ACCEPTANCE.md)).

## Decision

### Policy (per project, owner's configuration, default none)

```json
"events": { "extraction": { "<project id>": { "mode": "balanced", "share": "local_only" } } }
```

| Mode | Behaviour |
|---|---|
| `disabled` (default) | nothing; a listed project also ignores the ADR-0029 marker list |
| `manual` | every selected statement waits for the owner |
| `balanced` (recommended when enabling) | supported, unambiguous statements become records; others wait |
| `automatic` | **reserved**: no broader rule is validated; the configuration is refused |

`share` is `local_only` (default) or `trusted_agents`. Capture permission shares nothing.

### Pipeline

1. The application service, while processing a `USER_MESSAGE_CAPTURED` event with source `hook`, a session and a listed project, runs `kaiwen-extract` rules version `1` (Turkish and English). No model, adapter or MCP call is involved. A message of a conversation that used an external source is flagged by the hook and skipped.
2. The rules select **exact source spans** and keep their byte offsets. Excluded: questions, hypotheticals, negated decisions, reported speech, quoted passages, fenced, indented, `>` and `<pasted_content>` lines, some sensitive patterns, a short list of injection phrases. These are heuristics; detection is not complete.
3. `promote` or `review`. Review: weak cues, change or reversal words, short anaphora. A statement lexically close to an existing record (possible revision or contradiction) always waits. Nothing is overwritten or resolved.
4. A promoted statement goes through the canonical commit: `unverified`, kind `proposal`, `note` or `observation` (never an authoritative kind), authored by the capturing principal, evidence `event:<id>` with a note naming generator, version, rule and span and saying it is **not a model tool call**. The commit, candidate rows, sharing label and event state are one transaction.
5. Candidates (table `memory_candidates`, migration 8) are not memory: no search, context, handoff or MCP path reads them. Only a user with the verify grant lists, approves or rejects them (`candidate list|approve|reject`). Approval records stay `unverified` and `local_only`.
6. Candidate text exists only while pending. It is removed on decision, expiry (14 days), purge and redaction, including ledger replay on restore. Pending candidates are bounded (500 per workspace).

### Duplicates

Identity of a promoted record derives from event and span, so retries and replays add nothing. A statement with the same wording as an active record of the project (case, punctuation, spacing ignored, or one containing the other) is marked `duplicate`. An agent writing, from a conversation, what the engine already recorded for that agent is refused `ALREADY_RECORDED` without naming a record. Check and commit are serialised in the service. **Paraphrases and translations are not recognised**, so a model that rewords can still produce a second record.

## Optional local semantic span selection (future, not implemented)

```text
select(message: &str, rules: &[Span]) -> Vec<Span { start, end, topic, confidence }>
```

- Input is the same eligible message; output is only byte ranges of it. The service takes the text from the message itself, so nothing can be invented, summarised or rewritten.
- Every returned span passes the same exclusions, privacy checks and duplicate rules, and enters as `review`. Promotion of such spans needs its own measured thresholds and maintainer decision.
- Local only, off by default, models installed with approval under ADR-0035's package rules; failure or absence changes nothing. No download or engine is part of this phase. ADR-0034 to 0037 (embeddings, Hybrid RAG) are unchanged.

## What this guarantees, and what it does not

- Given a hook that ran, an authorized conversation, an enabled project and a statement matching a rule, a record or a candidate exists whatever the model does.
- A statement no rule recognises produces nothing.
- A record is readable by another agent only with `share: trusted_agents` or an owner label.
- It does not change any earlier live verdict.

## Alternatives

| Option | Verdict |
|---|---|
| Stronger instructions only | still voluntary |
| Blocking `Stop` until the model records | interferes, cannot check content; rejected in ADR-0029 |
| Owner approval for everything | rejected by the maintainer; kept as `manual` |
| Local semantic selection first | needs a model and evaluation; documented above for later |
| Paid or hosted extraction | rejected |

## Consequences and risks

- Rules are language-specific and conservative; recall on real conversations is unknown.
- `source_kind` of an extracted record is `agent` (the capturing principal), although the words are the user's; the evidence note tells them apart.
- A holder of an agent token can submit events that look like hook events; the same holder can already write memory.
- Where `share` is `local_only`, a model's identical write is also refused, so that statement stays unshared until the owner labels it.
- Revoking consent stops new capture; events already accepted are still processed. Use purge to remove them.
- Migration 8 has no in-place downgrade.
- Not implemented from the proposal: a hook message announcing pending candidates.

## Verification

`crates/memory-core/tests/extraction_eval.rs` ([plan](../M4-R5-EXTRACTION-EVALUATION-PLAN.md)), `crates/memory-cli/tests/m4_consolidation.rs`, `crates/memory-storage/tests/m3.rs` and `migration.rs`; [report](../reports/M4-R5-AUTOMATIC-MEMORY-REPORT.md). Synthetic data only.

## Reversal

Remove the project from `events.extraction`; pending candidates expire. Promoted records are ordinary memories and can be archived.
