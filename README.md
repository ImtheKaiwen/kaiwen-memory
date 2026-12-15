# Kaiwen Memory

> **Status:** experimental, **not production-ready**; no release. M4 closed with conditions; M5 work packages up to WP-05B technically accepted for internal experimental development; M6 (UI, Desktop, SDKs): plan accepted for internal development; the SDKs and a frontend foundation exist on unmerged candidate branches only, nothing is merged or released ([plan](docs/M6-PRODUCT-AND-DISTRIBUTION-PLAN.md)). Repository: [`kaiwen-technologies/kaiwen-memory`](https://github.com/kaiwen-technologies/kaiwen-memory) (transferred from `ImtheKaiwen/kaiwen-memory` on 2026-12-15; old URLs redirect) · **Date:** 2026-12-15

**Local-first, version-controlled knowledge infrastructure for AI agents.**

Kaiwen Memory is designed to let people retain ownership of persistent memory across coding agents and AI providers. A single local memory engine captures permitted conversation events, stores structured knowledge with provenance, tracks revisions and dependencies, and delivers relevant context within an explicit budget. Humans can inspect, edit, correct, export and erase their own knowledge.

**Project status:** built from source only (no installer, package or release). Implemented: a local SQLite vault, loopback daemon and the `kaiwen-memory` CLI; versioned memories with history, evidence, typed relations and a dependency engine; event capture, checkpoints, handoff, a sharing firewall and a context compiler with receipts; an MCP server, Claude Code and Codex hook adapters, installer, doctor and skills; per-conversation consent, session purge and owner redaction; opt-in deterministic extraction from user messages. Branches/merge, historical retrieval and dense/hybrid retrieval exist as **internal experimental** service capabilities with no API surface; UI, Desktop and SDKs are **not implemented**; some design documents and `INSTALL.md` describe intended interfaces.

**M4 closure (2026-12-06):** accepted with conditions for continued development, not production. Live checks ran once, on synthetic data, on Windows, with one version each of Claude Code and Codex CLI; some failed or were not met and stay on record ([assessment](docs/reports/M4-FINAL-ASSESSMENT.md)). No independent security review has been done. Read [SECURITY](SECURITY.md) and do not store sensitive data.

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

A model-free core is required; optional local embedding inference is a separate capability. Rust, SQLite, and a single local daemon are the proposed implementation foundation. React/TypeScript, Vite, shadcn/ui, Tailwind CSS and Tauri v2 are the approved UI direction (M6; a frontend foundation exists on candidate branches only, no product screen, nothing merged).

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
- For the planned installation experience, see [INSTALL](INSTALL.md) (illustrative). What the client integrations do today is in the [integration specification](docs/INTEGRATION-SPEC.md).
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

See [CONTRIBUTING](CONTRIBUTING.md), [SECURITY](SECURITY.md), [CURRENT-STATE](CURRENT-STATE.md) and [CHANGELOG](CHANGELOG.md). The project is experimental and not production-ready; nothing is released.

Licensed under [Apache-2.0](LICENSE); see [NOTICE](NOTICE) and [third-party attribution](docs/licensing/THIRD-PARTY.md).
