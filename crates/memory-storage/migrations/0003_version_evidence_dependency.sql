-- Migration 3 (M2): version engine extensions, evidence registry, typed relations, validity marks.
--
-- Concepts are kept separate on purpose:
--   lifecycle   current_state.status          active | archived            (authored)
--   trust       revisions.verification        unverified | user_confirmed  (authored) plus evidence states
--   validity    validity_marks / current_state.validity   current | needs_review | disputed | superseded
--                                                                          (derived, never authored)
-- Everything below is written in the same transaction as the commit that causes it.

-- 1. commit_changes learns the operations revalidate and revert (CHECK constraints cannot be
-- altered in place, so the table is rebuilt; it has no incoming foreign keys).
CREATE TABLE commit_changes_new (
    workspace_id TEXT NOT NULL,
    commit_seq   INTEGER NOT NULL,
    memory_id    TEXT NOT NULL,
    op           TEXT NOT NULL CHECK (op IN ('create', 'update', 'archive', 'revalidate', 'revert')),
    before_rev   INTEGER,
    after_rev    INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, commit_seq, memory_id),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq),
    FOREIGN KEY (workspace_id, memory_id, after_rev) REFERENCES memory_revisions(workspace_id, memory_id, rev),
    CHECK ((op = 'create' AND before_rev IS NULL AND after_rev = 1) OR (op <> 'create' AND before_rev = after_rev - 1))
) WITHOUT ROWID;
INSERT INTO commit_changes_new SELECT workspace_id, commit_seq, memory_id, op, before_rev, after_rev FROM commit_changes;
DROP TABLE commit_changes;
ALTER TABLE commit_changes_new RENAME TO commit_changes;
CREATE INDEX idx_changes_memory ON commit_changes(workspace_id, memory_id, commit_seq);
CREATE TRIGGER changes_immutable_update BEFORE UPDATE ON commit_changes BEGIN SELECT RAISE(ABORT, 'commit_changes is immutable'); END;
CREATE TRIGGER changes_immutable_delete BEFORE DELETE ON commit_changes BEGIN SELECT RAISE(ABORT, 'commit_changes is immutable'); END;

-- 2. Effective validity of the current state (derived from active validity_marks, same transaction).
ALTER TABLE current_state ADD COLUMN validity TEXT NOT NULL DEFAULT 'current'
    CHECK (validity IN ('current', 'needs_review', 'disputed', 'superseded'));
CREATE INDEX idx_state_validity ON current_state(workspace_id, validity, status);

-- 3. Evidence registry. A record is bound to the exact revision it was attached to: a test result
-- recorded for revision 3 stays a true historical statement about revision 3 and is never evidence
-- about revision 4. Only the verification state may change (history in commit_events).
CREATE TABLE evidence (
    workspace_id     TEXT NOT NULL,
    id               TEXT NOT NULL,
    memory_id        TEXT NOT NULL,
    memory_rev       INTEGER NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('user_decision', 'agent_assertion', 'tool_result', 'test_result', 'file_content', 'git_commit', 'external_source')),
    reference        TEXT NOT NULL,
    digest_sha256    TEXT,
    note             TEXT,
    -- who supplied the reference (never confused with who verified it)
    source_kind      TEXT NOT NULL CHECK (source_kind IN ('user', 'agent')),
    author_principal TEXT NOT NULL REFERENCES principals(id),
    created_at_us    INTEGER NOT NULL,
    commit_seq       INTEGER NOT NULL,
    -- asserted: reference supplied, nothing checked; integrity_checked: supplied bytes matched the digest;
    -- verified: an authorised verifier attested it; user_approved: a user approved this decision;
    -- rejected: a verifier found it invalid (terminal).
    state            TEXT NOT NULL CHECK (state IN ('asserted', 'integrity_checked', 'verified', 'user_approved', 'rejected')),
    state_by         TEXT REFERENCES principals(id),
    state_at_us      INTEGER,
    state_note       TEXT,
    state_commit_seq INTEGER,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, memory_id, memory_rev) REFERENCES memory_revisions(workspace_id, memory_id, rev),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq)
) WITHOUT ROWID;
CREATE INDEX idx_evidence_memory ON evidence(workspace_id, memory_id, memory_rev);
CREATE TRIGGER evidence_guard_update BEFORE UPDATE ON evidence
WHEN OLD.state = 'rejected' OR NEW.id <> OLD.id OR NEW.workspace_id <> OLD.workspace_id OR NEW.memory_id <> OLD.memory_id
  OR NEW.memory_rev <> OLD.memory_rev OR NEW.kind <> OLD.kind OR NEW.reference <> OLD.reference
  OR NEW.digest_sha256 IS NOT OLD.digest_sha256 OR NEW.note IS NOT OLD.note OR NEW.source_kind <> OLD.source_kind
  OR NEW.author_principal <> OLD.author_principal OR NEW.created_at_us <> OLD.created_at_us OR NEW.commit_seq <> OLD.commit_seq
BEGIN SELECT RAISE(ABORT, 'evidence is immutable except its verification state (rejected is terminal)'); END;
CREATE TRIGGER evidence_no_delete BEFORE DELETE ON evidence BEGIN SELECT RAISE(ABORT, 'evidence cannot be deleted'); END;

-- 4. Typed, versioned relations. Direction: src KIND dst ("src depends_on dst" = src needs dst).
-- Removal is recorded, never a delete. A rebinding creates a NEW row (relation revision).
CREATE TABLE relations (
    workspace_id       TEXT NOT NULL,
    id                 TEXT NOT NULL,
    kind               TEXT NOT NULL CHECK (kind IN ('related_to', 'depends_on', 'derived_from', 'supports', 'contradicts', 'supersedes')),
    src_memory_id      TEXT NOT NULL,
    dst_memory_id      TEXT NOT NULL,
    -- NULL: identity-level (tracks the memory across revisions); N: bound to revision N of dst
    bound_rev          INTEGER CHECK (bound_rev IS NULL OR bound_rev >= 1),
    created_by         TEXT NOT NULL REFERENCES principals(id),
    created_commit_seq INTEGER NOT NULL,
    created_at_us      INTEGER NOT NULL,
    removed_commit_seq INTEGER,
    removed_by         TEXT REFERENCES principals(id),
    removed_at_us      INTEGER,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, src_memory_id) REFERENCES memories(workspace_id, id),
    FOREIGN KEY (workspace_id, dst_memory_id) REFERENCES memories(workspace_id, id),
    FOREIGN KEY (workspace_id, created_commit_seq) REFERENCES commits(workspace_id, seq),
    CHECK (src_memory_id <> dst_memory_id),
    CHECK (bound_rev IS NULL OR kind IN ('depends_on', 'derived_from'))
) WITHOUT ROWID;
CREATE UNIQUE INDEX uq_relation_active ON relations(workspace_id, kind, src_memory_id, dst_memory_id) WHERE removed_commit_seq IS NULL;
-- reverse adjacency: who depends on this memory (the indexed direction of the dependency engine)
CREATE INDEX idx_relations_reverse ON relations(workspace_id, dst_memory_id, kind) WHERE removed_commit_seq IS NULL;
CREATE INDEX idx_relations_forward ON relations(workspace_id, src_memory_id, kind) WHERE removed_commit_seq IS NULL;
CREATE TRIGGER relations_guard_update BEFORE UPDATE ON relations
WHEN OLD.removed_commit_seq IS NOT NULL OR NEW.id <> OLD.id OR NEW.workspace_id <> OLD.workspace_id OR NEW.kind <> OLD.kind
  OR NEW.src_memory_id <> OLD.src_memory_id OR NEW.dst_memory_id <> OLD.dst_memory_id OR NEW.bound_rev IS NOT OLD.bound_rev
  OR NEW.created_by <> OLD.created_by OR NEW.created_commit_seq <> OLD.created_commit_seq OR NEW.created_at_us <> OLD.created_at_us
BEGIN SELECT RAISE(ABORT, 'relations are append-only: only the removal may be recorded, once'); END;
CREATE TRIGGER relations_no_delete BEFORE DELETE ON relations BEGIN SELECT RAISE(ABORT, 'relations cannot be deleted'); END;

-- 5. Validity marks: the reason a memory is not plainly current. Effective validity is the
-- strongest active mark: superseded > disputed > needs_review > (none) = current.
CREATE TABLE validity_marks (
    workspace_id       TEXT NOT NULL,
    id                 TEXT NOT NULL,
    memory_id          TEXT NOT NULL,
    kind               TEXT NOT NULL CHECK (kind IN ('needs_review', 'disputed', 'superseded')),
    reason             TEXT NOT NULL,
    trigger_memory_id  TEXT,
    trigger_rev        INTEGER,
    relation_id        TEXT,
    depth              INTEGER NOT NULL CHECK (depth >= 0),
    path_json          TEXT NOT NULL,
    created_commit_seq INTEGER NOT NULL,
    created_at_us      INTEGER NOT NULL,
    cleared_commit_seq INTEGER,
    cleared_at_us      INTEGER,
    cleared_by         TEXT REFERENCES principals(id),
    clear_reason       TEXT,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, memory_id) REFERENCES memories(workspace_id, id),
    FOREIGN KEY (workspace_id, created_commit_seq) REFERENCES commits(workspace_id, seq)
) WITHOUT ROWID;
CREATE INDEX idx_marks_active ON validity_marks(workspace_id, memory_id) WHERE cleared_commit_seq IS NULL;
CREATE INDEX idx_marks_relation ON validity_marks(workspace_id, relation_id) WHERE cleared_commit_seq IS NULL;
CREATE TRIGGER marks_guard_update BEFORE UPDATE ON validity_marks
WHEN OLD.cleared_commit_seq IS NOT NULL OR NEW.id <> OLD.id OR NEW.memory_id <> OLD.memory_id OR NEW.kind <> OLD.kind
  OR NEW.reason <> OLD.reason OR NEW.depth <> OLD.depth OR NEW.path_json <> OLD.path_json OR NEW.created_commit_seq <> OLD.created_commit_seq
BEGIN SELECT RAISE(ABORT, 'validity marks are append-only: only the clearing may be recorded, once'); END;
CREATE TRIGGER marks_no_delete BEFORE DELETE ON validity_marks BEGIN SELECT RAISE(ABORT, 'validity marks cannot be deleted'); END;

-- 6. Non-memory effects of a commit (evidence, relations, validity), in order, immutable.
CREATE TABLE commit_events (
    workspace_id TEXT NOT NULL,
    commit_seq   INTEGER NOT NULL,
    ord          INTEGER NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('evidence_added', 'evidence_state', 'relation_added', 'relation_removed', 'validity_marked', 'validity_cleared')),
    ref_id       TEXT NOT NULL,
    memory_id    TEXT,
    detail_json  TEXT NOT NULL,
    PRIMARY KEY (workspace_id, commit_seq, ord),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq)
) WITHOUT ROWID;
CREATE INDEX idx_events_memory ON commit_events(workspace_id, memory_id, commit_seq);
CREATE TRIGGER events_immutable_update BEFORE UPDATE ON commit_events BEGIN SELECT RAISE(ABORT, 'commit_events is immutable'); END;
CREATE TRIGGER events_immutable_delete BEFORE DELETE ON commit_events BEGIN SELECT RAISE(ABORT, 'commit_events is immutable'); END;

-- 7. Tags: immutable named references to a commit (checkpoints). They never move.
CREATE TABLE tags (
    workspace_id  TEXT NOT NULL,
    name          TEXT NOT NULL COLLATE NOCASE,
    commit_seq    INTEGER NOT NULL,
    created_by    TEXT NOT NULL REFERENCES principals(id),
    created_at_us INTEGER NOT NULL,
    message       TEXT NOT NULL,
    PRIMARY KEY (workspace_id, name),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq)
) WITHOUT ROWID;
CREATE TRIGGER tags_immutable_update BEFORE UPDATE ON tags BEGIN SELECT RAISE(ABORT, 'tags are immutable'); END;
CREATE TRIGGER tags_immutable_delete BEFORE DELETE ON tags BEGIN SELECT RAISE(ABORT, 'tags are immutable'); END;
