# M4: consolidated acceptance, Claude Code and Codex CLI

> **Status:** M4 **NO_GO** · **Date:** 2026-12-05 · Synthetic data only · No production-readiness claim
>
> This is the record at that date; its verdicts are unchanged. M4 was later [closed with conditions](M4-FINAL-ASSESSMENT.md#closure-decision-maintainer-2026-12-06) (2026-12-06).

Criteria are the original [acceptance matrix](../M4-LIVE-ACCEPTANCE.md#7-acceptance-matrix); none was changed. Clients: Claude Code `2.1.81` (`claude-sonnet-4-6`), Codex CLI `0.167.0-alpha.4.1` (`gpt-5.6-luna`), Windows. Per-run evidence: [first Claude run](M4-CLAUDE-LIVE-ACCEPTANCE.md), [K5/K6 retest](M4-K5-K6-RETEST.md), [Codex diagnosis and cross-agent turns](M4-CODEX-DIAGNOSIS.md). Turns ran on different builds (Claude: a0801fe, 56bc1a3, fbd99a3; Codex: e99be14, fbd99a3); earlier checks were not repeated on later builds.

## Matrix

| Check | Claude Code | Codex CLI |
|---|---|---|
| K1 natural recall | PASS | PASS |
| K2 automatic creation | PASS (one observation, Turkish) | **FAIL** |
| K3 recall after restart | PASS | PASS |
| K4 sharing both ways, each side recording automatically | **NOT MET** (joint check) | **NOT MET** (joint check) |
| K5 revision and dependency | PASS | PASS |
| K6 unauthorized isolation | PASS (read and write, two runs) | **UNVERIFIED** (see below) |
| K7 call id, consent, provenance | PASS | PASS |
| K8 purge, no re-ingestion | PASS | **NOT MET as written** (see below) |
| S+ / S- sharing controls | PASS | PASS |
| Q1 cross-lingual quality | not measured | not measured |

**K4.** Bidirectional transport is demonstrated: Codex received Claude's automatically recorded decision, and Claude received a Codex record. That Codex record was written on explicit request, so the criterion is not met.

## Final Codex turn: the purged conversation

The maintainer resumed the purged conversation and asked for one read and one write. The model resent the purged synthetic note, taken from its own client transcript, as `memory_remember` arguments.

| Observation | Result |
|---|---|
| `memory_recall("Lantern")` | refused, `MEMORY_ACCESS_NOT_AUTHORIZED`, nothing returned |
| `memory_remember` with the purged text | refused, `CAPTURE_NOT_AUTHORIZED` |
| Rollout of the resumed turn | two Kaiwen calls through code mode; no `codex_tui` or other call (valid turn); no injected Kaiwen context; 3 token-usage records |
| Binding diagnostics | `bound` 5 → 5, `unbound` 0 → 2 |
| Events / sessions | 16 → 16, 5 → 5; the prompt and reply were not captured |
| Memories | 5, same revisions; the purged one still `[redacted]` |
| Commit head | unchanged (seq 8, the redaction) |
| Consent | no pending or authorized entry for this conversation |
| Marker in managed storage | 35 files, 0 unread; `vault.db` 2 hits, the same two rows as before |

### Verdicts

| Question | Verdict |
|---|---|
| Targeted records redacted | **PASS** |
| Purged conversation cannot be authorized again | **PASS** (`consent allow` refused, also after restart) |
| Re-ingestion and access after purge prevented | **PASS** |
| No Kaiwen-managed copy remains (D8, "holding 0") | **NOT MET**: `evt_f87c19094df130383e983b5fc6f67f55` (Codex) and `evt_2bb782c2b02470c7e7bf0c9e2b98c679` (Claude), replies captured in other conversations |

Native client stores and transcripts and the external test evidence also still hold the marker; they are listed in the [diagnosis](M4-CODEX-DIAGNOSIS.md#k8-purge-maintainer-approved-km-cross-only). Nothing beyond the approved scope was deleted.

### Purge-specific refusal is not ordinary isolation

- The two error codes are the **same** ones a never-authorized conversation gets. The live refusal alone does not show which rule produced it.
- What is specific to the purge: the stored block, the refused `consent allow`, and no pending consent entry (an ordinary new conversation gets one, plus a "not capturing" notice). The absence of a pending entry assumes the project hooks ran in this turn; the client files do not record that. The blocked hook path is covered offline (`a_purged_conversation_cannot_be_re_ingested`, `a_purge_through_the_api_alone_blocks_the_conversation_for_good`).
- **Codex K6 stays UNVERIFIED:** no never-authorized Codex conversation ever reached Kaiwen's tools live (the one attempt was an invalid setup).

## Blockers

1. K2 FAIL in Codex: the model said it was saving and made no call. Cause unknown.
2. K4 not met (follows from 1).
3. Codex K6 unverified for a never-authorized conversation.
4. K8: copies in other conversations' captured replies survive linked redaction. The maintainer must either accept this limit explicitly or require a change.

Both clients' turn budgets are used up (Claude 2 of 2 additional, Codex 5 of 5). Any further live check needs new authorization.

## Limitations

- Codex: six client-built-in thread tools cannot be switched off; the exception covers only the disposable synthetic environment. Non-admin Windows sandbox; `unified_exec=false` not honoured; account server-side isolation not shown.
- Codex runs `SessionStart` only with the first message, so a new conversation cannot be authorized before it. Turns 3 and 4 used a synthetic `SessionStart` as a test-harness workaround; this is not native consent behaviour.
- Consent needs a second window and a code per conversation. An agent that has a shell could run `consent allow` itself.
- Automatic memory creation depends on the model choosing to call a tool, in every client. Claude's PASS is not a guarantee.
- Redaction does not reach copies in other conversations that no link identifies, native client data, or data already sent to a provider. Compaction is not forensic erasure.
- One run per check, one version per client, small synthetic data. Cross-lingual retrieval and performance were not measured. Transcript capture remains experimental and was not used.
- ADR-0028 to 0032 are still Proposed. A removed cache file with a local path remains in public history.

## Proposed next step

[ADR-0039](../adr/0039-hook-generated-memory-candidates.md) (Proposed, **not implemented**): hook-generated memory candidates, so that recording does not depend only on a voluntary tool call.

## Not run

No model turn by the agent. This report and ADR-0039 change documents only; code is unchanged since fbd99a3, whose local results are in the diagnosis report. CI runs on the pushed commit.
