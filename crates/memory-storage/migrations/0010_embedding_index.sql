-- ADR-0042: the derived vector index. Everything here can be deleted and rebuilt from the
-- canonical tables; nothing canonical refers to it.

-- what makes vectors comparable (immutable once written; the id is a hash of the parameters)
CREATE TABLE embedding_spaces (
    id               TEXT PRIMARY KEY,
    model            TEXT NOT NULL,
    model_sha256     TEXT NOT NULL,
    precision        TEXT NOT NULL,
    dimension        INTEGER NOT NULL CHECK (dimension BETWEEN 1 AND 4096),
    pooling          TEXT NOT NULL,
    prompt_template  TEXT NOT NULL,
    chunking_version TEXT NOT NULL,
    normalization    TEXT NOT NULL,
    created_at_us    INTEGER NOT NULL
) WITHOUT ROWID;

-- one row per (workspace, space); the single active row is the pointer that reindexing switches
CREATE TABLE embedding_space_state (
    workspace_id     TEXT NOT NULL REFERENCES workspaces(id),
    space_id         TEXT NOT NULL REFERENCES embedding_spaces(id),
    state            TEXT NOT NULL CHECK (state IN ('building', 'active', 'retired')),
    created_at_us    INTEGER NOT NULL,
    activated_at_us  INTEGER,
    PRIMARY KEY (workspace_id, space_id)
) WITHOUT ROWID;
CREATE UNIQUE INDEX idx_one_active_space ON embedding_space_state(workspace_id) WHERE state = 'active';

-- written in the transaction of the commit that makes the revision; run later by a worker
CREATE TABLE index_jobs (
    workspace_id  TEXT NOT NULL,
    memory_id     TEXT NOT NULL,
    revision      INTEGER NOT NULL,
    space_id      TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('pending', 'leased', 'done', 'dead')),
    attempts      INTEGER NOT NULL DEFAULT 0,
    not_before_us INTEGER NOT NULL DEFAULT 0,
    lease_owner   TEXT,
    lease_until_us INTEGER,
    error_code    TEXT,
    PRIMARY KEY (workspace_id, memory_id, revision, space_id)
) WITHOUT ROWID;
CREATE INDEX idx_jobs_due ON index_jobs(space_id, state, not_before_us);

-- float32 little endian; keyed by revision, so a vector of an old revision is recognisable
CREATE TABLE memory_vectors (
    workspace_id TEXT NOT NULL,
    memory_id    TEXT NOT NULL,
    revision     INTEGER NOT NULL,
    space_id     TEXT NOT NULL,
    chunk        INTEGER NOT NULL,
    vector       BLOB NOT NULL,
    PRIMARY KEY (workspace_id, memory_id, revision, space_id, chunk)
) WITHOUT ROWID;
CREATE INDEX idx_vectors_space ON memory_vectors(workspace_id, space_id, memory_id);
