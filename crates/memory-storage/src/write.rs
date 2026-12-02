//! Write execution. Runs ONLY on the dedicated writer thread. Each command executes inside its own
//! SAVEPOINT within a group transaction, so one failing command rolls back alone while every
//! acknowledged command is durable (the group COMMIT happens before any acknowledgement).

use crate::migrate::db_err;
use memory_core::StoreError;
use memory_core::ids::new_id;
use memory_core::model::*;
use memory_core::search::{SearchConfig, normalize, scope_token};
use memory_core::store::*;
use rusqlite::{Connection, ErrorCode, OptionalExtension, TransactionBehavior, params};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Fault injection for rollback tests (never set in production code paths).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fault {
    AfterCommitRow = 1,
    AfterRevision = 2,
    AfterProjection = 3,
    AfterIndex = 4,
    AfterOperation = 5,
}

#[derive(Clone, Default)]
pub struct Faults(pub(crate) Arc<AtomicU8>);

impl Faults {
    pub fn set(&self, f: Option<Fault>) {
        self.0.store(f.map_or(0, |f| f as u8), Ordering::SeqCst);
    }
    fn hit(&self, f: Fault) -> Result<(), StoreError> {
        if self.0.load(Ordering::SeqCst) == f as u8 {
            self.0.store(0, Ordering::SeqCst);
            return Err(StoreError::Internal(format!("injected fault {f:?}")));
        }
        Ok(())
    }
}

/// Map SQLite constraint failures to domain errors without leaking SQL text.
pub(crate) fn map_write(e: rusqlite::Error) -> StoreError {
    if let rusqlite::Error::SqliteFailure(f, msg) = &e {
        match f.code {
            ErrorCode::ConstraintViolation => {
                let m = msg.clone().unwrap_or_default();
                return if m.contains("UNIQUE") || m.contains("PRIMARY KEY") {
                    StoreError::AlreadyExists(
                        "an object with that name or identity already exists".into(),
                    )
                } else {
                    StoreError::Invalid("constraint violated".into())
                };
            }
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => return StoreError::Timeout,
            _ => {}
        }
    }
    db_err(e)
}

pub(crate) fn exec_group(
    conn: &mut Connection,
    cmds: &[WriteCommand],
    cfg: SearchConfig,
    faults: &Faults,
) -> Vec<Result<WriteOutcome, StoreError>> {
    let mut tx = match conn.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(t) => t,
        Err(e) => {
            let err = map_write(e);
            return cmds.iter().map(|_| Err(err.clone())).collect();
        }
    };
    let mut results = Vec::with_capacity(cmds.len());
    for cmd in cmds {
        let r = (|| {
            let sp = tx.savepoint().map_err(map_write)?;
            let out = exec_one(&sp, cmd, cfg, faults)?; // Err => savepoint dropped => rolled back
            sp.commit().map_err(map_write)?;
            Ok(out)
        })();
        results.push(r);
    }
    if let Err(e) = tx.commit() {
        // nothing in this group became durable: nobody may be acknowledged
        let err = map_write(e);
        return results.into_iter().map(|_| Err(err.clone())).collect();
    }
    results
}

fn exec_one(
    c: &Connection,
    cmd: &WriteCommand,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<WriteOutcome, StoreError> {
    match cmd {
        WriteCommand::CreateWorkspace {
            id,
            name,
            created_by,
            now_us,
        } => {
            c.execute(
                "INSERT INTO workspaces(id, name, created_by, created_at_us) VALUES (?1,?2,?3,?4)",
                params![id, name, created_by, now_us],
            )
            .map_err(map_write)?;
            c.execute("INSERT INTO grants(workspace_id, principal_id, can_read, can_write, can_verify, can_admin) VALUES (?1,?2,1,1,1,1)", params![id, created_by]).map_err(map_write)?;
            Ok(WriteOutcome::Workspace(Workspace {
                id: id.clone(),
                name: name.clone(),
                created_by: created_by.clone(),
                created_at_us: *now_us,
            }))
        }
        WriteCommand::CreateProject {
            workspace_id,
            id,
            name,
            created_by,
            now_us,
        } => {
            c.execute("INSERT INTO projects(workspace_id, id, name, created_by, created_at_us) VALUES (?1,?2,?3,?4,?5)", params![workspace_id, id, name, created_by, now_us]).map_err(map_write)?;
            Ok(WriteOutcome::Project(Project {
                workspace_id: workspace_id.clone(),
                id: id.clone(),
                name: name.clone(),
                created_by: created_by.clone(),
                created_at_us: *now_us,
            }))
        }
        WriteCommand::CreatePrincipal {
            id,
            name,
            kind,
            is_admin,
            token_sha256,
            now_us,
        } => {
            c.execute("INSERT INTO principals(id, name, kind, is_admin, token_sha256, created_at_us) VALUES (?1,?2,?3,?4,?5,?6)", params![id, name, kind.as_str(), *is_admin as i64, token_sha256, now_us]).map_err(map_write)?;
            Ok(WriteOutcome::Principal(Principal {
                id: id.clone(),
                name: name.clone(),
                kind: *kind,
                is_admin: *is_admin,
            }))
        }
        WriteCommand::SetGrant {
            workspace_id,
            principal_id,
            grant,
        } => {
            c.execute(
                "INSERT INTO grants(workspace_id, principal_id, can_read, can_write, can_verify, can_admin) VALUES (?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(workspace_id, principal_id) DO UPDATE SET can_read=?3, can_write=?4, can_verify=?5, can_admin=?6",
                params![workspace_id, principal_id, grant.read as i64, grant.write as i64, grant.verify as i64, grant.admin as i64],
            )
            .map_err(map_write)?;
            Ok(WriteOutcome::GrantSet)
        }
        WriteCommand::Memory(m) => exec_memory(c, m, cfg, faults),
    }
}

fn exec_memory(
    c: &Connection,
    m: &MemoryCommit,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<WriteOutcome, StoreError> {
    let ws = m.workspace_id.as_str();
    // 0. idempotent replay: answered BEFORE any revision check, so a retry after the record moved on
    // still returns the original result
    if let Some(key) = &m.idempotency_key {
        let prior: Option<(String, String)> = c
            .prepare_cached("SELECT request_digest, result_json FROM operations WHERE workspace_id = ?1 AND principal_id = ?2 AND idempotency_key = ?3")
            .map_err(db_err)?
            .query_row(params![ws, m.principal_id, key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(db_err)?;
        if let Some((digest, json)) = prior {
            if digest != m.request_digest {
                return Err(StoreError::IdempotencyMismatch);
            }
            let outcome: MemoryOutcome = serde_json::from_str(&json)
                .map_err(|e| StoreError::Internal(format!("corrupt stored result: {e}")))?;
            return Ok(WriteOutcome::Memory {
                outcome,
                replayed: true,
            });
        }
    }
    // 1. validate against the CURRENT state inside the transaction (the only authoritative check)
    let head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?
        .ok_or(StoreError::NotFound)?;
    let (memory_id, body, op, before_rev, created_at_us) = match &m.change {
        MemoryChange::Create { memory_id, body } => {
            let exists: bool = c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM memories WHERE workspace_id = ?1 AND id = ?2)",
                    params![ws, memory_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if exists {
                return Err(StoreError::AlreadyExists("memory id already exists".into()));
            }
            (memory_id.as_str(), body, ChangeOp::Create, None, m.now_us)
        }
        MemoryChange::Update {
            memory_id,
            expected_rev,
            op,
            body,
        } => {
            let cur: (i64, i64) = c.query_row("SELECT rev, created_at_us FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2", params![ws, memory_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(db_err)?.ok_or(StoreError::NotFound)?;
            if cur.0 as u64 != *expected_rev {
                return Err(StoreError::Conflict {
                    memory_id: memory_id.clone(),
                    expected: *expected_rev,
                    actual: cur.0 as u64,
                });
            }
            (memory_id.as_str(), body, *op, Some(*expected_rev), cur.1)
        }
    };
    let rev: u64 = before_rev.map_or(1, |b| b + 1);
    // 2. commit row (one linear chain per workspace)
    let seq = head + 1;
    let commit_id = new_id("c");
    c.execute("INSERT INTO commits(workspace_id, seq, commit_id, parent_seq, principal_id, message, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![ws, seq, commit_id, (head > 0).then_some(head), m.principal_id, m.message, m.now_us]).map_err(map_write)?;
    c.execute(
        "UPDATE workspaces SET commit_head = ?2 WHERE id = ?1",
        params![ws, seq],
    )
    .map_err(map_write)?;
    faults.hit(Fault::AfterCommitRow)?;
    // 3. immutable revision + change record
    let sha = memory_core::ids::sha256_hex(body.content.as_bytes());
    let evidence =
        serde_json::to_string(&body.evidence).map_err(|e| StoreError::Internal(e.to_string()))?;
    if op == ChangeOp::Create {
        c.execute("INSERT INTO memories(workspace_id, id, project_id, created_commit_seq) VALUES (?1,?2,?3,?4)", params![ws, memory_id, body.project_id, seq]).map_err(map_write)?;
    }
    c.execute(
        "INSERT INTO memory_revisions(workspace_id, memory_id, rev, commit_seq, project_id, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to, author_principal, recorded_at_us, content_sha256)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        params![ws, memory_id, rev as i64, seq, body.project_id, body.kind.as_str(), body.title, body.content, body.status.as_str(), body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(), evidence, body.valid_from, body.valid_to, m.principal_id, m.now_us, sha],
    )
    .map_err(map_write)?;
    c.execute("INSERT INTO commit_changes(workspace_id, commit_seq, memory_id, op, before_rev, after_rev) VALUES (?1,?2,?3,?4,?5,?6)", params![ws, seq, memory_id, op.as_str(), before_rev.map(|b| b as i64), rev as i64]).map_err(map_write)?;
    faults.hit(Fault::AfterRevision)?;
    // 4. current-state projection
    let rid: i64 = if op == ChangeOp::Create {
        c.execute(
            "INSERT INTO current_state(workspace_id, memory_id, project_id, rev, commit_seq, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to, author_principal, created_at_us, updated_at_us, content_sha256)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
            params![ws, memory_id, body.project_id, rev as i64, seq, body.kind.as_str(), body.title, body.content, body.status.as_str(), body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(), evidence, body.valid_from, body.valid_to, m.principal_id, created_at_us, m.now_us, sha],
        )
        .map_err(map_write)?;
        c.last_insert_rowid()
    } else {
        c.execute(
            "UPDATE current_state SET project_id=?3, rev=?4, commit_seq=?5, kind=?6, title=?7, content=?8, status=?9, importance=?10, pinned=?11, verification=?12, source_kind=?13, evidence_json=?14, valid_from=?15, valid_to=?16, author_principal=?17, updated_at_us=?18, content_sha256=?19
             WHERE workspace_id=?1 AND memory_id=?2",
            params![ws, memory_id, body.project_id, rev as i64, seq, body.kind.as_str(), body.title, body.content, body.status.as_str(), body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(), evidence, body.valid_from, body.valid_to, m.principal_id, m.now_us, sha],
        )
        .map_err(map_write)?;
        c.query_row(
            "SELECT rid FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2",
            params![ws, memory_id],
            |r| r.get(0),
        )
        .map_err(db_err)?
    };
    faults.hit(Fault::AfterProjection)?;
    // 5. derived FTS index in the same transaction: active memories only
    c.execute("DELETE FROM memory_fts WHERE rowid = ?1", [rid])
        .map_err(map_write)?;
    if body.status == Status::Active {
        c.execute(
            "INSERT INTO memory_fts(rowid, scope, title, body) VALUES (?1,?2,?3,?4)",
            params![
                rid,
                scope_token(ws),
                normalize(&body.title, cfg.normalization),
                normalize(&body.content, cfg.normalization)
            ],
        )
        .map_err(map_write)?;
    }
    faults.hit(Fault::AfterIndex)?;
    // 6. result + idempotency record
    let outcome = MemoryOutcome {
        record: MemoryRecord {
            workspace_id: ws.to_string(),
            id: memory_id.to_string(),
            rev,
            body: body.clone(),
            author: m.principal_id.clone(),
            created_at_us,
            updated_at_us: m.now_us,
            commit_id: commit_id.clone(),
            content_sha256: sha,
        },
        commit: CommitInfo {
            commit_id: commit_id.clone(),
            workspace_id: ws.to_string(),
            seq: seq as u64,
            parent_commit_id: parent_commit_id(c, ws, head)?,
            author: m.principal_id.clone(),
            message: m.message.clone(),
            created_at_us: m.now_us,
        },
    };
    if let Some(key) = &m.idempotency_key {
        let json =
            serde_json::to_string(&outcome).map_err(|e| StoreError::Internal(e.to_string()))?;
        c.execute("INSERT INTO operations(workspace_id, principal_id, idempotency_key, request_digest, result_json, created_at_us) VALUES (?1,?2,?3,?4,?5,?6)", params![ws, m.principal_id, key, m.request_digest, json, m.now_us]).map_err(map_write)?;
    }
    faults.hit(Fault::AfterOperation)?;
    Ok(WriteOutcome::Memory {
        outcome,
        replayed: false,
    })
}

fn parent_commit_id(c: &Connection, ws: &str, head: i64) -> Result<Option<String>, StoreError> {
    if head == 0 {
        return Ok(None);
    }
    c.query_row(
        "SELECT commit_id FROM commits WHERE workspace_id = ?1 AND seq = ?2",
        params![ws, head],
        |r| r.get(0),
    )
    .optional()
    .map_err(db_err)
}
