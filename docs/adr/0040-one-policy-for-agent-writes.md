# ADR-0040: One review and disclosure policy for agent writes

- Status: Accepted (architecture; not production). Accepted by the maintainer 2026-12-05, including the lexical and conversation-level limits
- Date: 2026-12-05
- Builds on: ADR-0029, ADR-0031, ADR-0039.

## Context

In a live Codex turn the extraction engine recorded the user's decision and held a second statement for the owner's review. The model then called `memory_batch`. That path ran none of the ADR-0039 checks: it stored a reworded copy of the recorded decision and stored the held statement as an active `trusted_agents` record. `memory_remember` compared wording for identity only; `memory_update` and checkpoints compared nothing.

## Decision

Applies when a writer is an **agent** principal and any project of the installation has an extraction policy other than `disabled`. One service function is used by `memory_remember`/`POST memories`, `memory_update`, evidence notes, event consolidation (so `memory_batch`) and checkpoints.

**1. Recognised by wording: refused, nothing written.**

| Text of the write | Result |
|---|---|
| same wording as a record the engine made from this agent's user | `ALREADY_RECORDED` |
| same or close to a statement of this agent still awaiting review | `REVIEW_REQUIRED` |
| create only: close to a record the engine made in this conversation | `REVIEW_REQUIRED` (revise with `memory_update`) |

"Close" is the ADR-0039 lexical measure. A batch is refused as a whole, both when submitted (the model sees the code) and again when processed (the event is quarantined).

**2. Held conversation: written, not disclosed.** A conversation is held while one of its statements is pending, rejected or expired, or a message of it is not yet processed. Without a conversation, any such statement of the principal counts. Then, whatever the wording:

- a new record keeps `local_only` and carries an evidence note saying why;
- an update of a record that others may receive is refused `REVIEW_REQUIRED`;
- a checkpoint is `local_only`.

Rule 2 is what stops disclosure when rule 1 does not recognise a rewording or translation. It rests on where the text was written, not on its meaning.

**3. Provenance.** Records from `memory_batch` also cite the latest user-message event of the conversation at the time of the call, as "originating turn; related, not proof".

Owner writes, redaction, labels and approval are unchanged. Refusals name no record or candidate. Idempotent retries of an accepted write replay without being screened again.

## What this does not claim

- **No semantic deduplication.** An unrecognised rewording of a recorded statement still creates a second record; in a held conversation it is not shared.
- Wording checks have false positives: a different fact in similar words is refused and must be written as an update or restated by the user.
- A held conversation shares nothing new by model write, including unrelated facts, until the owner labels them. Engine promotion is unaffected.
- A `local_only` record is not readable by the provider-bound agent that wrote it. Local and unbound agents can read it.
- An agent that carries held text into **another** conversation is caught by wording only.
- Rejection does not release a conversation.
- A holder of an agent token can still submit events that look like hook events (ADR-0039).

## Alternatives

| Option | Verdict |
|---|---|
| Wording checks only | a rewording or translation discloses the held statement |
| Turn every model write into a candidate | removes model recording; breaks batch dependencies |
| Hold every write of a held conversation outside memory | needs a new store for whole writes and migration; possible later |
| Embedding similarity | M5; not introduced |

## Verification

`crates/memory-cli/tests/m4_consolidation.rs`, section "one policy for agent writes": the synthetic live message and items, exact and reworded duplicates, unrecognised rewordings, updates, checkpoints, provenance. Synthetic data only. Live: one refused single write in Claude Code ([assessment](../reports/M4-FINAL-ASSESSMENT.md)); the batch path is verified offline only.

## Reversal

No schema change. Without an extraction policy behaviour is as before, except rule 3.
