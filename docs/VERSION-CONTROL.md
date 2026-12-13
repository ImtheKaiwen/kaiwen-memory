# Git-inspired memory version control

> **Status:** M2 implemented on `feat/m2-version-dependency` (READY_FOR_REVIEW) · **Date:** 2026-12-03

## Design

A memory commit is an atomic semantic change, not a snapshot of the whole database and not a Git commit. Events, commits and checkpoints are independent. Logical memory and relation identities are stable; immutable revisions describe changes, and a commit records their before/after references. The current-state projection makes normal queries fast. Git-inspired semantics are implemented above SQLite; a real Git repository is optional export/evidence only.

```mermaid
flowchart LR
  C1((C1)) --> C2((C2)) --> C3((C3)) --> C4((C4))
  C2 --> E1((E1)) --> E2((E2)) --> M((Merge))
  C4 --> M
```

Commit graph is acyclic; knowledge relations may cycle. v0.1 has linear `main` history; DAG schema anticipates later branches without committing to full implementation. IDs need not be content hashes; if hash chaining is adopted, canonical serialization and privacy-erasure exceptions must be specified. Hashes do not prove authorship or truth.

## Commit contract

Request: scope, message, authenticated principal, expected object revisions, idempotency key and typed changes (create/update/archive/link/unlink/verify). Validate all changes before committing, with dependencies, evidence and permissions. Persist parent, sequence, timestamp, revision references, current projection and invalidation barrier together. Failed writes leave no partial authoritative mutations. Batch size is bounded. Repeated identical idempotency keys return previous result.

```yaml
# Illustrative commit record
id: c0042
parents: [c0041]
branch: main
actor: owner
message: Correct codec decision
changes:
  - object: mem-codec
    before: r3
    after: r4
  - object: mem-old-benchmark
    operation: mark_needs_review
    before: r8
    after: r9
evidence: [ev-user-decision]
```

## Operations

v0.1: commit, log, show, diff (structured fields and links), blame (author/evidence by revision), tag (authorized immutable ref), revert (new inverse commit with preconditions and impact analysis). Revert never restores erased data, bypasses policy, or overwrites later conflicting edits. Diff/impact preview is non-mutating and revalidated on commit. No force reset/push exposed to agents.

v0.2 (design: [ADR-0054](adr/0054-branches-and-three-way-merge.md); implemented internally, not exposed, see the [report](reports/M5-I-BRANCH-MERGE.md)): branch references, branch-specific projection and index visibility, as-of queries, merge base and three-way merge. Branches inherit only data authorized in their scope; experimental data is not visible in main by default. Historical queries apply current privacy constraints and report gaps due to erase. Reuse immutable revisions instead of copying entire vaults. Benchmark historical snapshots and branch projection cost.

## Three-way merge policy

Compare base/current/incoming by object and typed field. Identical edits deduplicate; distinct objects or independent fields may merge after domain validation. Same-field disagreement, delete-vs-edit, protected record override, evidence/validity conflict or incompatible relationships require explicit resolution. Never equate embedding similarity with semantic identity. Recheck both branch heads and authorization at merge commit. Merge has two parents and records resolution; if heads move, recompute. No automatic policy downgrade or cross-workspace merge. v0.1 stale same-object writes conservatively fail.

## Human and Git integration

CLI and UI send the same commit requests, including expected revision, rationale and preview. Markdown roundtrip is export/edit/import, with stable IDs and expected revisions; never directly edit live SQLite. Later real Git hooks may associate repository ID, commit SHA, branch/worktree and CI evidence; a code commit is not proof of successful tests. Preserve existing hooks, and never auto-push personal data. Optional Git export has separate permission and erasure caveats. See SECURITY-AND-PRIVACY.

## Acceptance

History/diff accurately reproduce changes; independent writers preserve both edits; stale edits fail; revert produces a new commit; unauthorized history never leaks; old evidence retains historical scope; erasure cannot be undone; branch merge tests cover divergent, identical and deletion cases before v0.2.

## Implementation status (M2, 2026-12-03)

**Implemented** (production, `memory-core`/`memory-storage`/daemon/CLI): per-workspace linear commit log with inspection (`log`, `show` by sequence, id, tag or `head`); structured field-level revision diff and commit diff with a bounded line diff of content (`diff`); field-level blame (`blame`: the revision, commit and author that gave each field its current value); immutable tags (`tag`); **safe revert as a new commit** for one memory (`revert <id> --to N`) or one commit (`revert --commit REF`), with expected-revision validation, idempotency keys, the same authorization/trust/dependency rules as any write, `verification = unverified` after a revert unless a verifier explicitly confirms, and a structured `REVERT_CONFLICT` (nothing applied) when later changes conflict.

Every structured change (memory revision, evidence, relation, validity marks) is one commit; non-memory effects are recorded as ordered `commit_events` so `show` can explain a commit completely. Revert never edits history: the reverted revisions stay and the new revision is op `revert`.

**Deferred at M2; since implemented internally in M5:** historical (as-of) retrieval ([report](reports/M5-H-ASOF-GRAPH-SLICE1.md)), and branches, merge, cherry-pick and bisect ([report](reports/M5-I-BRANCH-MERGE.md)). No adapter offers them. History reads show revisions of one memory; there is no query "the whole workspace as of commit N" yet.

Examples: `kaiwen-memory log --workspace W --memory M`, `kaiwen-memory diff M --from 1 --to 3`, `kaiwen-memory revert M --to 1 --expected-revision 3`, `kaiwen-memory revert --commit <id>` (refused with the list of memories that changed later). Details: [DEPENDENCY-ENGINE](DEPENDENCY-ENGINE.md), [ADR-0021](adr/0021-version-evidence-relation-and-validity-model.md), [M1/M2 guide](M1-GUIDE.md).
