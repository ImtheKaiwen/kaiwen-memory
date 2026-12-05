# Roadmap and release gates

> **Status:** M0, M1 and M2 closed; M3 closed; M4 assessed, awaiting the maintainer's closure decision · **Date:** 2026-12-05

Release labels are proposed; scope and gates take precedence over dates. M0 is closed; M1 is accepted (remediation closed in M2); M2 is `READY_FOR_REVIEW` ([report](docs/reports/M2-VERSION-EVIDENCE-DEPENDENCY-REPORT.md)); no other milestone is started.

| Milestone | Target | Deliverable | Gate |
|---|---|---|---|
| M0 | design | 24 docs, ADR proposals, three spikes | maintainer review; known blockers recorded |
| M1 | v0.1 | Rust core, SQLite migrations, daemon, CLI, FTS5 (**accepted**) | atomic CRUD, revision history, isolation (tested) |
| M2 | v0.1 | evidence, dependencies v1, version commits/diff/revert (`READY_FOR_REVIEW`) | invalidation safety, no lost updates (tested; see report) |
| M3 | v0.1 | event capture, checkpoint, context compiler/receipts | recovery, stale filtering, budget tests |
| M4 | v0.1 | Claude Code and Codex adapters, MCP, skills, installer/doctor | real handoff, reversible config, backup restore |
| M5 | v0.2 | temporal graph expansion, semantic retrieval, time travel, branches/merge | ablation, branch isolation, three-way merge |
| M6 | v0.2–0.3 | web UI, Tauri, SDKs, Antigravity, Git evidence hooks | human editor and cross-platform integration |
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

## M4 status (2026-12-05)

Live validation ran on Windows. [Final assessment](docs/reports/M4-FINAL-ASSESSMENT.md) (2026-12-05): closure recommended with three conditions; **NO_GO** until the maintainer decides. M3 is conditionally accepted and closed. M5 has not started. M7 security and performance requirements are unchanged.
