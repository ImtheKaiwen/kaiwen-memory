# M4-R5: reliable automatic memory (offline)

> **Status:** implemented and tested offline; **M4 stays NO_GO** · **Date:** 2026-12-05 · Synthetic data only, no model turn, no download

Design: [ADR-0039](../adr/0039-hook-generated-memory-candidates.md). All verdicts of the [consolidated acceptance](M4-CONSOLIDATED-ACCEPTANCE.md) are unchanged.

## Built

Rules `kaiwen-extract/1`; per-project policy; candidate table (migration 8); extraction in event processing; `candidate list|approve|reject` (API and CLI, owner only); duplicate and conflict handling; purge, redaction, expiry and quota coverage; report counts `promoted`, `pending`, `duplicates`; OpenAPI regenerated.

## Evaluation

The thresholds were committed before the rules (`fc41a32`). **The labelled sets were meant to be in that commit and were not**: an ignore rule (`*.jsonl`) left them out, which the first CI run exposed. They were added afterwards, unchanged, so git history does not prove they predate the rules; only local file times do (sets written 21:21:30, `extract.rs` created 21:23:18).

| Set | Promotion precision | Promotion recall | Candidate recall | Forbidden promotions |
|---|---|---|---|---|
| dev (46 items) | 19/19 | 19/20 | 23/25 | 0 |
| held-out (67 items) | 29/29 | 29/29 | 36/36 | 0 |
| held-out English / Turkish precision | 19/19, 10/10 | | | |

**The held-out figure is not independent evidence.** One author wrote both sets and then the rules; a perfect first run shows conformance to intended behaviour only. Recall and false-promotion rates on real conversations are unknown. The two dev misses: a Turkish constraint dropped by the sensitive filter (`şifreli`) and a hedged sentence.

Latency, release build, Windows: sets p50 4 µs, p95 11 µs; 8 KiB message p50 59 µs, p95 76 µs (threshold 5 ms). No new dependency. Vault growth per candidate was **not measured**; one row, with text only while pending.

Security matrix (tests, all zero as required): unauthorized, revoked, tainted and purged conversations produce no candidate or record; pending candidates reach no search, injected context or MCP result; `local_only` records do not reach a provider-bound agent; approval shares nothing.

## K2 reproduction

The synthetic message of the failed live Codex turn, given to the Codex hook with **no** `memory_remember` call, under `balanced`: one `unverified` record holding the exact sentence, citing the event. Under `local_only` Claude's recall does not return it; under `trusted_agents` it does. Offline only: **live K2 stays FAIL.**

## Reliability tests

Injected fault during processing then daemon restart (nothing partial, one record on retry); replayed event; repeated and re-cased statement; contradicting statement waits; model first, engine first, and six concurrent rounds give one record; expiry; quota; purge; restore of a backup taken before a purge; schema 7 to 8.

## Purge completion (`km-cross`, dry run only)

Run with the existing schema-7 build; **nothing executed**.

```text
redact --workspace ws_67a3c634f74d587c8617be4b50268667 --events evt_f87c19094df130383e983b5fc6f67f55,evt_2bb782c2b02470c7e7bf0c9e2b98c679
```

| Plan field | Value |
|---|---|
| events | 2 |
| sessions, memories, checkpoints, commits, operations, tags | 0 / none |
| derived memories, candidate events or checkpoints, dependents | none |
| token | `45c371aebded7f47fe60de1ab4e7ee7c` (stops matching if records change) |

Existing owner redaction **can** remove exactly these two copies. Effect: the **whole** captured reply of each event is blanked, not only the marker; the two conversations are not purged or blocked; irreversible apart from backups (none exist). Afterwards `stop`, `compact`, `start`, scan; expected 0 managed hits, to be shown. Unmanaged copies remain: native client stores and transcripts, test evidence files, and this repository's reports.

## Limitations

- Duplicate detection is lexical: a reworded or translated model write can create a second record.
- Rules miss other phrasings; quotation, sensitivity and intent cannot be fully detected; unmarked pasted text in Codex is not recognisable.
- Extracted decisions are `proposal`, attributed to the agent principal.
- Comparison covers up to 4000 active records of a project (beyond that statements wait); the model-after-engine check covers the 200 newest promoted candidates.
- Policy is edited in `config.json`; no CLI setter. No hook notice about pending candidates.
- Codex cannot be authorized before the first message of a new conversation; that message is not captured.
- Consent revocation does not retract already accepted events.

## Verification

Local, Windows: see the pull request for the exact commands and CI. Not run: any live client, any model, Linux or macOS locally.

## Remaining acceptance blockers

1. Codex K2 (live, as written) FAIL; K4 not met.
2. Engine-based automatic recording is unproven live; the [acceptance extension](../M4-R5-LIVE-TEST-PLAN.md) awaits approval.
3. Codex K6 unverified.
4. K8: two managed copies remain until the dry-run plan is approved and executed.
5. ADR-0028 to 0032 still Proposed.
