-- Migration 8 (M4-R5, ADR-0039): statements selected from captured user messages. A candidate is
-- not a memory: nothing searches or shares this table. Its text is kept only while it waits for the
-- owner; promotion, rejection, expiry and redaction remove it.

CREATE TABLE memory_candidates (
    workspace_id  TEXT NOT NULL REFERENCES workspaces(id),
    id            TEXT NOT NULL,
    event_id      TEXT NOT NULL,
    session_id    TEXT NOT NULL,
    principal_id  TEXT NOT NULL REFERENCES principals(id),
    project_id    TEXT NOT NULL,
    span_start    INTEGER NOT NULL,
    span_end      INTEGER NOT NULL,
    text          TEXT,
    kind          TEXT NOT NULL,
    label         TEXT NOT NULL,
    rule          TEXT NOT NULL,
    generator     TEXT NOT NULL,
    rules_version TEXT NOT NULL,
    class         TEXT NOT NULL CHECK (class IN ('promote', 'review')),
    state         TEXT NOT NULL CHECK (state IN ('pending', 'promoted', 'rejected', 'expired', 'duplicate', 'purged')),
    reason        TEXT,
    memory_id     TEXT,
    created_at_us INTEGER NOT NULL,
    expires_at_us INTEGER NOT NULL,
    updated_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, id),
    CHECK (text IS NULL OR state = 'pending'),
    FOREIGN KEY (workspace_id, event_id) REFERENCES events(workspace_id, id),
    FOREIGN KEY (workspace_id, session_id) REFERENCES sessions(workspace_id, id),
    FOREIGN KEY (workspace_id, memory_id) REFERENCES memories(workspace_id, id)
) WITHOUT ROWID;
CREATE INDEX idx_candidates_state ON memory_candidates(workspace_id, state, created_at_us);
CREATE INDEX idx_candidates_event ON memory_candidates(workspace_id, event_id);

CREATE TRIGGER candidates_not_into_purged BEFORE INSERT ON memory_candidates
WHEN EXISTS (SELECT 1 FROM purged_sessions p WHERE p.workspace_id = NEW.workspace_id AND p.session_id = NEW.session_id)
BEGIN SELECT RAISE(ABORT, 'session was purged'); END;

-- only a waiting candidate changes, except that redaction may close any of them
CREATE TRIGGER candidates_only_pending_resolves BEFORE UPDATE ON memory_candidates
WHEN OLD.state <> 'pending' AND NEW.state <> 'purged'
BEGIN SELECT RAISE(ABORT, 'a resolved candidate is final'); END;
