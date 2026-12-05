# M4 final acceptance assessment

> **Status:** M4 **CLOSED / ACCEPTED WITH CONDITIONS** (maintainer, 2026-12-06) for continued development, **not** production readiness · Assessment: 2026-12-05 · Synthetic data only · No merge, release or M5

Builds on the [consolidated acceptance](M4-CONSOLIDATED-ACCEPTANCE.md) (original runs) and the [M4-R5 live run](M4-R5-LIVE-RUN-REPORT.md). Clients: Claude Code `2.1.81`, Codex CLI `0.167.0-alpha.4.1`, Windows. The maintainer typed every prompt.

## Last three turns (`km-r5`, build `13a9991`)

Same vault and sign-ins; only the binary was replaced (old one kept), state unchanged by the swap.

**Claude, new allowed conversation.** The engine recorded the dashboard decision (`mem_948e…`, exact sentence, bytes 210..321, event `evt_c012…`, rule `en.decided`, `unverified`, `trusted_agents`) at 20:42:55Z. At 20:43:14Z the model called `memory_remember` with a rewording: refused `REVIEW_REQUIRED`, nothing written. Claude also received the Codex conversation's engine record `mem_712c…` with its evidence. The `local_only` record was not returned. Binding `bound 4`, `unbound 0`.

**Codex, resumed conversation A.** No Codex file held the dashboard marker before the turn. The record arrived from Kaiwen (injected context, then `memory_recall`), with its evidence. No write call; 6 records before and after.

**Codex, never allowed.** `memory_recall` refused `MEMORY_ACCESS_NOT_AUTHORIZED`; `memory_remember` refused `CAPTURE_NOT_AUTHORIZED`.

| Check | Before → after |
|---|---|
| memories / events / candidates / sessions | 6 → 6 / 8 → 8 / 3 → 3 / 2 → 2 (same identifiers) |
| commit head | unchanged (seq 5) |
| binding | `bound` 3 → 3, `unbound` 0 → 2 |
| consent | one pending entry (identifiers only), never allowed |
| rollout | only the two Kaiwen calls plus two searches of the tool list; no `codex_tui` or shell call; no Kaiwen context injected; no marker or record id anywhere; valid |

## Verdicts

| Check | Claude Code | Codex CLI | Note |
|---|---|---|---|
| K1 natural recall | PASS | PASS | earlier builds |
| K2 automatic creation (TR) | PASS (one observation) | **FAIL** (unchanged) | |
| K3 recall after restart | PASS | PASS | earlier builds |
| K4 both ways, each side recording automatically | **NOT MET** (unchanged, joint) | **NOT MET** | |
| K5 revision and dependency | PASS | PASS | earlier builds |
| K6 unauthorized isolation | PASS | **PASS** (was UNVERIFIED) | ordinary never-allowed conversation |
| K7 call id, consent, provenance | PASS | PASS | |
| K8 purge, no re-ingestion | PASS | **NOT MET as written** (unchanged) | see below |
| S+ / S- sharing controls | PASS | PASS | |
| K2e, historical | not run | **NOT MET** (unchanged) | a model write followed |
| K4e sharing with a named writer | **PASS** | **PASS** | both transported records written by the engine |
| Q1 cross-lingual quality | not measured | not measured | |

**K2e, prospective** (maintainer decision 2026-12-05: engine persistence is judged separately; a later model write is not a failure if the write policy handles it safely).

| Part | Claude Code | Codex CLI |
|---|---|---|
| Independent engine persistence | demonstrated | demonstrated (21 s before the model's batch) |
| Later model write handled safely | demonstrated live (`memory_remember` refused) | **not demonstrated live**: in that turn it duplicated and published a held statement; fixed afterwards, reproduced and verified offline with the same items |
| Result | PASS | persistence PASS; write handling offline only |

**K8.** The original verdict stands: linked purge left copies in other conversations' captured replies. Those two events were later redacted under a separately approved plan; a scan then found 0 copies in managed storage. Native client files, test evidence and one repository report still hold the synthetic marker.

The two records the model wrote before the fix (reworded duplicate, held banner statement) remain in `km-r5`. Their visibility in later turns says nothing about the new policy.

## Review of ADR-0028 to ADR-0032

Checked against the code at `13a9991`. Statuses are **unchanged (Proposed)**: acceptance is the maintainer's.

| ADR | Recommendation | Holds | Deviations and open points |
|---|---|---|---|
| 0028 integration architecture | Accept (architecture), keeping the MCP condition | adapter crate depends only on core types and the daemon client; per-client 90-day credentials; no token in client configuration; tools-only stdio server; hooks report `dispatched` | the stated condition (compatibility **and security validation** of the in-house MCP server) is only partly met: two clients, one version each, no independent security review. Binding now also relies on undocumented `_meta` fields (0031). Codex plugin path not validated live |
| 0029 consolidation, checkpoints, transcripts | Accept as amended | marked statements off by default and `local_only`; recovery checkpoints carry no state; context sent whole | for extraction projects the marker list is replaced (0039, 0040). Skill and MCP text still say a decision becomes memory only if someone records it. Transcript capture stays experimental, unvalidated and unused; the parser also accepts Codex `0.171.`, which the text omits |
| 0030 binding and freshness | Accept **only as amended by 0031** | origin evidence by the service; `CHECKPOINT_NOT_WARRANTED`; stale text withheld | decision 1 (argument-digest matching) and the unbound-write behaviour are superseded; "Codex `PreToolUse` unverified" is outdated (bound calls seen live) |
| 0031 authorization, binding, purge | Accept as amended | fail-closed per conversation, read and capture separate, call-id binding, revoke ordering, purge blocks the conversation | consent is enforced by the adapter, not the service: an agent token or a shell as the same OS user bypasses it. The text's "a direct API purge does not [block]" is outdated: the service refuses later data of a purged conversation. "Memories are only listed" is superseded by ADR-0033 |
| 0032 prefix retrieval | **Keep Proposed** | `off` by default, context compilation only | experimental; not part of any live check; no evidence to change the default |

## Accepted architecture

ADR-0033, 0038, 0039 and now **0040** (accepted by the maintainer 2026-12-05 with its lexical and conversation-level limits): architecture only, not production.

## Release-blocking defects

**For M4 closure: no unfixed defect is known** in consent isolation, sharing, provenance or purge within what was tested. This is not a security review: ADR-0039 and ADR-0040 code has had no independent review, and each live check ran once.

## Conditions the maintainer must accept to close M4

1. Closure rests on K2e and K4e. Original Codex K2 (FAIL) and K4 (NOT MET) stay on record.
2. Codex handling of a write **after** engine persistence (`memory_batch`) is verified offline only.
3. K8 as written: copies in other conversations' replies need their own owner redaction.

If any is not acceptable, M4 stays NO_GO; item 2 alone could be closed by one authorized Codex turn.

## Required before a public release, not for M4

- Independent security review (MCP server, consent boundary, ADR-0039/0040).
- Merge and release approval; the removed cache file with a local path is still in public history.
- Linux and macOS have CI tests only; no live client run there.

## Documented limitations for later milestones

- Duplicate and review matching is lexical; false negatives and false positives are possible. Held conversations share no new model write until the owner labels it; a `local_only` record is not readable by the provider-bound agent that wrote it.
- Tags and reverts by an agent are not screened by ADR-0040 (not exposed through MCP).
- Guidance text (skill, MCP instructions) invites redundant model writes in extraction projects; both live clients made one.
- Extraction rules are conservative Turkish and English; the evaluation sets are not independent; real-world recall is unknown.
- Extraction policy is edited in `config.json`.
- Codex cannot be allowed before the first message of a new conversation; that message is not captured.
- Codex built-in thread tools and `apply_patch` stay model-visible (read-only sandbox); account server-side isolation is not shown.
- Redaction is not forensic and does not reach native client files, unmanaged copies or data already sent to a provider.
- Earlier unexplained reliability failures remain unexplained.
- One version per client, one run per check, small synthetic data; performance and cross-lingual quality not measured.
- `reversible config` and `backup restore` from the roadmap gate rest on automated tests here.

## Verification

Local, Windows, at `13a9991` (documentation changes only since): `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (371 passed, 0 failed, 4 ignored); `cargo doc` with `-D warnings`; `gen-openapi --check`; `cargo audit`; `python scripts/test_pty_drive.py` (8 tests). All succeeded. CI result for the commit of this report: draft PR #1. Not run: any further model turn, live Linux or macOS clients.

## Closure decision (maintainer, 2026-12-06)

M4 is **CLOSED / ACCEPTED WITH CONDITIONS**. It is accepted for continued development, not for production. The sections above are the assessment as written before this decision.

| Decision | Content |
|---|---|
| Acceptance basis | K2e and K4e are the product architecture acceptance basis |
| History | every FAIL, NOT MET and UNVERIFIED result stands as recorded |
| Condition 1 | closure rests on K2e and K4e; Codex K2 FAIL and K4 NOT MET remain |
| Condition 2 | the corrected Codex batch path is accepted with offline verification only |
| Condition 3 | the scope and limits of linked purge, and additional owner redaction for copies in other conversations, are accepted as documented |
| ADRs | 0028 accepted (architecture), independent MCP security validation still required; 0029 and 0031 accepted as amended; 0030 only as amended by 0031; 0032 stays Proposed; 0040 stays Accepted (architecture; not production) |
| Deferred work | [roadmap](../../ROADMAP.md#deferred-requirements-from-m4); security boundary improvements and independent security review are mandatory before production release |

At closure the two running test daemons (`km-cross`, `km-r5`) were stopped. Vaults, test evidence, transcripts and test sign-ins were not deleted. No model turn and no new environment. Merge, release and M5 need separate approval.

## Pre-merge review findings and fixes (2026-12-06)

After closure, the automated review of PR #1 at `8a41456` reported three defects. The maintainer approved fixing them before merge. This qualifies the statement above that no unfixed release-blocking defect was known: the first one concerned purge coverage and was present then.

| Finding | Reproduced before fixing | Fix |
|---|---|---|
| P1 captured events sent without a session when session creation was refused | yes, direct submission and spool replay | no event is sent without a session; see ADR-0031 amendment |
| P2 transcript authorization compared whole seconds, ignoring offsets | yes | complete instants; invalid or ambiguous times left out |
| P2 summary lost behind ten recovery checkpoints | yes, hook and MCP tool | `resumable=true` selection without a cutoff |

**Test vaults:** copies of the `km-accept`, `km-cross`, `km-r5` and `km-retest` databases (4, 16, 8 and 3 events) held **no** sessionless event, and their spools were empty. Originals were only read; their hashes were unchanged.

**Behaviour change:** when a session quota is reached, new captured text is now dropped and reported, where it was previously stored without a session.

**Verification:** offline only, synthetic data, no model turn; the live verdicts above are unchanged and were obtained on builds without these fixes. One end-to-end test (`the_model_and_the_engine_never_both_record_one_statement`) failed once in a full local run (round 5 recorded nothing) and did not recur in 25 single runs, 15 runs of its suite or the next full run; 25 runs without these fixes also passed. The cause is **unexplained**.
