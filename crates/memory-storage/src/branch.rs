//! M5-I (ADR-0054): branch identity, grants and lifecycle, and reads of a branch. One transaction
//! per command; a read runs authorization, policy and data in one read transaction.

use crate::branch_access::{caller, changed, open, visible};
use crate::branch_commit;
use crate::migrate::db_err;
use crate::overlay::{self, Overlay};
use crate::write::{Faults, blocked, map_write};
use memory_core::StoreError;
use memory_core::branch::*;
use memory_core::event::SharingPolicy;
use memory_core::search::SearchConfig;
use memory_core::store::WriteOutcome;
use rusqlite::{Connection, OptionalExtension, Row, params};

const COLS: &str = "workspace_id, id, name, base_seq, created_by, created_at_us, state, abandoned_at_us, head_seq, merged_at_us";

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
        head_seq: r.get::<_, i64>(8)? as u64,
        merged_at_us: r.get(9)?,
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

pub(crate) fn exec(
    c: &Connection,
    cmd: &BranchCommand,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<WriteOutcome, StoreError> {
    let out = match cmd {
        BranchCommand::Create {
            workspace_id,
            id,
            name,
            created_by,
            base_seq,
            now_us,
        } => {
            let who = caller(c, workspace_id, created_by)?;
            if !who.grant.write {
                return Err(changed());
            }
            let held: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM branches WHERE workspace_id = ?1 AND created_by = ?2 AND state = 'open'",
                    params![workspace_id, created_by],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if held as u64 >= MAX_OPEN_PER_CREATOR {
                return Err(blocked(
                    "BRANCH_LIMIT",
                    "too many open branches of this principal: abandon or merge one first",
                    vec![],
                ));
            }
            // the base is the workspace head AS SEEN BY THIS TRANSACTION, or a commit it has
            let head: i64 = c
                .query_row(
                    "SELECT commit_head FROM workspaces WHERE id = ?1",
                    [workspace_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            let base = base_seq.map_or(head, |b| b as i64);
            if base > head {
                return Err(StoreError::NotFound);
            }
            c.execute(
                "INSERT INTO branches(workspace_id, id, name, base_seq, created_by, created_at_us) VALUES (?1,?2,?3,?4,?5,?6)",
                params![workspace_id, id, name, base, created_by, now_us],
            )
            .map_err(map_write)?;
            BranchOutcome::Branch(get(c, workspace_id, id)?.ok_or(StoreError::NotFound)?)
        }
        BranchCommand::Grant {
            workspace_id,
            branch_id,
            principal_id,
            granted_by,
            now_us,
        } => {
            let who = caller(c, workspace_id, granted_by)?;
            let b = visible(c, workspace_id, &who, branch_id)?;
            if !who.maintainer {
                return Err(changed());
            }
            open(&b)?;
            // never a way around workspace access: the grantee must hold it now
            if caller(c, workspace_id, principal_id).is_err() {
                return Err(StoreError::Invalid(
                    "the principal needs read access to the workspace first".into(),
                ));
            }
            c.execute(
                "INSERT INTO branch_grants(workspace_id, branch_id, principal_id, granted_by, granted_at_us) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(workspace_id, branch_id, principal_id) DO NOTHING",
                params![workspace_id, branch_id, principal_id, granted_by, now_us],
            )
            .map_err(map_write)?;
            BranchOutcome::Done
        }
        BranchCommand::Revoke {
            workspace_id,
            branch_id,
            principal_id,
            by,
        } => {
            let who = caller(c, workspace_id, by)?;
            visible(c, workspace_id, &who, branch_id)?;
            if !who.maintainer {
                return Err(changed());
            }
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
            by,
            now_us,
        } => {
            let who = caller(c, workspace_id, by)?;
            let b = visible(c, workspace_id, &who, branch_id)?;
            if !(who.maintainer || (b.created_by == who.id && who.grant.write)) {
                return Err(changed());
            }
            open(&b)?;
            c.execute(
                "UPDATE branches SET state = 'abandoned', abandoned_at_us = ?3 WHERE workspace_id = ?1 AND id = ?2",
                params![workspace_id, branch_id, now_us],
            )
            .map_err(map_write)?;
            BranchOutcome::Done
        }
        BranchCommand::Commit(r) => branch_commit::commit(c, r, faults)?,
        BranchCommand::RecordConflicts { .. } => crate::merge::record_conflicts(c, cmd)?,
        BranchCommand::Decide { .. } => crate::merge::decide(c, cmd)?,
        BranchCommand::Merge { .. } => crate::merge::apply(c, cmd, cfg, faults)?,
    };
    Ok(WriteOutcome::Branch(out))
}

fn commit_entry(c: &Connection, b: &Branch, seq: u64) -> Result<BranchCommitEntry, StoreError> {
    let ws = b.workspace_id.as_str();
    let mut st = c
        .prepare_cached("SELECT memory_id, op, rev FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 AND commit_seq = ?3 ORDER BY memory_id")
        .map_err(db_err)?;
    let changes = st
        .query_map(params![ws, b.id, seq as i64], |r| {
            let rev = r.get::<_, i64>(2)? as u64;
            let op: String = r.get(1)?;
            Ok((r.get(0)?, (op != "create").then(|| rev - 1), rev))
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    let ids = |sql: &str| -> Result<Vec<String>, StoreError> {
        c.prepare_cached(sql)
            .and_then(|mut s| {
                s.query_map(params![ws, b.id, seq as i64], |r| r.get(0))?
                    .collect()
            })
            .map_err(db_err)
    };
    let mut relations_added = Vec::new();
    for id in ids(
        "SELECT id FROM branch_relations WHERE workspace_id = ?1 AND branch_id = ?2 AND created_seq = ?3 ORDER BY id",
    )? {
        relations_added.extend(overlay::branch_relation(c, ws, &b.id, &id, seq)?);
    }
    let o = Overlay::new(c, b, b.head_seq);
    let mut touched = Vec::new();
    for id in ids(
        "SELECT memory_id FROM branch_commit_memories WHERE workspace_id = ?1 AND branch_id = ?2 AND seq = ?3 ORDER BY memory_id",
    )? {
        let label = o.label(&id)?;
        touched.push((id, label));
    }
    Ok(BranchCommitEntry {
        commit: branch_commit::info(c, ws, &b.id, seq)?,
        changes,
        relations_added,
        relations_removed: ids(
            "SELECT relation_id FROM branch_relation_removals WHERE workspace_id = ?1 AND branch_id = ?2 AND removed_seq = ?3 ORDER BY relation_id",
        )?,
        touched,
    })
}

/// `c` is a read transaction: authorization, policy and data agree.
pub(crate) fn read(
    c: &Connection,
    ws: &str,
    principal: &str,
    branch: &str,
    q: &BranchQuery,
) -> Result<BranchRead, StoreError> {
    let who = caller(c, ws, principal)?;
    let b = visible(c, ws, &who, branch)?;
    let policy: SharingPolicy = crate::inbox::routes(c, ws)?;
    let at = |at: &Option<u64>| -> Result<u64, StoreError> {
        match at {
            None => Ok(b.head_seq),
            Some(n) if *n <= b.head_seq => Ok(*n),
            Some(_) => Err(StoreError::NotFound),
        }
    };
    let data = match q {
        BranchQuery::Info => BranchData::Info,
        BranchQuery::Record { memory_id, at: n } => BranchData::Record(
            Overlay::new(c, &b, at(n)?)
                .record(memory_id)?
                .map(Box::new),
        ),
        BranchQuery::Snapshot { at: n, caps } => {
            BranchData::Snapshot(Overlay::new(c, &b, at(n)?).snapshot(caps)?)
        }
        BranchQuery::Revisions { memory_id } => {
            let o = Overlay::new(c, &b, b.head_seq);
            let (v, of_base) = overlay::revisions(&o, memory_id)?;
            BranchData::Revisions(v, of_base, o.label(memory_id)?)
        }
        BranchQuery::Commits { before, limit } => {
            let top = before.map_or(b.head_seq, |n| n.saturating_sub(1).min(b.head_seq));
            let mut out = Vec::new();
            for seq in (1..=top).rev().take(*limit) {
                out.push(commit_entry(c, &b, seq)?);
            }
            BranchData::Commits(out)
        }
        BranchQuery::Commit { seq } => {
            if *seq == 0 || *seq > b.head_seq {
                return Err(StoreError::NotFound);
            }
            BranchData::Commits(vec![commit_entry(c, &b, *seq)?])
        }
        BranchQuery::Resolve { reference } => BranchData::Resolved(
            c.query_row(
                "SELECT seq FROM branch_commits WHERE workspace_id = ?1 AND branch_id = ?2 AND (commit_id = ?3 OR CAST(seq AS TEXT) = ?3)",
                params![ws, b.id, reference],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(db_err)?
            .map(|n| n as u64),
        ),
        BranchQuery::Plan { pick } => {
            BranchData::Plan(Box::new(crate::merge::plan(c, &b, *pick)?))
        }
    };
    Ok(BranchRead {
        branch: b,
        maintainer: who.maintainer,
        policy,
        data,
    })
}

pub(crate) fn merge_parents(
    c: &Connection,
    ws: &str,
    main_seq: u64,
) -> Result<Option<MergeParents>, StoreError> {
    c.query_row(
        "SELECT p.main_seq, m.commit_id, p.kind, p.main_parent_seq,
                (SELECT commit_id FROM commits x WHERE x.workspace_id = p.workspace_id AND x.seq = p.main_parent_seq),
                p.branch_id, p.branch_seq, p.branch_commit_id, p.base_seq, p.applied_by, p.applied_at_us
         FROM merge_parents p JOIN commits m ON m.workspace_id = p.workspace_id AND m.seq = p.main_seq
         WHERE p.workspace_id = ?1 AND p.main_seq = ?2",
        params![ws, main_seq as i64],
        |r| {
            Ok(MergeParents {
                main_seq: r.get::<_, i64>(0)? as u64,
                main_commit_id: r.get(1)?,
                kind: r.get(2)?,
                main_parent_seq: r.get::<_, i64>(3)? as u64,
                main_parent_commit_id: r.get(4)?,
                branch_id: r.get(5)?,
                branch_seq: r.get::<_, i64>(6)? as u64,
                branch_commit_id: r.get(7)?,
                base_seq: r.get::<_, i64>(8)? as u64,
                applied_by: r.get(9)?,
                applied_at_us: r.get(10)?,
            })
        },
    )
    .optional()
    .map_err(db_err)
}
