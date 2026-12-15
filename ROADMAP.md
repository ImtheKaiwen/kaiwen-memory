# Roadmap and release gates

> **Status (reconciled 2026-12-14):** M0 to M3 closed; M4 closed with conditions; M5 work packages WP-01 to WP-05B technically accepted for internal experimental development (latest: WP-05B, PR #67, `main` `907ccb8`); **M6 planning (WP-06A) accepted for continued internal development, no M6 implementation**; repository transferred to `kaiwen-technologies/kaiwen-memory` with repository governance (WP-06B, 2026-12-15); nothing is production-ready or released. Earlier status lines below are kept as history. · **Date:** 2026-12-14

Release labels are proposed; scope and gates take precedence over dates. M0 is closed; M1 is accepted; M2 and M3 are conditionally accepted; M4 is closed with conditions ([current status](#m4-status-2026-12-06)); M5 and later are not started. Gate cells below that name `READY_FOR_REVIEW` record the state at that milestone.

| Milestone | Target | Deliverable | Gate |
|---|---|---|---|
| M0 | design | 24 docs, ADR proposals, three spikes | maintainer review; known blockers recorded |
| M1 | v0.1 | Rust core, SQLite migrations, daemon, CLI, FTS5 (**accepted**) | atomic CRUD, revision history, isolation (tested) |
| M2 | v0.1 | evidence, dependencies v1, version commits/diff/revert (`READY_FOR_REVIEW`) | invalidation safety, no lost updates (tested; see report) |
| M3 | v0.1 | event capture, checkpoint, context compiler/receipts | recovery, stale filtering, budget tests |
| M4 | v0.1 | Claude Code and Codex adapters, MCP, skills, installer/doctor (**closed with conditions**) | real handoff, reversible config, backup restore |
| M5 | v0.2 | temporal graph expansion, semantic retrieval, time travel, branches/merge | ablation, branch isolation, three-way merge |
| M6 | v0.2–0.3 | web UI, Tauri, SDKs, Antigravity, Git evidence hooks ([execution plan WP-06A to WP-06M](docs/M6-PRODUCT-AND-DISTRIBUTION-PLAN.md), proposed; WP-06C to WP-06H implemented on candidate branches, PRs #72 to #77, none merged or accepted as of 2026-12-16) | human editor and cross-platform integration |
| M7 | v1.0 | hardened public stable distribution; performance certification on an idle reference machine (repetitions >= 5, variance, cold/warm, cold-read cause, 1M+ scale, power-loss durability) | security review, reproducible release, compatibility policy, performance targets verified or revised with evidence |

## M2 scope (implemented) and what stays on the roadmap

Implemented in M2: version engine (log, show, diff, blame, tags, revert), evidence registry, typed relations, dependency engine with transitive invalidation, validity model, revalidation, impact analyzer, validity-aware recall, M1 remediation (transport, shutdown, ACL, token lifecycle, throttling, migration protection). **Preserved for later (unchanged):** full branch and merge engine, cherry-pick, bisect and as-of retrieval (M5); the richer temporal Knowledge Graph, graph expansion and semantic retrieval (M5); transcript capture, event inbox, checkpoints, Context Compiler and receipts (M3); Claude Code/Codex adapters, MCP and installer (M4); web/desktop UI and the manual Memory Editor/Impact Analyzer UI, SDKs, Antigravity (M6); performance certification and hardening (M7).

## M0 exit work

**Status note (2026-12-02):** Spike A is implemented as M0-A and is `READY_FOR_REVIEW` (see [report](docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md)); spikes B and C and maintainer acceptance remain.

**M0-B (retrieval and index validation)** is `READY_FOR_REVIEW` ([report](docs/reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md)); its performance numbers are preliminary and deferred to M7 under the strategy below.

**M0 is closed (2026-12-03)** under the revised architectural validation scope ([M0-D baseline](docs/reports/M0-D-ARCHITECTURE-BASELINE.md)); production implementation starts with M1.

**M0-C (agent integration validation)** is `READY_FOR_REVIEW` at contract level ([report](docs/reports/M0-C-INTEGRATION-VALIDATION-REPORT.md)); runtime verification of hooks per client is deferred to M4 (a per-client conformance harness is a prerequisite).

**Revised validation strategy (maintainer decision, 2026-12-02):** M0 spikes establish *architectural feasibility and correctness*, not production performance certification. The mandatory five-repetition benchmark requirement for M0-A is removed. Comprehensive performance repetitions, variance analysis, the cold-read investigation, idle-machine runs and larger scales (1M/10M records, 128 clients) are **deferred to M7** and tracked as open validation items; unmet performance targets do not alone block M0 spike acceptance. All current performance numbers are preliminary contention measurements (an unrelated compute-heavy workload was running). Data-integrity and security checks are never deferred.

Spike A: Rust + SQLite WAL concurrency/durability with multiple clients and bounded transactions. Spike B: FTS5 baseline, graph expansion, exact vector and ANN candidates. Spike C: actual installed Claude Code/Codex/Antigravity capabilities, transcripts, resume and compaction. Record versions, machine, dataset, commands and failures. Select dependencies and write ADRs only after evidence. Confirm license and release identity.

## v0.1 scope (first usable vertical product)

Linear `main` history; immutable revisions except privacy erasure; provenance and explicit dependencies; scoped retrieval with FTS5 and deterministic context compilation; raw capture with retention policy; checkpoint/handoff; CLI manual edits; local MCP; backup/export; two tested adapters. Basic graph relations required for dependencies, not a full graph UI. GUI editor is planned for M6; CLI editing is sufficient for v0.1. No embeddings required.

## Deferred

Full branch DAG and historical retrieval, semantic indices, richer graph ranking, Context Delta on verified clients, SDK packaging, web/Tauri UI and visual debugger follow evidence. C# SDK and real Git export/cherry-pick/bisect are later work. Cloud plugin, device sync, autonomous actions, custom model training and distributed databases are outside the initial local release.

## M5 plan (proposed, not started)

[M5 architecture](docs/M5-ARCHITECTURE.md) defines the Local Multilingual Hybrid Retrieval Engine and milestones M5-A to M5-J. The temporal graph, branch, merge and time-travel scope above is unchanged and is part of it.

## Release decision

Do not advance a milestone with open critical security, data loss, scope leakage or corruption defects. Performance goals in [benchmark specification](docs/TESTING-AND-BENCHMARKS.md) are proposed targets, not achievements. If a gate fails, narrow scope or repair; keep CURRENT-STATE truthful. User adoption and comparative research are measured after a working product exists.

## M3 status (2026-12-03)

M3 is `READY_FOR_REVIEW` ([report](docs/reports/M3-AUTOMATIC-MEMORY-CONTEXT-COMPILER-REPORT.md)); this supersedes the M3 entry in the "preserved for later" list above. **Not started / later:** M4 production MCP, live hooks, client configuration, real history import, per-client conformance; M5 branch/merge, temporal queries, vectors; M6 UI (including a receipt debugger), SDKs; cloud sync, permanent erasure, user-authored memory unit testing, performance certification (M7).

## M4 status (2026-12-06)

**CLOSED / ACCEPTED WITH CONDITIONS** for continued development, not production readiness ([decision](docs/reports/M4-FINAL-ASSESSMENT.md#closure-decision-maintainer-2026-12-06)). Live validation ran on Windows only; Codex K2 FAIL and K4 NOT MET stay on record. M3 is conditionally accepted and closed. M5 has not started. M7 security and performance requirements are unchanged.

## Deferred requirements from M4

Tracked, not implemented. Scheduling is a maintainer decision except where a gate is stated.

| Requirement | Today | Gate |
|---|---|---|
| Security boundary improvements | adapter, vault and agent run as one operating-system user | **mandatory before production release** |
| Independent MCP and privacy security review (includes ADR-0028 MCP validation, ADR-0039/0040) | none done | **mandatory before production release** |
| Service-side enforcement of conversation authorization | WP-05A: the vault issues consent and checks it for every write of the MCP operation contract; agent HTTP writes without a claim and hook capture are still authorized by the adapter only ([proposed correction](docs/reports/M5-OPERATION-IDENTITY-WP05A.md#production-readiness-blocker-consent-is-not-a-universal-agent-write-boundary)) | **mandatory before production release** (security boundary) |
| Restore lineage and anchor recovery limits | WP-05B (accepted for internal experimental development): rollback of the vault or its ledger is detected while an anchor stays current; a joint rollback of the vault and every anchor, an unanchored prepared tail lost with all evidence, and power loss are not; no recovery for a `LEDGER_ROLLED_BACK` vault whose newer ledger is gone, for a lost authority reference with several plausible lineages, or for a destroyed vault in use; orphan child anchors are not cleaned up ([report](docs/reports/M5-RESTORE-LINEAGE-WP05B.md)) | **mandatory before production release**: power-loss durability, real process-termination tests at the anchor boundaries, an owner-reviewed evidence-based authority recovery workflow, guidance for keeping an anchor location outside the machine |
| Semantic duplicate detection and improved multilingual retrieval | lexical only | not scheduled; relates to the M5 plan |
| Improved automatic extraction quality | conservative Turkish and English rules; real-world recall unknown | not scheduled |
| Review and disclosure coverage for tags and reverts | not screened by ADR-0040 | not scheduled |
| Improved skill and MCP guidance to avoid redundant writes | both live clients made a redundant write | not scheduled |
| Sessions required on captured events | the adapter always sends one; the service does not require it and cannot relate a sessionless event to a conversation, so any agent token holder can submit one | **mandatory before production release** |
| Cross-platform live integration validation | Windows only; Linux and macOS CI tests only | before claiming support for those platforms |
| Remaining production hardening (private vulnerability reporting, binary licence bundle, unexplained earlier reliability failures, removed cache file in public history, M7 certification) | open | before production release |

## Deferred reliability issues

Unexplained; neither was reproduced. A retry that passed is not an explanation.

| Test (`m4_consolidation`) | Observed | Not reproduced in |
|---|---|---|
| `ordinary_language_is_enough_and_extraction_is_off_by_default` | Windows CI, run 47574167315 attempt 1, head `6888c31`: a prompt injected no context; the retried job passed. A hook time limit is a guess | 30 local runs |
| `the_model_and_the_engine_never_both_record_one_statement` | one local full run: round 5 recorded nothing | 25 single runs, 15 suite runs, next full run |

## M5 status

M4 is merged into `main` (`b26540c`). [M5-A](docs/reports/M5-A-EVALUATION-BASELINE.md) was implemented and merged (PR #3) and, with M5-A1 (PR #4), is **CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06). [M5-B](docs/reports/M5-B-EMBEDDING-INDEX-AND-JOBS.md) (index and jobs, no model) is implemented on a draft PR awaiting review; M5-C is not started. Added by M5-A:

| Requirement | Gate |
|---|---|
| Ineligible and other-workspace records must not change recall scores ([F1](docs/reports/M5-A-EVALUATION-BASELINE.md#f1-ineligible-records-change-recall-scores-open-security-relevant)) | **proposed:** before production and before fusion (M5-F) |
| M5-A1 retrieval isolation, including compilation candidate displacement ([ADR-0041](docs/adr/0041-eligibility-scoped-lexical-ranking.md), [report](docs/reports/M5-A1-RETRIEVAL-ISOLATION.md)) | mandatory before M5-B (maintainer, 2026-12-06); merged and closed/accepted (2026-12-06); warning allowance provisional, revisit in M5-F. Open: timing side channel, same-batch identifier ties, final latency targets (search p95 below 50 ms, compile at most 150 ms). M5-B measured and reduced the commit cost: a running worker adds about 4 to 6 % to commit p95 (small harness, medians of 5 rounds); indexing is slow while canonical writes are active (open for M5-C) |
| Reproducible ordering of equal scores (F2) | resolved for the dense channel in M5-D (score, newer commit, identifier); lexical ties unchanged |
| M5-D exact dense retrieval ([ADR-0044](docs/adr/0044-exact-dense-retrieval.md) Accepted with conditions, [report](docs/reports/M5-D-EXACT-DENSE-RETRIEVAL.md)) | **CLOSED / ACCEPTED WITH CONDITIONS** (maintainer, 2026-12-06; PR #7; ADR-0044 Accepted). Conditions: Q5 NOT MET; Q2 numerically met on an insufficiently small dataset (5 queries per direction); the Windows writer timeout in `eligibility_precedes_the_pinned_limit` is unresolved; missing-chunk detection is not implemented (the read path cannot see chunks that were never stored); an end-to-end query deadline is mandatory before any adapter exposes dense retrieval; exact FP32 retrieval is the reference oracle; lexical stays the default; the independent v2 evaluation is required before any default changes. Experimental, no adapter, lexical stays the default. Q0 met; Q2 numerically met on 5 queries per direction (a count); **Q5 not met** (dense p95 1.9 s at 100 000 synthetic vectors; lexical 273 ms also misses). Open for M5-E: vector layout (contiguous or memory-mapped segment, reader cache, parallel scan), approximate index only against this exact reference. Open for M5-F: coverage, abstention, fusion. Independent v2 evaluation still required before any default changes. Maintainer review (2026-12-06) accepted the direction in principle and asked for bounded corrections (deadline contract, partial-corruption completeness, report reconciliation, flake investigation); M5-E is planned in [docs/M5-E-PLAN.md](docs/M5-E-PLAN.md), not started |
| M5-E E1 to E3 derived vector segments ([ADR-0045](docs/adr/0045-derived-vector-segments.md) Accepted with conditions, [report](docs/reports/M5-E-VECTOR-SEGMENTS.md)) | **CLOSED WITH CONDITIONS (ADR-0045 Accepted)**: exact, 15 to 17 times faster than the SQLite scan, **Q5 still NOT MET** (100 000 records warm p95 74.6 ms best case vs 50 ms; eligibility about 54 ms dominates). E4, E5, v2 evaluation: plan only |
| M5-E eligibility slice ([ADR-0046](docs/adr/0046-materialized-eligibility-metadata.md) Accepted with conditions, [report](docs/reports/M5-E-ELIGIBILITY.md)) | **CLOSED WITH CONDITIONS**: dense warm p95 36 ms at 100 000 records in one controlled run (Q5 met for dense only), **lexical p95 470 ms unchanged (Q5 NOT MET for lexical)**; results identical to the SQLite reference; snapshot slower below about 10 000 records |
| M5-E next work packages ([plan](docs/M5-E-NEXT-PACKAGES.md)) | **A0/A1 accepted and merged ([report](docs/reports/M5-E-LEXICAL-PROFILE.md)); A2/A3 closed with conditions and merged (PR #12); E4 closed as evaluated, FP32 retained (PR #13) ([report](docs/reports/M5-E-OPTIMIZATION.md)): Q5 NOT MET for lexical and compilation; A4 not authorized**; [ADR-0047](docs/adr/0047-additional-vector-representations.md) Accepted: FP32 retained. A lexical ranking optimization (profile first; eligibility-scoped BM25 and no candidate displacement preserved), B E4 vector representation comparison (FP32 reference, FP16, INT8 with exact rescoring). Needs maintainer approval of the optimization list before any code |
| M5-E closure, with E5 ([report](docs/reports/M5-E5-GRANITE.md), [ADR-0049](docs/adr/0049-own-modernbert-encoder.md)) | **CLOSED WITH CONDITIONS** (maintainer, 2026-12-08): E1 to E3 and A2/A3 completed; E4 evaluated, FP32 retained; E5 Small and Granite validated; ONNX, E5 Base, Qwen3 deferred; model selection pending independent v2; lexical and compilation Q5 NOT MET; Q6 NOT DEMONSTRATED; dense latency preliminary, not certified. Open: durability, authorization, writer timeouts, purge and platform reliability, end-to-end query deadline. Long-context ModernBERT input (above 512 tokens) not supported, not scheduled |
| M5-F fusion foundation | first slice implemented, awaiting review ([report](docs/reports/M5-F-FUSION-FOUNDATION.md)): internal and experimental, no adapter, no default change; foundation accepted; second slice (evidence rule, [report](docs/reports/M5-F2-EVIDENCE-FUSION.md)) closed as an experiment; any default needs the independent v2 set. F3: abstention contract prepared, no rule |
| Evaluation set v2 by an independent author, with the criteria defects fixed | before any retrieval default changes |
