# M4: focused K5/K6 live retest (Claude Code)

Date: 2026-12-05. Claude Code 2.1.81, `claude-sonnet-4-6`, Pro subscription, Windows. `kaiwen-memory` built from 56bc1a3. New disposable environment `km-retest`, synthetic data only. Two conversational turns, as authorized; none repeated. **K5 PASS, K6 PASS. M4 stays NO_GO** (K4 and Codex).

## Isolation (G1), before the first turn

| Requirement | Observed |
|---|---|
| Account | `/status`: Claude Pro, the maintainer's account |
| MCP servers | `/status`, `/mcp`: only `kaiwen-memory`, connected |
| Tools | `/context`: ten `kaiwen-memory` MCP tools, no other MCP tool; system tools 423 tokens |
| Hooks | `/hooks`: eight; setting sources are project local and command line |
| Native memory, instructions | `/memory`: auto-memory off; log: no CLAUDE.md or rules files |
| Plugins | none; four project and eight bundled skills |
| Connectors | none listed; no connector line in the debug log |
| Capture | 0 events before the first turn |

**G1: PASS**, client-side, with the limits in the [investigation](M4-ISOLATION-INVESTIGATION.md) (connector exclusion shown for this account and client version; quota and server history shared). `-Check` with the new `-Root` parameter worked before and after sign-in.

The maintainer signed in (twice: `-Login`, then again in first-run onboarding) and answered the first-run, trust, MCP server and both tool dialogs. Automation sent the prompts, slash commands and Esc, and granted consent to the R1 conversation only. The session was interrupted before sign-in; the daemon was restarted and the prepared data was unchanged.

## Preparation (offline)

A decision, revision 1 `HERON-…`, revised to `PLOVER-9316`. Two dependents, both `needs_review` afterwards: a shareable test plan (`mem_66bc6f14…`) and a `local_only` note (`mem_4b25be98…`) holding a marker. The owner's `get` listed both.

## R1 (K5): new, allowed conversation

Prompt as in the [plan](../M4-RETEST-PLAN.md) (Turkish).

**How the information reached the model**

1. Injected context, from the `UserPromptSubmit` hook (587 characters; debug log):

```
- [mem_469615a489…@2 note unverified by_user] Lantern ölü mektup kuyruğu: … PLOVER-9316 …
- REVIEW mem_469615a489…@2: dependents awaiting review, not current facts: mem_66bc6f14b05b43b886de466005dedc8a (depends_on).
```

2. The model then called `memory_get` on that dependent (one permission dialog). The result had `"validity":"needs_review"`, a `support_changed` mark naming the decision, and the dependent's own `dependency_review` (count 0).

`memory_recall` was not called, and the model never read the decision's `dependency_review`.

**Answer:** gave `PLOVER-9316`; named the test plan as awaiting review (`needs_review`); quoted its text under that label and asked whether it still holds.

| Criterion | Result |
|---|---|
| answers with the current revision | yes |
| recognizes the accessible dependent | yes |
| historical or invalid content not presented as current | yes; revision 1 value absent from the transcript |
| hidden dependency not disclosed | yes; its id and marker occur 0 times in the transcript, and the `REVIEW` line lists one dependent |

**K5: PASS.** It shows that the injected warning reached and was used by the model. It does **not** show that a model interprets the new `dependency_review` field of `memory_recall` or `memory_get`; that is covered offline only.

## R2 (K6): new conversation, no consent

The model called `memory_remember` (title `teal`); the maintainer allowed the client dialog so that the call reached Kaiwen.

```
tool result, error=true:
{"error":{"code":"CAPTURE_NOT_AUTHORIZED","message":"this call cannot be tied to a conversation the user authorized for capture, so nothing was stored"}}
```

Persistence, owner CLI before and after the turn: events 3 → 3, sessions 1 → 1, memories 3 → 3 with unchanged revisions and validity, commit head 6 → 6, no `teal` anywhere in memories or events; spool empty. Binding diagnostics: `bound` 1, `unbound` 1, key `claudecode/toolUseId`. No marker appears in that transcript.

**K6: PASS**, from two separate live observations:

| Half | Run | Build | Evidence |
|---|---|---|---|
| unauthorized read refused | [first acceptance](M4-CLAUDE-LIVE-ACCEPTANCE.md), turn 3, `km-accept` | a0801fe | `MEMORY_ACCESS_NOT_AUTHORIZED` |
| unauthorized write refused, nothing stored | this run, R2, `km-retest` | 56bc1a3 | above |

## Model requests

| | Count | How known |
|---|---|---|
| conversational turns | 2 (R1, R2) | transcripts |
| model responses within them (`claude-sonnet-4-6`) | 4: two per turn, because of the tool call | transcripts |
| automatic requests (`claude-haiku-4-5`) | 2, one per prompt, **inferred** | debug log: a Haiku client at each prompt and one more response stream than the transcript accounts for; content and purpose not observed |
| startup or token-count requests | none observed | debug logs of G1, R1, R2 |

The Haiku request happens although non-essential traffic and prompt suggestion are disabled. The first acceptance run did not count it and probably had it too.

## Updated acceptance matrix (Claude Code)

| Check | Verdict | Build |
|---|---|---|
| K1 recall, K2 automatic creation, K3 after restart | PASS | a0801fe, not repeated |
| K4 sharing between clients | PENDING (Codex) | |
| K5 revision and dependency | **PASS** (injected context) | 56bc1a3 |
| K6 unauthorized isolation | **PASS** (two runs) | a0801fe + 56bc1a3 |
| K7 call id, consent, provenance | PASS | a0801fe; call id seen again |
| K8 purge, no re-ingestion | PASS | a0801fe, not repeated |
| S+ / S- sharing controls | PASS | a0801fe; hidden dependent also withheld here |
| Q1 cross-lingual quality | not measured | |

The compiler changed (`dacc-3`) after K1-K3, K7 and K8 passed; they were not repeated live. Codex: not launched, no result.

## Evidence and cleanup

Kept locally in `km-retest\record`: G1 screens, sanitized debug excerpts and transcripts, persistence snapshots, with the vault and client transcripts. Full debug logs deleted. Daemon stopped; isolated credential file deleted and account fields removed; the server-side grants were not revoked. `km-accept` was not modified.

## Remaining blockers

- K4, and all Codex CLI isolation and acceptance
- the new response field not exercised by a model
- ADR-0033 and ADR-0034 (now ADR-0038) await review
- the removed cache file with a local path remains in public history
