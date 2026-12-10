# ADR-0054: Branches, snapshots and three-way merge

> **Status:** **Proposed** (2026-12-11). Design only: nothing here is implemented, accepted or authorized. Acceptance needs maintainer review. Scope: M5-I (R-21), after M5-H. Related: [VERSION-CONTROL](../VERSION-CONTROL.md), [DEPENDENCY-ENGINE](../DEPENDENCY-ENGINE.md), [ADR-0027](0027-central-disclosure-gate-and-operational-quotas.md) (disclosure gate), the maintainer decisions of 2026-12-10 (historical retrieval is always subject to current redaction and authorization; merge never widens access).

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
3. **Who may use a branch.** A branch is created by a principal with write access and is visible only to its creator and to principals the owner explicitly grants it to. An agent gets no branch by default. Branch names, existence, counts and conflicts are not disclosed to anyone without the grant: the same `NotFound` as an unknown branch.
4. **Labels never widen.** A record written on a branch carries a sharing label at least as restrictive as the label of the record it changes (or the principal's default if new). A merge copies labels unchanged and takes the more restrictive of two on conflict. Merging never lowers a label and never grants anything; a merge result that would make a record visible to a destination that could not see either side is refused.
5. **Authorization is current.** Every branch read, diff, merge preview and conflict listing goes through the disclosure gate with the caller's current grants, at read time. A grant revoked after a branch was created applies at once. A commit or conflict that mentions a hidden record is hidden whole, as `commit_visible` does for main.
6. **Redaction is global.** A redaction of a record applies to every branch overlay and to main; the purge inventory is extended with the branch tables, and a redaction is not complete until the overlay rows are purged. A merge never reintroduces redacted content: redacted fingerprints are refused on merge.
7. **Three-way merge.** Inputs: `base` (main at `base_seq`), `ours` (main now), `theirs` (the branch). Per record and per field: unchanged on one side takes the other; identical changes take either; different changes are a conflict. Relations merge as sets keyed by `(kind, src, dst)`: added on one side stays, removed on one side and untouched on the other is removed, added on one and removed on the other is a conflict. A merge is **atomic**: all or nothing in one main commit (`parent` main head, message naming the branch), with a revision check on main head (a merge prepared against an older main head is refused and must be recomputed). Validity marks and dependency propagation are recomputed by the existing engine after the merge, never copied.
8. **Conflict inbox.** A merge with conflicts commits nothing. It creates a conflict set (visible only to the principals who may see every record involved) with both sides' content as the disclosure gate allows. Resolution is an explicit act that names the winning side or supplies new content and is itself an ordinary write subject to the write policy. Agents may list and propose; applying a resolution to a record the agent could not write is refused.
9. **Cherry-pick.** Applying one branch commit onto another line is a merge of that commit's changes with the commit's parent as base, under the same rules. **Bisect** is a read-only search over an ordered range of main commits and branch commits with a caller-supplied predicate, visible commits only; a hidden commit is skipped as if absent and the answer says "within the visible range".
10. **Compatibility.** No change to main's tables, ids, ledger, backup format or any existing API until a branch exists. A vault with no branch rows behaves exactly as today. Migrations add tables only. An older binary opening a vault with branch rows refuses it (schema version), never ignores it.

## Failure windows and safety

- Crash during branch write: the branch commit is atomic in one transaction like main commits; no partial branch commit.
- Crash during merge: the merge is one transaction on main; either the merged main commit exists with the branch marked `merged` or neither.
- Concurrent writer on main during merge preparation: refused by the main head check; no silent rebase.
- Branch deletion (`abandoned`) keeps overlay rows until purge so history can be audited; redaction still reaches them.
- Restore and lineage ([ADR-0053](0053-restore-lineage-and-ledger-anchoring.md)): a restored vault restores its branches; the lineage rules apply to the whole vault.

## What this does not decide

- Remote or cross-vault branches (a branch is local to one vault).
- Automatic merge by an agent without a human or owner rule: not proposed; merging is an explicit act of a principal with write access to main.
- Any change to retrieval ranking across branches: retrieval on a branch is a later, separate decision; the first version would give main-only retrieval and branch reads by id.
- Semantic (non-textual) conflict detection.

## Verification plan

1. Isolation: with a branch holding a record and relations, every read path used by a main reader (get, list, search, graph, context, log, diff, history, export) returns exactly what it returns without the branch; property test over generated operation sequences.
2. A reader without the branch grant gets `NotFound` for the branch, its commits and its conflicts, identically to unknown ones.
3. Merge never widens: generated label combinations; the merged label is the more restrictive; a merge that would widen is refused; a revoked grant stops branch reads at once.
4. Redaction on a record changed on a branch: purge completes across overlay and main; merge of a branch holding redacted content is refused.
5. Three-way merge table tests per field and per relation case; atomicity by fault injection at every step; stale main head refused.
6. Conflict inbox visibility with a mix of visible and hidden records.
7. Upgrade: a vault with no branches is byte-identical in behaviour; older binary refuses a vault with branches; migration tests.
8. Cost: as-of and main queries do not slow down measurably with N branches (the resolver is not on the main path).

## Open questions for the maintainer

1. Is option B accepted, or is a branch copy (C) preferred for its stronger physical isolation despite the redaction cost?
2. Who may create a branch and who may be granted one: owner only, or any writer?
3. May an agent merge into main (with write access), or only propose a merge for a human to apply?
4. How long are `abandoned` branches kept before purge?
