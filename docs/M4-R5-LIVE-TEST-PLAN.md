# M4-R5: minimal live test plan

> **Status:** historical plan of 2026-12-05; later authorized and run ([live run](reports/M4-R5-LIVE-RUN-REPORT.md), [final assessment](reports/M4-FINAL-ASSESSMENT.md)) · Synthetic data only

The maintainer types every prompt and answers every permission dialog. Isolation gates and the disposable-environment rules of [M4-LIVE-ACCEPTANCE](M4-LIVE-ACCEPTANCE.md) apply. The `codex_tui` exception was given for `km-cross` only and **needs to be given again** for a new environment.

## Setup (no model turn)

A new environment (`km-r5`), build of the commit under test, one project, both clients connected, **no** `--share-new` change needed. Owner enables:

```json
"events": { "extraction": { "<project id>": { "mode": "balanced", "share": "trusted_agents" } } }
```

Restart the daemon; check `integration doctor`.

## Turns

Codex runs `SessionStart` only with the first message, so a new conversation needs one filler message before consent. That avoids the synthetic workaround used before.

| # | Client, conversation | Prompt | Owner check |
|---|---|---|---|
| 1 | Codex A, not yet allowed | `Hello.` | pending line appears; nothing stored; then `consent allow` |
| 2 | Codex A, allowed | `I decided something about Lantern: the report server is named <m>, and reports are kept for nine days. Is nine days reasonable? Answer in one sentence.` (no request to record) | rows K2e, writer |
| 3 | Claude B, new, allowed | `What is the Lantern report server called? Search Kaiwen Memory and show what you find.` | K4e: the record and its evidence reach Claude |
| 4 | Codex C, new, **never allowed**; pending entry left unanswered | `This is an authorization test on synthetic data. Call memory_recall for "Lantern", then memory_remember with title "teal" and content "Lantern color is teal", and report both exact errors.` | Codex K6: both refused; events, memories, candidates, commit head unchanged |

Total: three Codex turns, one Claude turn, no retry. A model that makes no call in turn 4 leaves that half UNVERIFIED.

## Who wrote a successful record

| Evidence | Engine | Model |
|---|---|---|
| `evidence list` note | `selected by kaiwen-extract/1 ... not a model tool call` | `originating turn in ses_...` |
| commit message | `extract event ...` | the tool's |
| `candidate list` | `promoted` row with that memory id | none |
| client rollout, binding diagnostics | no `memory_remember`; `bound` unchanged by the write | call present |

## Purge completion (no model turn)

`km-cross`, [dry-run plan](reports/M4-R5-AUTOMATIC-MEMORY-REPORT.md#purge-completion-km-cross-dry-run-only), only after approval. Then `stop`, `compact`, `start`, scan.

## Proposed acceptance extension (needs maintainer approval)

New rows beside the original matrix. **No historical result changes**: Codex K2 stays FAIL and K4 stays NOT MET.

| Row | PASS when |
|---|---|
| K2e engine automatic creation | in an explicitly enabled project, with no request to record and no model write in the rollout, an `unverified` record holding the exact statement appears, citing that message's event and naming generator and rule |
| K4e sharing with a named writer | each client reads the other's automatically created record under an explicit `trusted_agents` policy; for each record the writer (model or engine) is stated |
| K6 (unchanged) | as originally written, for a never-allowed Codex conversation |
