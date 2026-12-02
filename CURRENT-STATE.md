# Current state

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

**Stage:** M0 in progress; **M0-A (repository bootstrap and storage validation) is `ACCEPTED` under the revised scope** (feasibility and correctness; performance certification deferred to M7) on branch `feat/m0-a-storage-validation` (local only, not pushed). **M0-B (retrieval and index validation) is `ACCEPTED` under the revised scope (conditional on documented limitations)** (spike in `spikes/retrieval-validation/`, [report](docs/reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md); retrieval ADRs 0009-0012 Proposed; performance preliminary and partial). **M0-C (agent integration validation) is `READY_FOR_REVIEW`** at contract level (see [report](docs/reports/M0-C-INTEGRATION-VALIDATION-REPORT.md); ADRs 0013-0017 Proposed; no hook capability runtime-verified). M0 itself is not complete. **Release:** none. **Source code:** experimental spikes only (`spikes/`); no production code.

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
| License, package names, API version, supported OS/client versions | Open |
| Cloud integrations, sync, hosted memory | Deferred |

## Evidence available

M0-A storage spike (closure round): 27 automated tests pass, 0 ignored; workspace-scoped identity fixed the cross-workspace existence leak (backup/benchmark data predate that schema change and were not re-run): correctness, concurrency, crash by process kill, backup/restore. Backup/restore verified at 10k and 100k records under concurrent writes (restore equals live restricted to the snapshot boundary). Zero lost, duplicate, partial or stale-overwrite outcomes in every benchmark run. **Performance numbers are preliminary contention measurements** (an unrelated compute-heavy job ran in the background); the **single-write p95 < 25 ms target under 8/32 closed-loop clients is an open validation item**; repetitions, variance and the cold-read investigation are deferred to M7 by maintainer decision. Power-loss durability, 1M+ records, Linux/macOS, remote CI and transitive dependency auditing are unverified. The repository now lives at `C:\work\kaiwen-memory`. Details and limits: [M0-A report](docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md). Otherwise the documentation set is the delivered artifact. Public references are listed in [RESEARCH](docs/RESEARCH.md). No upstream implementation was executed and no client/version compatibility is certified. A local git repository was initialised for M0-A; nothing was pushed or published, and no licence is applied.

## M0-B evidence (summary)

20 retrieval tests pass. On a small hand-written, assistant-authored Turkish/English corpus (44 records, 45 queries, not native-reviewed): FTS5 default tokenization reached Recall@5 0.833 on language queries versus 1.000 with application-side Turkic mapping + ASCII fold + prefix queries; explicit dependency validity removed all stale results; graph/vector signals gave no measurable recall gain and lowered precision@5; workspace isolation held (0 leaks). Performance numbers are preliminary contention measurements from one partial run (100k and trigram not measured). Spike C (client capabilities) and maintainer acceptance remain before M0 is complete.

## M0-C evidence (summary)

64 integration-contract tests pass on synthetic fixtures: canonical event envelope and three client adapters, incremental transcript capture with durable acceptance, mock context delivery with ledger/delta/epochs, a cross-agent handoff rendered identically by three adapters, a dry-run configuration patcher, and four canonical skills with generated client layouts and drift detection. Local inspection: Claude Code 2.1.81, Codex desktop package 26.1120.6357.0 and Antigravity IDE 2.6.0 are present; the Codex CLI and `agy` are not installed. The one Claude Code hook smoke test attempted did not fire the hook, so **no hook capability is runtime-verified**. Antigravity lacks resume, assistant-text, compaction and session-end hooks (documented fallbacks). Not built: daemon, MCP server, installer, per-client transcript parsers.

## Next authorized work

Maintainer review of M0-A and the proposed ADRs; resolve open license and naming questions; then M0 spikes B and C from [ROADMAP](ROADMAP.md). Do not claim M0 complete until accepted decisions, evidence and remaining risks are recorded.

## Reporting template

For each milestone record status (`PLANNED`, `IN_PROGRESS`, `BLOCKED`, `READY_FOR_REVIEW`, `ACCEPTED`), PR/commit, requirement IDs, test commands/results, risks, unrun checks, and next action. Link only real artifacts. Never substitute an AI summary for an actual test result.
