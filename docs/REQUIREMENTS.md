# Product and engineering requirements

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

Requirements use MUST (mandatory for the stated release), SHOULD (desired), and MAY (optional). IDs are stable; implementation status belongs in CURRENT-STATE. v0.1 is the minimal local product; later requirements are planned, not release promises.

| ID | Release | Requirement / measurable acceptance |
|---|---|---|
| R-01 | 0.1 | MUST operate locally without required LLM, paid API, GPU, or external network. Offline core tests pass. |
| R-02 | 0.1 | MUST enforce workspace/project/agent/session scopes before retrieval and mutations; denied data never appears in results or traces. |
| R-03 | 0.1 | MUST support create/read/update/archive with stable IDs, revision preconditions and provenance. Stale update returns conflict. |
| R-04 | 0.1 | MUST commit related revisions atomically; history, diff, show, blame, tag and safe revert available via CLI. |
| R-05 | 0.1 | MUST separate events, candidates, accepted claims and checkpoints; repeated event ID produces no duplicate effect. |
| R-06 | 0.1 | MUST record evidence and verification authority; agent assertions cannot automatically become verified. |
| R-07 | 0.1 | MUST support explicit version-bound dependency edges and mark affected claims pending review on change. Unrelated edges do not invalidate. |
| R-08 | 0.1 | MUST provide scoped FTS5/metadata retrieval, status filtering, bounded expansion and source links. |
| R-09 | 0.1 | MUST compile task/project-scoped context with token budget, mandatory safety exclusions and deterministic tie breaks. |
| R-10 | 0.1 | MUST issue context receipts with selected versions, algorithm/policy version, and reasons; no unauthorized identifiers. |
| R-11 | 0.1 | MUST capture approved client events incrementally; resume and compaction behavior capability-tested. |
| R-12 | 0.1 | MUST provide conditional checkpoints and handoff; unchanged session end does not force model summarization. |
| R-13 | 0.1 | MUST expose local CLI, versioned HTTP and MCP stdio, reusing one application service. |
| R-14 | 0.1 | MUST support permissioned Claude Code and Codex integration with install dry-run, doctor, detach and rollback. Unsupported modes must be declared. |
| R-15 | 0.1 | MUST use a single vault writer, bounded durable intake, atomic transaction, idempotency and crash recovery; zero lost updates in tests. |
| R-16 | 0.1 | MUST support manual edits via CLI with diff/impact preview and revision-aware commit. |
| R-17 | 0.1 | MUST provide backup, verified restore and portable export/import with schema version and manifest. |
| R-18 | 0.1 | MUST enforce consent, redaction, retention, least privilege and explicit permanent erase with index cleanup. |
| R-19 | 0.1 | MUST supply safe installation, documentation, synthetic tests and release verification before public beta. |
| R-20 | 0.1 | MUST provide memory assertions and retrieval regression fixtures; distinguish answer quality from retrieval quality. |
| R-21 | 0.2 | SHOULD provide temporal queries, branch isolation, three-way merge, conflict inbox and historical retrieval. |
| R-22 | 0.2 | SHOULD evaluate hybrid/vector/graph retrieval and revision-aware context deltas on supported clients. |
| R-23 | 0.2–0.3 | SHOULD expose React/shadcn UI and Tauri desktop with human editor, graph, history, evidence, impact and receipts. |
| R-24 | 0.2–0.3 | SHOULD ship typed Python/TypeScript clients, later C#; OpenAPI is canonical for HTTP. |
| R-25 | 0.2–0.3 | MAY support Git evidence hooks, controlled Markdown roundtrip, optional Git export, advanced branch operations and additional adapters. |
| R-26 | 0.1 | MUST publish explicit limits, error codes, protocol versioning and migration compatibility; no silent feature fallback across security boundaries. |

## Non-functional acceptance

Performance targets are owned by TESTING-AND-BENCHMARKS; security and data erasure by SECURITY-AND-PRIVACY; concurrency by CONCURRENCY. These are release gates, not optional UI features. An adapter cannot declare compliance merely because its process starts. No cloud sync, mobile app or public provider plugin is required for v0.1.
