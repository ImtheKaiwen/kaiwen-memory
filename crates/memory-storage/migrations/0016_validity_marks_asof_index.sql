-- M5-H: validity as of a commit. The existing mark indexes are partial (only marks that are not
-- cleared), so a query that must also see marks cleared LATER than the commit asked about could
-- not use them. This index is not partial. No data changes.
CREATE INDEX idx_marks_asof ON validity_marks(workspace_id, memory_id, created_commit_seq);
