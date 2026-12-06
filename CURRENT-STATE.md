# Current state

> **Status:** M4 CLOSED / ACCEPTED WITH CONDITIONS (continued development, not production); M5-A and M5-A1 CLOSED / ACCEPTED for continued development; M5-B CLOSED / ACCEPTED for continued development (PR #5, merge `99fc53f`); M5-C CLOSED / ACCEPTED for continued development (PR #6) · **Date:** 2026-12-06

**Stage:** M0 closed; M1 accepted; M2 and M3 conditionally accepted; **M4 closed, accepted with conditions** on 2026-12-06 ([decision](docs/reports/M4-FINAL-ASSESSMENT.md#closure-decision-maintainer-2026-12-06)). **Release:** none; not production-ready. The repository is public under Apache-2.0; M4 was merged into `main` on 2026-12-06 (PR #1, merge commit `b26540c`, head `6888c31`); no release. **M5:** [M5-A](docs/reports/M5-A-EVALUATION-BASELINE.md) `READY_FOR_REVIEW`, not merged (Ubuntu CI failed on a pre-existing test race); [M5-A1 retrieval isolation](docs/reports/M5-A1-RETRIEVAL-ISOLATION.md) implemented on a draft PR, not merged: ranking and candidate limits now see only records the caller may receive (**migration 9**). M5-B merged. Review warnings have a reserved budget allowance. Open: timing side channel; same-batch identifier ties; commit p95 about 30 % higher at 100 000.

## M5 status

**2026-12-06 closure:** M5-A (PR #3, merge `ea90030`) and M5-A1 (PR #4, merge `2901bf6`) are **CLOSED / ACCEPTED for continued development** (not production). Preserved limitations: timing side channels, same-batch tie ordering, commit p95 about 30 % higher at 100 000 records, final performance targets unmet, the measured compilation quality trade-offs; the review-warning allowance is provisional (revisit in M5-F).

**M5-C** ([report](docs/reports/M5-C-LOCAL-INFERENCE-RUNTIME.md), [ADR-0043](docs/adr/0043-local-inference-runtime-and-model-packages.md) Accepted; PR #6): crate `memory-inference`: pinned model-package manifests, SHA-256 verification at install and load, offline install, tokenization, pooling, normalisation, space compatibility checks, lifecycle, failure codes, and an `Embedder` for the existing index worker. Candle (pure-Rust CPU, the initial backend, not the exclusive one) behind the optional cargo feature `candle`. **Validated against one real model, `intfloat/multilingual-e5-small` revision `614241f6...` (approved for validation, not the production default; weights outside the repository):** token ids identical to the Python reference for 34 synthetic Turkish/English cases, vectors within 2.2e-7, bit-identical reload, tampered package refused, real-model run through the index worker. Offline packaging tool `kaiwen_model`; query and document templates are both part of the embedding space; verification and load read the same bytes. CPU, one run: cold open about 1 s, about 0.7 GiB resident (peak 1.26 GiB), p50 67 ms for a 45-token text. **No dense retrieval, no quality evaluation, no CLI or daemon integration yet.** Fixed: `eligible_vectors` completeness no longer depends on records the caller cannot see.

**M5-B** ([report](docs/reports/M5-B-EMBEDDING-INDEX-AND-JOBS.md), [ADR-0042](docs/adr/0042-vector-index-storage-and-jobs.md) **Accepted**; **CLOSED / ACCEPTED for continued development** by the maintainer on 2026-12-06; PR #5 merged as `99fc53f`, head `ddeac18`, CI green on all platforms; **power-loss validation of the relaxed index flush is mandatory before production**, not done): migration 10, embedding spaces, durable leased index jobs, revision-aware vectors, fake deterministic embedder, purge and eligibility integration. Draft PR [#5](https://github.com/ImtheKaiwen/kaiwen-memory/pull/5); no real model, no dense search, no retrieval change. Commits never wait for inference. After the optimisation pass (batched completions, background writer lane, relaxed flush for derived transactions, duty cap) a running worker adds about 4 to 6 % to commit p95 in the small harness, at the cost of slow indexing while canonical writes are active. The Windows CI failure on main (a spike backup test that assumed enough operations at a fixed time) was a test assumption, fixed in the same PR.

## M4 status

**Closure (2026-12-06):** K2e and K4e are the architecture acceptance basis. Codex K2 FAIL, K4 NOT MET, Codex historical K2e NOT MET and K8 NOT MET as written stay on record. The corrected Codex batch path is verified offline only. ADR-0028, 0029, 0030 (as amended by 0031) and 0031 are accepted as architecture; ADR-0032 stays Proposed. Security boundary improvements and an independent security review are mandatory before production ([deferred requirements](ROADMAP.md#deferred-requirements-from-m4)). Test daemons are stopped; test vaults, evidence and sign-ins are kept.

**Pre-merge fixes (2026-12-06):** three review findings fixed and verified offline ([details](docs/reports/M4-FINAL-ASSESSMENT.md#pre-merge-review-findings-and-fixes-2026-12-06)); the corrected head was approved and merged. Two intermittent test failures are [deferred](ROADMAP.md#deferred-reliability-issues).

The dated entries below are history; their statuses ("NO_GO", "pending", "nothing pushed") describe those dates.

**M4-R5 (2026-12-05): NO_GO.** Deterministic automatic extraction ([ADR-0039](docs/adr/0039-hook-generated-memory-candidates.md), opt-in, migration 8) is implemented and tested offline; no live client has run it ([report](docs/reports/M4-R5-AUTOMATIC-MEMORY-REPORT.md)). Live verdicts of the [consolidated acceptance](docs/reports/M4-CONSOLIDATED-ACCEPTANCE.md) are unchanged.

**M4 final assessment (2026-12-05), before closure:** recommendation to close with conditions ([assessment](docs/reports/M4-FINAL-ASSESSMENT.md)). Live: K4e PASS both ways, Codex K6 PASS; Codex K2 FAIL, K4 and K2e NOT MET stay on record. The write-path defect of Codex turn 2 is fixed ([ADR-0040](docs/adr/0040-one-policy-for-agent-writes.md), accepted architecture). No live turn is pending; M5 not started.

**K5/K6 retest (2026-12-05):** both PASS for Claude Code on 56bc1a3 ([report](docs/reports/M4-K5-K6-RETEST.md); K5 through injected context only). K4 PENDING, Codex not run, M4 NO_GO. Next task: Codex isolation and cross-client acceptance.

Earlier, first acceptance run (superseded for K5 and K6): Gate G1 (2026-12-05): **PASS** for Claude Code, client-side; [Claude acceptance](docs/reports/M4-CLAUDE-LIVE-ACCEPTANCE.md): dependency check failed, one unverified, Codex pending, M4 NO_GO; see the [isolation investigation](docs/reports/M4-ISOLATION-INVESTIGATION.md).

**M4 preflight (2026-12-04): NO_GO.** Ledger, restore and purge defects fixed offline ([report](docs/reports/M4-PREFLIGHT.md)). [Live acceptance](docs/M4-LIVE-ACCEPTANCE.md) is prepared and not authorized; every client is currently blocked pending its isolation gate.

**M4-R4 (2026-12-04): M4 remains NO_GO.** Privacy lifecycle (owner redaction, purge, backup ledger, compaction) is implemented and tested offline with synthetic data; isolated live integration acceptance has not run ([report](docs/reports/M4-R4-PRIVACY-LIFECYCLE.md)). Statements below that purge is incomplete describe earlier stages.

**M4-R3 (2026-12-04): M4 remains NO_GO.** An independent review's findings were reproduced and most were fixed offline; memory purge is still incomplete and nothing was verified live ([report](docs/reports/M4-R3-REVIEW-REMEDIATION.md)). The repository is public; draft pull requests are open and remote CI runs (the "nothing pushed" statements below are historical).

**2026-12-04:** the repository is intended to be public open source; history was sanitized before the first push ([release audit](docs/reports/M4-R2-PUBLIC-RELEASE-AUDIT.md)). Licensed under Apache-2.0 since 2026-12-04 ([licensing](docs/licensing/README.md)); older statements below that no licence is applied are historical. M5 is [planned](docs/M5-ARCHITECTURE.md), not started.

**Retrieval experiment (2026-12-04):** configurable expansion added, default unchanged ([evaluation](docs/reports/M4-R2-RETRIEVAL-EVALUATION.md)). Nothing has been pushed: the GitHub repository found is public.

**M4-R2 (2026-12-04): NO_GO until live acceptance.** Capture authorization, data minimization, session binding, purge and revision attribution are implemented and verified offline ([report](docs/reports/M4-R2-PRIVACY-REMEDIATION-REPORT.md)). The retrieval miss is diagnosed, not fixed. The contaminated test vault was deleted (ordinary deletion) and both test environments are disconnected; see [cleanup and acceptance preparation](docs/reports/M4-R2-CLEANUP-ACCEPTANCE-PREP.md).

**M4 is open (2026-12-03).** A [first live run](docs/reports/M4-LIVE-VALIDATION-REPORT.md) with Claude Code and Codex Desktop showed the shared-memory workflow working and found defects. Corrections are in the [remediation report](docs/reports/M4-REMEDIATION-REPORT.md); a [targeted live retest](docs/reports/M4-TARGETED-ACCEPTANCE-REPORT.md) mostly passed and found new defects, including capture of a Codex background session. M4 remains open. The paragraph below predates the run.

**`READY_FOR_LIVE_VALIDATION`** on local branch `feat/m4-agent-integrations`. Built: MCP server, Claude Code and Codex hook adapters, installer, doctor, skills. Offline tests pass; **no real client has run it** ([report](docs/reports/M4-PRODUCTION-INTEGRATIONS-REPORT.md), [live procedure](docs/M4-LIVE-SMOKE.md)). Statements below that integrations are not implemented predate M4. M5 has not started. [Live preparation](docs/reports/M4-LIVE-PREPARATION-REPORT.md): Codex plugin added; since then, recovery checkpoints, opt-in marked statements and experimental transcript capture were added ([ADR-0029](docs/adr/0029-consolidation-checkpoints-transcripts.md), offline only).

## M3 capabilities and evidence

Working today (built from source): durable event inbox, explicit-candidate consolidation, transcript capture of a synthetic JSONL schema from configured directories, sessions, checkpoints, handoff, sharing firewall, context compiler with receipts, delta and replay; HTTP API and CLI. 267 tests pass (155 production, 112 spike), 2 ignored, on Windows, including a real-binary end-to-end scenario with synthetic agent principals. **Not implemented:** any live client integration, hooks, MCP, installer, semantic extraction, vectors, UI, SDKs. **M3 closure (2026-12-03):** the sharing policy now applies to every operation ([ADR-0027](docs/adr/0027-central-disclosure-gate-and-operational-quotas.md)) and operational quotas exist; test counts here predate the closure. Details: [M3 report](docs/reports/M3-AUTOMATIC-MEMORY-CONTEXT-COMPILER-REPORT.md). The M2 and M1 sections below describe those milestones as delivered.

## Decision ledger

| Decision | Status |
|---|---|
| Local-first, provider-independent, human-owned memory | User direction |
| Public open-source intent; no mandatory LLM | User direction / agreed product scope |
| Automatic capture, shared skills/hooks, Git-style history, manual edits | Agreed design direction |
| React + TypeScript + shadcn/ui; no Eleven UI | User direction |
| Rust core, SQLite WAL, single writer | Proposed (ADRs 0001-0007); M0-A spike evidence in [report](docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md), awaiting maintainer review |
| Daemon, Tauri | Proposed; not yet validated |
| FTS5 baseline; exact/ANN vector selection | Proposed / benchmark pending |
| Dependency-aware compiler, evidence, receipts | Proposed implementation design |
| Branch/merge after linear history | Proposed sequencing |
| License | Apache-2.0 (approved 2026-12-04) |
| Package names, API version, supported OS/client versions | Open |
| Cloud integrations, sync, hosted memory | Deferred |

## M2 capabilities and evidence

Working today (built from source), in addition to M1: commit log/show, structured diffs, blame, tags, **safe revert** (new commit, expected revisions, idempotency, structured conflicts); an **evidence registry** (revision-bound; asserted / integrity_checked / verified / user_approved / rejected; only a user with the verify grant verifies; `tool_verified` derived); **typed relations** (`related_to`, `depends_on`, `derived_from`, `supports`, `contradicts`, `supersedes`) versioned through commits; a deterministic **dependency engine** (transitive, bounded, cycle-safe, revision-bound and identity-level semantics; fail-safe refusal beyond bounds); **validity** (`current`, `needs_review`, `disputed`, `superseded`) separate from lifecycle and trust; **revalidation**; a read-only **impact analyzer** with a state token re-validated inside the commit; **validity-aware recall**; token rotation/revocation, credential ACL verification, authentication throttling, a strict `std::net` HTTP transport with real deadlines and limits, graceful stop, and verified pre-migration backups (migration of a real M1 vault tested). 36 API operations. 242 tests pass (130 production, 112 spike), including a real-binary end-to-end scenario with a daemon restart. **Not implemented:** branches/merge/cherry-pick/bisect/as-of retrieval (M5), transcript capture and event inbox, Context Compiler/receipts, hook adapters, MCP, vectors, UI, SDKs, cloud sync, permanent erasure. **Unverified:** Linux/macOS and remote CI, power loss, 1M+ records, performance targets, fuzzing of the HTTP parser, Ctrl+C signal delivery on Windows. Smoke only (preliminary): plain update p50 10 ms; one change flagging 200 dependents about 0.5 s. Limits (same-OS-user isolation, no token expiry) are in the [guide](docs/M1-GUIDE.md).

## M1 capabilities and evidence

Working today (built from source): `kaiwen-memory init|start|stop|status|doctor|serve`, `workspace`, `project`, `remember`, `get`, `list`, `update`, `archive`, `recall`, `history`, `principal create`, `grant`, `backup`, `restore`, `reindex`; a loopback-only authenticated HTTP API (17 operations, generated `contracts/openapi.json`); a SQLite vault with versioned migrations, linear per-workspace commits, immutable revisions, idempotent writes, expected-revision updates, FTS5 recall, online backup and restore into a new vault. 184 tests pass (72 production, 112 spike), including a real-binary end-to-end flow with a daemon restart; fmt, clippy `-D warnings`, rustdoc `-D warnings` and `cargo audit --no-fetch` are clean locally. Smoke only (preliminary): sequential HTTP create p50 5.2 ms / p95 7.1 ms with `synchronous=FULL`. **Not implemented:** Dependency Engine, diff/revert/branches, Context Compiler/receipts, transcript capture and the durable event inbox, hook adapters, MCP, client installation, vectors, advanced graph, UI, SDKs, cloud sync, permanent erasure. **Unverified:** Linux/macOS and remote CI (nothing pushed), power loss, 1M+ records, performance targets. Known limits (same-OS-user isolation, no HTTP read timeouts, no token rotation) are in the [guide](docs/M1-GUIDE.md).

## Evidence available (M0 research phase)

M0-A storage spike (closure round): 27 automated tests pass, 0 ignored; workspace-scoped identity fixed the cross-workspace existence leak (backup/benchmark data predate that schema change and were not re-run): correctness, concurrency, crash by process kill, backup/restore. Backup/restore verified at 10k and 100k records under concurrent writes (restore equals live restricted to the snapshot boundary). Zero lost, duplicate, partial or stale-overwrite outcomes in every benchmark run. **Performance numbers are preliminary contention measurements** (an unrelated compute-heavy job ran in the background); the **single-write p95 < 25 ms target under 8/32 closed-loop clients is an open validation item**; repetitions, variance and the cold-read investigation are deferred to M7 by maintainer decision. Power-loss durability, 1M+ records, Linux/macOS, remote CI and transitive dependency auditing are unverified. The repository now lives at `C:\work\kaiwen-memory`. Details and limits: [M0-A report](docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md). Otherwise the documentation set is the delivered artifact. Public references are listed in [RESEARCH](docs/RESEARCH.md). No upstream implementation was executed and no client/version compatibility is certified. A local git repository was initialised for M0-A; nothing was pushed or published, and no licence is applied.

## M0-B evidence (summary)

20 retrieval tests pass. On a small hand-written, assistant-authored Turkish/English corpus (44 records, 45 queries, not native-reviewed): FTS5 default tokenization reached Recall@5 0.833 on language queries versus 1.000 with application-side Turkic mapping + ASCII fold + prefix queries; explicit dependency validity removed all stale results; graph/vector signals gave no measurable recall gain and lowered precision@5; workspace isolation held (0 leaks). Performance numbers are preliminary contention measurements from one partial run (100k and trigram not measured). Spike C (client capabilities) and maintainer acceptance remain before M0 is complete.

## M0-C evidence (summary)

64 integration-contract tests pass on synthetic fixtures: canonical event envelope and three client adapters, incremental transcript capture with durable acceptance, mock context delivery with ledger/delta/epochs, a cross-agent handoff rendered identically by three adapters, a dry-run configuration patcher, and four canonical skills with generated client layouts and drift detection. Local inspection: Claude Code 2.1.81, Codex desktop package 26.1120.6357.0 and Antigravity IDE 2.6.0 are present; the Codex CLI and `agy` are not installed. The one Claude Code hook smoke test attempted did not fire the hook, so **no hook capability is runtime-verified**. Antigravity lacks resume, assistant-text, compaction and session-end hooks (documented fallbacks). Not built: daemon, MCP server, installer, per-client transcript parsers.

## Next authorized work

The maintainer's instruction to start [M5-A](docs/M5-A-PLAN.md) and its open decisions. Release, M5 implementation, further live turns and deleting test environments each need separate approval.

## Reporting template

For each milestone record status (`PLANNED`, `IN_PROGRESS`, `BLOCKED`, `READY_FOR_REVIEW`, `ACCEPTED`), PR/commit, requirement IDs, test commands/results, risks, unrun checks, and next action. Link only real artifacts. Never substitute an AI summary for an actual test result.
