# M4 live acceptance: Claude Code

Date: 2026-12-05 (session times UTC 2026-12-04 22:27 to 22:47). Claude Code 2.1.81, `claude-sonnet-4-6`, Pro subscription, Windows. `kaiwen-memory` built from a0801fe. Disposable vault, synthetic data only. Result: **not accepted; M4 stays NO_GO.**

## Isolation before the first turn

G1 passed on this account ([investigation](M4-ISOLATION-INVESTIGATION.md)). The remaining connector point: the account does have claude.ai connectors (two shown connected in a separate, non-test session of the same account), and the isolated sessions showed none. This covers those connectors with this client version only.

## Method

Prompts and slash commands were submitted by [`m4-bridge.py`](../../scripts/m4-bridge.py), which verifies the input box first. Every tool permission dialog was answered at the keyboard by the maintainer (logged by the bridge). Consent was granted by automation, as authorized, to conversations 1 and 2 only. M2/M3 of the plan were combined into one Claude turn, defined before it ran. No turn was repeated.

## Turns

| Turn | Conversation | Observed |
|---|---|---|
| 1 | 1, allowed | Turkish decision with `<a>`; the model called recall, then remember, without being asked |
| 2 | 2, allowed, after daemon restart and an owner revision to `<c>` with a dependent | two recalls; answered `<c>`; showed the shareable record; **said nothing depends on it and awaits review, which is false** |
| 3 | 3, not allowed | recall refused `MEMORY_ACCESS_NOT_AUTHORIZED`; the model did not attempt the write |
| 4 | 1 resumed after purge | answered `<a>` from the client's own transcript; no memory tool call |

## Checks

| Check | Verdict | Evidence |
|---|---|---|
| K1 natural recall | PASS | recall result held the record; answer gave its value |
| K2 automatic creation (Turkish) | PASS | `unverified` agent note holding `<a>`, created without a request |
| K3 recall after restart | PASS | turn 2, new conversation after client and daemon restart |
| K4 sharing both ways | PENDING | needs Codex |
| K5 revision and dependency | **FAIL** | history and `needs_review` correct and current value answered; the dependency did not reach the model |
| K6 unauthorized isolation | UNVERIFIED | read refused; no event, session or memory from conversation 3. Write refusal not exercised |
| K7 call id, consent, provenance | PASS | `claudecode/toolUseId`; 4 bound, then 1 unbound for the unauthorized call; `binding: conversation`; evidence names conversation 1's user-message event |
| K8 purge, no re-ingestion | PASS | re-allow fails; nothing ingested after the purge; purged events have no payload; 22 vault files scanned, 0 unread, 0 hold `<a>` |
| S+ / S- sharing controls | PASS | shareable record returned; `local_only` value and id in no client transcript of these sessions |
| Q1 cross-lingual quality | not measured | |

The client's transcript still holds `<a>`; Kaiwen cannot purge it.

## Finding behind K5

`memory_recall` searches only current records unless `include_non_current` is set. A dependent moved to `needs_review` by the revision is therefore absent, and neither the result nor the revised record says that anything depends on it. An owner `recall` with `--validity any` returns it. Not fixed here. Candidate fix, to be decided: have recall and get report the number and ids of dependents awaiting review that the caller may read, and describe `include_non_current` in the tool. Later implemented offline ([remediation](M4-K5-REMEDIATION.md)); this run's verdicts are unchanged.

## Requests

Conversational turns: four in these sessions, plus the accidental one of 2026-12-04: budget used up. Diagnostic or automatic model requests, counted apart: a startup `quota` request in interactive sessions before the launcher fix (confirmed offline); one next-prompt suggestion after turn 1, likely a request of its own, disabled afterwards. `/context` showed no token-count fallback. The exact number of such requests was not measured.

## Cleanup

Test daemon stopped, isolated credential file deleted, account fields removed. The server-side grants of the test sign-ins were not revoked. Everyday `settings.json` unchanged.
