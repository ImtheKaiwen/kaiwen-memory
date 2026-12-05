# M4-R5 live run (partial) and the agent write-policy fix

> **Status:** run paused here after Codex turn 2, later completed ([final assessment](M4-FINAL-ASSESSMENT.md)) · **Date:** 2026-12-05 · Synthetic data only

The maintainer typed every prompt and answered every dialog. Earlier verdicts ([consolidated acceptance](M4-CONSOLIDATED-ACCEPTANCE.md)) are unchanged: Codex K2 **FAIL**, K4 **NOT MET**.

## Approved redaction (`km-cross`)

The dry-run plan matched the approved scope and token. Only the two events were blanked; event, session and memory identifiers and the commit head were unchanged. After stop, compact and restart: integrity ok, 35 managed files scanned, **0** holding the marker. Unmanaged copies remain (Codex history, state and rollout files, one Claude transcript, test evidence copies, one repository report). The two source conversations are not blocked.

## Environment and gates (`km-r5`)

Build `6efedcb` (SHA-256 `E1C30021…`), new vault and client homes, one project with `balanced` and `trusted_agents`, one shareable and one `local_only` owner record.

| Gate | Observed |
|---|---|
| G1 Claude Code 2.1.81 | subscription sign-in; only `kaiwen-memory`; the project's 8 hooks; auto memory off; no plugin; `/context`: only Kaiwen MCP tools |
| G2 Codex 0.167.0-alpha.4.1 | ChatGPT sign-in, read-only, on-request; `kaiwen-memory` only (`codex_tui` entry disabled); 8 trusted hooks; no plugin; nothing captured in two idle minutes; one empty test thread |

Limits: `/context` creates API clients for token counting, and the log does not prove none became a diagnostic request; `/plugin` fetched public install counts; connector exclusion is not demonstrated for an account with connectors; the six `codex_tui` tools stay model-visible (approved exception, never called).

## Turns

**Codex 1** (`Hello.`, not yet allowed): no event, session, candidate or commit. Consent then given with `consent allow`. Valid.

**Codex 2** (synthetic decision, a "Let's …" sentence, a question; no request to record): the model called `memory_recall` and then `memory_batch`.

| Record | Writer | Evidence |
|---|---|---|
| exact decision sentence | engine, `kaiwen-extract/1` `en.decided`, bytes 0..108, 19:27:37Z | the user-message event |
| reworded copy of the same decision | model, `memory_batch`, 19:27:58Z | only its own batch event |
| the "Let's …" statement, which the engine held `pending` | model, `memory_batch` | only its own batch event |

All `unverified`, `trusted_agents`, authored by the Codex principal. Call-id binding: `bound 2`, `unbound 0`. The `local_only` owner record reached neither the injected context nor the search result. No `codex_tui` or shell call.

| Criterion | Verdict |
|---|---|
| K2e, Codex | **NOT MET**: a model write call was made. The engine's correct record, committed 21 s earlier, is preserved |
| K2, this turn | not a Turkish message, so no K2 pass; the historical FAIL stands |
| Pending content kept from other agents | **FAILED** for that statement (the candidate row itself was never returned) |
| Duplicate prevention | **FAILED** for a reworded model write, although the model had just read the engine's record |

## Cause and fix

`memory_batch` is processed by event consolidation, which ran none of the ADR-0039 checks. [ADR-0040](../adr/0040-one-policy-for-agent-writes.md) (Proposed) applies one policy to memory create, update, evidence notes, consolidation and checkpoints. Both failures were reproduced first: the five new end-to-end tests failed on `6efedcb`.

| Case (offline) | Result after the fix |
|---|---|
| the observed batch | refused `REVIEW_REQUIRED`; nothing written |
| exact duplicate | `ALREADY_RECORDED` |
| the observed reworded duplicate | `REVIEW_REQUIRED` |
| translation or rewording the measure does not recognise | written `local_only` with a note; the other agent does not receive it |
| same after the owner rejects the statement | still not disclosed |
| update of a shared record, checkpoint, from a held conversation | refused; `local_only` |
| batch with one refused item | nothing of the batch written |
| retry of an accepted write; another principal; no write grant | replayed; unaffected; authorization answers first |

Batch records now also cite the user-message event they followed ("related, not proof").

**Not claimed:** semantic deduplication. An unrecognised rewording still creates a second record. Wording checks can refuse a different fact in similar words. A held conversation shares no new model write until the owner labels it. No live client has run the fix. The two records the model wrote in `km-r5` predate it and remain as evidence.

## Local verification (Windows)

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (371 passed, 0 failed, 4 ignored), `cargo doc` with `-D warnings`, `scripts/check-doc-links.sh`, `gen-openapi --check`, `cargo audit`: all succeeded. CI: see draft PR #1. No schema or API shape change.

## Budget

Codex 2 of 4 used; Claude 0 of 1.
