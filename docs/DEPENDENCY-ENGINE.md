# Dependency engine and evidence integrity

> **Status:** M2 implemented on `feat/m2-version-dependency` (READY_FOR_REVIEW) · **Date:** 2026-12-03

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

## Implementation status (M2, 2026-12-03)

The engine is implemented in `memory-core::deps` (pure, deterministic, no model) over the SQLite reverse-adjacency index and runs **inside the write transaction**. ADR: [ADR-0021](adr/0021-version-evidence-relation-and-validity-model.md).

### Validity model (three independent axes)

| Axis | Values | Who sets it |
|---|---|---|
| Lifecycle `status` | `active`, `archived` | authors |
| Trust `verification` + evidence states | `unverified`, `user_confirmed`; evidence `asserted`, `integrity_checked`, `verified`, `user_approved`, `rejected`; derived `tool_verified` | authors / authorised verifiers |
| **Validity** | `current`, `needs_review`, `disputed`, `superseded` | **derived** by the engine from active marks; strongest wins |

A *historical* revision is not "invalid": it stays a true statement about that revision. Example: a test passed at commit X is evidence bound to revision X. When revision Y is committed the record is still there and still `verified` for X, but revision Y has no evidence and is not `tool_verified`; anything that depends on the memory at revision X is flagged `needs_review`.

### Relations and when they propagate

| Kind (`src KIND dst`) | Effect |
|---|---|
| `depends_on`, `derived_from` | necessary dependency: src needs dst. Revision-bound (default) or `--track identity`. The only kinds that invalidate dependents. |
| `supports` | informational evidence link; never invalidates |
| `related_to` | informational; never invalidates |
| `contradicts` | marks BOTH memories `disputed`; removing the relation clears it |
| `supersedes` | marks dst `superseded` (src replaces it); dependents of dst need review; removing clears it |

Cycles among dependency edges are rejected at creation (`RELATION_CYCLE`); the traversal is nevertheless cycle-safe (visited set) and bounded.

### Rules

1. *Revision-bound edge* (`bound_rev = N`): invalidated when the support gets a **semantic** change producing a revision > N (kind, title, content, validity window, status), is archived, superseded, disputed, or itself needs review.
2. *Identity-level edge*: ignores ordinary edits; invalidated only by archive, supersession, dispute or the support needing review.
3. Metadata-only edits (importance, pinned, verification, message) never propagate.
4. Propagation is transitive and breadth-first with a visited set, `max_nodes` 500 and `max_depth` 16. Each affected memory gets one `needs_review` mark recording reason, trigger, depth and the path from the origin; marks of memories that are already flagged are not duplicated; archived dependents are history and not flagged; user decisions are **flagged, never rewritten**.
5. AND semantics: a dependent needs all supports. Independent support is preserved: unrelated supports and evidence are untouched, and the preview lists the other valid supports of each affected dependent.
6. Evidence: rejecting the **last** relied-upon (`verified`/`user_approved`) evidence of the current revision flags the memory (`evidence_rejected`) and its dependents; rejecting a bare assertion, or one of several verified items, changes nothing.
7. **Failure handling**: if a change would exceed the bounds, the write is **refused** (`DEPENDENCY_LIMIT_EXCEEDED`, 422) and nothing changes; the preview reports `truncated` and a warning. Any error inside the transaction rolls the whole commit back (fault-injection tested at every step).
8. **Revalidation** (`revalidate`) creates a new revision, clears the memory's review marks and rebinds its revision-bound dependencies (a new relation revision); refused with `SUPPORT_NOT_VALID` while a support is not valid; confirmation survives only a verifier's re-affirmation. Review marks of the memory's own dependents remain until they are reviewed (conservative). An ordinary update does not clear marks. A generic revert never re-verifies.

### Impact Analyzer

`kaiwen-memory impact <id> --proposal update|archive|revert|revalidate|revert_commit ...` (API `POST .../memories/{id}/impact`) is read-only on one snapshot and returns: current and proposed revision, structured diff, direct and transitive dependents (reason, path, protected flag), proposed validity changes, evidence of the revision, independent support kept, edges examined but not affected, conflicts (stale revision, protected record for agents, missing permission), traversal limits and a `state_token`. Pass `--impact-token` when writing: the engine is re-run inside the commit transaction and a changed closure fails with `STALE_PREVIEW`.

### Not implemented

OR-groups / alternative evidence sets (**not implemented**: a dependent with several supports is flagged when any one becomes invalid; oversized changes stay fail-closed and are refused), propagation and preview performance (per-mark cost, per-node preview lookups: M7 optimisation items), dirty-epoch barrier with asynchronous recomputation, automatic semantic dependency discovery, graph-expansion retrieval, cross-memory evidence lineage.

## Branches (WP-04, internal)

On a branch the engine runs over the branch's effective state (its overlay over main at the base): superseded and disputed follow from the effective relations, review marks from the base plus the branch's own changes. A merge applies the branch's changes through main's engine; a dependency written against a support text main does not end up with marks its dependent `needs_review` (`support_changed`), as does a support left out because it was redacted (`support_not_merged`). See the [report](reports/M5-I-BRANCH-MERGE.md).

## Review status on reads

Get, search and compiled context report dependents that are `needs_review`, within what the caller may see ([ADR-0038](adr/0038-dependency-review-status-in-retrieval.md)).
