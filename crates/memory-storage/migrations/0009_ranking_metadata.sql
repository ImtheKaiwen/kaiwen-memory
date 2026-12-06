-- ADR-0041: what ranking needs to know about a record before it may count it.
--   privacy     effective sharing label (0 local_only, 1 trusted_agents, 2 shareable), derived
--               from the append-only sharing_policy ledger, which stays authoritative
--   fts_tokens  token count of the indexed row; NULL = never ranked (not indexed, or redacted).
--               Filled for existing rows inside this migration's transaction.
ALTER TABLE current_state ADD COLUMN privacy INTEGER NOT NULL DEFAULT 0 CHECK (privacy IN (0, 1, 2));
ALTER TABLE current_state ADD COLUMN fts_tokens INTEGER;

UPDATE current_state SET privacy = COALESCE((
    SELECT CASE p.value WHEN 'shareable' THEN 2 WHEN 'trusted_agents' THEN 1 ELSE 0 END
    FROM sharing_policy p
    WHERE p.workspace_id = current_state.workspace_id AND p.subject_kind = 'label'
      AND p.subject = current_state.memory_id
    ORDER BY p.rev DESC LIMIT 1), 0);

-- same transaction as the ledger row, whoever writes it
CREATE TRIGGER state_privacy_follows_ledger AFTER INSERT ON sharing_policy
WHEN NEW.subject_kind = 'label'
BEGIN
    UPDATE current_state
    SET privacy = CASE NEW.value WHEN 'shareable' THEN 2 WHEN 'trusted_agents' THEN 1 ELSE 0 END
    WHERE workspace_id = NEW.workspace_id AND memory_id = NEW.subject;
END;

CREATE TRIGGER state_privacy_on_create AFTER INSERT ON current_state
BEGIN
    UPDATE current_state SET privacy = COALESCE((
        SELECT CASE p.value WHEN 'shareable' THEN 2 WHEN 'trusted_agents' THEN 1 ELSE 0 END
        FROM sharing_policy p
        WHERE p.workspace_id = NEW.workspace_id AND p.subject_kind = 'label'
          AND p.subject = NEW.memory_id
        ORDER BY p.rev DESC LIMIT 1), 0)
    WHERE rid = NEW.rid;
END;

CREATE INDEX idx_state_rank
    ON current_state(workspace_id, status, validity, privacy, project_id, fts_tokens);
