//! Experimental schema (user_version 1). Spike-only: the production schema is owned by
//! versioned migrations in M1 (docs/DEVELOPMENT.md "Single source of truth").

pub const SCHEMA_VERSION: i64 = 1;

pub const SCHEMA_V1: &str = r#"
-- Identity is (workspace, memory_id): the same id in two workspaces is two unrelated
-- records, so a create can never collide with, or reveal, another workspace's record.
CREATE TABLE memories (
    workspace          TEXT NOT NULL,
    memory_id          TEXT NOT NULL,
    created_commit_seq INTEGER NOT NULL,
    PRIMARY KEY (workspace, memory_id)
) WITHOUT ROWID;

-- Linear history: every commit has exactly the previous commit as parent, and a parent
-- can have only one child (UNIQUE), so a forked history is unrepresentable.
-- A commit belongs to exactly one workspace; UNIQUE (seq, workspace) lets child tables
-- enforce "same workspace as the commit" with a composite foreign key.
CREATE TABLE commits (
    seq           INTEGER PRIMARY KEY,
    parent_seq    INTEGER UNIQUE REFERENCES commits(seq),
    workspace     TEXT NOT NULL,
    principal     TEXT NOT NULL,
    author        TEXT NOT NULL,
    message       TEXT NOT NULL,
    created_at_us INTEGER NOT NULL,
    UNIQUE (seq, workspace),
    CHECK ((seq = 1 AND parent_seq IS NULL) OR parent_seq = seq - 1)
);

CREATE TABLE memory_revisions (
    workspace      TEXT NOT NULL,
    memory_id      TEXT NOT NULL,
    rev            INTEGER NOT NULL CHECK (rev >= 1),
    commit_seq     INTEGER NOT NULL,
    author         TEXT NOT NULL,
    content        TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    recorded_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace, memory_id, rev),
    FOREIGN KEY (workspace, memory_id) REFERENCES memories(workspace, memory_id),
    FOREIGN KEY (commit_seq, workspace) REFERENCES commits(seq, workspace)
);
CREATE INDEX idx_revisions_commit ON memory_revisions(commit_seq);

CREATE TABLE commit_changes (
    commit_seq INTEGER NOT NULL,
    workspace  TEXT NOT NULL,
    memory_id  TEXT NOT NULL,
    op         TEXT NOT NULL CHECK (op IN ('create', 'update')),
    before_rev INTEGER,
    after_rev  INTEGER NOT NULL,
    PRIMARY KEY (commit_seq, workspace, memory_id),
    FOREIGN KEY (commit_seq, workspace) REFERENCES commits(seq, workspace),
    FOREIGN KEY (workspace, memory_id, after_rev) REFERENCES memory_revisions(workspace, memory_id, rev),
    CHECK ((op = 'create' AND before_rev IS NULL AND after_rev = 1)
        OR (op = 'update' AND before_rev = after_rev - 1))
) WITHOUT ROWID;
CREATE INDEX idx_changes_memory ON commit_changes(workspace, memory_id, commit_seq);

-- Current-state projection, maintained in the same transaction as the revision.
CREATE TABLE current_state (
    workspace      TEXT NOT NULL,
    memory_id      TEXT NOT NULL,
    rev            INTEGER NOT NULL,
    commit_seq     INTEGER NOT NULL,
    content        TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    updated_at_us  INTEGER NOT NULL,
    PRIMARY KEY (workspace, memory_id),
    FOREIGN KEY (workspace, memory_id) REFERENCES memories(workspace, memory_id),
    FOREIGN KEY (workspace, memory_id, rev) REFERENCES memory_revisions(workspace, memory_id, rev),
    FOREIGN KEY (commit_seq, workspace) REFERENCES commits(seq, workspace)
);
CREATE INDEX idx_current_scope ON current_state(workspace, commit_seq);

-- Idempotency keys are scoped by workspace AND principal: a key used in one workspace is
-- invisible from another (no cross-workspace "key already used" oracle).
CREATE TABLE operations (
    workspace       TEXT NOT NULL,
    principal       TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    digest          TEXT NOT NULL,
    commit_seq      INTEGER NOT NULL UNIQUE,
    result_json     TEXT NOT NULL,
    created_at_us   INTEGER NOT NULL,
    PRIMARY KEY (workspace, principal, idempotency_key),
    FOREIGN KEY (commit_seq, workspace) REFERENCES commits(seq, workspace)
) WITHOUT ROWID;

-- Revisions, commits, changes and operation records are immutable under normal operation.
-- (Privacy erasure is a separate, privileged path that is out of scope for M0-A.)
CREATE TRIGGER revisions_no_update BEFORE UPDATE ON memory_revisions
BEGIN SELECT RAISE(ABORT, 'memory_revisions is immutable'); END;
CREATE TRIGGER revisions_no_delete BEFORE DELETE ON memory_revisions
BEGIN SELECT RAISE(ABORT, 'memory_revisions is immutable'); END;
CREATE TRIGGER commits_no_update BEFORE UPDATE ON commits
BEGIN SELECT RAISE(ABORT, 'commits is immutable'); END;
CREATE TRIGGER commits_no_delete BEFORE DELETE ON commits
BEGIN SELECT RAISE(ABORT, 'commits is immutable'); END;
CREATE TRIGGER changes_no_update BEFORE UPDATE ON commit_changes
BEGIN SELECT RAISE(ABORT, 'commit_changes is immutable'); END;
CREATE TRIGGER changes_no_delete BEFORE DELETE ON commit_changes
BEGIN SELECT RAISE(ABORT, 'commit_changes is immutable'); END;
CREATE TRIGGER operations_no_update BEFORE UPDATE ON operations
BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;
CREATE TRIGGER operations_no_delete BEFORE DELETE ON operations
BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;
"#;
