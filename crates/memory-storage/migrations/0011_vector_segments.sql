-- ADR-0045 (M5-E): coverage metadata and generations for derived vector segments.
-- Everything here is derived or metadata about derived data; nothing canonical refers to it.

-- the number of chunk vectors a (record, revision, space) was stored with, so a missing chunk
-- can be told from a short record. Existing rows are backfilled with the count observed now: a
-- loss that happened before this migration cannot be detected.
ALTER TABLE memory_vectors ADD COLUMN chunk_count INTEGER NOT NULL DEFAULT 0;
UPDATE memory_vectors SET chunk_count = (
    SELECT COUNT(*) FROM memory_vectors m
    WHERE m.workspace_id = memory_vectors.workspace_id AND m.memory_id = memory_vectors.memory_id
      AND m.revision = memory_vectors.revision AND m.space_id = memory_vectors.space_id
);

-- A durable generation per (workspace, space), advanced by triggers in the very transaction that
-- changes any vector row, so that a derived segment built at generation g is valid exactly while
-- the generation is still g. The epoch is random and is rotated by restore, so that a segment of
-- another database lineage can never match.
CREATE TABLE vector_generations (
    workspace_id TEXT NOT NULL,
    space_id     TEXT NOT NULL,
    generation   INTEGER NOT NULL,
    epoch        TEXT NOT NULL,
    PRIMARY KEY (workspace_id, space_id)
) WITHOUT ROWID;
INSERT INTO vector_generations(workspace_id, space_id, generation, epoch)
    SELECT workspace_id, space_id, 1, lower(hex(randomblob(16))) FROM memory_vectors GROUP BY workspace_id, space_id;

CREATE TRIGGER trg_vectors_gen_insert AFTER INSERT ON memory_vectors BEGIN
    INSERT INTO vector_generations(workspace_id, space_id, generation, epoch)
        VALUES (NEW.workspace_id, NEW.space_id, 1, lower(hex(randomblob(16))))
        ON CONFLICT(workspace_id, space_id) DO UPDATE SET generation = generation + 1;
END;
CREATE TRIGGER trg_vectors_gen_delete AFTER DELETE ON memory_vectors BEGIN
    INSERT INTO vector_generations(workspace_id, space_id, generation, epoch)
        VALUES (OLD.workspace_id, OLD.space_id, 1, lower(hex(randomblob(16))))
        ON CONFLICT(workspace_id, space_id) DO UPDATE SET generation = generation + 1;
END;
CREATE TRIGGER trg_vectors_gen_update AFTER UPDATE ON memory_vectors BEGIN
    INSERT INTO vector_generations(workspace_id, space_id, generation, epoch)
        VALUES (NEW.workspace_id, NEW.space_id, 1, lower(hex(randomblob(16))))
        ON CONFLICT(workspace_id, space_id) DO UPDATE SET generation = generation + 1;
END;

-- Purge obligations: every transaction that deletes vectors because a record must not be retained
-- (archive, redaction, clearing a space) advances the workspace's counter IN THAT TRANSACTION. A
-- purge may be acknowledged only after the derived segments of the workspace have been retired up
-- to the committed counter (the store tracks that per process and re-derives it at every open,
-- where all segment files are deleted).
CREATE TABLE derived_purge_seq (
    workspace_id TEXT NOT NULL PRIMARY KEY,
    seq          INTEGER NOT NULL
) WITHOUT ROWID;

-- compact eligibility, revision and identifier metadata: a covering index over exactly the columns
-- the eligibility predicate and the segment check read, so that a request touches index pages
-- (about 100 bytes per record) and not the wide current_state rows
CREATE INDEX idx_current_compact ON current_state(
    workspace_id, status, privacy, project_id, validity, rid, rev, commit_seq, memory_id, fts_tokens);
