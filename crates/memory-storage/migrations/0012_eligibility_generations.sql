-- ADR-0046 (M5-E eligibility slice): a canonical generation per workspace, advanced by triggers in
-- the very transaction that changes any input of the eligibility decision, so that a derived,
-- in-memory materialization built at generation g is valid exactly while the generation is g.
--
-- Inputs of the decision (see rank::eligible_rows): the columns of current_state listed below and
-- the live dependency relations. Principals, grants and policies are NOT inputs: they are turned
-- into the request scope by the service layer before the store is called.
CREATE TABLE eligibility_generations (
    workspace_id TEXT NOT NULL PRIMARY KEY,
    generation   INTEGER NOT NULL
) WITHOUT ROWID;
INSERT INTO eligibility_generations(workspace_id, generation)
    SELECT workspace_id, 1 FROM (SELECT workspace_id FROM current_state UNION SELECT workspace_id FROM relations);

CREATE TRIGGER trg_elig_state_insert AFTER INSERT ON current_state BEGIN
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (NEW.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
END;
CREATE TRIGGER trg_elig_state_delete AFTER DELETE ON current_state BEGIN
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (OLD.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
END;
CREATE TRIGGER trg_elig_state_update AFTER UPDATE OF
    workspace_id, memory_id, rid, status, privacy, project_id, validity, fts_tokens, rev, commit_seq
    ON current_state BEGIN
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (NEW.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (OLD.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
END;

CREATE TRIGGER trg_elig_rel_insert AFTER INSERT ON relations BEGIN
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (NEW.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
END;
CREATE TRIGGER trg_elig_rel_delete AFTER DELETE ON relations BEGIN
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (OLD.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
END;
CREATE TRIGGER trg_elig_rel_update AFTER UPDATE OF
    workspace_id, kind, src_memory_id, dst_memory_id, removed_commit_seq
    ON relations BEGIN
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (NEW.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
    INSERT INTO eligibility_generations(workspace_id, generation) VALUES (OLD.workspace_id, 1)
        ON CONFLICT(workspace_id) DO UPDATE SET generation = generation + 1;
END;
