# System architecture

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Proposed architecture

A modular monolith provides a reusable Rust core and a user-level daemon. HTTP/MCP/CLI/SDK/UI translate requests into the same application operations. The daemon owns the vault and all mutations. Embedded Rust use is allowed only with exclusive vault ownership; it cannot bypass a running daemon. Python/TypeScript/C# clients are lightweight remote/local API clients, not database engines.

```mermaid
flowchart TD
  A[Agent hooks and skills] --> I[Integration adapters]
  I --> T[CLI / MCP / HTTP]
  U[React shadcn UI / Tauri] --> T
  K[SDKs] --> T
  T --> P[Authentication and scope policy]
  P --> S[Application service]
  S --> W[Write coordinator]
  S --> C[Context compiler]
  W --> V[Version engine]
  V --> D[Dependency and evidence rules]
  C --> R[Retrieval and validity checks]
  D --> DB[(SQLite WAL)]
  R --> DB
  W --> J[Durable jobs]
  J --> X[Derived index workers]
  X --> DB
```

## Boundaries and source of truth

SQLite is the authoritative record of events, revisions, commits, evidence, permissions, relations and jobs. Current state and FTS are transactionally maintained projections; vector index and caches are derived and rebuildable. Large raw artifacts MAY use content-addressed blobs with a staged durable write protocol. Never classify the sole copy of a raw blob as a derived index. Markdown export is not a second live authority. Git export is opt-in only.

## Write/read paths

Writes authenticate, authorize, validate schema, deduplicate, check expected versions, apply dependency effects, persist commit and job entries, and acknowledge only after commit. Reads use a consistent snapshot, filter scopes, select a historical or current view, compile results and record a receipt. Expensive inference/indexing runs outside the writer transaction. See [CONCURRENCY](CONCURRENCY.md).

## Proposed stack

Rust, Tokio, Axum, rusqlite (bundled SQLite with FTS5), Serde, Clap, tracing, rmcp; React/TypeScript/shadcn/ui, Cytoscape.js candidate, Tauri v2 candidate. *As built (M1 to M5):* the daemon uses its own loopback HTTP transport (ADR-0020), not Axum; Clap is not used. *M6 (approved 2026-12-14):* React, TypeScript, Vite, shadcn/ui, Tailwind CSS, Tauri v2, pnpm; SDKs are typed clients of the canonical OpenAPI and never reimplement the engine ([M6 plan](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md)). Evaluate Moka for cache and exact/ANN vector options later. Version pinning, license review, Windows support and performance verification are M0 gates, not implied by naming a library.

## Repository layout (grow on demand)

```text
crates/{memory-core,memory-daemon,memory-cli,memory-mcp}/
adapters/{claude-code,codex,antigravity}/
skills/  plugins/  sdks/{python,typescript,dotnet}/
apps/{web,desktop}/  contracts/  docs/{adr,reports}/
benchmarks/  tests/  scripts/  examples/  .github/workflows/
```

*As built:* the crates are `memory-core`, `memory-storage`, `memory-protocol`, `memory-daemon`, `memory-cli` (binary `kaiwen-memory`), `memory-agent` (MCP server, hooks, installer) and `memory-inference`; there is no `memory-mcp` crate or `adapters/` directory. The proposed M6 layout (`sdks/`, `apps/desktop`, `apps/web`, `packages/*`, `contracts/conformance/`) keeps the Rust crates where they are ([M6 plan §12](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md#12-proposed-repository-layout-monorepo-rust-crates-stay-where-they-are)).

Storage/search/graph/protocol modules start within core or daemon and become crates only when boundaries justify it. OpenAPI, event schemas, migrations, canonical skills and adapter manifests each have one owner. Generated artifacts are checked for drift. Frontend is shared, not duplicated.

## Deployment modes

Local per-user daemon + CLI is first. Tauri is a management client; closing UI does not stop a configured running daemon. Later Docker/headless distribution must preserve vault ownership and default private network boundaries. Remote MCP and public plugin distribution are deferred. No background service installation without approval.
