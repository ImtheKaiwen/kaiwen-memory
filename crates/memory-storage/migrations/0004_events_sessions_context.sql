-- Migration 4 (M3): durable event inbox, transcript cursors, sessions, checkpoints, context
-- receipts and the sharing policy ledger. Existing tables are not modified.
--
-- Acknowledgement levels are separate facts:
--   accepted  the event row is committed (state 'accepted'); nothing else has happened
--   processed the processor ran; state change and any memory commit are ONE transaction
--   committed processed_commit_seq names the structured-memory commit, if one was made

CREATE TABLE events (
    workspace_id        TEXT NOT NULL REFERENCES workspaces(id),
    id                  TEXT NOT NULL,
    principal_id        TEXT NOT NULL REFERENCES principals(id),
    project_id          TEXT,
    session_id          TEXT,
    protocol            TEXT NOT NULL,
    event_type          TEXT NOT NULL,
    client_type         TEXT NOT NULL,
    client_version      TEXT,
    event_ts            TEXT NOT NULL,
    ingested_at_us      INTEGER NOT NULL,
    source_kind         TEXT NOT NULL,
    source_ref          TEXT NOT NULL,
    source_offset       INTEGER,
    privacy             TEXT NOT NULL CHECK (privacy IN ('local_only', 'trusted_agents', 'shareable')),
    idempotency_key     TEXT NOT NULL,
    payload_sha256      TEXT NOT NULL,
    -- NULL only after retention purged the payload of a finished event (the tombstone keeps
    -- identity and digest so a retry is still recognised).
    payload_json        TEXT,
    state               TEXT NOT NULL CHECK (state IN ('accepted', 'processing', 'processed', 'quarantined', 'rejected')),
    attempts            INTEGER NOT NULL DEFAULT 0,
    reason              TEXT,
    processed_commit_seq INTEGER,
    updated_at_us       INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, principal_id, idempotency_key),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects(workspace_id, id),
    FOREIGN KEY (workspace_id, processed_commit_seq) REFERENCES commits(workspace_id, seq)
);
CREATE INDEX idx_events_state ON events(state, ingested_at_us);
CREATE INDEX idx_events_list ON events(workspace_id, principal_id, state);
CREATE INDEX idx_events_session ON events(workspace_id, session_id, ingested_at_us);

CREATE TABLE capture_cursors (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    principal_id TEXT NOT NULL REFERENCES principals(id),
    source_key   TEXT NOT NULL,
    byte_offset  INTEGER NOT NULL,
    head_sha256  TEXT NOT NULL,
    tail_sha256  TEXT NOT NULL,
    file_born    TEXT NOT NULL,
    generation   INTEGER NOT NULL,
    skipping     INTEGER NOT NULL CHECK (skipping IN (0, 1)),
    updated_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, principal_id, source_key)
) WITHOUT ROWID;

CREATE TABLE sessions (
    workspace_id    TEXT NOT NULL REFERENCES workspaces(id),
    id              TEXT NOT NULL,
    principal_id    TEXT NOT NULL REFERENCES principals(id),
    project_id      TEXT,
    client_type     TEXT NOT NULL,
    state           TEXT NOT NULL CHECK (state IN ('active', 'completed', 'interrupted')),
    revision        INTEGER NOT NULL CHECK (revision >= 1),
    epoch           INTEGER NOT NULL CHECK (epoch >= 0),
    -- messages/tool results processed since the last checkpoint
    unsaved_events  INTEGER NOT NULL DEFAULT 0,
    checkpoint_requested INTEGER NOT NULL DEFAULT 0 CHECK (checkpoint_requested IN (0, 1)),
    created_at_us   INTEGER NOT NULL,
    last_activity_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, project_id) REFERENCES projects(workspace_id, id)
) WITHOUT ROWID;

CREATE TABLE checkpoints (
    workspace_id      TEXT NOT NULL,
    id                TEXT NOT NULL,
    session_id        TEXT NOT NULL,
    principal_id      TEXT NOT NULL REFERENCES principals(id),
    project_id        TEXT,
    number            INTEGER NOT NULL CHECK (number >= 1),
    session_revision  INTEGER NOT NULL,
    memory_commit_seq INTEGER NOT NULL,
    trigger_kind      TEXT NOT NULL,
    privacy           TEXT NOT NULL CHECK (privacy IN ('local_only', 'trusted_agents', 'shareable')),
    digest_sha256     TEXT NOT NULL,
    body_json         TEXT NOT NULL,
    created_at_us     INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, session_id, number),
    FOREIGN KEY (workspace_id, session_id) REFERENCES sessions(workspace_id, id)
) WITHOUT ROWID;

-- Append-only sharing policy ledger. The workspace policy revision is MAX(rev); the latest row of a
-- (subject_kind, subject) wins. Anything without a row is the most restrictive value.
CREATE TABLE sharing_policy (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    rev          INTEGER NOT NULL CHECK (rev >= 1),
    subject_kind TEXT NOT NULL CHECK (subject_kind IN ('provider', 'binding', 'label')),
    subject      TEXT NOT NULL,
    value        TEXT NOT NULL,
    changed_by   TEXT NOT NULL REFERENCES principals(id),
    changed_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, rev)
) WITHOUT ROWID;
CREATE INDEX idx_policy_subject ON sharing_policy(workspace_id, subject_kind, subject, rev);

-- Context receipts reference immutable revisions; they never store rendered context or query text.
CREATE TABLE context_receipts (
    workspace_id  TEXT NOT NULL REFERENCES workspaces(id),
    id            TEXT NOT NULL,
    principal_id  TEXT NOT NULL REFERENCES principals(id),
    session_id    TEXT NOT NULL,
    epoch         INTEGER NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('compiled', 'dispatched', 'confirmed', 'unknown')),
    created_at_us INTEGER NOT NULL,
    receipt_json  TEXT NOT NULL,
    PRIMARY KEY (workspace_id, id),
    FOREIGN KEY (workspace_id, session_id) REFERENCES sessions(workspace_id, id)
) WITHOUT ROWID;
CREATE INDEX idx_receipts_session ON context_receipts(workspace_id, session_id, created_at_us);

CREATE TRIGGER events_identity_immutable BEFORE UPDATE OF workspace_id, id, principal_id, idempotency_key, payload_sha256, event_type, ingested_at_us ON events
BEGIN SELECT RAISE(ABORT, 'event identity is immutable'); END;
CREATE TRIGGER events_no_delete BEFORE DELETE ON events BEGIN SELECT RAISE(ABORT, 'events are never deleted'); END;
CREATE TRIGGER events_terminal BEFORE UPDATE OF state ON events WHEN OLD.state IN ('processed', 'rejected')
BEGIN SELECT RAISE(ABORT, 'terminal event state'); END;
CREATE TRIGGER checkpoints_immutable_update BEFORE UPDATE ON checkpoints BEGIN SELECT RAISE(ABORT, 'checkpoints is immutable'); END;
CREATE TRIGGER checkpoints_immutable_delete BEFORE DELETE ON checkpoints BEGIN SELECT RAISE(ABORT, 'checkpoints is immutable'); END;
CREATE TRIGGER policy_immutable_update BEFORE UPDATE ON sharing_policy BEGIN SELECT RAISE(ABORT, 'sharing_policy is append-only'); END;
CREATE TRIGGER policy_immutable_delete BEFORE DELETE ON sharing_policy BEGIN SELECT RAISE(ABORT, 'sharing_policy is append-only'); END;
CREATE TRIGGER receipts_body_immutable BEFORE UPDATE OF receipt_json, principal_id, session_id, epoch ON context_receipts
BEGIN SELECT RAISE(ABORT, 'receipt body is immutable'); END;
