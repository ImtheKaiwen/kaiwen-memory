# Current state

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

**Stage:** M0 in progress; **M0-A (repository bootstrap and storage validation) is `READY_FOR_REVIEW`** on branch `feat/m0-a-storage-validation` (local only, not pushed). M0 itself is not complete (spikes B and C pending, ADRs not accepted). **Release:** none. **Source code:** experimental spike only (`spikes/storage-validation/`); no production code.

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

M0-A storage spike: 21 automated tests pass (correctness, concurrency, crash by process kill, backup/restore) and a 25-cell synthetic benchmark was run once on one Windows machine; zero lost, duplicate, partial or stale-overwrite outcomes were observed. Exact-read p95 target met; **single-write p95 < 25 ms target not met with 8/32 closed-loop clients**; power-loss durability, 1M+ records, Linux/macOS and remote CI are unverified. Details and limits: [M0-A report](docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md). Otherwise the documentation set is the delivered artifact. Public references are listed in [RESEARCH](docs/RESEARCH.md). No upstream implementation was executed and no client/version compatibility is certified. A local git repository was initialised for M0-A; nothing was pushed or published, and no licence is applied.

## Next authorized work

Maintainer review of M0-A and the proposed ADRs; resolve open license and naming questions; then M0 spikes B and C from [ROADMAP](ROADMAP.md). Do not claim M0 complete until accepted decisions, evidence and remaining risks are recorded.

## Reporting template

For each milestone record status (`PLANNED`, `IN_PROGRESS`, `BLOCKED`, `READY_FOR_REVIEW`, `ACCEPTED`), PR/commit, requirement IDs, test commands/results, risks, unrun checks, and next action. Link only real artifacts. Never substitute an AI summary for an actual test result.
