-- M5-I foundation (ADR-0054, Proposed): branch identity and branch-level grants. Tables only: no
-- existing table, index, trigger or query changes, and a vault without branch rows behaves exactly
-- as before. A branch holds identities and a base position, never memory content (a branch's own
-- records and commits come in a later slice), so nothing here needs a redaction purge yet.
--
-- `base_seq` is the main commit the branch forked from. It never changes: advancing main must not
-- change what an existing branch snapshot means. Names are unique per creator, not per workspace,
-- so creating a branch can never reveal that another principal's private branch exists.
CREATE TABLE branches (
    workspace_id  TEXT NOT NULL REFERENCES workspaces(id),
    id            TEXT NOT NULL,
    name          TEXT NOT NULL,
    base_seq      INTEGER NOT NULL CHECK (base_seq >= 0),
    created_by    TEXT NOT NULL REFERENCES principals(id),
    created_at_us INTEGER NOT NULL,
    state         TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'merged', 'abandoned')),
    abandoned_at_us INTEGER,
    PRIMARY KEY (workspace_id, id),
    UNIQUE (workspace_id, created_by, name),
    CHECK ((state = 'abandoned') = (abandoned_at_us IS NOT NULL) OR state = 'merged')
) WITHOUT ROWID;

CREATE TABLE branch_grants (
    workspace_id  TEXT NOT NULL,
    branch_id     TEXT NOT NULL,
    principal_id  TEXT NOT NULL REFERENCES principals(id),
    granted_by    TEXT NOT NULL REFERENCES principals(id),
    granted_at_us INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, branch_id, principal_id),
    FOREIGN KEY (workspace_id, branch_id) REFERENCES branches(workspace_id, id)
) WITHOUT ROWID;
CREATE INDEX idx_branch_grants_principal ON branch_grants(principal_id, workspace_id);

CREATE TRIGGER branches_identity_immutable
BEFORE UPDATE OF workspace_id, id, name, base_seq, created_by, created_at_us ON branches
BEGIN SELECT RAISE(ABORT, 'branch identity and base are immutable'); END;
-- a branch is never deleted physically (an abandoned branch stays inside the redaction inventory
-- until an explicit, authorized removal exists), and only an open branch can change state
CREATE TRIGGER branches_never_deleted BEFORE DELETE ON branches
BEGIN SELECT RAISE(ABORT, 'a branch is never deleted physically'); END;
CREATE TRIGGER branches_state_forward_only BEFORE UPDATE OF state ON branches
WHEN OLD.state <> 'open'
BEGIN SELECT RAISE(ABORT, 'a closed branch cannot change state'); END;
