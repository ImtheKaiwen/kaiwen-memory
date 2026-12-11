//! M5-I foundation (ADR-0054, Proposed): storage of branch identity and grants. Runs on the
//! store's writer (one transaction per command); reads use the reader pool. No record content.

use crate::migrate::db_err;
use crate::write::map_write;
use memory_core::StoreError;
use memory_core::branch::{Branch, BranchCommand, BranchOutcome, BranchState};
use memory_core::store::WriteOutcome;
use rusqlite::{Connection, OptionalExtension, Row, params};

const COLS: &str =
    "workspace_id, id, name, base_seq, created_by, created_at_us, state, abandoned_at_us";

fn row(r: &Row) -> rusqlite::Result<Branch> {
    let state: String = r.get(6)?;
    Ok(Branch {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        name: r.get(2)?,
        base_seq: r.get::<_, i64>(3)? as u64,
        created_by: r.get(4)?,
        created_at_us: r.get(5)?,
        state: BranchState::parse(&state).unwrap_or(BranchState::Abandoned),
        abandoned_at_us: r.get(7)?,
    })
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Option<Branch>, StoreError> {
    c.query_row(
        &format!("SELECT {COLS} FROM branches WHERE workspace_id = ?1 AND id = ?2"),
        params![ws, id],
        row,
    )
    .optional()
    .map_err(db_err)
}

pub fn list(c: &Connection, ws: &str) -> Result<Vec<Branch>, StoreError> {
    let mut st = c
        .prepare(&format!(
            "SELECT {COLS} FROM branches WHERE workspace_id = ?1 ORDER BY created_at_us, id"
        ))
        .map_err(db_err)?;
    st.query_map([ws], row)
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
}

pub fn grantees(c: &Connection, ws: &str, id: &str) -> Result<Vec<String>, StoreError> {
    let mut st = c
        .prepare("SELECT principal_id FROM branch_grants WHERE workspace_id = ?1 AND branch_id = ?2 ORDER BY principal_id")
        .map_err(db_err)?;
    st.query_map(params![ws, id], |r| r.get(0))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
}

pub(crate) fn exec(c: &Connection, cmd: &BranchCommand) -> Result<WriteOutcome, StoreError> {
    let out = match cmd {
        BranchCommand::Create {
            workspace_id,
            id,
            name,
            created_by,
            now_us,
        } => {
            // the base is the workspace head AS SEEN BY THIS TRANSACTION: exact, never a guess
            let base: i64 = c
                .query_row(
                    "SELECT commit_head FROM workspaces WHERE id = ?1",
                    [workspace_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            c.execute(
                "INSERT INTO branches(workspace_id, id, name, base_seq, created_by, created_at_us) VALUES (?1,?2,?3,?4,?5,?6)",
                params![workspace_id, id, name, base, created_by, now_us],
            )
            .map_err(map_write)?;
            match get(c, workspace_id, id)? {
                Some(b) => BranchOutcome::Branch(b),
                None => BranchOutcome::Refused,
            }
        }
        BranchCommand::Grant {
            workspace_id,
            branch_id,
            principal_id,
            granted_by,
            now_us,
        } => {
            let open =
                matches!(get(c, workspace_id, branch_id)?, Some(b) if b.state == BranchState::Open);
            if !open {
                BranchOutcome::Refused
            } else {
                c.execute(
                    "INSERT INTO branch_grants(workspace_id, branch_id, principal_id, granted_by, granted_at_us) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(workspace_id, branch_id, principal_id) DO NOTHING",
                    params![workspace_id, branch_id, principal_id, granted_by, now_us],
                )
                .map_err(map_write)?;
                BranchOutcome::Done
            }
        }
        BranchCommand::Revoke {
            workspace_id,
            branch_id,
            principal_id,
        } => {
            c.execute(
                "DELETE FROM branch_grants WHERE workspace_id = ?1 AND branch_id = ?2 AND principal_id = ?3",
                params![workspace_id, branch_id, principal_id],
            )
            .map_err(map_write)?;
            BranchOutcome::Done
        }
        BranchCommand::Abandon {
            workspace_id,
            branch_id,
            now_us,
        } => {
            let n = c
                .execute(
                    "UPDATE branches SET state = 'abandoned', abandoned_at_us = ?3 WHERE workspace_id = ?1 AND id = ?2 AND state = 'open'",
                    params![workspace_id, branch_id, now_us],
                )
                .map_err(map_write)?;
            if n == 1 {
                BranchOutcome::Done
            } else {
                BranchOutcome::Refused
            }
        }
    };
    Ok(WriteOutcome::Branch(out))
}
