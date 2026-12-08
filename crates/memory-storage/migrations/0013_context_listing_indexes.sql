-- M5-E: context compilation lists pinned records, and records of one kind, newest first. These
-- indexes give both in order, so that no pass over every permitted record and no temporary sort is
-- needed. Both are partial: only active records are ever listed. No data changes.
CREATE INDEX idx_current_pinned ON current_state(workspace_id, updated_at_us DESC, memory_id)
    WHERE status = 'active' AND pinned = 1;
CREATE INDEX idx_current_kind ON current_state(
    workspace_id, kind, updated_at_us DESC, memory_id, privacy, project_id)
    WHERE status = 'active';
