# ADR-0054: Branches, snapshots and three-way merge

> **Status:** **Proposed**; its architectural directions are authorized by the maintainer for implementation in WP-04 (2026-12-13). Implementing them is not a production acceptance of M5-I. (2026-12-11; revised 2026-12-11 and 2026-12-13.) Scope: M5-I (R-21), after M5-H. Related: [VERSION-CONTROL](../VERSION-CONTROL.md), [DEPENDENCY-ENGINE](../DEPENDENCY-ENGINE.md), [ADR-0027](0027-central-disclosure-gate-and-operational-quotas.md) (disclosure gate), the maintainer decisions of 2026-12-10 (historical retrieval is always subject to current redaction and authorization; merge never widens access).

## Problem

Commits form one linear history per workspace (`commits.seq`, `parent_seq = seq - 1`, enforced by a CHECK). R-21 asks for branch isolation, three-way merge, a conflict inbox, cherry-pick and bisect. Every one of them touches what a reader may see, so the hard part is not the merge algorithm but keeping three guarantees: nothing on a branch leaks to a reader of another branch, a merge never gives anyone access they did not have, and redaction and authorization are decided at the time of reading, on every branch.

## Options

| | A. Branch id on every row, shared tables | B. Branch as an overlay of changed records over a base snapshot | C. A branch is a copy (a second workspace) |
| --- | --- | --- | --- |
| History | `commits` gets `branch_id` and a DAG parent; the linear CHECK is replaced | a branch is `(base_seq, own commits)`; reads resolve overlay first, then base as of `base_seq` | each copy is linear; merge compares two workspaces |
| Isolation | every query needs a branch predicate: one missed predicate leaks | reads go through one resolver; the overlay is physically separate | physical, strongest |
| Cost | all indexes and the as-of queries (migrations 15, 16) change | new tables, existing tables and indexes untouched; as-of queries gain a resolver | copying cost, doubled storage, ids duplicated, redaction must be applied to every copy |
| Redaction and purge | one place | must reach overlay rows too (purge inventory extended) | must reach every copy: easy to miss one |
| Merge base | needs a DAG walk | the base is explicit (`base_seq`) and moves forward only through a merge | needs a recorded fork point |

**Recommendation:** B. The base history stays linear and unchanged (the main branch is the existing workspace history); a branch is a small, separate set of records with an explicit base. This keeps the existing as-of machinery and indexes, makes isolation structural (a branch row is unreachable except through the resolver) and gives three-way merge its base for free. A and C are rejected: A turns isolation into a convention every query must honour; C duplicates content, so redaction and purge must find every copy.

## Decision (proposed)

1. **Identity.** `branch_id` (opaque, random), `name` (unique per workspace), `base_seq` (the main commit it forked from), `created_by`, `created_at`, `state` (`open`, `merged`, `abandoned`). Main has no row; it is the workspace history. A branch carries its own monotonic commit counter; a reference is `(branch_id, seq)`. All existing identifiers stay valid and mean main.
2. **Snapshots.** A snapshot is `(branch_id | main, seq)`. Reading a branch at `seq` is: the branch overlay up to `seq`, then main as of `base_seq` for everything the overlay does not mention. A reader on main never touches branch rows.
3. **Who may use a branch.** The owner and an authorized writer principal may create a branch. A new branch is **private**: visible only to its creator and to principals the owner explicitly grants it to; branch-level grants are controlled by the owner and never replace workspace-level authorization (a grant on a branch does not let a principal read or write anything the workspace denies it). An agent works only on a branch it created or was explicitly granted. Branch names, existence, counts and conflicts are not disclosed to anyone without the grant: the same `NotFound` as an unknown branch.
4. **Labels never widen.** A record written on a branch carries a sharing label at least as restrictive as the label of the record it changes (or the principal's default if new). A merge copies labels unchanged and takes the more restrictive of two on conflict. Merging never lowers a label and never grants anything; a merge result that would make a record visible to a destination that could not see either side is refused. **Merging into main is limited, in the first implementation, to the owner or a human maintainer.** An agent may create a merge preview, propose conflict resolutions and work on a branch it holds; it cannot apply a merge to main on its own decision.
5. **Authorization is current.** Every branch read, diff, merge preview and conflict listing goes through the disclosure gate with the caller's current grants, at read time. A grant revoked after a branch was created applies at once. A commit or conflict that mentions a hidden record is hidden whole, as `commit_visible` does for main.
6. **Redaction is global.** A redaction of a record applies to every branch overlay and to main; the purge inventory is extended with the branch tables (abandoned branches included), and a redaction is not complete until the overlay rows are purged. A merge never reintroduces redacted content, and the check is **not** a content-fingerprint match alone: it uses the stable memory identity, revision lineage, overlay records, dependency state and the purge obligations together (a redacted record's identity and lineage are refused even if its text was edited). The redacted record is left out of the merge and the rest may be merged, under the contract in the maintainer decision of 2026-12-13 below; while a redaction is still owed, no merge of the workspace is previewed or applied.
7. **Three-way merge.** Inputs: `base` (main at `base_seq`), `ours` (main now), `theirs` (the branch). Per record and per field: unchanged on one side takes the other; identical changes take either; different changes are a conflict. Relations merge as sets keyed by `(kind, src, dst)`: added on one side stays, removed on one side and untouched on the other is removed, added on one and removed on the other is a conflict. A merge is **atomic**: all or nothing in one main commit. **Provenance has two parents:** the main commit keeps its linear storage position (`parent_seq = seq - 1`, unchanged) and a separate, permanent merge-parent record names the main parent AND the incoming branch commit (`branch_id`, `branch_seq`); this record is never rewritten, and survives abandonment and purge of overlay content (it holds identities only). The transaction re-validates BOTH the main head and the branch head it was prepared against and the caller's current authorization; a **stale preview cannot be applied** and must be recomputed. The branch's `base_seq` and its commit identities are immutable: advancing main never changes the meaning of an existing branch snapshot, and a branch is rebased only by an explicit, new, recorded operation. Validity marks and dependency propagation are recomputed by the existing engine after the merge, never copied.
8. **Conflict inbox.** A merge with conflicts commits nothing. It creates a conflict set (visible only to the principals who may see every record involved) with both sides' content as the disclosure gate allows. Resolution is an explicit act that names the winning side or supplies new content and is itself an ordinary write subject to the write policy. Agents may list and propose; applying a resolution to a record the agent could not write is refused.
9. **Cherry-pick.** Applying one branch commit onto another line is a merge of that commit's changes with the commit's parent as base, under the same rules. **Bisect** is a read-only search over an ordered range of main commits and branch commits with a caller-supplied predicate, visible commits only; a hidden commit is skipped as if absent and the answer says "within the visible range".
10. **Compatibility.** No change to main's tables, ids, ledger, backup format or any existing API until a branch exists. A vault with no branch rows behaves exactly as today. Migrations add tables only. An older binary opening a vault with branch rows refuses it (schema version), never ignores it.

## Failure windows and safety

- Crash during branch write: the branch commit is atomic in one transaction like main commits; no partial branch commit.
- Crash during merge: the merge is one transaction on main; either the merged main commit exists with the branch marked `merged` or neither.
- Concurrent writer on main during merge preparation: refused by the main head check; no silent rebase.
- An abandoned branch is kept for a **provisional 90 days**; the expiry is not a purge authority and nothing is deleted physically and automatically: removal needs an explicit, authorized act. Overlay rows of abandoned branches stay inside the redaction and purge inventory.
- Restore and lineage ([ADR-0053](0053-restore-lineage-and-ledger-anchoring.md)): a restored vault restores its branches; the lineage rules apply to the whole vault.

## What this does not decide

- Remote or cross-vault branches (a branch is local to one vault).
- Automatic merge by an agent without a human or owner rule: not proposed; merging is an explicit act of a principal with write access to main.
- Any change to retrieval ranking across branches: retrieval on a branch is a later, separate decision; the first version would give main-only retrieval and branch reads by id.
- Semantic (non-textual) conflict detection.

## Verification plan

1. Isolation: with a branch holding a record and relations, every read path used by a main reader (get, list, search, graph, context, log, diff, history, export) returns exactly what it returns without the branch, and the derived indexes (lexical, dense, segments, eligibility cache) and the retrieval scope are branch-aware or main-only (a branch record is never ranked or counted for a main reader); property test over generated operation sequences.
2. A reader without the branch grant gets `NotFound` for the branch, its commits and its conflicts, identically to unknown ones.
3. Merge never widens: generated label combinations; the merged label is the more restrictive; a merge that would widen is refused; a revoked grant stops branch reads at once.
4. Redaction on a record changed on a branch: purge completes across overlay and main; a merge of a branch that changed a redacted record leaves that record out, openly, and flags what rests on it.
5. Three-way merge table tests per field and per relation case; atomicity by fault injection at every step; stale main head refused.
6. Conflict inbox visibility with a mix of visible and hidden records.
7. Upgrade: a vault with no branches is byte-identical in behaviour; older binary refuses a vault with branches; migration tests.
8. Cost: as-of and main queries do not slow down measurably with N branches (the resolver is not on the main path).

## Maintainer directions (2026-12-11)

1. **Architecture:** option B, the overlay with an explicit base snapshot; the main history is not changed; the whole vault is never copied.
2. **Creation and access:** owner and authorized writer principals create branches; new branches are private; an agent acts only on a branch it created or was explicitly granted; grants are the owner's; a branch grant never replaces workspace authorization.
3. **Merge authority:** in the first implementation only the owner or a human maintainer applies a merge into main; an agent may preview, propose resolutions and work on its branch.
4. **Abandoned branches:** 90 days provisional retention; expiry is not a purge authority; no automatic physical deletion; they remain in the redaction and purge inventory.
5. **Corrections applied above:** two-parent merge provenance with both heads re-validated and stale previews refused; immutable base and branch commit identity; explicit conflicts from the three-way merge; redaction checks that do not rest on fingerprint matching alone; isolation over every main read and export surface and over the derived indexes and retrieval scope; alignment with [VERSION-CONTROL](../VERSION-CONTROL.md) (two parents recorded, both heads re-checked, recompute when heads move, no automatic policy downgrade, no cross-workspace merge).

## Order of implementation (proposed)

Branch creation, identity, base snapshot and isolation of every read surface first; three-way merge, the conflict inbox, cherry-pick and bisect only after that foundation is verified.

## Still open

None of these blocks the foundation: how a rebase of a branch onto a newer base is requested and recorded; the exact shape of the permanent merge-parent record (a side table keyed by the main commit); the quota of open branches per workspace.

## Implementation status (2026-12-13, WP-04)

Implemented, internal only: [report](../reports/M5-I-BRANCH-MERGE.md). Migration 17 holds identity and grants, migration 18 the overlay, merge provenance and the conflict inbox. Choices made where this ADR left room:

* **Permanent merge parent:** a side table keyed by the main commit (`merge_parents`), identities only.
* **Open branches:** at most 64 per creator (a defensive bound).
* **Redacted records in a merge** are left out; see the next section.
* **Archive against change**, and a change of a record that main protects and changed meanwhile, conflict as a whole record.
* **Cherry-pick** targets main. **Rebase** is still not designed, and a merged branch is closed.
* **Administration** of other principals' branches is for human workspace administrators only; a workspace `admin` grant does not give it to an agent.

## Maintainer decision: redacted merge inputs (2026-12-13)

Leaving a redacted record out of a merge, instead of refusing every merge that contains one, is **accepted** on these conditions. They hold for a merge and for a cherry-pick alike:

1. Redacted content and its identity lineage never return; a skipped record is never replaced with another revision of itself.
2. The human maintainer sees every skipped record in the preview. The token binds the skipped set and the resulting review marks; a redaction after the preview makes it stale.
3. What rested on a skipped record is evaluated by the existing dependency engine: it is marked `needs_review` in the merge commit, and so is what rests on it in turn, also when the same merge edits it. The mark belongs to the merge commit: if the only thing left of the branch (or of a picked commit, which holds one operation) is the dropped dependency, there is nothing to merge and main, which never had that dependency, is not marked.
4. An owed redaction stays fail-closed: no preview and no application until it is complete.
5. A restricted caller is told neither the identity nor the number of skipped records it may not see.
