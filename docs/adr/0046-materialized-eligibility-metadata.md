# ADR-0046: Materialized eligibility metadata and bitmap evaluation (M5-E, eligibility slice)

- Status: **Accepted with conditions** (maintainer, 2026-12-07; eligibility slice closed with conditions). Conditions: lexical Q5 NOT MET (469.9 ms warm p95 at 100 000, unchanged); dense Q5 is preliminary evidence from one controlled run (36.4 ms), not a performance certification; the commit-p95 overhead gate (20 %) is unproven; the unexplained 23.7-second segment build in that run and the Windows `eligibility_precedes_the_pinned_limit` timeout are recorded, not investigated; SQLite remains the reference and the fail-closed fallback; no final authorization decision is ever cached. Builds on [ADR-0045](0045-derived-vector-segments.md) (needs its generation pattern), [ADR-0044](0044-exact-dense-retrieval.md) and [ADR-0041](0041-eligibility-scoped-lexical-ranking.md). Changes none of their semantics.
- Date: 2026-12-07
- Related: [M5-E report](../reports/M5-E-VECTOR-SEGMENTS.md), [eligibility report](../reports/M5-E-ELIGIBILITY.md) (written with the measurements), [eval/GATES.md](../../eval/GATES.md) (Q5, frozen)

## Context

After ADR-0045 the exact dense scan is 7 to 16 ms at 100 000 records, but the per-request **eligibility decision costs about 54 ms** (SQLite stepping a covering index over every record of the workspace, then the dependency closure), and the lexical path pays the same decision (`eligible_rows`) before ranking. Q5 (warm p95 below 50 ms at 100 000 records) applies to **both** retrieval paths; dense alone does not satisfy it.

## What eligibility depends on (the whole input)

`eligible_rows` / `eligible_compact` are a pure function of:

1. the **request scope** `Eligibility` (minimum privacy rank, project scope, optional validity, `deliverable_supports`), already computed by the service layer from principal, grants, destination and policy **before** the store is called; the store never sees a principal;
2. the rows of `current_state` of the workspace: `status`, `privacy`, `project_id`, `validity`, `fts_tokens` (null or its count), `rid`, `rev`, `commit_seq`, `memory_id`;
3. the live `relations` of the workspace of kind `depends_on` or `derived_from` (`removed_commit_seq IS NULL`), used by the dependency rule.

Nothing else (no clock, no other table). Therefore a materialization of (2) and (3) at a known canonical state, plus the request scope, determines the decision exactly.

## Decision

1. **SQLite stays the reference.** The existing `eligible_rows` / `eligible_compact` path is unchanged and is the answer whenever the materialization is absent, stale, over budget or in doubt. It is the oracle of every test.
2. **A canonical generation per workspace, advanced in the transaction that changes any input.** Migration 12 adds `eligibility_generations(workspace_id, generation)` and triggers on `current_state` (INSERT, DELETE, UPDATE OF the eligibility columns) and `relations` (INSERT, DELETE, UPDATE OF `kind`, `src_memory_id`, `dst_memory_id`, `removed_commit_seq`) that increment it. The generation moves exactly when a decision could change; no code path (service, worker, redaction, restore, reconcile, hand edit) can change the inputs without moving it.
3. **Compact materialized metadata, not decisions.** A per-workspace, immutable, in-memory snapshot holds, indexed by record handle, a packed record (status, privacy rank, project handle, validity, has-tokens, token count, revision, commit sequence, identifier hash) and the live dependency edges as two `u32` arrays (about 40 bytes per record, 4 MB at 100 000). It is built from **one read snapshot together with the generation read in that same snapshot**, off the request path (background, like segment builds), and published by an atomic swap.
4. **Per-request evaluation is bit operations over the snapshot with the request's own scope**: a bitmap of records passing status, privacy, project and validity; then, if `deliverable_supports`, the transitive closure over the edge arrays (the same fixpoint as `unsupported`) clears dependents of any record that is not current, in scope and permitted. The result feeds the existing `Mask` (dense) and the `rid -> token count` map (lexical) unchanged. **No final authorization decision is cached**: the scope is applied afresh on every request, so principal, grant, sharing-policy, destination and project changes cannot leave a stale decision (they change the scope argument, not a cached value).
5. **Freshness is checked in the request's own snapshot and fails closed.** A request reads the workspace generation inside its read transaction; the snapshot is used only if its generation **equals** that value and it belongs to the same store instance. Anything else (no snapshot, older, a build in flight, memory budget exceeded, an internal inconsistency such as a record handle beyond the table) means the SQLite path, which is always correct. No TTL, no `PRAGMA data_version`, no timestamp is involved in the correctness argument.
6. **Bounded retained memory, deterministic eviction.** `eligibility_cache_bytes` (default 64 MB) bounds the **retained cache** (published snapshots) only; it is not a bound on total process memory (see the next paragraph). A build is refused before any row is read when its estimated construction memory (256 bytes per record, conservative) exceeds the budget, so one construction is bounded by about the budget and the worst case during a build is retained cache plus one construction. Snapshots that were replaced, evicted or purged but are still referenced by a running request are **retired**: counted exactly (`retired_bytes`), bounded only by the number of concurrent requests times the snapshot size, and freed when the last request ends. Per-request temporaries (bit sets, the eligible set, the token map) are additional and are not budgeted. When a new snapshot would exceed it, the workspace with the smallest last-use sequence number (a monotonic counter incremented per request, no clocks) is evicted first; ties by workspace identifier. One build at a time, deduplicated per workspace.
7. **Purge and restore.** A purge obligation (ADR-0045) also drops the workspace's snapshot (metadata of a purged record must not linger); a snapshot is per store instance and is never persisted, so a restore, a copy of the vault directory or a crash starts empty.
8. **Both retrieval paths.** Dense (`Mask`) and lexical (`rid -> token count`) use the same evaluation; both are measured; Q5 is reported per path.

## Alternatives considered

- **Cache final per-scope masks** keyed by (workspace, scope, generation): fastest, but it caches an authorization outcome; correctness would then rest on the completeness of the key and of the invalidation. Not adopted; revisit only if the bitmap evaluation proves insufficient.
- **Key freshness on `PRAGMA data_version` or a TTL:** rejected; neither identifies which inputs changed, and data_version is per connection.
- **Push the predicate into SQLite more cleverly (covering index is already used):** measured at about 54 ms at 100 000; it is row stepping cost, not planning.
- **Maintain the materialization incrementally from write commands:** more code on the write path and a second place where eligibility rules live; the generation-and-rebuild design keeps one rule set (SQL for the reference, one evaluation function for the snapshot, differentially tested).

## Trade-offs and risks

- Two implementations of the same rule (SQL and the snapshot evaluation) must stay equal: mitigated by differential tests over randomized states and scopes and by running the dense and lexical suites on both paths.
- The first request after any eligibility-relevant write uses the SQLite path until the background rebuild finishes (about the cost of one eligibility pass plus the build). A write-heavy workspace therefore never benefits; this is stated in the report.
- Write path: triggers add one upsert per changed `current_state` or relation row (measured, with the existing 20 % foreground commit p95 target).
- Memory: about 50 bytes per record retained (5.0 MB at 100 000); construction needs several times that transiently (identifier index, vector growth), admission-controlled as in decision 6; retired snapshots held by requests are extra. There is **no hard bound on total process memory**: the budget bounds what the cache retains.
- Small workspaces: at or below `eligibility_min_records` (default 1 000) the snapshot is not built; it was measured slower at 1 000 records (dense p50 1.9 -> 3.0 ms, lexical p50 2.7 -> 4.2 ms) and faster at 10 000 (10.2 -> 3.9 and 12.7 -> 7.2 ms). The break-even between 1 000 and 10 000 was not measured; 1 000 is the conservative value supported by the existing development measurements (synthetic data, no held-out quality data involved).

## Verification plan

Differential: for randomized states (statuses, privacy, projects, validity, dependency chains, cycles, archived and redacted records, several workspaces) and every scope shape, the snapshot evaluation equals `eligible_rows` and `eligible_compact` exactly. Safety (each on both paths, with the SQLite path as oracle): revocation of a grant or sharing policy between two requests; archive, redaction, purge, restore and rebuild; revision, validity and dependency changes; a concurrent write between the generation read and the use (the request answers from its own snapshot or from SQLite, never a mix); cross-workspace and cross-project isolation; unauthorized records never influence ranking, candidate selection, completeness or fallback; budget exceeded and eviction determinism; a hand edit of `current_state` moves the generation. Measurements: 1k and 10k first, then one controlled 100k comparison for dense **and** lexical, at a clean commit; write-path A/B with the 20 % p95 target.

## Limitations (not decided here)

No ANN; no change to Q5's definition; the end-to-end query deadline of ADR-0044 is still required before adapter exposure; lexical ranking cost beyond the eligibility decision (FTS5 phrase lookups) is outside this ADR and is reported as measured.
