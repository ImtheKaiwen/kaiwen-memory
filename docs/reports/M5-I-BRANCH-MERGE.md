# M5-I: branches, three-way merge, conflicts, cherry-pick and bisect (WP-04)

> **Status:** technically accepted by the maintainer for internal experimental development, merged (PR #65, `284eda5`) · **Date:** 2026-12-13 · Design: [ADR-0054](../adr/0054-branches-and-three-way-merge.md) (option B) · Internal and experimental: no CLI, REST, MCP or SDK surface offers branches. This is not a production acceptance of M5-I.

## What works

| Operation (`MemoryService`) | What it does |
| --- | --- |
| `create_branch`, `create_branch_from` | private branch at the head of main, or at a commit the caller may see; the base is immutable |
| `branch_create_memory`, `branch_update_memory`, `branch_archive_memory`, `branch_add_relation`, `branch_remove_relation` | one immutable branch commit each, under main's write rules: limits, trust, protected records, capture screening, expected revision (the branch's own numbering), relation checks, idempotency |
| `branch_memory`, `branch_memories`, `branch_relations`, `branch_history`, `branch_log`, `branch_diff`, `branch_search` | the effective state at the branch head, at `base` or at an earlier branch commit |
| `merge_preview`, `prepare_merge`, `merge_conflicts`, `decide_conflict`, `apply_merge`, `merge_provenance` | three-way merge into main; with a branch commit as `pick`, a cherry-pick |
| `bisect` | bounded read-only search on main or on a branch |
| `grant_branch`, `revoke_branch`, `branch_grants`, `abandon_branch`, `list_branches`, `get_branch` | access and lifecycle (migration 17), now authorized in the writer |

## Storage and snapshots

Migration 18 (additive; schema 17 → 18; no in-place downgrade): `branch_commits`, `branch_commit_memories`, `branch_memories`, `branch_revisions`, `branch_relations`, `branch_relation_removals`, `branch_marks`, `branch_operations`, `merge_parents`, `merge_conflicts`, `merge_conflict_memories`; two columns on `branches`. No existing table is rebuilt and no existing query changes. History tables refuse updates and deletes; the only exception is text replaced by the redaction marker. A binary that knows migrations up to 17 refuses the vault (test).

A branch snapshot is the branch's own revisions and relations up to a branch commit over **main as of the immutable base** (`memory_storage::overlay`). It reuses the WP-03 snapshot with the same hard caps and the same exact BM25 reference; nothing is indexed or embedded per branch. Branch revisions continue the base's numbering.

Validity on a branch is evaluated, not copied: `superseded` and `disputed` follow from the branch's effective relations; `needs_review` is what was open at the base plus what the dependency engine marks for the branch's own changes, over the branch's own graph, in the same transaction. There is no revalidation on a branch: a review mark stays there until the merge.

A record created on a branch has a stable identity that is unique over main and every branch. Triggers refuse a branch identity on main unless the very commit is a merge or pick of that branch, and refuse a main identity on a branch.

## Authorization

Every branch command names its principal and is authorized **inside the writer's transaction**: the principal is enabled, the workspace grant is the one the service decided with, the branch is visible to it (creator, granted, or human workspace administrator) and open. Reads take authorization, sharing policy and data from one read transaction. Tested by holding the writer, queueing a withdrawal (workspace grant, write permission, branch grant, principal) and then the branch action, whose service-side checks still passed: create, write, update, relation, prepare, decide and abandon were all refused and left nothing.

- An agent never has administrative authority over a branch, whatever workspace permissions it holds (changed: migration-17 code accepted any workspace `admin` grant).
- Unknown and hidden branches give the same `NotFound` on every operation (compared pairwise). Names are unique per creator, so a name reveals nothing.
- Branch numbers (`base_seq`, `head_seq`, main head, policy revision) are withheld from restricted callers.
- **Idempotent replay** follows ADR-0052 A.6. The result of an earlier request is disclosed as that branch commit would be disclosed now, or answered `NotFound`; it is never written again. The operation stays recorded: the same key answers again if the caller may read the result again, and another payload is refused. (Corrected at closure: a replay returned the commit message, the record identity and, for a removed relation, its kind after the caller's access had narrowed.) After a redaction the stored digest is gone, so a replay is answered `IDEMPOTENCY_MISMATCH`.

## Isolation of main

`every_main_read_is_the_same_with_and_without_busy_branches` compares, for an owner and for a restricted agent, before and after three branches with 24 new records that match the queries, updates, archives, a prepared merge and an abandonment: list, get, history, graph, lexical search with scores, historical search, dense and fused search with scores, lexical and hybrid context compilation, log, commit diffs, relations and storage status. All equal. The vector table, the index jobs and the full-text index hold no branch row. Two branches do not see each other.

Export: the only export of content is the vault backup, which contains branches like everything else; a protected restore applies later redactions to them (test).

## Three-way merge

Base: main at the branch's base. Ours: main now. Theirs: the branch head. Per record and field (`project_id`, `kind`, `title`, `content`, `importance`, `pinned`, `evidence`, validity window):

- changed on one side: that side; the same change: once; different fields: combined; the same field differently: **conflict**;
- archived on one side and changed on the other, or a branch change of the text or validity window of a record that is protected on main and changed there too: a conflict of the **whole record**;
- `verification` and source attribution are never merged as values. They follow the side whose text the result has; a combination neither side had is `unverified`. A merge confirms nothing, and new evidence references enter as `asserted`;
- relations merge as a set by `(kind, source, target)` against the parent snapshot (one the branch took away and put back is unchanged). A relation main cannot hold (cycle, archived or missing end, support that is not current, supersession the other way round) is a conflict whose only decision is to leave it out. A relation main rebound while the branch removed it is a conflict;
- a dependency made against a text main does not end up with is applied and its dependent is marked `needs_review`.

The plan is deterministic and is computed by the same code for the preview and, again, inside the applying transaction. The token a maintainer passes is a digest of the whole plan: both heads, base, policy revision, redactions, every change and every decision. If anything moved: `STALE_PREVIEW`, nothing written. One refusal is not previewed: a change that would flag more dependents than main's engine allows (`DEPENDENCY_LIMIT_EXCEEDED`), as for any write to main. The merge is **one** commit of main through main's own commit engine (revisions, indexes, dependency propagation, label ledger), alone in its SQLite transaction. Interrupted at seven points, it leaves nothing (test). Only a human workspace administrator applies.

**Provenance.** Main keeps its linear storage. `merge_parents` stores both parents permanently: the previous main head, and the branch id, commit number and commit id, with the base. It cannot be updated or deleted, and redaction and abandonment do not touch it. A caller that may not know the branch is told nothing of it.

**Labels.** A record keeps the most restrictive of main's present label and the labels its branch text was written under; a created record gets the narrower of its label then and its creator's default now. All nine combinations are tested, with an external reader.

## Conflicts

`prepare_merge` records the conflicts with stable identities. The inbox stores identities, the basis (the revisions of the three sides) and the decision; the sides themselves are read live, under the reader's current authorization. Decisions: main's side, the branch's side, or a supplied value, which passes the checks of its author's writes (limits, trust, links, capture screening). A decision counts only on the basis it was made on; when a side moves, the conflict reopens, and deciding on the old basis is refused (`STALE_CONFLICT`). An agent's decision is a proposal and changes nothing; a maintainer's counts. A hidden conflict is neither listed nor counted, and does not change `ready`.

## Redaction

The obligation is expressed with the existing ledger contract (stable memory identities); no ledger change was needed. One redaction covers main and every branch, open, merged or abandoned: revisions of the same identity, branch commit messages, evidence text, typed conflict values and request digests. Records that exist only on a branch can be named. A reference the branch took to a session that was purged later is left out of the merge and listed. Tested by scanning every column of the database, then of a restored older backup, for the text. Older branch commits answer with the marker. A redacted record is recognised by identity, not by its text: no branch accepts a new revision of it, and a merge or pick leaves it out (listed as `skipped: redacted`) and marks what rested on it for review. While a redaction is owed, the WP-03 barrier withholds every branch read and content write (tested with a record that exists only on a branch).

Leaving the record out, instead of refusing the whole merge, is a maintainer decision with conditions ([ADR-0054](../adr/0054-branches-and-three-way-merge.md), last section). Each condition has a test in `m5i_closure.rs`, for a merge and for a pick: the skipped set is in the preview and in the token, a preview from before the redaction applies nothing, dependents are flagged transitively, an owed redaction refuses the application, and a reader who may not see the record is told nothing of it.

## Bisect

The caller supplies a pure function over the visible records of a snapshot. No command, no model. `Monotonic` declares that bad stays bad: both ends and the commit before the answer are evaluated; a predicate that breaks its declaration elsewhere cannot be detected. `Unordered` evaluates every visible commit and reports how often the verdict changes. Evaluations are bounded (at most 256), the range too. Hidden commits are not named; if no visible commit accounts for the change, the answer is inconclusive.

## Limits and open points

1. Not exposed, and not to be exposed before a separate decision: the WP-03 gates (hard caps count hidden rows) apply to branch snapshots too.
2. A restricted principal learns the number of its own new branch commit, and thereby how many commits the branch has.
3. Cherry-pick targets main only. Picking onto another branch, rebasing and merging main into a branch are not implemented.
4. Branch reads are exact and unindexed: cost grows with the workspace, up to the hard caps. No performance measurement was made.
5. Branch names are not a redaction target. Branches are never deleted; the 90-day retention of abandoned branches is recorded, not acted on.
6. A removed relation of a redacted record stays visible as identities.
7. No evidence registry, revalidation, tags or context compilation on a branch.
8. The label of a record that exists only on a branch cannot be changed there; withdrawing it means revoking the branch grant, changing the reader's binding, or redacting it.
9. At most 64 open branches per creator (a defensive bound, not a measurement).

## Verification

Tests: `m5i_branches.rs` (4), `m5i_overlay.rs` (12), `m5i_merge.rs` (16, with the complete scenario of the work package), `m5i_review.rs` (11), `m5i_closure.rs` (10: replay authorization and the redacted-merge contract), and the pure merge rules in `memory_core::merge`. Faults are injected at four points of a branch commit and seven of a merge. 22 mutations of the guards (authorization, visibility, labels, redaction, plan token, validity, review fixes) each failed at least one test.

**Independent review** (read-only, one pass, on the first complete version `c513f5e`): two high, six medium and six low findings, all confirmed in the code. Corrected, with regression tests for the high and medium ones: `branch_history` showed messages of commits a restricted reader may not see; a maintainer's decision on a whole record could be reported as resolved and not applied; a redaction could leave a conflict nobody can decide; capture screening did not hold an update of a branch-only record, nor a typed conflict value; a relation main removed came back when the branch had only put it back; evidence of a purged session made every application fail after a clean preview; `pick = head` told a restricted reader the branch head number. Low ones corrected: digest of merge requests, picking the same commit again, the validity window of a protected record, hidden causes in a single record's validity, validation of a plan that changed back. One low finding is documented as limit 8. The review found the overlay, the isolation of main, the authorization in the writer and the bisect conclusions sound. The corrections were not reviewed again.

**Closure review** (read-only, targeted at the replay correction and the redacted-merge contract): the replay correction has no blocking finding. One blocking finding on the contract, reproduced and corrected: the dependency engine used only the first cause a commit gives a record, so a dependent whose support was skipped did not pass its review mark on when the same merge edited it. The same rule hid a second case, found while correcting the first: a record edited in the same merge as its own support was not marked. Both were corrected in `memory_core::deps::plan`, which main uses too; a commit that changes one record is not affected.
