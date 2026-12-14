# Agent integration, hooks, skills, MCP and SDKs

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Integration contract

Hooks determine when automation runs; skills teach agent procedure; tools expose operations; MCP transports tool access; plugins bundle configuration. The installer adapts one canonical skill and event schema to each supported client. No Hugging Face account is required. Do not rely on skill compliance for data capture or authorization. Client hooks are untrusted input, not proof of identity.

| Canonical event | Action | Delivery |
|---|---|---|
| session.start / resume | Bootstrap / delta | bounded synchronous if supported |
| prompt.submit | Capture; optional relevant context | durable intake + bounded recall |
| response.complete | Incremental transcript capture | async after durable acceptance |
| tool.before / after | permitted metadata, structured evidence | policy-controlled |
| context.compact.before / after | checkpoint, epoch refresh | bounded sync if supported |
| task.complete / subagent.start / stop | structured outcomes | async |
| session.end / error | flush permitted cursor and dirty checkpoint | bounded; recover on restart |

Envelope (proposed): `schema_version`, `event_id`, `producer_id` (server-bound identity), `session_id`, `project_hint`, `event_type`, `occurred_at`, `sequence`, `payload`, `source_cursor`, `idempotency_key`. Authenticate separately; never trust actor/project hints as authorization. Validate JSON, cap sizes, normalize timestamps and retain source ordering; handle duplicates and out-of-order events.

## Adapter manifest and installation

Each manifest defines client ID, tested version range, OS, config paths, supported events, context injection semantics, transcript access, compaction, transport, timeouts, installer and rollback strategy. Capability flags default false until verified. Claude Code and Codex are v0.1 targets; Antigravity follows. CLI/desktop/web variants are separate capabilities. If unsupported, use explicit MCP/manual recall; no UI scraping or hidden interception. Installer patches only managed entries, preserves existing hooks and backups, and supports dry-run, idempotent reconnect and detach. Hooks execute fixed binaries with validated arguments, not arbitrary shell text from transcripts.

## Skills (planned canonical directory)

`skills/kaiwen-memory/SKILL.md` teaches recall, remember, evidence, revision and safe conflict handling. Additional `kaiwen-memory-setup`, `kaiwen-memory-doctor`, `kaiwen-memory-import`; optional `kaiwen-memory-audit` later. Follow Agent Skills format; detailed references loaded on demand. Generated client plugin bundles reference the canonical sources. Do not write one competing set of rules per client. No skills are installed by this documentation package.

## API and tools

HTTP versioned `/v1` proposal; OpenAPI owns HTTP contracts, canonical domain DTOs and schema generation/checks prevent MCP/CLI drift. MCP stdio bridges to existing authenticated daemon, writes only protocol messages to stdout, logs redacted metadata to stderr. Negotiate supported MCP protocol; no remote exposure in v0.1. Local API authentication and browser protections are required. Suggested tools:

| Tool | Operation |
|---|---|
| memory_recall / memory_get | scoped search / exact authorized revision |
| memory_remember / memory_update | candidate or revision-aware update |
| memory_link | explicit relationship with evidence |
| memory_context / memory_checkpoint | compile / store resumable checkpoint |
| memory_history / memory_batch | authorized history / atomic batch |
| memory_status | safe service health |

Future `memory_diff`, `memory_impact`; destructive erase, permission changes and branch merge are admin operations. Errors include INVALID_ARGUMENT, UNAUTHENTICATED, FORBIDDEN, NOT_FOUND (non-enumerating as appropriate), CONFLICT, QUEUE_FULL, TIMEOUT, UNSUPPORTED, INTERNAL; HTTP status mapping and MCP structured error contract to be pinned. Batch semantics atomic or explicitly rejected, not silently partial.

## SDK/distribution

Rust library for exclusive embedded mode; HTTP clients for Python, TypeScript and later C#, generated from pinned contract with idiomatic wrappers. *M6 (approved 2026-12-14):* first wave Python and TypeScript/JavaScript; then a Rust HTTP client, Go, C#/.NET, Java/JVM; further languages optional. Contract (layers, errors, retries, idempotency, expected revision, pagination, compatibility, conformance) in the [M6 plan §5](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md#5-sdk-architecture-proposed); not implemented. Each client handles timeouts, retries with same idempotency key and conflict errors. Local CLI and daemon first, package registry identities unconfirmed. Cloud plugins, public directories and remote MCP require separate security and provider review; deferred.

## Validation

For each target run real installed client with synthetic fixtures, observe actual hook payload and output acceptance, session resume/compaction, transcript rotation, crash, MCP handshake, config rollback, no duplicate install, and permission-denied behavior. Record client version and exact capability matrix. No assumed parity across clients.

## Evidence from M0-C (proposed amendments, pending maintainer acceptance)

Source: [M0-C report](reports/M0-C-INTEGRATION-VALIDATION-REPORT.md). Fixture, documentation and local-inspection evidence only; **no hook capability was runtime-verified**.

- **Capabilities differ per client and per surface.** Claude Code and Codex document the full lifecycle (including pre/post compaction and session end); Antigravity documents only SessionStart, PreToolUse, PostToolUse, PreInvocation, PostInvocation and Stop (no resume, assistant text, compaction or session-end hook). Keep one adapter manifest per surface with every flag false until a runtime conformance test passes (matrix and manifests are generated from one source).
- **Envelope:** adopt a versioned canonical event (`kaiwen.event/0.1`) with nine canonical lifecycle events; the proposed envelope in this document gains `client.type/version`, `source`, `privacy` and `ingested_ts`. See ADR-0013.
- **Identity** comes from the authenticated transport; `cwd`/`workspacePaths` are hints.
- **Codex** skips new or changed hooks until the user trusts them; a duplicate registration runs twice; its transcript path is nullable and its format is not a stable interface.
- **Antigravity** injects through `injectSteps`, uses camelCase payloads, a 30 s default timeout, and exposes `transcriptPath`; its skills directory `.agents/skills` is shared with Codex.
- **Installation:** dry run, managed marker, backups, fail-closed quoting (ADR-0017). Skills from one canonical source (ADR-0016).
- Open: runtime verification, the hook-to-daemon authentication mechanism, per-client transcript parsers.

## Implemented server contract (M3)

The daemon implements the event, session, checkpoint, handoff and context operations (`contracts/openapi.json`); the envelope version is `kaiwen.event/0.1`. **No client adapter, hook, MCP server or installer exists**, and no Claude Code, Codex or Antigravity behaviour has been verified against these endpoints; tests use synthetic principals and synthetic files. An adapter (M4) must: supply stable idempotency keys; treat the submit response as acceptance only; supply structured candidates if anything should become memory; report `dispatched`/`confirmed` honestly (without confirmation it will always receive full packages); and treat returned context as untrusted data.

## Implemented client integration (M4)

Decision record: [ADR-0028](adr/0028-agent-integration-architecture.md). Live verification: [procedure](M4-LIVE-SMOKE.md); [first run](reports/M4-LIVE-VALIDATION-REPORT.md) found defects ([fixes](reports/M4-REMEDIATION-REPORT.md)); later live results are in the [final assessment](reports/M4-FINAL-ASSESSMENT.md).

Commands: `connect|disconnect claude-code|codex --project-dir DIR [--scope project|user] [--dry-run]`; `connect` also takes `--workspace`, `--project`, `--trust external|trusted`, `--share-new`, `--token-days`. `integration doctor|rotate|package`. `mcp-serve` and `agent-hook` are started by the client.

| Native hook | Canonical event | Injection |
|---|---|---|
| SessionStart (startup) | SESSION_STARTED | project context, latest permitted checkpoint |
| SessionStart (resume, clear) | SESSION_RESUMED | same |
| SessionStart (compact) | CONTEXT_COMPACTION_COMPLETED | same |
| UserPromptSubmit | USER_MESSAGE_CAPTURED | task context, checkpoint hint |
| PreToolUse (all tools) | none: binds the next Kaiwen MCP call to the conversation ([ADR-0030](adr/0030-session-binding-and-checkpoint-freshness.md)) and marks recognised external tools before they run. Shell output and pasted text are not recognised | none |
| PostToolUse | TOOL_RESULT_CAPTURED | none |
| PostToolUseFailure (Claude Code) | TOOL_RESULT_CAPTURED, `failed: true` | none |
| Stop | ASSISTANT_MESSAGE_CAPTURED | none |
| PreCompact | CONTEXT_COMPACTION_STARTED | none |
| PostCompact (Codex) | CONTEXT_COMPACTION_COMPLETED | none |
| SessionEnd | SESSION_ENDED | none |

MCP tools: memory_recall, memory_get, memory_remember, memory_update, memory_link, memory_context, memory_checkpoint, memory_history, memory_batch (atomic, asynchronous), memory_status.

A local Codex plugin package is generated by `integration package codex`; pair it with `connect codex --plugin` ([evidence](reports/M4-LIVE-PREPARATION-REPORT.md)).

Opt-in statement extraction, recovery checkpoints and experimental transcript capture: [ADR-0029](adr/0029-consolidation-checkpoints-transcripts.md).

Not supported: context deltas from hooks; delivery confirmation; the MCP 2026-07-28 stateless protocol; Antigravity; a checkpoint written by an agent reaching an `external` provider.

## Capture authorization (M4-R2)

Hooks do nothing for a session until the owner runs `consent allow`, which the vault records (the daemon must run); every MCP write is checked against that record when it commits. MCP writes need an authorized session proven by the client's call id in `_meta`; reads work unbound and say `binding: unbound`. Tool events carry name and sizes only unless the tool is listed with `--capture-tool-content`.

## Extraction from user messages (ADR-0039, M4-R5)

Opt-in per project (`events.extraction`). The application service, not an adapter or model, selects exact spans from hook-captured user messages while processing the event. An adapter must mark a message captured after an external source with `payload.external = true`, and must treat `ALREADY_RECORDED` as nothing stored. With an extraction policy, agent writes on every path can be refused `REVIEW_REQUIRED` or kept `local_only` ([ADR-0040](adr/0040-one-policy-for-agent-writes.md)); an adapter treats a refusal as nothing stored. `GET /v1/workspaces/{ws}/candidates` and `POST .../candidates/{id}` are owner-only; candidates are not memory and no retrieval path reads them. Process reports distinguish `promoted` (committed) from `pending` (not memory). Offline tests only.
