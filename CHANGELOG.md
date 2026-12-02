# Changelog

> **Status:** M1 `READY_FOR_REVIEW` · **Date:** 2026-12-03

The changelog records actual repository changes, not features promised by a roadmap. Use an Unreleased section and dated release sections after release artifacts exist.

## [Unreleased] — 2026-12-03

### Added

- M1 production memory core (branch `feat/m1-production-core`): crates `memory-core` (domain model, application service, storage port), `memory-storage` (SQLite vault, checksummed migration `0001_initial`, dedicated writer with bounded queue, read pool, FTS5/BM25, online backup, restore, doctor, reindex), `memory-protocol` (v1 DTOs, error mapping, generated `contracts/openapi.json` with drift test), `memory-daemon` (loopback-only authenticated HTTP daemon, structured logs without secrets, graceful shutdown), `memory-cli` (`kaiwen-memory`: init, start, stop, status, doctor, serve, workspace, project, remember, get, list, update, archive, recall, history, principal, grant, backup, restore, reindex). 72 production tests (184 workspace-wide), a real-binary end-to-end test with a daemon restart, [M1 guide](docs/M1-GUIDE.md), [M1 report](docs/reports/M1-PRODUCTION-MEMORY-CORE-REPORT.md). New dependencies: `tiny_http`, `utoipa` (+ `utoipa-gen`), `tempfile` (dev). One scoped `unsafe` module (two Win32 calls, `memory-cli/src/detach.rs`) so the detached daemon does not inherit a caller's captured stdout pipe.
- DEVELOPMENT.md: the canonical HTTP contract is the generated `contracts/openapi.json`.

- Initial M0 documentation baseline: eight root documents and sixteen design documents.
- Proposed local-first, versioned, evidence-driven memory architecture; explicit lifecycle, concurrency, dependency invalidation, context compilation and human editing designs.
- Requirements, release gates, security policy, research backlog and benchmark plan.

- M0 closure (2026-12-03): M0-C accepted at contract/fixture level; all ADRs resolved (ADR-0001 to ADR-0018: accepted baseline, experimental Turkish normalisation, contract-level integration ADRs); new ADR-0018 (production workspace and dependency policy); `docs/reports/M0-D-ARCHITECTURE-BASELINE.md` with dependency inventory (`cargo audit --no-fetch`: no vulnerabilities in the local advisory database), licence recommendation (Apache-2.0, not applied) and production order.
- M0-C (2026-12-03): integration validation spike (`spikes/integration-validation`): canonical event envelope, Claude Code/Codex/Antigravity adapters, incremental transcript capture with durable acceptance, mock context ledger with delta and epochs, cross-agent handoff, dry-run installer, canonical `skills/` with generated layouts and drift detection, capability matrix and adapter manifests generated from one source, 64 tests, `docs/reports/M0-C-INTEGRATION-VALIDATION-REPORT.md`, proposed ADRs 0013-0017, evidence appendices in INTEGRATION-SPEC, MEMORY-LIFECYCLE, CONTEXT-COMPILER and SECURITY-AND-PRIVACY. New dependencies: `indexmap`/`equivalent` (via serde_json `preserve_order`).
- M0-B closure (2026-12-03): maintainer retrieval decisions recorded in ADR-0009 to ADR-0012, RETRIEVAL.md and DEPENDENCY-ENGINE.md; Turkish pipeline marked experimental/configurable with documented false matches; targeted backup/restore workspace-isolation regression on the final schema; M0-B accepted under the revised scope.
- M0-B: retrieval validation spike (`spikes/retrieval-validation`): FTS5/BM25 with workspace-scoped index, nine tokenizer/normalisation configurations, bounded graph traversal, dependency validity and invalidation, Reciprocal Rank Fusion, exact synthetic-vector search, labelled Turkish/English corpus, 20 tests, bounded preliminary benchmark, `docs/reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md`, proposed ADRs 0009-0012, evidence appendix in `docs/RETRIEVAL.md`.
- M0-A closure: workspace-scoped identity `(workspace, id)` with composite keys and workspace-scoped idempotency keys (fixes the cross-workspace existence oracle; former ignored security test now passes), ADR-0008 closure decisions, ADRs 0002/0003/0005/0006/0007 conditionally accepted, M0-A accepted under the revised scope.
- M0-A review remediation: write-phase timings, backup/restore verification at 10k and 100k records, masked cross-workspace errors (SEC-1 documented), documentation audit (`docs/reports/M0-A-DOC-AUDIT.md`), partial contention benchmark data, idle-machine benchmark scripts; revised M0 validation strategy (performance certification deferred to M7).
- M0-A: Cargo workspace with an experimental SQLite storage spike (`spikes/storage-validation`), 21 automated tests, benchmark driver and raw results, seven Proposed ADRs (`docs/adr/`), CI workflow, doc-link check script, and `docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md`.

### Not implemented

- Dependency Engine, diff/revert/branches, Context Compiler and receipts, transcript capture and event inbox, hook adapters, MCP server, client installation, vectors, advanced graph, UI, SDKs, cloud sync, permanent erasure, installer and release assets. The spikes are not a stable API.
- No client compatibility tests or security audit results. Benchmarks are single-run measurements from one machine (see the M0-A report for limits).

## Release convention

Use SemVer once the first API is released. Before 1.0, explicitly communicate breaking API or storage changes. Record migration instructions, compatibility ranges and security fixes. Never list a proposed feature as shipped.
