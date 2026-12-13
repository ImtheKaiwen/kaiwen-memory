-- 0019: authoritative consent registry and canonical logical operations (ADR-0052 part B).
-- Additive: two new tables; no existing table, index or query changes. Upgrade only.

-- One row per consent generation. At most one generation of a conversation is current. Only an
-- owner's command adds a row; a generation is revoked once and never comes back.
CREATE TABLE consent_grants (
    workspace_id     TEXT NOT NULL REFERENCES workspaces(id),
    principal_id     TEXT NOT NULL REFERENCES principals(id),
    client           TEXT NOT NULL,
    conversation_ref TEXT NOT NULL,
    generation       TEXT NOT NULL,
    can_capture      INTEGER NOT NULL CHECK (can_capture IN (0, 1)),
    can_read         INTEGER NOT NULL CHECK (can_read IN (0, 1)),
    granted_by       TEXT NOT NULL REFERENCES principals(id),
    granted_at_us    INTEGER NOT NULL,
    revoked_at_us    INTEGER,
    PRIMARY KEY (workspace_id, principal_id, client, conversation_ref, generation)
) WITHOUT ROWID;
CREATE UNIQUE INDEX idx_consent_generation ON consent_grants(generation);
CREATE UNIQUE INDEX idx_consent_current
    ON consent_grants(workspace_id, principal_id, client, conversation_ref)
    WHERE revoked_at_us IS NULL;
CREATE TRIGGER consent_no_delete BEFORE DELETE ON consent_grants
BEGIN SELECT RAISE(ABORT, 'consent history is permanent'); END;
CREATE TRIGGER consent_revoked_once BEFORE UPDATE ON consent_grants
WHEN OLD.revoked_at_us IS NOT NULL OR NEW.revoked_at_us IS NULL
  OR NEW.workspace_id IS NOT OLD.workspace_id OR NEW.principal_id IS NOT OLD.principal_id
  OR NEW.client IS NOT OLD.client OR NEW.conversation_ref IS NOT OLD.conversation_ref
  OR NEW.generation IS NOT OLD.generation OR NEW.can_capture IS NOT OLD.can_capture
  OR NEW.can_read IS NOT OLD.can_read OR NEW.granted_by IS NOT OLD.granted_by
  OR NEW.granted_at_us IS NOT OLD.granted_at_us
BEGIN SELECT RAISE(ABORT, 'a consent generation can only be revoked, once'); END;

-- One row per COMPLETED logical operation, written in the transaction of its result. The identity
-- is unique per workspace and principal whatever the conversation, session or generation, so none
-- of them can turn a used identity into a new write. Identities and a digest; never content.
CREATE TABLE logical_operations (
    workspace_id     TEXT NOT NULL,
    principal_id     TEXT NOT NULL,
    operation_id     TEXT NOT NULL CHECK (length(operation_id) = 32),
    tool             TEXT NOT NULL,
    client           TEXT NOT NULL,
    conversation_ref TEXT NOT NULL,
    session_id       TEXT NOT NULL,
    generation       TEXT NOT NULL,
    -- 'redacted' once the content it was computed from is redacted
    request_digest   TEXT NOT NULL,
    result_kind      TEXT NOT NULL CHECK (result_kind IN ('commit', 'checkpoint', 'event')),
    result_ref       TEXT NOT NULL,
    created_at_us    INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, principal_id, operation_id),
    FOREIGN KEY (workspace_id, session_id) REFERENCES sessions(workspace_id, id),
    FOREIGN KEY (workspace_id, principal_id, client, conversation_ref, generation)
        REFERENCES consent_grants(workspace_id, principal_id, client, conversation_ref, generation)
) WITHOUT ROWID;
CREATE INDEX idx_logical_operations_result
    ON logical_operations(workspace_id, result_kind, result_ref);
CREATE TRIGGER logical_operations_no_delete BEFORE DELETE ON logical_operations
BEGIN SELECT RAISE(ABORT, 'a logical operation identity is permanent'); END;
CREATE TRIGGER logical_operations_immutable BEFORE UPDATE ON logical_operations
WHEN NEW.request_digest IS NOT 'redacted'
  OR NEW.workspace_id IS NOT OLD.workspace_id OR NEW.principal_id IS NOT OLD.principal_id
  OR NEW.operation_id IS NOT OLD.operation_id OR NEW.tool IS NOT OLD.tool
  OR NEW.client IS NOT OLD.client OR NEW.conversation_ref IS NOT OLD.conversation_ref
  OR NEW.session_id IS NOT OLD.session_id OR NEW.generation IS NOT OLD.generation
  OR NEW.result_kind IS NOT OLD.result_kind OR NEW.result_ref IS NOT OLD.result_ref
  OR NEW.created_at_us IS NOT OLD.created_at_us
BEGIN SELECT RAISE(ABORT, 'logical_operations is immutable'); END;
