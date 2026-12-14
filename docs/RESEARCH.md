# Research references and M0 decision backlog

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Research posture

This is a design baseline, not a completed systematic literature review or source-code audit. Public reference pages were checked during document preparation on 2026-12-02; no repositories were built or benchmarked. Check upstream versions, licenses, exact API and feature claims before adopting any code. Feature overlap is expected; novelty must be demonstrated by comparative tests.

| Reference | Design lesson / evaluation question |
|---|---|
| [AvenoxBeyin setup](https://github.com/avenoxai/avenoxbeyin/blob/main/SETUP.md) | Agent-assisted installation, local memory, managed configuration; compare actual capture/merge behavior |
| [Avenox V4 RFC discussion](https://github.com/avenoxai/avenoxbeyin/issues/368) | Community design discussion, not a released feature specification |
| [Mem0](https://github.com/mem0ai/mem0) | Reusable memory layer and SDK experience; benchmark same inputs |
| [Graphiti](https://github.com/getzep/graphiti) | Temporal graph design, relation provenance; compare current vs historical retrieval |
| [Basic Memory](https://github.com/basicmachines-co/basic-memory) | Portable knowledge and MCP; evaluate manual editing ergonomics |
| [Hindsight](https://github.com/hindsightai/hindsight) | Evidence/learning reference; assess required model dependencies |
| [agent-git](https://github.com/2aronS/agent-git) | Direct competing Git-based agent knowledge management; inspect versioning and retrieval before originality claims |
| [Dolt](https://github.com/dolthub/dolt) | Versioned database, branch/merge principles; not a required dependency |
| [SQLite WAL](https://www.sqlite.org/wal.html), [FTS5](https://sqlite.org/fts5.html), [Backup API](https://sqlite.org/backup.html) | Foundational concurrency, text index and backup capabilities |
| [Agent Skills](https://agentskills.io/specification) | Canonical skill directory format and metadata |
| [MCP transport spec, 2026-07-28](https://github.com/modelcontextprotocol/modelcontextprotocol/blob/main/docs/specification/2026-07-28/basic/transports/index.mdx) | Transport negotiation and version compatibility; choose supported SDK version |
| [Claude hooks overview](https://claude.com/resources/articles/how-to-configure-hooks) | Client events and context injection; verify exact installed versions |
| [LongMemEval](https://github.com/xiaowu0162/LongMemEval), [LoCoMo](https://github.com/snap-research/locomo) | Long-term memory evaluation candidates |

**M6 reassessment (2026-12-14):** the references above are kept; their relevance to the product and SDK milestones, newly proposed product/distribution references (Ollama, Qdrant, LanceDB, SurrealDB, GitHub Desktop, Letta), observed licences (note Basic Memory AGPL-3.0, LoCoMo CC BY-NC 4.0, SurrealDB BSL 1.1: reference or evaluation only) and frontend candidates are in the [M6 adoption and reuse matrix](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md#16-open-source-adoption-and-reuse-matrix). MemPalace (R01) is listed there.

## Open investigation queue

R01 inspect Avenox and MemPalace capture, concurrency, adapters and licenses; R02 compare Graphiti, Hindsight, Basic Memory and agent-git on temporal claims, evidence and history; R03 validate official Claude Code, Codex and Antigravity event semantics and config changes; R04 benchmark SQLite WAL, checkpoints, fsync, readers/writer and restore; R05 compare FTS5, graph and exact/ANN vector strategies; R06 evaluate multilingual retrieval and frozen fixtures; R07 review MCP/HTTP/SDK contract compatibility; R08 threat model and privacy/erasure tests; R09 Rust/Tauri packaging and platform support; R10 measure scope scaling and history replay.

## Research hypothesis: DACC (working name)

Dependency-Aware Context Compilation selects relevant current claims and required supporting revisions within a bounded budget, excludes unauthorized/stale knowledge, and records an explanation. Hypothesis: it reduces stale recall and unnecessary tokens compared with matched lexical, vector, hybrid and graph baselines. Dependency-aware invalidation has precedent in truth-maintenance and incremental computation; Git-like memory also has direct prior art. Treat algorithm as a candidate combination, not an invention claim. See CONTEXT-COMPILER and TESTING-AND-BENCHMARKS for experiment design.

## ADR gate

Record a proposed ADR for Rust, SQLite, writer ownership, model-free core, event schema, revision model, dependency semantics, retrieval, canonical skills, API distribution, UI and privacy. Each ADR includes context, options, decision, consequences, evidence and reversal conditions. Accept only after owner review and relevant spikes. No upstream code copied into this package.
