-- 0020: restore lineage identity, ledger-anchor events and retired operation identities (ADR-0053).
-- Additive: three new tables; no existing table, index or query changes. Upgrade only. The
-- migration creates no identity: start-up records a 'legacy' lineage for a vault that has none,
-- so migration, identity, anchor establishment and authority selection stay distinguishable.

-- Every lineage this database descends from, and its own (meta 'lineage_id' names the current
-- one). A restore copies its reference's rows and adds the child. Immutable.
CREATE TABLE vault_lineage (
    lineage_id        TEXT PRIMARY KEY,
    instance_id       TEXT NOT NULL UNIQUE,
    parent_lineage_id TEXT,
    source_seq        INTEGER,
    source_head       TEXT,
    origin            TEXT NOT NULL CHECK (origin IN ('init', 'restore', 'legacy')),
    created_at_us     INTEGER NOT NULL,
    CHECK ((origin = 'restore') = (parent_lineage_id IS NOT NULL AND source_seq IS NOT NULL
                                   AND source_head IS NOT NULL))
) WITHOUT ROWID;
CREATE TRIGGER vault_lineage_no_update BEFORE UPDATE ON vault_lineage
BEGIN SELECT RAISE(ABORT, 'lineage records are immutable'); END;
CREATE TRIGGER vault_lineage_no_delete BEFORE DELETE ON vault_lineage
BEGIN SELECT RAISE(ABORT, 'lineage records are immutable'); END;

-- The database mirror of the anchor transitions the ledger records (establishment, loss repair,
-- degradation, extra locations, adoption, authority selection). Append-only.
CREATE TABLE anchor_events (
    n           INTEGER PRIMARY KEY AUTOINCREMENT,
    lineage_id  TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('established', 'reestablished', 'degraded',
                                              'location', 'adopted', 'selected')),
    anchor_id   TEXT NOT NULL,
    location    TEXT,
    ledger_seq  INTEGER NOT NULL,
    ledger_head TEXT NOT NULL,
    at_us       INTEGER NOT NULL
);
CREATE UNIQUE INDEX idx_anchor_events_once
    ON anchor_events(lineage_id, kind, anchor_id, ledger_seq, ledger_head);
CREATE TRIGGER anchor_events_no_update BEFORE UPDATE ON anchor_events
BEGIN SELECT RAISE(ABORT, 'anchor events are permanent'); END;
CREATE TRIGGER anchor_events_no_delete BEFORE DELETE ON anchor_events
BEGIN SELECT RAISE(ABORT, 'anchor events are permanent'); END;

-- Logical operation identities completed in another lineage (the reference of a restore, the
-- superseded authority of an adoption) that this database has no record of. Such an identity is
-- refused, never a fresh write. Identifiers only. Permanent.
CREATE TABLE operation_tombstones (
    workspace_id      TEXT NOT NULL,
    principal_id      TEXT NOT NULL,
    operation_id      TEXT NOT NULL,
    source_lineage_id TEXT NOT NULL,
    at_us             INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, principal_id, operation_id)
) WITHOUT ROWID;
CREATE TRIGGER operation_tombstones_no_update BEFORE UPDATE ON operation_tombstones
BEGIN SELECT RAISE(ABORT, 'a retired operation identity is permanent'); END;
CREATE TRIGGER operation_tombstones_no_delete BEFORE DELETE ON operation_tombstones
BEGIN SELECT RAISE(ABORT, 'a retired operation identity is permanent'); END;
