# Dependency engine and evidence integrity

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Model

A dependency is a typed assertion that a claim relies on a specific supporting revision or condition. General `related_to`, `belongs_to` and similarity edges do not imply validity. Use `depends_on` and `derived_from` with explicit revision binding; `supports` is evidence unless declared necessary. `supersedes` marks replacement and `contradicts` records disagreement, not automatic truth selection. Relation types and weights are versioned. All edge creation is scoped and authorized.

v0.1 supports explicit necessary dependencies only. Alternative evidence sets (OR groups) and complex truth maintenance are later work. Missing or unknown dependency information remains unknown; this engine cannot discover all semantic dependencies without extraction or human input. No automatic inference that a changed fact makes every related claim false.

```mermaid
flowchart TD
  A[Codec decision r4] --> B[Token format r7]
  A --> C[Training config r2]
  B --> D[Benchmark r8]
  C --> E[Dataset encoding r3]
  X[Independent hardware fact]
```

Arrows indicate propagation direction (support to dependents), independent of stored edge orientation.

## Invalidation algorithm

1. Identify changed/deleted/superseded supporting revisions and changed validity or evidence state. Metadata-only edits that cannot affect semantics should not trigger unnecessary propagation (explicit field classification).
2. Traverse reverse indexed dependency edges in the relevant branch/scope using a visited set. Check whether each dependent actually requires the changed revision. Preserve evidence independent of that dependency; do not mark independent facts invalid.
3. Mark affected claims `needs_review` with reason, changed revision and triggering commit; propagate transitive effects. Preserve old content and historical validity; do not silently rewrite evidence. Cycles: detect/visit once and mark affected component conservatively, or reject cyclic necessary dependencies under the initial policy.
4. Persist invalidation with the commit. For fan-out exceeding configured work budget, atomically mark a dirty epoch/scope before acknowledgement and enqueue recomputation. Current recall must exclude or clearly label unresolved records; never serve them as verified. Clear dirty state only when recomputation matches current head and policy.
5. Revalidation creates a new revision with updated support and evidence. A generic revert does not automatically verify previously invalidated records.

Impact preview is read-only against a snapshot; report count, affected authorized IDs, reason paths and whether traversal is truncated. Apply rechecks head/version before mutation. No cross-scope IDs in preview. A dirty barrier is conservative and may temporarily reduce recall; measure latency and availability trade-offs.

## Evidence registry

Evidence types: explicit user decision, transcript observation, file/hash, Git repository+commit, test artifact bound to exact commit/config, external source URL+date, derived claim. Record verifier identity, observed time and verification method. A hash proves content equality, not factual truth. Tool attestation must be produced through a trusted verification path; an agent saying tests passed is an assertion, not an attestation. Owner can confirm a preference or decision; factual claims may remain disputed. Keep lineage and prevent repeated derived claims from becoming independent corroboration.

## Acceptance tests

A changed necessary support invalidates transitive dependents, not unrelated graph neighbors. Metadata edit no false invalidation. Cycles terminate. Dirty barrier blocks stale recall under fan-out and concurrent writes. Branch isolation, permission revocation, deletion and independent evidence preserved. Revalidation requires evidence and creates revision. Tests include stale index, bounded traversal and replay after crash.

## Maintainer decisions (M0-B closure, 2026-12-03)

Dependency validity filtering is mandatory for current-mode retrieval. Bounded traversal and dependency closure remain supported and are applied where the task and relationships require them; the Knowledge Graph remains a core product feature. Graph expansion must not run unconditionally. See [RETRIEVAL](RETRIEVAL.md) and ADR-0011.
