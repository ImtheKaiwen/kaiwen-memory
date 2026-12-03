-- Migration 6 (M4-R2): owner purge of one session's captured content. Event identities and digests
-- stay (so a retry is still recognised); payloads and checkpoint text go.

CREATE TABLE purged_sessions (
    workspace_id TEXT NOT NULL,
    session_id   TEXT NOT NULL,
    purged_by    TEXT NOT NULL REFERENCES principals(id),
    purged_at_us INTEGER NOT NULL,
    events       INTEGER NOT NULL,
    checkpoints  INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, session_id),
    FOREIGN KEY (workspace_id, session_id) REFERENCES sessions(workspace_id, id)
) WITHOUT ROWID;

CREATE TRIGGER purged_immutable_delete BEFORE DELETE ON purged_sessions
BEGIN SELECT RAISE(ABORT, 'purge records are permanent'); END;

-- nothing comes back into a purged session
CREATE TRIGGER events_not_into_purged BEFORE INSERT ON events
WHEN EXISTS (SELECT 1 FROM purged_sessions p WHERE p.workspace_id = NEW.workspace_id AND p.session_id = NEW.session_id)
BEGIN SELECT RAISE(ABORT, 'session was purged'); END;
CREATE TRIGGER checkpoints_not_into_purged BEFORE INSERT ON checkpoints
WHEN EXISTS (SELECT 1 FROM purged_sessions p WHERE p.workspace_id = NEW.workspace_id AND p.session_id = NEW.session_id)
BEGIN SELECT RAISE(ABORT, 'session was purged'); END;

-- checkpoints stay immutable, except for blanking those of a purged session
DROP TRIGGER checkpoints_immutable_update;
CREATE TRIGGER checkpoints_immutable_update BEFORE UPDATE ON checkpoints
WHEN NOT EXISTS (SELECT 1 FROM purged_sessions p WHERE p.workspace_id = OLD.workspace_id AND p.session_id = OLD.session_id)
BEGIN SELECT RAISE(ABORT, 'checkpoints is immutable'); END;
