# M4: K5 remediation (offline)

Date: 2026-12-05. Base commit aee82bc. No model turn, no Codex launch, no download. **K5 stays FAIL and K6 UNVERIFIED until a live retest; K4 PENDING; M4 NO_GO.**

## Change

Design: [ADR-0034](../adr/0034-dependency-review-status-in-retrieval.md). `dependency_review` on get and search, `REVIEW` lines in compiled context (`dacc-3`), MCP instructions and tool descriptions, standing note and skill. `contracts/openapi.json` regenerated. The tracked `scripts/__pycache__` file is removed and Python caches are ignored.

## Evidence (synthetic data)

| Required case | Test |
|---|---|
| live K5 reproduction; recall, get, context; delta; receipt and replay | `the_live_k5_case_is_announced_by_recall_get_and_context` |
| nothing to review is an explicit complete answer | same test |
| withheld dependent, path through it, policy change after compilation | `a_withheld_dependent_changes_nothing_a_bound_agent_can_observe` |
| project and workspace isolation | `dependents_stay_inside_the_project_and_the_workspace` |
| multiple and transitive | `multiple_and_transitive_dependents_are_listed_with_their_depth` |
| list bound, completeness, context budget | `a_long_list_is_cut_and_says_so` |
| redacted dependent | `a_redacted_dependent_is_named_but_none_of_its_text_survives` |
| revisions during reads | `a_status_read_during_revisions_matches_the_revision_it_comes_with` (a stress check, not a proof) |
| K6: all MCP write tools refused, nothing stored | `write_tools_are_refused_without_write_permission_and_store_nothing` |

A redacted dependent remains an (emptied) record in `needs_review`, so its id is still listed.

Two compiler tests were tightened: a stale record is still never delivered as an entry, but its id now appears in a `REVIEW` line.

Added before the live retest: `the_depth_bound_is_exact_and_a_withheld_level_does_not_reveal_itself` and `the_node_bound_is_exact_and_withheld_records_do_not_use_it_up` (8 and 100 are complete, one more is not; withheld records are not charged). `cargo audit` and the seven terminal-driver tests passed.

Not tested: the retry that yields an unknown warning, performance.

## Repository hygiene: a path in public history

Commit b2eb259 had added `scripts/__pycache__/pty_drive.cpython-313.pyc`, which embeds the local checkout path (no user name or address). Its strings were scanned (ASCII and UTF-16): the only local path is that checkout path; no credential or personal identifier was found. It is removed from the tree but stays in public history; history was not rewritten. The earlier pre-push scan missed it because its path pattern did not match backslashes.
