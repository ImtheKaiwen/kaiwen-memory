-- Kaiwen Memory vault schema, migration 1.
-- Conventions: identities are scoped by workspace; history tables are immutable under normal
-- operation (triggers); one linear commit chain per workspace; derived indexes (FTS) are rebuildable.

CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE principals (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE COLLATE NOCASE,
    kind          TEXT NOT NULL CHECK (kind IN ('user', 'agent')),
    is_admin      INTEGER NOT NULL CHECK (is_admin IN (0, 1)),
    -- SHA-256 of the bearer token. The token itself is never stored in the database.
    token_sha256  TEXT NOT NULL UNIQUE,
    created_at_us INTEGER NOT NULL,
    CHECK (NOT (is_admin = 1 AND kind = 'agent'))
) WITHOUT ROWID;

CREATE TABLE workspaces (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_by    TEXT NOT NULL REFERENCES principals(id),
    created_at_us INTEGER NOT NULL,
    -- sequence number of the latest commit of this workspace's linear history (0 = none yet)
    commit_head   INTEGER NOT NULL DEFAULT 0 CHECK (commit_head >= 0)
) WITHOUT ROWID;

CREATE TABLE grants (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    principal_id TEXT NOT NULL REFERENCES principals(id),
    can_read     INTEGER NOT NULL CHECK (can_read IN (0, 1)),
    can_write    INTEGER NOT NULL CHECK (can_write IN (0, 1)),
    can_verify   INTEGER NOT NULL CHECK (can_verify IN (0, 1)),
    can_admin    INTEGER NOT NULL CHECK (can_admin IN (0, 1)),
    PRIMARY KEY (workspace_id, principal_id)
) WITHOUT ROWID;
CREATE INDEX idx_grants_principal ON grants(principal_id);

CREATE TABLE projects (
    workspace_id  TEXT NOT NULL REFERENCES workspaces(id),
    id            TEXT NOT NULL,
    name          TEXT NOT NULL COLLATE NOCASE,
    created_by    TEXT NOT NULL REFERENCES principals(id),
    created_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, name)
) WITHOUT ROWID;

-- One linear history per workspace: every commit's parent is the previous commit of the same
-- workspace. Reserved for later milestones: branches (refs), temporal queries, dependency edges.
CREATE TABLE commits (
    workspace_id  TEXT NOT NULL REFERENCES workspaces(id),
    seq           INTEGER NOT NULL CHECK (seq >= 1),
    commit_id     TEXT NOT NULL UNIQUE,
    parent_seq    INTEGER,
    principal_id  TEXT NOT NULL REFERENCES principals(id),
    message       TEXT NOT NULL,
    created_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, seq),
    FOREIGN KEY (workspace_id, parent_seq) REFERENCES commits(workspace_id, seq),
    CHECK ((seq = 1 AND parent_seq IS NULL) OR parent_seq = seq - 1)
) WITHOUT ROWID;

CREATE TABLE memories (
    workspace_id       TEXT NOT NULL REFERENCES workspaces(id),
    id                 TEXT NOT NULL,
    project_id         TEXT,
    created_commit_seq INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects(workspace_id, id),
    FOREIGN KEY (workspace_id, created_commit_seq) REFERENCES commits(workspace_id, seq)
) WITHOUT ROWID;

CREATE TABLE memory_revisions (
    workspace_id     TEXT NOT NULL,
    memory_id        TEXT NOT NULL,
    rev              INTEGER NOT NULL CHECK (rev >= 1),
    commit_seq       INTEGER NOT NULL,
    project_id       TEXT,
    kind             TEXT NOT NULL CHECK (kind IN ('decision', 'preference', 'observation', 'proposal', 'verified_result', 'note', 'reference')),
    title            TEXT NOT NULL,
    content          TEXT NOT NULL,
    status           TEXT NOT NULL CHECK (status IN ('active', 'archived')),
    importance       INTEGER NOT NULL CHECK (importance BETWEEN 0 AND 100),
    pinned           INTEGER NOT NULL CHECK (pinned IN (0, 1)),
    verification     TEXT NOT NULL CHECK (verification IN ('unverified', 'user_confirmed', 'tool_verified')),
    source_kind      TEXT NOT NULL CHECK (source_kind IN ('user', 'agent')),
    evidence_json    TEXT NOT NULL,
    valid_from       TEXT,
    valid_to         TEXT,
    author_principal TEXT NOT NULL REFERENCES principals(id),
    recorded_at_us   INTEGER NOT NULL,
    content_sha256   TEXT NOT NULL,
    PRIMARY KEY (workspace_id, memory_id, rev),
    FOREIGN KEY (workspace_id, memory_id) REFERENCES memories(workspace_id, id),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq)
) WITHOUT ROWID;
CREATE INDEX idx_revisions_commit ON memory_revisions(workspace_id, commit_seq);

CREATE TABLE commit_changes (
    workspace_id TEXT NOT NULL,
    commit_seq   INTEGER NOT NULL,
    memory_id    TEXT NOT NULL,
    op           TEXT NOT NULL CHECK (op IN ('create', 'update', 'archive')),
    before_rev   INTEGER,
    after_rev    INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, commit_seq, memory_id),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq),
    FOREIGN KEY (workspace_id, memory_id, after_rev) REFERENCES memory_revisions(workspace_id, memory_id, rev),
    CHECK ((op = 'create' AND before_rev IS NULL AND after_rev = 1) OR (op <> 'create' AND before_rev = after_rev - 1))
) WITHOUT ROWID;
CREATE INDEX idx_changes_memory ON commit_changes(workspace_id, memory_id, commit_seq);

-- Current-state projection, updated in the same transaction as the revision. `rid` is the
-- rowid that the derived FTS index refers to.
CREATE TABLE current_state (
    rid              INTEGER PRIMARY KEY,
    workspace_id     TEXT NOT NULL,
    memory_id        TEXT NOT NULL,
    project_id       TEXT,
    rev              INTEGER NOT NULL,
    commit_seq       INTEGER NOT NULL,
    kind             TEXT NOT NULL,
    title            TEXT NOT NULL,
    content          TEXT NOT NULL,
    status           TEXT NOT NULL CHECK (status IN ('active', 'archived')),
    importance       INTEGER NOT NULL,
    pinned           INTEGER NOT NULL,
    verification     TEXT NOT NULL,
    source_kind      TEXT NOT NULL,
    evidence_json    TEXT NOT NULL,
    valid_from       TEXT,
    valid_to         TEXT,
    author_principal TEXT NOT NULL,
    created_at_us    INTEGER NOT NULL,
    updated_at_us    INTEGER NOT NULL,
    content_sha256   TEXT NOT NULL,
    UNIQUE (workspace_id, memory_id),
    FOREIGN KEY (workspace_id, memory_id) REFERENCES memories(workspace_id, id),
    FOREIGN KEY (workspace_id, memory_id, rev) REFERENCES memory_revisions(workspace_id, memory_id, rev),
    FOREIGN KEY (workspace_id, commit_seq) REFERENCES commits(workspace_id, seq)
);
CREATE INDEX idx_state_list ON current_state(workspace_id, status, updated_at_us DESC, memory_id DESC);
CREATE INDEX idx_state_project ON current_state(workspace_id, project_id, status, updated_at_us DESC, memory_id DESC);

-- Idempotency: scoped by workspace AND principal. A key reused with another digest is rejected.
CREATE TABLE operations (
    workspace_id    TEXT NOT NULL REFERENCES workspaces(id),
    principal_id    TEXT NOT NULL REFERENCES principals(id),
    idempotency_key TEXT NOT NULL,
    request_digest  TEXT NOT NULL,
    result_json     TEXT NOT NULL,
    created_at_us   INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, principal_id, idempotency_key)
) WITHOUT ROWID;

-- History is immutable under normal operation. (Privacy erasure is deliberately not implemented
-- yet: it needs history, backup and derived-data semantics first.)
CREATE TRIGGER revisions_immutable_update BEFORE UPDATE ON memory_revisions BEGIN SELECT RAISE(ABORT, 'memory_revisions is immutable'); END;
CREATE TRIGGER revisions_immutable_delete BEFORE DELETE ON memory_revisions BEGIN SELECT RAISE(ABORT, 'memory_revisions is immutable'); END;
CREATE TRIGGER commits_immutable_update BEFORE UPDATE ON commits BEGIN SELECT RAISE(ABORT, 'commits is immutable'); END;
CREATE TRIGGER commits_immutable_delete BEFORE DELETE ON commits BEGIN SELECT RAISE(ABORT, 'commits is immutable'); END;
CREATE TRIGGER changes_immutable_update BEFORE UPDATE ON commit_changes BEGIN SELECT RAISE(ABORT, 'commit_changes is immutable'); END;
CREATE TRIGGER changes_immutable_delete BEFORE DELETE ON commit_changes BEGIN SELECT RAISE(ABORT, 'commit_changes is immutable'); END;
CREATE TRIGGER operations_immutable_update BEFORE UPDATE ON operations BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;
CREATE TRIGGER operations_immutable_delete BEFORE DELETE ON operations BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;
