# M5-H slice 1: bounded as-of relation graph (service level)

> **Status:** implemented 2026-12-10, independent review pending; internal service API only (no CLI, REST, MCP or UI exposure). Requirements: R-21 (temporal queries, historical retrieval), R-22 (graph evaluation, later). Not production-ready.

## What exists

`MemoryService::graph_as_of(principal, workspace, seed, as_of, GraphQuery) -> GraphView`; `memory_core::graph` (pure traversal, tested without a database); store methods `memory_rev_as_of` and `relations_as_of`.

- **As-of semantics.** `as_of` is `head`, a commit sequence, a commit id or a tag (existing `resolve_commit`). A relation exists at commit N iff `created_commit_seq <= N` and `removed_commit_seq` is null or `> N`. A memory exists at N iff it has a revision with `commit_seq <= N`; the node carries that revision number.
- **Structure only.** Nodes: `id, depth, rev`. Edges: `relation_id, kind, src, dst, bound_rev`. No title, content, evidence, note or timestamp is returned, so a historical query cannot restore content that was redacted or revised away (test: redacted content absent, and the result is identical before and after redaction because redaction keeps identities and relations).
- **Current authorization applies.** The service uses the caller's present visibility. A node the caller cannot see is neither returned nor expanded and its edges are dropped **before** any budget is counted; the pure test compares the view with and without hidden neighbours (including a path that exists only through a hidden record) for four budget settings and requires identical results. An invisible, unknown or not-yet-existing seed is one and the same `NotFound`.
- **Bounded.** Hard caps: depth 8, nodes 200, edges 1000 (defaults 2/50/200); cycles are cut by a visited set; a cut is reported in `truncated` (`max_depth`, `max_nodes`, `max_edges`). Order is deterministic (BFS, edges ordered by `(kind, relation id)`, independent of the order the store returns them).

## Tests

`crates/memory-core/tests/graph.rs` (7, synthetic graph): cycle, direction and kind filters, as-of creation and removal, budgets and validation, hidden-record interference, determinism, only structure serialized. `crates/memory-storage/tests/graph_as_of.rs` (3, real vault): history through adds and removals, not-yet-existing seed, redaction. Mutation checks: dropping the visibility test fails the interference test; ignoring `removed_commit_seq` fails the history test.

## Independent review (read-only, Opus, 2026-12-10) and what it changed

- **Critical, fixed.** The first version limited each node's rows (`LIMIT max_edges+1`) before the kind, direction and visibility filters, so hidden or unwanted relations that sorted first could push a visible edge out of the result silently (and, for a restricted caller, reveal by its presence that hidden neighbours exist). Now the kind and direction filters and the keyset position are conditions of the query, the scan reads pages of 128 until the node's rows are exhausted, and visibility is applied row by row. A node with more than 20,000 matching **eligible** relations is **refused** (an error), not cut. Re-review found that counting raw rows made the error depend on hidden records (an oracle for a restricted caller); only visible, existing rows are counted now, and a hidden row can never fail a call. Hidden rows still cost scan time. Tests: 400 hidden rows sorting before one visible edge give exactly the view of a vault without them; filters apply before the row limit; the same in a real vault with 140 rows.
- **Important, fixed.** The edge budget is checked before a node is admitted (no orphan nodes). `truncated` is documented as the first cut met.
- **Not changed, disclosed:** each store call takes its own reader, so the traversal is not one read snapshot like `impact`; structural columns at commits <= N are immutable (only a later removal is added), so the as-of result is stable, but it is a departure from the pattern; `relations_as_of` has no covering index for removed rows (a migration), so a large graph costs a scan per node; archived memories are returned as existing nodes (as `list_relations` does); comparing different `as_of` values reveals the commit at which a relation between two visible records appeared (as `list_relations` already does); `resolve_commit` accepts any commit of the workspace.
- Two tests are only regression guards (a redaction does not change the structure; no content field exists) and say so; a test with a real restricted principal against a vault is still missing.

## Re-review (read-only, Opus) and what remains

Fixed: the cap counts eligible rows only; the scan stops once the edge budget is full and a cut is reported; already-known nodes are not re-queried and an edge is checked against the seen set before its endpoint's revision is read; repeated `kinds` are refused; a real-vault test (140 relations, two pages) exercises the SQL keyset.

**Index (addressed in migration 15, see the section at the end; kept here as the review's finding).** Every relation index is partial (`removed_commit_seq IS NULL`), so the as-of query is a workspace scan with a temporary sort per page (confirmed with `EXPLAIN QUERY PLAN`); a deep traversal on a large vault is expensive, and hidden rows add to the cost. A migration adding non-partial `(workspace_id, src_memory_id, kind, id)` and `(workspace_id, dst_memory_id, kind, id)` indexes, a two-index merge for `Both`, and a plan test are required first. Also open: per-edge revision look-ups (N+1) remain for first-seen neighbours; the `kinds` list is formatted into the SQL (values come only from the static enum strings, no injection, but each distinct combination is a separate cached statement).

## Not done

1. **No exposure.** Nothing in the CLI, daemon routes, MCP or SDKs; no authorization surface beyond the service's.
2. **Real restricted principal untested.** The visibility rule is exercised through the predicate in the pure test; a test with an agent principal whose labels limit its destination against a real vault is still to be added.
3. **Index.** `relations_as_of` filters on `(src or dst)` and the commit columns; the existing partial indexes cover active relations only, so a large graph needs a covering index (a migration) before this is used on big vaults.
4. **Identity-level versus revision-bound dependencies** are returned as stored (`bound_rev`); historical dependency *state* (validity at commit N) is not computed. Validity as of N, dependency closure, graph expansion in retrieval, graph eligibility inside ranking, branch awareness and the ablation experiment are later slices.
5. Memory-level time (`valid_from`/`valid_to` of a record) is not interpreted here; the query is by commit, which is what history guarantees.

## Index migration (migration 15, 2026-12-10)

`0015_relation_asof_indexes.sql` adds two non-partial indexes, `(workspace_id, src_memory_id, kind, id)` and `(workspace_id, dst_memory_id, kind, id)`. The as-of query was rewritten to one index-ordered scan per direction; `both` merges the two with `UNION ALL ... ORDER BY kind, id LIMIT`. A relation cannot join a memory to itself (CHECK), so no row repeats.

Verified: `EXPLAIN QUERY PLAN` for out, in and both, with and without a kinds list, uses `idx_relations_asof_*`, does not scan `relations` and needs no temporary sort (`the_as_of_query_uses_the_relation_indexes_and_needs_no_sort`); a schema-14 vault gains exactly the two indexes and keeps its relations and passes the foreign-key check (`a_schema_14_vault_gains_the_as_of_relation_indexes_and_keeps_its_data`); the checksum of the migration is pinned. The earlier traversal tests still pass unchanged (same rows, same order).

Still open: per-edge `MAX(rev)` look-ups for first-seen neighbours; the kinds list is formatted into the SQL (static enum strings only); a migration is a schema change and needs maintainer review before any release; the migration adds one index entry per relation and direction, not measured on a large vault.

## Slice 2: validity as of a commit (migration 16, 2026-12-10)

Every node of the view now carries `validity`: the effective validity of that memory as of the query commit (`superseded` beats `disputed` beats `needs_review` beats `current`), derived from the append-only `validity_marks` (a mark counts if it was created at or before the commit and not cleared at or before it). Only the kind is exposed: never the reason, trigger, relation or path. A mark counts for a reader only if its trigger memory AND every memory on its path are visible to that reader (the same rule as `Visibility::record` for current marks), so a hidden record that contradicts, supersedes or is depended on cannot change what a visible node shows. (The first version of this slice counted every mark; the independent review of 2026-12-10 found that a hidden `contradicts` relation could show up as `disputed` on a visible node, and this was corrected with a regression test.) Migration 16 adds the non-partial index `(workspace_id, memory_id, created_commit_seq)` because the existing mark indexes are partial.

Tests: a real vault where a semantic change of a support flags a revision-bound dependent and a revalidation clears it (current before, `needs_review` at the flagging commit, current after; no reason text in the serialized view); the query plan uses `idx_marks_asof` without a scan; a schema-15 vault gains the index and keeps its marks; the core fake and the structure-only key test (now `depth`, `id`, `rev`, `validity`).

Not done: archived or superseded-by-relation history of the memory itself (`status` as of a commit), dependency closure as of a commit, graph expansion into retrieval, the ablation experiment, branch awareness. Migration 16 needs the same maintainer review as migration 15 before any release.

## Restricted callers on a real vault, and commit probing (2026-12-11)

- A restricted caller (not the owner) may name only commits it may see (`commit_visible`, the same rule as `show_commit`); any other numeric, id or tag reference is the same `NotFound` as an unknown one. Before this, `graph_as_of` accepted any commit, so a restricted agent could walk commit numbers and see where hidden records changed the graph. `head` is the present state and stays allowed. Residual: `as_of_seq` of a `head` answer is the real head sequence number (a count of commits, not their content).
- `a_restricted_agent_sees_neither_hidden_nodes_nor_hidden_triggers_nor_hidden_commits` runs against a real SQLite vault with an agent bound to a trusted provider: a `local_only` memory, a hidden edge, a hidden record that `contradicts` a visible one. The owner sees `disputed` at the commit where the hidden dispute is active; the agent, at a commit it may see in the same window, sees `current`; no hidden id or relation id appears in the serialized view; hidden commits and an unknown commit are one and the same `NotFound`; a hidden seed is `NotFound`. Mutation checks: removing the commit-visibility check, and removing the trigger/path filter, each fail the test.
- This is caller-visible historical validity. It is NOT the canonical dependency validity, and nothing here may be used to decide whether a record is usable for retrieval: a record unusable because of a hidden support must stay unusable whatever a filtered view says.
- **Dependency closure as of a commit** is the same bounded query with `direction = out` and `kinds = [depends_on]` (and a depth up to 8); there is no separate machinery. `a_dependency_closure_as_of_a_commit_ignores_later_dependencies_and_is_never_silently_cut` checks that later added or removed dependencies do not appear at the earlier commit and that a closure that exceeds `max_nodes` carries `truncated`. The closure is structure only; usability of a record is decided by the canonical dependency validity, never by this view.

## Archive and revert history (2026-12-11)

Every node of the as-of view now carries `archived`: whether the revision of that memory current at the query commit had status `archived`. An archive and a revert are ordinary revisions, so the answer is exact per commit (`archive_and_revert_history_is_answered_per_commit`: active at the first commit, archived at the archive commit, active again after a revert, and unchanged for earlier commits when later ones are made). It is read only for nodes the caller may see, adds one indexed point query per admitted node, and exposes a status flag only (no content). Superseded-by-relation history of the memory is already covered by `validity`. Still not done: expansion into retrieval, the ablation experiment, branch awareness.
