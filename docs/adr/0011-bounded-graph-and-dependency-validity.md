# ADR-0011: Bounded SQL-backed graph traversal and explicit dependency validity

> **Status:** Accepted for dependency validity and bounded traversal (maintainer, M0-B closure, 2026-12-03) · **Milestone:** M0-B

## Status

Accepted by the maintainer (2026-12-03): dependency validity filtering is **mandatory**; bounded graph traversal and dependency closure remain supported; the Knowledge Graph remains a core product feature.

## Context

docs/DEPENDENCY-ENGINE.md requires version-bound dependencies, transitive invalidation without touching unrelated records, cycle safety, a work budget with a dirty barrier, and bounded expansion in retrieval.

## Requirements

R-07, R-08, R-09 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-B report](../reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md).

## Alternatives considered

- Adjacency lists in SQLite + Rust BFS with limits (proposed).
- Recursive CTEs for traversal (works; measured about 15x slower and plan-fragile without ANALYZE).
- A graph database or in-memory graph (new storage authority).

## Proposed decision

Edges `(workspace, src, dst, kind, weight, bound_rev)` with the forward primary key and a covering reverse index; statistics maintained (`ANALYZE`/`PRAGMA optimize`). Traversal is Rust BFS with a kind allow-list, visited set, depth and node limits (<= 2 for similarity expansion, <= 4-8 for dependency checks), always workspace-qualified. Validity is a rule: a record is valid iff none of its transitive `depends_on` supports is non-current or newer than the bound revision. Apply it to every current-mode retrieval, and persist `needs_review` at write time with a budget that reports `dirty`. Revalidation is explicit.

## Advantages and disadvantages

+ In the labelled cases the rule removed all stale results (0.14 to 0.0) without graph or vectors; closure raised dependency coverage 0.667 to 1.0; cycles terminate; independent and unrelated records untouched (tested).
- Graph expansion for recall gave no measurable gain and lowered precision@5 on this corpus; metadata-only edits are not yet distinguished from semantic edits; OR evidence groups, branches and large fan-out are untested.

## Security implications

Traversal never crosses workspaces (tested); bounded limits mitigate denial of service.

## Performance implications

BFS depth 2 / 50 nodes about 0.1 ms p50; recursive CTE about 1.6 ms without statistics; invalidation BFS about 50-60 µs p50 on random sparse graphs (contended, tiny dependency chains).

## Verification criteria

tests/retrieval.rs (cycles, depth/node limits, CTE equals BFS, invalidation, revalidation, budget exhaustion); tests/planner_statistics.rs (statistics hazard pinned).

## Maintainer decisions (M0-B closure, 2026-12-03)

* **Dependency validity filtering is mandatory** for current-mode retrieval.
* **Bounded graph traversal and dependency closure remain supported.** Closure is applied **where the task and the memory relationships require it** (for example to attach the supports of a selected claim), not by default for every query.
* The **Knowledge Graph remains a core product feature**, even though this experiment did not demonstrate a retrieval-quality benefit (recall unchanged, precision lower in the small corpus). Its value for dependency tracking, invalidation, history and explanation is separate from ranking.
* **Graph expansion must not run unconditionally**; it needs an explicit trigger (task type, relation type, request flag) and the documented bounds.

## Reversal conditions

Reconsider if real dependency graphs have large fan-out needing a different algorithm, or if measured recall benefits justify graph expansion.
