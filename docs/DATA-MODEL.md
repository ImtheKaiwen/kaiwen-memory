# Logical data model

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Identity and time

Use opaque stable public IDs (UUID candidate), internal integer keys where measured beneficial, UTC timestamps and monotonic commit sequence per vault. A revision ID identifies immutable content/metadata; a logical memory ID survives edits. Distinguish observed/valid time from recorded time. Unknown valid time remains null; never infer it from ingestion date. Use explicit branch/view and workspace in every scoped key. Store canonical normalized hashes only for deduplication, not as proof of truth or identity.

## Logical tables (not executable DDL)

| Table | Keys and important fields |
|---|---|
| workspaces, projects | id, workspace_id, aliases, privacy policy, project identity |
| agents, grants | agent_id, scope, allowed operations, policy revision, revoked_at |
| sessions | id, client, client_version, external_session_id, project, branch, context_epoch, cursor |
| events | id, authenticated producer, source event ID, session, sequence, payload ref, captured_at, policy |
| memories | stable id, workspace, project, type, created_at |
| memory_revisions | revision_id, memory_id, commit_id, content ref, status, valid_from/to, recorded_at, author, confidence, importance, pin/protection |
| entities, relation_revisions | stable edge id, source/target logical IDs, bound revisions where required, type, weight, validity, commit |
| evidence, evidence_links | source type/ref/hash, observed_at, verifier, verification method/status, linked revision |
| commits, commit_parents | commit id, sequence, author, message, parents, timestamp |
| commit_changes | commit, object kind/id, prior/new revision, operation |
| refs, current_state | branch/tag ref, head commit, CAS version; branch-scoped current revision projection |
| checkpoints | session, project, head, cursor, outcome, remaining work, evidence refs |
| conflicts | scope, base/current/incoming refs, actor, status, resolution commit |
| jobs, idempotency | durable intake/derived work, lease, attempts, payload digest, result ref |
| context_receipts | caller/scope, snapshot, policy/algorithm version, selected revisions, reasons, budget, timing |
| audit_log, access_stats | redacted security events, bounded aggregate counters |
| blobs, embeddings | storage ref, digest, size, embedding model/version/dimension, source revision |
| erasure_ledger | minimal non-content markers preventing resurrection from replay/restore |

```mermaid
erDiagram
  WORKSPACE ||--o{ PROJECT : contains
  PROJECT ||--o{ MEMORY : scopes
  MEMORY ||--o{ MEMORY_REVISION : versions
  COMMIT ||--o{ MEMORY_REVISION : creates
  COMMIT ||--o{ COMMIT_CHANGE : records
  COMMIT ||--o{ COMMIT_PARENT : links
  MEMORY_REVISION ||--o{ EVIDENCE_LINK : supported_by
  EVIDENCE ||--o{ EVIDENCE_LINK : references
  SESSION ||--o{ EVENT : captures
  SESSION ||--o{ CHECKPOINT : records
  MEMORY ||--o{ RELATION_REVISION : source
```

## Types and state

Types: fact, decision, preference, constraint, observation, result, hypothesis, task/checkpoint, reference. Lifecycle status and verification status are separate: active/candidate/needs_review/superseded/archived/disputed versus unverified/source_attested/user_confirmed/tool_verified. A user preference may be confirmed by its owner, not objectively true in all contexts. Confidence, importance, relevance and access count are distinct. Pinned does not mean verified; protected means authorization required to alter.

## Index strategy

Foreign keys enabled on every connection. Unique `(producer, source_event_id)` and `(principal, operation, idempotency_key)`, composite `(workspace, project, status, updated_at)` and both adjacency directions. Current revision and FTS update in the authoritative transaction. Historical revisions are excluded from default FTS candidates. Scope-aware vector index entries include source revision and model signature. Use `EXPLAIN QUERY PLAN`; actual indexes follow measured workloads. No uncontrolled JSON blobs for frequently filtered attributes.

## Portability

Versioned manifest + JSONL for structured data + optional Markdown + referenced blobs with hashes. Validate sizes, paths, schema, foreign references, scopes and hashes before transactional import. Never import executable configuration or trust claims blindly. Exclude credentials and machine-local secrets. Export/restore and erase semantics are specified in SECURITY-AND-PRIVACY. Migration scripts are canonical, append-only after release, with backup and tested upgrade paths.
