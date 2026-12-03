# Kaiwen Memory

> **Status:** M0 and M1 closed; M2 (version, evidence, dependency engine) `READY_FOR_REVIEW` · **Date:** 2026-12-03

**Local-first, version-controlled knowledge infrastructure for AI agents.**

Kaiwen Memory is designed to let people retain ownership of persistent memory across coding agents and AI providers. A single local memory engine captures permitted conversation events, stores structured knowledge with provenance, tracks revisions and dependencies, and delivers relevant context within an explicit budget. Humans can inspect, edit, correct, export and erase their own knowledge.

**Project status:** the production core is implemented (branch `feat/m2-version-dependency`, built on the accepted M1 core): a local vault (SQLite), a loopback daemon and the `kaiwen-memory` CLI for workspaces, projects and versioned memories with full-text recall, Git-style history (log, diff, blame, tags, safe revert), an evidence registry with explicit verification authority, typed relations, a dependency engine that flags stale dependents (`needs_review`), a read-only impact analyzer, validity-aware recall, backup/restore and verified migration. Built from source only (no installer, package or release). Branches/merge, automatic capture, the Context Compiler, agent integrations (hooks, MCP), vectors, UI and SDKs are **not implemented yet**; design documents and `INSTALL.md` still describe those as intended interfaces.

## Why this exists

Moving from one agent to another should not require repeating project decisions or trusting stale summaries. The product focuses on three outcomes: continuity across agents, integrity of knowledge, and portability without vendor lock-in. It is not an autonomous agent, a chat application, or a new language model.

## Design at a glance

```mermaid
flowchart TD
    A[Claude Code / Codex / future adapters] --> B[Hooks / Skills / MCP / SDK]
    U[Human editor / CLI] --> C[Application service]
    B --> C
    C --> V[Versioned memory and evidence]
    C --> R[Context compiler]
    V --> D[Dependency engine]
    R --> D
    V --> S[(SQLite WAL)]
    D --> S
    R --> S
```

A model-free core is required; optional local embedding inference is a separate capability. Rust, SQLite, and a single local daemon are the proposed implementation foundation. React/TypeScript and shadcn/ui are the selected UI direction; Tauri is the proposed desktop shell.

## Getting started

Build and try the core (any platform with a Rust toolchain; Windows-first; see the [M1 guide](docs/M1-GUIDE.md) for everything below):

```powershell
cargo build --release -p memory-cli
.\target\release\kaiwen-memory.exe init
.\target\release\kaiwen-memory.exe start
.\target\release\kaiwen-memory.exe workspace create "Project Alpha"
```

The vault lives in `%LOCALAPPDATA%\Kaiwen\Memory\` (never inside the repository). Security limits, notably that same-OS-user isolation is not a strong boundary, are listed in the guide.

- Read [Product vision](docs/PRODUCT-VISION.md) and [Requirements](docs/REQUIREMENTS.md).
- Read [Architecture](docs/ARCHITECTURE.md) and [Roadmap](ROADMAP.md) before implementing.
- For the planned installation experience, see [INSTALL](INSTALL.md) (illustrative; only the M1 commands above exist).
- Reference: [guide](docs/M1-GUIDE.md), [M1 report](docs/reports/M1-PRODUCTION-MEMORY-CORE-REPORT.md), [M2 report](docs/reports/M2-VERSION-EVIDENCE-DEPENDENCY-REPORT.md), [OpenAPI contract](contracts/openapi.json).
- For coding agents, read [AGENTS](AGENTS.md) and [Development](docs/DEVELOPMENT.md).

## Design index

| Subject | Canonical document |
|---|---|
| Data and revisions | [Data model](docs/DATA-MODEL.md), [Version control](docs/VERSION-CONTROL.md) |
| Capture and checkpoints | [Memory lifecycle](docs/MEMORY-LIFECYCLE.md) |
| Search and context | [Retrieval](docs/RETRIEVAL.md), [Context compiler](docs/CONTEXT-COMPILER.md) |
| Knowledge dependencies | [Dependency engine](docs/DEPENDENCY-ENGINE.md) |
| Agents and protocols | [Integration specification](docs/INTEGRATION-SPEC.md) |
| Reliability and privacy | [Concurrency](docs/CONCURRENCY.md), [Security and privacy](docs/SECURITY-AND-PRIVACY.md) |
| Human interaction | [UI and UX](docs/UI-AND-UX.md) |
| Evaluation | [Testing and benchmarks](docs/TESTING-AND-BENCHMARKS.md), [Research](docs/RESEARCH.md) |

## Contributing and licensing

See [CONTRIBUTING](CONTRIBUTING.md), [SECURITY](SECURITY.md), [CURRENT-STATE](CURRENT-STATE.md) and [CHANGELOG](CHANGELOG.md). Open-source publication is intended, but the project license is not yet selected. No license grant or publication readiness is implied by this draft. Add the approved LICENSE and third-party notices before public distribution.
