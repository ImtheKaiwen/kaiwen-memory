-- M5-H: as-of graph reads. The existing relation indexes are partial (only relations that are not
-- removed), so a query that must also see relations removed LATER than the commit asked about
-- could not use them and scanned the workspace. These two are not partial and end with
-- (kind, id), the order the traversal pages in, so one memory's relations come back in order
-- without a temporary sort. No data changes; costs one index entry per relation and direction.
CREATE INDEX idx_relations_asof_src ON relations(workspace_id, src_memory_id, kind, id);
CREATE INDEX idx_relations_asof_dst ON relations(workspace_id, dst_memory_id, kind, id);
