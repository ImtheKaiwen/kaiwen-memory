# ADR-0011: Bounded SQL-backed graph traversal and explicit dependency validity

> **Status:** Proposed · **Date:** 2026-12-02 · **Milestone:** M0-B · Maintainer review pending. Evidence comes from a small contended spike and does not make this Accepted.

## Status

Proposed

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

## Reversal conditions

Reconsider if real dependency graphs have large fan-out needing a different algorithm, or if measured recall benefits justify graph expansion.
