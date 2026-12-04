-- Migration 7 (M4-R4, ADR-0033): owner redaction of immutable history and authoritative
-- re-ingestion prevention. History stays immutable except for text replaced by the fixed marker,
-- for rows named in the ledger, inside the one transaction in which a ledger entry is 'applying'.

CREATE TABLE redactions (
    id           TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    redacted_by  TEXT NOT NULL REFERENCES principals(id),
    at_us        INTEGER NOT NULL,
    state        TEXT NOT NULL CHECK (state IN ('applying', 'applied')),
    -- identifiers only: never content, names or content digests
    spec_json    TEXT NOT NULL
) WITHOUT ROWID;
CREATE TRIGGER redactions_no_delete BEFORE DELETE ON redactions
BEGIN SELECT RAISE(ABORT, 'redaction records are permanent'); END;
CREATE TRIGGER redactions_only_finish BEFORE UPDATE ON redactions
WHEN NOT (OLD.state = 'applying' AND NEW.state = 'applied' AND NEW.id = OLD.id AND NEW.workspace_id = OLD.workspace_id
          AND NEW.redacted_by = OLD.redacted_by AND NEW.at_us = OLD.at_us AND NEW.spec_json = OLD.spec_json)
BEGIN SELECT RAISE(ABORT, 'redaction records are immutable'); END;

CREATE TABLE redaction_targets (
    redaction_id TEXT NOT NULL REFERENCES redactions(id),
    workspace_id TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('memory', 'event', 'checkpoint', 'commit', 'operation', 'tag')),
    ref          TEXT NOT NULL,
    PRIMARY KEY (redaction_id, kind, ref)
) WITHOUT ROWID;
CREATE INDEX idx_redaction_target ON redaction_targets(workspace_id, kind, ref);
CREATE TRIGGER redaction_targets_no_delete BEFORE DELETE ON redaction_targets
BEGIN SELECT RAISE(ABORT, 'redaction records are permanent'); END;
CREATE TRIGGER redaction_targets_no_update BEFORE UPDATE ON redaction_targets
BEGIN SELECT RAISE(ABORT, 'redaction records are immutable'); END;
CREATE TRIGGER redaction_targets_only_while_applying BEFORE INSERT ON redaction_targets
WHEN NOT EXISTS (SELECT 1 FROM redactions r WHERE r.id = NEW.redaction_id AND r.state = 'applying')
BEGIN SELECT RAISE(ABORT, 'redaction records are immutable'); END;

-- what is being redacted right now
CREATE VIEW redacting AS
    SELECT t.workspace_id, t.kind, t.ref FROM redaction_targets t
    JOIN redactions r ON r.id = t.redaction_id WHERE r.state = 'applying';

DROP TRIGGER revisions_immutable_update;
CREATE TRIGGER revisions_immutable_update BEFORE UPDATE ON memory_revisions
WHEN NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'memory' AND x.ref = OLD.memory_id)
          AND NEW.title = '[redacted]' AND NEW.content = '[redacted]'
          AND NEW.workspace_id = OLD.workspace_id AND NEW.memory_id = OLD.memory_id AND NEW.rev = OLD.rev
          AND NEW.commit_seq = OLD.commit_seq AND NEW.project_id IS OLD.project_id AND NEW.kind = OLD.kind
          AND NEW.status = OLD.status AND NEW.importance = OLD.importance AND NEW.pinned = OLD.pinned
          AND NEW.verification = OLD.verification AND NEW.source_kind = OLD.source_kind
          AND NEW.valid_from IS OLD.valid_from AND NEW.valid_to IS OLD.valid_to
          AND NEW.author_principal = OLD.author_principal AND NEW.recorded_at_us = OLD.recorded_at_us)
BEGIN SELECT RAISE(ABORT, 'memory_revisions is immutable'); END;

DROP TRIGGER commits_immutable_update;
CREATE TRIGGER commits_immutable_update BEFORE UPDATE ON commits
WHEN NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'commit' AND x.ref = CAST(OLD.seq AS TEXT))
          AND NEW.message = '[redacted]'
          AND NEW.workspace_id = OLD.workspace_id AND NEW.seq = OLD.seq AND NEW.commit_id = OLD.commit_id
          AND NEW.parent_seq IS OLD.parent_seq AND NEW.principal_id = OLD.principal_id AND NEW.created_at_us = OLD.created_at_us)
BEGIN SELECT RAISE(ABORT, 'commits is immutable'); END;

DROP TRIGGER events_immutable_update;
CREATE TRIGGER events_immutable_update BEFORE UPDATE ON commit_events
WHEN NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'commit' AND x.ref = CAST(OLD.commit_seq AS TEXT))
          AND NEW.workspace_id = OLD.workspace_id AND NEW.commit_seq = OLD.commit_seq AND NEW.ord = OLD.ord
          AND NEW.kind = OLD.kind AND NEW.ref_id = OLD.ref_id AND NEW.memory_id IS OLD.memory_id)
BEGIN SELECT RAISE(ABORT, 'commit_events is immutable'); END;

DROP TRIGGER operations_immutable_update;
CREATE TRIGGER operations_immutable_update BEFORE UPDATE ON operations
WHEN NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'operation'
                  AND x.ref = OLD.principal_id || '/' || OLD.idempotency_key)
          AND NEW.request_digest = 'redacted'
          AND NEW.workspace_id = OLD.workspace_id AND NEW.principal_id = OLD.principal_id
          AND NEW.idempotency_key = OLD.idempotency_key AND NEW.created_at_us = OLD.created_at_us)
BEGIN SELECT RAISE(ABORT, 'operations is immutable'); END;

DROP TRIGGER evidence_guard_update;
CREATE TRIGGER evidence_guard_update BEFORE UPDATE ON evidence
WHEN (OLD.state = 'rejected' OR NEW.id <> OLD.id OR NEW.workspace_id <> OLD.workspace_id OR NEW.memory_id <> OLD.memory_id
  OR NEW.memory_rev <> OLD.memory_rev OR NEW.kind <> OLD.kind OR NEW.reference <> OLD.reference
  OR NEW.digest_sha256 IS NOT OLD.digest_sha256 OR NEW.note IS NOT OLD.note OR NEW.source_kind <> OLD.source_kind
  OR NEW.author_principal <> OLD.author_principal OR NEW.created_at_us <> OLD.created_at_us OR NEW.commit_seq <> OLD.commit_seq)
 AND NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'memory' AND x.ref = OLD.memory_id)
  AND NEW.id = OLD.id AND NEW.workspace_id = OLD.workspace_id AND NEW.memory_id = OLD.memory_id AND NEW.memory_rev = OLD.memory_rev
  AND NEW.kind = OLD.kind AND NEW.state = OLD.state AND NEW.source_kind = OLD.source_kind AND NEW.digest_sha256 IS NULL
  AND NEW.author_principal = OLD.author_principal AND NEW.created_at_us = OLD.created_at_us AND NEW.commit_seq = OLD.commit_seq)
BEGIN SELECT RAISE(ABORT, 'evidence is immutable except its verification state (rejected is terminal)'); END;

DROP TRIGGER marks_guard_update;
CREATE TRIGGER marks_guard_update BEFORE UPDATE ON validity_marks
WHEN (OLD.cleared_commit_seq IS NOT NULL OR NEW.id <> OLD.id OR NEW.memory_id <> OLD.memory_id OR NEW.kind <> OLD.kind
  OR NEW.reason <> OLD.reason OR NEW.depth <> OLD.depth OR NEW.path_json <> OLD.path_json OR NEW.created_commit_seq <> OLD.created_commit_seq)
 AND NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'memory'
                  AND (x.ref = OLD.memory_id OR x.ref = OLD.trigger_memory_id))
  AND NEW.id = OLD.id AND NEW.memory_id = OLD.memory_id AND NEW.kind = OLD.kind AND NEW.depth = OLD.depth
  AND NEW.path_json = OLD.path_json AND NEW.created_commit_seq = OLD.created_commit_seq
  AND NEW.cleared_commit_seq IS OLD.cleared_commit_seq)
BEGIN SELECT RAISE(ABORT, 'validity marks are append-only: only the clearing may be recorded, once'); END;

DROP TRIGGER tags_immutable_update;
CREATE TRIGGER tags_immutable_update BEFORE UPDATE ON tags
WHEN NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'tag'
                  AND x.ref = CAST(OLD.commit_seq AS TEXT) || '/' || CAST(OLD.created_at_us AS TEXT))
          AND NEW.name LIKE 'redacted-%' AND NEW.message = '[redacted]'
          AND NEW.workspace_id = OLD.workspace_id AND NEW.commit_seq = OLD.commit_seq
          AND NEW.created_by = OLD.created_by AND NEW.created_at_us = OLD.created_at_us)
BEGIN SELECT RAISE(ABORT, 'tags are immutable'); END;

-- a content digest of destroyed text would let short texts be guessed: it goes too
DROP TRIGGER events_identity_immutable;
CREATE TRIGGER events_identity_immutable BEFORE UPDATE OF workspace_id, id, principal_id, idempotency_key, payload_sha256, event_type, ingested_at_us ON events
WHEN NOT (EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'event' AND x.ref = OLD.id)
          AND NEW.payload_sha256 = '' AND NEW.workspace_id = OLD.workspace_id AND NEW.id = OLD.id
          AND NEW.principal_id = OLD.principal_id AND NEW.idempotency_key = OLD.idempotency_key
          AND NEW.event_type = OLD.event_type AND NEW.ingested_at_us = OLD.ingested_at_us)
BEGIN SELECT RAISE(ABORT, 'event identity is immutable'); END;

DROP TRIGGER checkpoints_immutable_update;
CREATE TRIGGER checkpoints_immutable_update BEFORE UPDATE ON checkpoints
WHEN NOT EXISTS (SELECT 1 FROM redacting x WHERE x.workspace_id = OLD.workspace_id AND x.kind = 'checkpoint' AND x.ref = OLD.id)
BEGIN SELECT RAISE(ABORT, 'checkpoints is immutable'); END;

-- a redacted memory takes no further revision, revert or evidence
CREATE TRIGGER revisions_not_after_redaction BEFORE INSERT ON memory_revisions
WHEN EXISTS (SELECT 1 FROM redaction_targets t WHERE t.workspace_id = NEW.workspace_id AND t.kind = 'memory' AND t.ref = NEW.memory_id)
BEGIN SELECT RAISE(ABORT, 'memory was redacted'); END;
CREATE TRIGGER evidence_not_after_redaction BEFORE INSERT ON evidence
WHEN EXISTS (SELECT 1 FROM redaction_targets t WHERE t.workspace_id = NEW.workspace_id AND t.kind = 'memory' AND t.ref = NEW.memory_id)
BEGIN SELECT RAISE(ABORT, 'memory was redacted'); END;

-- nothing new may cite a purged session or its events
CREATE TRIGGER evidence_not_from_purged BEFORE INSERT ON evidence
WHEN EXISTS (SELECT 1 FROM purged_sessions p WHERE p.workspace_id = NEW.workspace_id AND NEW.reference = 'session:' || p.session_id)
  OR EXISTS (SELECT 1 FROM events e JOIN purged_sessions p ON p.workspace_id = e.workspace_id AND p.session_id = e.session_id
             WHERE e.workspace_id = NEW.workspace_id AND NEW.reference = 'event:' || e.id)
BEGIN SELECT RAISE(ABORT, 'session was purged'); END;

-- The client conversation a session belongs to, as an opaque digest supplied by the adapter.
ALTER TABLE sessions ADD COLUMN conversation_ref TEXT;
CREATE INDEX idx_sessions_conversation ON sessions(workspace_id, conversation_ref);
CREATE TABLE blocked_conversations (
    workspace_id     TEXT NOT NULL REFERENCES workspaces(id),
    conversation_ref TEXT NOT NULL,
    blocked_at_us    INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, conversation_ref)
) WITHOUT ROWID;
CREATE TRIGGER blocked_no_delete BEFORE DELETE ON blocked_conversations
BEGIN SELECT RAISE(ABORT, 'purge records are permanent'); END;
CREATE TRIGGER sessions_not_for_blocked BEFORE INSERT ON sessions
WHEN EXISTS (SELECT 1 FROM blocked_conversations b WHERE b.workspace_id = NEW.workspace_id AND b.conversation_ref = NEW.conversation_ref)
BEGIN SELECT RAISE(ABORT, 'conversation was purged'); END;
