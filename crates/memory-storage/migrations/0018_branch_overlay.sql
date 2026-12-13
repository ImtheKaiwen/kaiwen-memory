-- M5-I (ADR-0054, option B): what a branch holds. Tables and triggers only; no existing row, index
-- or query changes. Main never reads these tables. A branch snapshot is the overlay up to a
-- branch commit over main as of the branch's immutable base.
ALTER TABLE branches ADD COLUMN head_seq INTEGER NOT NULL DEFAULT 0;
ALTER TABLE branches ADD COLUMN merged_at_us INTEGER;
CREATE TRIGGER branches_head_moves_by_one BEFORE UPDATE OF head_seq ON branches
WHEN OLD.state <> 'open' OR NEW.head_seq <> OLD.head_seq + 1
BEGIN SELECT RAISE(ABORT, 'a branch head moves one commit at a time, while the branch is open'); END;

-- one linear, immutable history per branch; seq 0 is the base itself
CREATE TABLE branch_commits (
    workspace_id  TEXT NOT NULL,
    branch_id     TEXT NOT NULL,
    seq           INTEGER NOT NULL CHECK (seq >= 1),
    commit_id     TEXT NOT NULL UNIQUE,
    principal_id  TEXT NOT NULL REFERENCES principals(id),
    message       TEXT NOT NULL,
    created_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, branch_id, seq),
    FOREIGN KEY (workspace_id, branch_id) REFERENCES branches(workspace_id, id)
) WITHOUT ROWID;

-- every memory a branch commit touches (a revision, an endpoint of a relation): decides whether a
-- reader may be shown the commit, and how redaction finds its message
CREATE TABLE branch_commit_memories (
    workspace_id TEXT NOT NULL,
    branch_id    TEXT NOT NULL,
    seq          INTEGER NOT NULL,
    memory_id    TEXT NOT NULL,
    PRIMARY KEY (workspace_id, branch_id, seq, memory_id),
    FOREIGN KEY (workspace_id, branch_id, seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;
CREATE INDEX idx_branch_commit_memories ON branch_commit_memories(workspace_id, memory_id);

-- identities created on a branch: unique over every branch, and never a main identity unless the
-- branch that created it is being merged (or picked from)
CREATE TABLE branch_memories (
    workspace_id TEXT NOT NULL,
    memory_id    TEXT NOT NULL,
    branch_id    TEXT NOT NULL,
    created_seq  INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, memory_id),
    FOREIGN KEY (workspace_id, branch_id, created_seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;

-- revisions continue the numbering of the base revision (created records start at 1)
CREATE TABLE branch_revisions (
    workspace_id     TEXT NOT NULL,
    branch_id        TEXT NOT NULL,
    memory_id        TEXT NOT NULL,
    rev              INTEGER NOT NULL CHECK (rev >= 1),
    commit_seq       INTEGER NOT NULL,
    op               TEXT NOT NULL CHECK (op IN ('create', 'update', 'archive')),
    -- the sharing label this text was written under: a merge never publishes it under a wider one
    label            TEXT NOT NULL CHECK (label IN ('local_only', 'trusted_agents', 'shareable')),
    project_id       TEXT,
    kind             TEXT NOT NULL,
    title            TEXT NOT NULL,
    content          TEXT NOT NULL,
    status           TEXT NOT NULL CHECK (status IN ('active', 'archived')),
    importance       INTEGER NOT NULL CHECK (importance BETWEEN 0 AND 100),
    pinned           INTEGER NOT NULL CHECK (pinned IN (0, 1)),
    verification     TEXT NOT NULL,
    source_kind      TEXT NOT NULL,
    evidence_json    TEXT NOT NULL,
    valid_from       TEXT,
    valid_to         TEXT,
    author_principal TEXT NOT NULL REFERENCES principals(id),
    recorded_at_us   INTEGER NOT NULL,
    content_sha256   TEXT NOT NULL,
    PRIMARY KEY (workspace_id, branch_id, memory_id, rev),
    FOREIGN KEY (workspace_id, branch_id, commit_seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;
CREATE INDEX idx_branch_revisions_memory ON branch_revisions(workspace_id, memory_id);
CREATE INDEX idx_branch_revisions_commit ON branch_revisions(workspace_id, branch_id, commit_seq);

CREATE TABLE branch_relations (
    workspace_id  TEXT NOT NULL,
    branch_id     TEXT NOT NULL,
    id            TEXT NOT NULL,
    kind          TEXT NOT NULL,
    src_memory_id TEXT NOT NULL,
    dst_memory_id TEXT NOT NULL,
    -- revision of dst ON THE BRANCH
    bound_rev     INTEGER,
    created_by    TEXT NOT NULL REFERENCES principals(id),
    created_seq   INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, branch_id, id),
    FOREIGN KEY (workspace_id, branch_id, created_seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;

-- a removal on the branch, of a relation of the base or of the branch itself
CREATE TABLE branch_relation_removals (
    workspace_id TEXT NOT NULL,
    branch_id    TEXT NOT NULL,
    relation_id  TEXT NOT NULL,
    removed_seq  INTEGER NOT NULL,
    removed_by   TEXT NOT NULL REFERENCES principals(id),
    PRIMARY KEY (workspace_id, branch_id, relation_id),
    FOREIGN KEY (workspace_id, branch_id, removed_seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;

-- needs_review marks the dependency engine set for changes made ON the branch. Superseded and
-- disputed are not stored: they follow from the branch's effective relations.
CREATE TABLE branch_marks (
    workspace_id      TEXT NOT NULL,
    branch_id         TEXT NOT NULL,
    memory_id         TEXT NOT NULL,
    created_seq       INTEGER NOT NULL,
    reason            TEXT NOT NULL,
    trigger_memory_id TEXT NOT NULL,
    path_json         TEXT NOT NULL,
    PRIMARY KEY (workspace_id, branch_id, memory_id, created_seq),
    FOREIGN KEY (workspace_id, branch_id, created_seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;

-- idempotency of branch writes and merges: identities only, never content
CREATE TABLE branch_operations (
    workspace_id    TEXT NOT NULL,
    principal_id    TEXT NOT NULL REFERENCES principals(id),
    idempotency_key TEXT NOT NULL,
    branch_id       TEXT NOT NULL,
    request_digest  TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('commit', 'merge')),
    -- a commit number of the branch, or of main for a merge
    result_seq      INTEGER NOT NULL,
    result_ref      TEXT,
    created_at_us   INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, principal_id, idempotency_key),
    FOREIGN KEY (workspace_id, branch_id) REFERENCES branches(workspace_id, id)
) WITHOUT ROWID;

-- permanent provenance: a main commit made by a merge has TWO parents. Identities only, so
-- neither abandonment nor redaction has a reason to touch it.
CREATE TABLE merge_parents (
    workspace_id     TEXT NOT NULL,
    main_seq         INTEGER NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('merge', 'cherry_pick')),
    main_parent_seq  INTEGER NOT NULL,
    branch_id        TEXT NOT NULL,
    branch_seq       INTEGER NOT NULL,
    branch_commit_id TEXT NOT NULL,
    base_seq         INTEGER NOT NULL,
    applied_by       TEXT NOT NULL REFERENCES principals(id),
    applied_at_us    INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, main_seq),
    FOREIGN KEY (workspace_id, main_seq) REFERENCES commits(workspace_id, seq),
    FOREIGN KEY (workspace_id, branch_id, branch_seq) REFERENCES branch_commits(workspace_id, branch_id, seq)
) WITHOUT ROWID;

-- the conflict inbox. The sides' content is never copied here: it is read from the revisions, under
-- the reader's current authorization. Only a resolution that supplies a value holds text.
CREATE TABLE merge_conflicts (
    workspace_id  TEXT NOT NULL,
    branch_id     TEXT NOT NULL,
    id            TEXT NOT NULL,
    -- 0: a merge of the whole branch; otherwise the branch commit being picked
    pick_seq      INTEGER NOT NULL,
    subject_json  TEXT NOT NULL,
    -- what the two sides were when the conflict was recorded or last resolved
    basis         TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('open', 'proposed', 'resolved', 'applied', 'redacted')),
    side          TEXT CHECK (side IN ('ours', 'theirs', 'value')),
    value_json    TEXT,
    decided_by    TEXT REFERENCES principals(id),
    created_at_us INTEGER NOT NULL,
    decided_at_us INTEGER,
    PRIMARY KEY (workspace_id, branch_id, id),
    FOREIGN KEY (workspace_id, branch_id) REFERENCES branches(workspace_id, id),
    CHECK ((side = 'value') = (value_json IS NOT NULL) OR state = 'redacted')
) WITHOUT ROWID;

-- which memories a conflict is about (redaction reaches it by identity)
CREATE TABLE merge_conflict_memories (
    workspace_id TEXT NOT NULL,
    branch_id    TEXT NOT NULL,
    conflict_id  TEXT NOT NULL,
    memory_id    TEXT NOT NULL,
    PRIMARY KEY (workspace_id, memory_id, branch_id, conflict_id)
) WITHOUT ROWID;

-- ---------------------------------------------------------------- immutability and redaction

CREATE TRIGGER branch_commits_no_delete BEFORE DELETE ON branch_commits
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_commits_immutable BEFORE UPDATE ON branch_commits
WHEN NOT EXISTS (SELECT 1 FROM redacting x JOIN branch_commit_memories m
                   ON m.workspace_id = x.workspace_id AND m.memory_id = x.ref
                 WHERE x.kind = 'memory' AND m.workspace_id = OLD.workspace_id
                   AND m.branch_id = OLD.branch_id AND m.seq = OLD.seq)
  OR NEW.message <> '[redacted]' OR NEW.workspace_id <> OLD.workspace_id OR NEW.branch_id <> OLD.branch_id
  OR NEW.seq <> OLD.seq OR NEW.commit_id <> OLD.commit_id OR NEW.principal_id <> OLD.principal_id
  OR NEW.created_at_us <> OLD.created_at_us
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;

CREATE TRIGGER branch_commit_memories_no_delete BEFORE DELETE ON branch_commit_memories
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_commit_memories_immutable BEFORE UPDATE ON branch_commit_memories
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;

CREATE TRIGGER branch_memories_no_delete BEFORE DELETE ON branch_memories
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_memories_immutable BEFORE UPDATE ON branch_memories
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_memories_not_on_main BEFORE INSERT ON branch_memories
WHEN EXISTS (SELECT 1 FROM memories m WHERE m.workspace_id = NEW.workspace_id AND m.id = NEW.memory_id)
BEGIN SELECT RAISE(ABORT, 'that memory identity exists on main'); END;
-- a branch identity enters main only in the commit of a merge (or pick) of its own branch
CREATE TRIGGER memories_not_from_a_branch BEFORE INSERT ON memories
WHEN EXISTS (SELECT 1 FROM branch_memories b WHERE b.workspace_id = NEW.workspace_id AND b.memory_id = NEW.id
               AND NOT EXISTS (SELECT 1 FROM merge_parents p WHERE p.workspace_id = b.workspace_id
                                 AND p.main_seq = NEW.created_commit_seq AND p.branch_id = b.branch_id))
BEGIN SELECT RAISE(ABORT, 'that memory identity belongs to a branch'); END;

CREATE TRIGGER branch_revisions_no_delete BEFORE DELETE ON branch_revisions
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_revisions_immutable BEFORE UPDATE ON branch_revisions
WHEN NOT EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'memory' AND x.ref = OLD.memory_id)
  OR NEW.title <> '[redacted]' OR NEW.content <> '[redacted]'
  OR NEW.workspace_id <> OLD.workspace_id OR NEW.branch_id <> OLD.branch_id OR NEW.memory_id <> OLD.memory_id
  OR NEW.rev <> OLD.rev OR NEW.commit_seq <> OLD.commit_seq OR NEW.op <> OLD.op OR NEW.label <> OLD.label
  OR NEW.project_id IS NOT OLD.project_id OR NEW.kind <> OLD.kind OR NEW.status <> OLD.status
  OR NEW.importance <> OLD.importance OR NEW.pinned <> OLD.pinned OR NEW.verification <> OLD.verification
  OR NEW.source_kind <> OLD.source_kind OR NEW.valid_from IS NOT OLD.valid_from OR NEW.valid_to IS NOT OLD.valid_to
  OR NEW.author_principal <> OLD.author_principal OR NEW.recorded_at_us <> OLD.recorded_at_us
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_revisions_not_after_redaction BEFORE INSERT ON branch_revisions
WHEN EXISTS (SELECT 1 FROM redaction_targets t WHERE t.workspace_id = NEW.workspace_id AND t.kind = 'memory' AND t.ref = NEW.memory_id)
BEGIN SELECT RAISE(ABORT, 'memory was redacted'); END;

CREATE TRIGGER branch_relations_no_delete BEFORE DELETE ON branch_relations
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_relations_immutable BEFORE UPDATE ON branch_relations
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_relation_removals_no_delete BEFORE DELETE ON branch_relation_removals
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_relation_removals_immutable BEFORE UPDATE ON branch_relation_removals
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_marks_no_delete BEFORE DELETE ON branch_marks
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;
CREATE TRIGGER branch_marks_immutable BEFORE UPDATE ON branch_marks
BEGIN SELECT RAISE(ABORT, 'branch history is immutable'); END;

CREATE TRIGGER merge_parents_no_delete BEFORE DELETE ON merge_parents
BEGIN SELECT RAISE(ABORT, 'merge provenance is permanent'); END;
CREATE TRIGGER merge_parents_immutable BEFORE UPDATE ON merge_parents
BEGIN SELECT RAISE(ABORT, 'merge provenance is permanent'); END;

CREATE TRIGGER branch_operations_no_delete BEFORE DELETE ON branch_operations
BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;
CREATE TRIGGER branch_operations_immutable BEFORE UPDATE ON branch_operations
WHEN NEW.request_digest <> 'redacted' OR NEW.workspace_id <> OLD.workspace_id OR NEW.principal_id <> OLD.principal_id
  OR NEW.idempotency_key <> OLD.idempotency_key OR NEW.branch_id <> OLD.branch_id OR NEW.kind <> OLD.kind OR NEW.result_seq <> OLD.result_seq
  OR NEW.result_ref IS NOT OLD.result_ref OR NEW.created_at_us <> OLD.created_at_us
BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;

CREATE TRIGGER merge_conflicts_no_delete BEFORE DELETE ON merge_conflicts
BEGIN SELECT RAISE(ABORT, 'a conflict record is never deleted'); END;
CREATE TRIGGER merge_conflicts_final BEFORE UPDATE ON merge_conflicts
WHEN (OLD.state = 'redacted' AND NEW.state <> 'redacted')
  -- an applied one is over, unless the sides moved and the same commit is picked again
  OR (OLD.state = 'applied' AND NEW.state <> 'redacted' AND NEW.basis = OLD.basis) OR NEW.id <> OLD.id
  OR NEW.branch_id <> OLD.branch_id OR NEW.workspace_id <> OLD.workspace_id
  OR NEW.pick_seq <> OLD.pick_seq OR NEW.subject_json <> OLD.subject_json
BEGIN SELECT RAISE(ABORT, 'a settled conflict cannot change'); END;
-- text about a redacted record is never stored again
CREATE TRIGGER merge_conflicts_not_after_redaction BEFORE UPDATE OF value_json ON merge_conflicts
WHEN NEW.value_json IS NOT NULL AND EXISTS (
    SELECT 1 FROM merge_conflict_memories m JOIN redaction_targets t
      ON t.workspace_id = m.workspace_id AND t.kind = 'memory' AND t.ref = m.memory_id
    WHERE m.workspace_id = NEW.workspace_id AND m.branch_id = NEW.branch_id AND m.conflict_id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'memory was redacted'); END;
