//! Write execution. Runs ONLY on the dedicated writer thread. Each command executes inside its own
//! SAVEPOINT within a group transaction, so one failing command rolls back alone while every
//! acknowledged command is durable (the group COMMIT happens before any acknowledgement).

use crate::migrate::db_err;
use crate::versioning::SqlGraph;
use memory_core::StoreError;
use memory_core::deps::{Cause, DependencyGraph, PlanError, Seed, seed_for_change, would_cycle};
use memory_core::ids::new_id;
use memory_core::model::*;
use memory_core::search::{SearchConfig, normalize, scope_token};
use memory_core::store::*;
use memory_core::validity::*;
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
    AfterDependency = 6,
    /// Part of a redaction is written.
    DuringRedaction = 7,
    /// Everything of a redaction is written, nothing committed.
    BeforeRedactionCommit = 8,
    /// Vectors of an index job are written, the job is not yet finished.
    AfterVectors = 9,
    /// A merge commit is written, its branch is not closed yet.
    BeforeMergeFinish = 10,
}

#[derive(Clone, Default)]
pub struct Faults(pub(crate) Arc<AtomicU8>);

impl Faults {
    pub fn set(&self, f: Option<Fault>) {
        self.0.store(f.map_or(0, |f| f as u8), Ordering::SeqCst);
    }
    pub(crate) fn hit(&self, f: Fault) -> Result<(), StoreError> {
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
    probe: &crate::probe::Probe,
    barrier: &crate::barrier::Barrier,
) -> Vec<Result<WriteOutcome, StoreError>> {
    // the barrier is up before anything can be recorded in the ledger, and is lowered only by
    // what the ledger and the database say after the group
    let redacting: std::collections::BTreeSet<String> = cmds
        .iter()
        .filter_map(confirmed_redaction)
        .map(str::to_string)
        .collect();
    if redacting.is_empty() {
        return run_group(conn, cmds, cfg, faults, probe, barrier);
    }
    barrier.raise(&redacting);
    let results = run_group(conn, cmds, cfg, faults, probe, barrier);
    let unproven = cmds
        .iter()
        .zip(&results)
        .filter(|(_, r)| r.is_err())
        .filter_map(|(c, _)| confirmed_redaction(c))
        .map(str::to_string)
        .collect();
    barrier.settle(crate::ledger::owed_workspaces(conn), unproven);
    results
}

/// Whether a command must be alone in its transaction. A receipt's checks hold at its savepoint;
/// its authorization is declared at the COMMIT. A later command of the same transaction could
/// withdraw a grant, narrow the policy, move the session or record a redaction in between, and
/// the package would be handed out after that became durable. Alone, nothing stands between.
pub(crate) fn runs_alone(cmd: &WriteCommand) -> bool {
    use memory_core::inbox::M3Command as M;
    match cmd {
        // and so is a logical operation: its consent must hold when its write, or the stored
        // result it is answered with, becomes final
        WriteCommand::Commit(c) => c.operation.is_some(),
        WriteCommand::M3(m) => match &**m {
            M::SaveReceipt(_) | M::ReplayCheckpoint { .. } => true,
            M::CreateCheckpoint(d) => d.operation.is_some(),
            M::AcceptEvents { operation, .. } => operation.is_some(),
            _ => false,
        },
        // a merge is authorized at its commit for the same reason
        WriteCommand::Branch(b) => {
            matches!(b, memory_core::branch::BranchCommand::Merge { .. })
        }
        _ => false,
    }
}

/// Command names for the writer's test seam.
pub(crate) fn name(cmd: &WriteCommand) -> &'static str {
    use memory_core::inbox::M3Command as M;
    match cmd {
        WriteCommand::SetGrant { .. } => "set_grant",
        WriteCommand::CreateProject { .. } => "create_project",
        WriteCommand::Commit(_) => "commit",
        WriteCommand::Branch(b) => match b {
            memory_core::branch::BranchCommand::Commit(_) => "branch_commit",
            memory_core::branch::BranchCommand::Merge { .. } => "merge",
            memory_core::branch::BranchCommand::Revoke { .. } => "branch_revoke",
            _ => "branch",
        },
        WriteCommand::M3(m) => match &**m {
            M::SaveReceipt(_) => "save_receipt",
            M::SetPolicy { .. } => "set_policy",
            M::UpdateSession { .. } => "update_session",
            M::Redact { .. } => "redact",
            M::CreateCheckpoint(_) | M::ReplayCheckpoint { .. } => "checkpoint",
            M::AcceptEvents { .. } => "accept_events",
            _ => "m3",
        },
        WriteCommand::Consent(_) => "consent",
        _ => "other",
    }
}

/// The workspace of a redaction the owner confirmed (it may pass its point of no return).
fn confirmed_redaction(cmd: &WriteCommand) -> Option<&str> {
    match cmd {
        WriteCommand::M3(m) => match &**m {
            memory_core::inbox::M3Command::Redact {
                workspace_id,
                confirm: Some(_),
                ..
            } => Some(workspace_id),
            _ => None,
        },
        _ => None,
    }
}

/// Commands that store or answer with workspace content. They wait for an owed redaction: the
/// text they carry or repeat may be what it covers. Redaction itself, grants, policy, sessions,
/// capture intake and event state keep working.
fn content_workspace(cmd: &WriteCommand) -> Option<&str> {
    use memory_core::inbox::M3Command as M;
    match cmd {
        WriteCommand::Commit(c) => Some(&c.workspace_id),
        WriteCommand::CreateTag { workspace_id, .. } => Some(workspace_id),
        WriteCommand::M3(m) => match &**m {
            M::FinishEvent { workspace_id, .. }
            | M::ResolveCandidate { workspace_id, .. }
            | M::ReplayCheckpoint { workspace_id, .. }
            | M::SetReceiptState { workspace_id, .. } => Some(workspace_id),
            M::CreateCheckpoint(d) => Some(&d.workspace_id),
            M::SaveReceipt(s) => Some(&s.receipt.workspace_id),
            _ => None,
        },
        WriteCommand::Branch(b) if b.carries_content() => Some(b.workspace_id()),
        _ => None,
    }
}

fn run_group(
    conn: &mut Connection,
    cmds: &[WriteCommand],
    cfg: SearchConfig,
    faults: &Faults,
    probe: &crate::probe::Probe,
    barrier: &crate::barrier::Barrier,
) -> Vec<Result<WriteOutcome, StoreError>> {
    use crate::probe::WriterPhase;
    // what is owed now; a redaction of this group that fails joins it for the rest of the group
    let mut owed = barrier.owed();
    probe.enter(WriterPhase::Begin);
    let mut tx = match conn.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(t) => t,
        Err(e) => {
            let err = map_write(e);
            return cmds.iter().map(|_| Err(err.clone())).collect();
        }
    };
    probe.enter(WriterPhase::Execute);
    let mut results = Vec::with_capacity(cmds.len());
    for cmd in cmds {
        if content_workspace(cmd).is_some_and(|ws| owed.contains(ws)) {
            results.push(Err(crate::barrier::withheld()));
            continue;
        }
        let r = (|| {
            let sp = tx.savepoint().map_err(map_write)?;
            let out = exec_one(&sp, cmd, cfg, faults, &owed)?; // Err => savepoint dropped => rolled back
            if let Err(e) = sp.commit() {
                // a redaction past its point of no return is pending, whatever fails after it
                return Err(match &out {
                    WriteOutcome::M3(memory_core::inbox::M3Outcome::Redacted(rep))
                        if rep.redaction_id.is_some() =>
                    {
                        blocked(
                            "REDACTION_PENDING",
                            &format!(
                                "redaction {} was authorized and recorded durably, but completing it failed ({}). It is NOT rolled back: repeat the same confirmation, or restart; do not treat it as not redacted",
                                rep.redaction_id.as_deref().unwrap_or(""),
                                map_write(e)
                            ),
                            rep.redaction_id.iter().cloned().collect(),
                        )
                    }
                    _ => map_write(e),
                });
            }
            Ok(out)
        })();
        if let (Err(_), Some(ws)) = (&r, confirmed_redaction(cmd)) {
            owed.insert(ws.to_string());
        }
        results.push(r);
    }
    probe.enter(WriterPhase::Commit);
    if let Err(e) = tx.commit() {
        // nothing in this group became durable: nobody may be acknowledged. A redaction that
        // reached its point of no return is the exception in what it is TOLD: it was authorized
        // and recorded in the ledger, so it is pending, never "not redacted".
        let err = map_write(e);
        return results
            .into_iter()
            .map(|r| match r {
                Ok(WriteOutcome::M3(memory_core::inbox::M3Outcome::Redacted(rep)))
                    if rep.redaction_id.is_some() =>
                {
                    Err(blocked(
                        "REDACTION_PENDING",
                        &format!(
                            "redaction {} was authorized and recorded durably, but the commit failed ({err}). It is NOT rolled back: repeat the same confirmation, or restart; do not treat it as not redacted",
                            rep.redaction_id.as_deref().unwrap_or("")
                        ),
                        rep.redaction_id.into_iter().collect(),
                    ))
                }
                _ => Err(err.clone()),
            })
            .collect();
    }
    results
}

fn exec_one(
    c: &Connection,
    cmd: &WriteCommand,
    cfg: SearchConfig,
    faults: &Faults,
    owed: &std::collections::BTreeSet<String>,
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
        WriteCommand::RotateToken {
            principal_id,
            new_token_sha256,
            now_us,
        } => {
            let n = c
                .execute(
                    "UPDATE principals SET token_sha256 = ?2, token_rotated_at_us = ?3 WHERE id = ?1 AND disabled_at_us IS NULL",
                    params![principal_id, new_token_sha256, now_us],
                )
                .map_err(map_write)?;
            if n == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(WriteOutcome::Done)
        }
        WriteCommand::SetTokenExpiry {
            principal_id,
            expires_at_us,
        } => {
            let n = c
                .execute(
                    "UPDATE principals SET token_expires_at_us = ?2 WHERE id = ?1 AND disabled_at_us IS NULL",
                    params![principal_id, expires_at_us],
                )
                .map_err(map_write)?;
            if n == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(WriteOutcome::Done)
        }
        WriteCommand::DisablePrincipal {
            principal_id,
            now_us,
        } => {
            let n = c
                .execute(
                    "UPDATE principals SET disabled_at_us = ?2 WHERE id = ?1 AND disabled_at_us IS NULL",
                    params![principal_id, now_us],
                )
                .map_err(map_write)?;
            if n == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(WriteOutcome::Done)
        }
        WriteCommand::CreateTag {
            workspace_id,
            name,
            commit_seq,
            created_by,
            message,
            now_us,
        } => {
            c.execute(
                "INSERT INTO tags(workspace_id, name, commit_seq, created_by, created_at_us, message) VALUES (?1,?2,?3,?4,?5,?6)",
                params![workspace_id, name, *commit_seq as i64, created_by, now_us, message],
            )
            .map_err(map_write)?;
            let commit_id: String = c
                .query_row(
                    "SELECT commit_id FROM commits WHERE workspace_id = ?1 AND seq = ?2",
                    params![workspace_id, *commit_seq as i64],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            Ok(WriteOutcome::Tag(Tag {
                name: name.clone(),
                commit_id,
                commit_seq: *commit_seq,
                created_by: created_by.clone(),
                created_at_us: *now_us,
                message: message.clone(),
            }))
        }
        WriteCommand::Commit(m) => exec_commit(c, m, cfg, faults),
        WriteCommand::M3(m) => crate::inbox::exec(c, m, cfg, faults, owed),
        WriteCommand::Index(m) => crate::index::exec(c, m, faults, owed),
        WriteCommand::Branch(m) => crate::branch::exec(c, m, cfg, faults),
        WriteCommand::Consent(m) => crate::operations::exec(c, m).map(WriteOutcome::Consent),
    }
}

// ------------------------------------------------------------------------------ structured commits

struct Ctx<'a> {
    ws: &'a str,
    seq: i64,
    commit_id: String,
    principal: &'a str,
    now: i64,
    ord: i64,
}

#[derive(Default)]
struct Acc {
    memory_ids: Vec<String>,
    seeds: Vec<Seed>,
    evidence_ids: Vec<String>,
    relation_ids: Vec<String>,
    validity: Vec<ValidityChange>,
}

fn event(
    c: &Connection,
    ctx: &mut Ctx,
    kind: &str,
    ref_id: &str,
    memory_id: Option<&str>,
    detail: serde_json::Value,
) -> Result<(), StoreError> {
    ctx.ord += 1;
    c.execute(
        "INSERT INTO commit_events(workspace_id, commit_seq, ord, kind, ref_id, memory_id, detail_json) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![ctx.ws, ctx.seq, ctx.ord, kind, ref_id, memory_id, detail.to_string()],
    )
    .map_err(map_write)?;
    Ok(())
}

/// Strongest active mark wins: superseded > disputed > needs_review > current.
fn refresh_validity(c: &Connection, ws: &str, id: &str) -> Result<Validity, StoreError> {
    let v: String = c
        .query_row(
            "SELECT COALESCE((SELECT CASE MIN(CASE kind WHEN 'superseded' THEN 0 WHEN 'disputed' THEN 1 ELSE 2 END)
                                         WHEN 0 THEN 'superseded' WHEN 1 THEN 'disputed' WHEN 2 THEN 'needs_review' END
                              FROM validity_marks WHERE workspace_id = ?1 AND memory_id = ?2 AND cleared_commit_seq IS NULL), 'current')",
            params![ws, id],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    c.execute(
        "UPDATE current_state SET validity = ?3 WHERE workspace_id = ?1 AND memory_id = ?2",
        params![ws, id, v],
    )
    .map_err(map_write)?;
    Validity::parse(&v).ok_or_else(|| StoreError::Internal("corrupt validity".into()))
}

#[allow(clippy::too_many_arguments)]
fn add_mark(
    c: &Connection,
    ctx: &mut Ctx,
    acc: &mut Acc,
    memory_id: &str,
    kind: Validity,
    reason: &str,
    trigger_memory: Option<&str>,
    trigger_rev: Option<u64>,
    relation_id: Option<&str>,
    depth: u32,
    path: &[String],
) -> Result<(), StoreError> {
    let from = refresh_validity(c, ctx.ws, memory_id)?;
    let id = new_id("vm");
    c.execute(
        "INSERT INTO validity_marks(workspace_id, id, memory_id, kind, reason, trigger_memory_id, trigger_rev, relation_id, depth, path_json, created_commit_seq, created_at_us)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            ctx.ws, id, memory_id, kind.as_str(), reason, trigger_memory, trigger_rev.map(|v| v as i64), relation_id, depth as i64,
            serde_json::to_string(path).map_err(|e| StoreError::Internal(e.to_string()))?, ctx.seq, ctx.now
        ],
    )
    .map_err(map_write)?;
    let to = refresh_validity(c, ctx.ws, memory_id)?;
    event(
        c,
        ctx,
        "validity_marked",
        &id,
        Some(memory_id),
        serde_json::json!({"kind": kind.as_str(), "reason": reason, "trigger": trigger_memory, "depth": depth, "path": path, "from": from.as_str(), "to": to.as_str()}),
    )?;
    acc.validity.push(ValidityChange {
        memory_id: memory_id.into(),
        from,
        to,
        reason: reason.into(),
        mark_id: Some(id),
        depth,
        path: path.to_vec(),
    });
    Ok(())
}

/// Clear active marks of a memory. `relation_id`: only marks created by that relation;
/// `None` with `only_review`: its needs_review marks.
fn clear_marks(
    c: &Connection,
    ctx: &mut Ctx,
    acc: &mut Acc,
    memory_id: &str,
    relation_id: Option<&str>,
    only_review: bool,
    why: &str,
) -> Result<(), StoreError> {
    let ids: Vec<(String, String)> = {
        let mut st = c
            .prepare_cached(
                "SELECT id, kind FROM validity_marks WHERE workspace_id = ?1 AND memory_id = ?2 AND cleared_commit_seq IS NULL
                 AND (?3 IS NULL OR relation_id = ?3) AND (?4 = 0 OR kind = 'needs_review') ORDER BY created_at_us, id",
            )
            .map_err(db_err)?;
        st.query_map(
            params![ctx.ws, memory_id, relation_id, only_review as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?
    };
    for (id, kind) in ids {
        let from = refresh_validity(c, ctx.ws, memory_id)?;
        c.execute(
            "UPDATE validity_marks SET cleared_commit_seq = ?3, cleared_at_us = ?4, cleared_by = ?5, clear_reason = ?6 WHERE workspace_id = ?1 AND id = ?2",
            params![ctx.ws, id, ctx.seq, ctx.now, ctx.principal, why],
        )
        .map_err(map_write)?;
        let to = refresh_validity(c, ctx.ws, memory_id)?;
        event(
            c,
            ctx,
            "validity_cleared",
            &id,
            Some(memory_id),
            serde_json::json!({"kind": kind, "why": why, "from": from.as_str(), "to": to.as_str()}),
        )?;
        acc.validity.push(ValidityChange {
            memory_id: memory_id.into(),
            from,
            to,
            reason: why.into(),
            mark_id: Some(id),
            depth: 0,
            path: vec![memory_id.into()],
        });
    }
    Ok(())
}

/// Revision of the policy rows an agent's initial label depends on: every provider and binding
/// row and the principal's own default label. Labels of records do not count, so creations by
/// different agents never invalidate each other.
pub(crate) fn policy_gate(c: &Connection, ws: &str, principal_id: &str) -> Result<u64, StoreError> {
    let default = format!("default:{principal_id}");
    c.query_row(
        "SELECT COALESCE(MAX(rev), 0) FROM sharing_policy INDEXED BY idx_policy_subject
         WHERE workspace_id = ?1
           AND ((subject_kind IN ('provider', 'binding'))
                OR (subject_kind = 'label' AND subject = ?2))",
        params![ws, default],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v as u64)
    .map_err(db_err)
}

/// The principal is not revoked and still holds the grants the operation needs (ADR-0052 A.3).
/// Revocation is a property of the principal (`DisablePrincipal` sets `disabled_at_us` and keeps
/// the grant rows), so it is checked on its own; expiry and rotation of the credential are not.
pub(crate) fn authorize_principal(
    c: &Connection,
    ws: &str,
    principal_id: &str,
    needs_read: bool,
) -> Result<(), StoreError> {
    let active: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM principals WHERE id = ?1 AND disabled_at_us IS NULL)",
            [principal_id],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if !active {
        return Err(blocked(
            "PRINCIPAL_REVOKED",
            "this principal was revoked while the request was in flight: nothing was written",
            vec![],
        ));
    }
    let grant: Option<(i64, i64)> = c
        .query_row(
            "SELECT can_write, can_read FROM grants WHERE workspace_id = ?1 AND principal_id = ?2",
            params![ws, principal_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db_err)?;
    if !grant.is_some_and(|(w, r)| w != 0 && (!needs_read || r != 0)) {
        return Err(blocked(
            "AUTHORIZATION_CHANGED",
            "the grant of this principal changed while the request was in flight: nothing was written",
            vec![],
        ));
    }
    Ok(())
}

/// What the commit decided about the destination of its records.
struct Resolved {
    label: memory_core::event::Privacy,
    /// Lowest privacy rank the destination may receive; 3 = none (the destination is unknown).
    min_rank: u8,
}

/// The label the records of this commit receive: `min(cap, default at commit)`. Fails closed.
fn initial_label_for(
    c: &Connection,
    ws: &str,
    principal_id: &str,
    il: &InitialLabel,
) -> Result<Resolved, StoreError> {
    use memory_core::event::Privacy;
    authorize_principal(c, ws, principal_id, il.needs_read)?;
    let policy = crate::inbox::routes(c, ws)?;
    let min_rank = policy.bindings.get(principal_id).and_then(|b| {
        if b == "local" {
            return Some(0);
        }
        match policy.providers.get(b).map(String::as_str) {
            Some("trusted") => Some(Privacy::TrustedAgents.rank()),
            Some("external") => Some(Privacy::Shareable.rank()),
            _ => None,
        }
    });
    if il.needs_read && min_rank.is_none() {
        // the record is returned to its creator: the destination must still resolve
        return Err(blocked(
            "SHARING_POLICY_UNKNOWN",
            "the destination of this principal no longer resolves: nothing was written",
            vec![],
        ));
    }
    if policy_gate(c, ws, principal_id)? != il.gate {
        return Err(blocked(
            "POLICY_CHANGED",
            "the sharing policy changed while the request was in flight: nothing was written; repeat the request",
            vec![],
        ));
    }
    // the default is read in this transaction; absent or unreadable is the most restrictive
    let default = c
        .query_row(
            "SELECT value FROM sharing_policy INDEXED BY idx_policy_subject
             WHERE workspace_id = ?1 AND subject_kind = 'label' AND subject = ?2
             ORDER BY rev DESC LIMIT 1",
            params![ws, format!("default:{principal_id}")],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(db_err)?
        .and_then(|v| Privacy::parse(&v))
        .unwrap_or(Privacy::LocalOnly);
    let mut label = if default.rank() < il.cap.rank() {
        default
    } else {
        il.cap
    };
    // an unknown or unbound destination never authorizes wider sharing: a durable event of such
    // an agent is still accepted and processed, but only local
    if min_rank.is_none() {
        label = Privacy::LocalOnly;
    }
    Ok(Resolved {
        label,
        min_rank: min_rank.unwrap_or(3),
    })
}

/// Existing records a creation depends on must still be disclosable to its author: label
/// narrowings are outside the policy gate, so this is checked against the labels this
/// transaction sees. A failure writes nothing, names nothing and rolls back the whole batch.
fn check_dependencies(
    c: &Connection,
    ws: &str,
    ops: &[CommitOp],
    min_rank: u8,
) -> Result<(), StoreError> {
    let created: std::collections::HashSet<&str> = ops
        .iter()
        .filter_map(|o| match o {
            CommitOp::Memory(MemoryChange::Create { memory_id, .. }) => Some(memory_id.as_str()),
            _ => None,
        })
        .collect();
    for o in ops {
        let CommitOp::AddRelation(r) = o else {
            continue;
        };
        if r.kind != RelationKind::DependsOn
            || !created.contains(r.src.as_str())
            || created.contains(r.dst.as_str())
        {
            continue;
        }
        let privacy: Option<i64> = c
            .query_row(
                "SELECT privacy FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2",
                params![ws, r.dst],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        // absent or unreadable is not disclosable
        if !privacy.is_some_and(|p| p >= i64::from(min_rank)) {
            return Err(blocked(
                "DEPENDENCY_CHANGED",
                "a record this write depends on is no longer available to its author: nothing was written",
                vec![],
            ));
        }
    }
    Ok(())
}

pub(crate) fn blocked(code: &'static str, message: &str, items: Vec<String>) -> StoreError {
    StoreError::Blocked {
        code,
        message: message.into(),
        items,
    }
}

fn revalidate(c: &Connection, ctx: &mut Ctx, acc: &mut Acc, id: &str) -> Result<(), StoreError> {
    let graph = SqlGraph { c, ws: ctx.ws };
    let supports = graph.supports_of(id)?;
    let mut bad = Vec::new();
    for e in &supports {
        let st = graph.node(&e.dependent)?;
        match st {
            Some(s) if s.status == Status::Active && s.validity == Validity::Current => {}
            Some(s) => bad.push(format!(
                "{}: {}",
                e.dependent,
                if s.status == Status::Archived {
                    "archived"
                } else {
                    s.validity.as_str()
                }
            )),
            None => bad.push(format!("{}: missing", e.dependent)),
        }
    }
    if !bad.is_empty() {
        return Err(blocked(
            "SUPPORT_NOT_VALID",
            "a support of this memory is not valid: revalidate or replace it first",
            bad,
        ));
    }
    clear_marks(c, ctx, acc, id, None, true, "revalidated")?;
    // rebind revision-bound dependencies to the current revision of their supports (a new relation
    // revision; the old one is closed, never edited)
    for e in supports {
        let Some(b) = e.bound_rev else { continue };
        let cur = graph.node(&e.dependent)?.map_or(b, |s| s.rev);
        if cur == b {
            continue;
        }
        c.execute(
            "UPDATE relations SET removed_commit_seq = ?3, removed_by = ?4, removed_at_us = ?5 WHERE workspace_id = ?1 AND id = ?2",
            params![ctx.ws, e.relation_id, ctx.seq, ctx.principal, ctx.now],
        )
        .map_err(map_write)?;
        event(
            c,
            ctx,
            "relation_removed",
            &e.relation_id,
            Some(id),
            serde_json::json!({"rebound": true}),
        )?;
        let nid = new_id("rel");
        c.execute(
            "INSERT INTO relations(workspace_id, id, kind, src_memory_id, dst_memory_id, bound_rev, created_by, created_commit_seq, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![ctx.ws, nid, e.kind.as_str(), id, e.dependent, cur as i64, ctx.principal, ctx.seq, ctx.now],
        )
        .map_err(map_write)?;
        event(
            c,
            ctx,
            "relation_added",
            &nid,
            Some(id),
            serde_json::json!({"kind": e.kind.as_str(), "src": id, "dst": e.dependent, "bound_rev": cur, "rebound": true}),
        )?;
        acc.relation_ids.push(nid);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_memory(
    c: &Connection,
    ctx: &mut Ctx,
    change: &MemoryChange,
    cfg: SearchConfig,
    faults: &Faults,
    acc: &mut Acc,
    head: i64,
) -> Result<(), StoreError> {
    let ws = ctx.ws;
    let seq = ctx.seq;
    let (memory_id, body, op, before_rev, created_at_us, old_body) = match change {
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
            (
                memory_id.as_str(),
                body,
                ChangeOp::Create,
                None,
                ctx.now,
                None,
            )
        }
        MemoryChange::Update {
            memory_id,
            expected_rev,
            op,
            body,
        } => {
            let cur = crate::read::get_memory(c, ws, memory_id)?.ok_or(StoreError::NotFound)?;
            if cur.rev != *expected_rev {
                return Err(StoreError::Conflict {
                    memory_id: memory_id.clone(),
                    expected: *expected_rev,
                    actual: cur.rev,
                });
            }
            (
                memory_id.as_str(),
                body,
                *op,
                Some(*expected_rev),
                cur.created_at_us,
                Some(cur.body),
            )
        }
    };
    let rev: u64 = before_rev.map_or(1, |b| b + 1);
    let sha = memory_core::ids::sha256_hex(body.content.as_bytes());
    let evidence =
        serde_json::to_string(&body.evidence).map_err(|e| StoreError::Internal(e.to_string()))?;
    if op == ChangeOp::Create {
        c.execute("INSERT INTO memories(workspace_id, id, project_id, created_commit_seq) VALUES (?1,?2,?3,?4)", params![ws, memory_id, body.project_id, seq]).map_err(map_write)?;
    }
    c.execute(
        "INSERT INTO memory_revisions(workspace_id, memory_id, rev, commit_seq, project_id, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to, author_principal, recorded_at_us, content_sha256)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        params![ws, memory_id, rev as i64, seq, body.project_id, body.kind.as_str(), body.title, body.content, body.status.as_str(), body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(), evidence, body.valid_from, body.valid_to, ctx.principal, ctx.now, sha],
    )
    .map_err(map_write)?;
    c.execute("INSERT INTO commit_changes(workspace_id, commit_seq, memory_id, op, before_rev, after_rev) VALUES (?1,?2,?3,?4,?5,?6)", params![ws, seq, memory_id, op.as_str(), before_rev.map(|b| b as i64), rev as i64]).map_err(map_write)?;
    faults.hit(Fault::AfterRevision)?;
    let rid: i64 = if op == ChangeOp::Create {
        c.execute(
            "INSERT INTO current_state(workspace_id, memory_id, project_id, rev, commit_seq, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to, author_principal, created_at_us, updated_at_us, content_sha256)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
            params![ws, memory_id, body.project_id, rev as i64, seq, body.kind.as_str(), body.title, body.content, body.status.as_str(), body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(), evidence, body.valid_from, body.valid_to, ctx.principal, created_at_us, ctx.now, sha],
        )
        .map_err(map_write)?;
        c.last_insert_rowid()
    } else {
        c.execute(
            "UPDATE current_state SET project_id=?3, rev=?4, commit_seq=?5, kind=?6, title=?7, content=?8, status=?9, importance=?10, pinned=?11, verification=?12, source_kind=?13, evidence_json=?14, valid_from=?15, valid_to=?16, author_principal=?17, updated_at_us=?18, content_sha256=?19
             WHERE workspace_id=?1 AND memory_id=?2",
            params![ws, memory_id, body.project_id, rev as i64, seq, body.kind.as_str(), body.title, body.content, body.status.as_str(), body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(), evidence, body.valid_from, body.valid_to, ctx.principal, ctx.now, sha],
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
        crate::rank::record_length(c, rid)?;
    } else {
        c.execute(
            "UPDATE current_state SET fts_tokens = NULL WHERE rid = ?1",
            [rid],
        )
        .map_err(map_write)?;
    }
    faults.hit(Fault::AfterIndex)?;
    // the derived vector index learns of the revision in this transaction, and only queues it
    crate::index::on_revision(c, ws, memory_id, rev, body.status == Status::Active)?;
    let _ = head;
    if let Some(old) = &old_body
        && let Some(seed) = seed_for_change(memory_id, old, body, rev)
    {
        acc.seeds.push(seed);
    }
    if op == ChangeOp::Revalidate {
        revalidate(c, ctx, acc, memory_id)?;
    }
    acc.memory_ids.push(memory_id.to_string());
    Ok(())
}

fn apply_evidence(
    c: &Connection,
    ctx: &mut Ctx,
    acc: &mut Acc,
    e: &NewEvidence,
) -> Result<(), StoreError> {
    let exists: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM memory_revisions WHERE workspace_id = ?1 AND memory_id = ?2 AND rev = ?3)",
            params![ctx.ws, e.memory_id, e.memory_rev as i64],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if !exists {
        return Err(StoreError::NotFound);
    }
    let decided = e.state_by.is_some();
    c.execute(
        "INSERT INTO evidence(workspace_id, id, memory_id, memory_rev, kind, reference, digest_sha256, note, source_kind, author_principal, created_at_us, commit_seq, state, state_by, state_at_us, state_note, state_commit_seq)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,NULL,?16)",
        params![
            ctx.ws, e.id, e.memory_id, e.memory_rev as i64, e.kind.as_str(), e.reference, e.digest_sha256, e.note, e.source_kind.as_str(),
            ctx.principal, ctx.now, ctx.seq, e.state.as_str(), e.state_by, decided.then_some(ctx.now), decided.then_some(ctx.seq)
        ],
    )
    .map_err(map_write)?;
    event(
        c,
        ctx,
        "evidence_added",
        &e.id,
        Some(&e.memory_id),
        serde_json::json!({"kind": e.kind.as_str(), "rev": e.memory_rev, "state": e.state.as_str(), "digest": e.digest_sha256}),
    )?;
    acc.evidence_ids.push(e.id.clone());
    Ok(())
}

fn apply_evidence_state(
    c: &Connection,
    ctx: &mut Ctx,
    acc: &mut Acc,
    id: &str,
    state: EvidenceState,
    note: &Option<String>,
) -> Result<(), StoreError> {
    let ev = crate::versioning::get_evidence(c, ctx.ws, id)?.ok_or(StoreError::NotFound)?;
    if ev.state == EvidenceState::Rejected {
        return Err(StoreError::Invalid("rejected evidence is terminal".into()));
    }
    c.execute(
        "UPDATE evidence SET state = ?3, state_by = ?4, state_at_us = ?5, state_note = ?6, state_commit_seq = ?7 WHERE workspace_id = ?1 AND id = ?2",
        params![ctx.ws, id, state.as_str(), ctx.principal, ctx.now, note, ctx.seq],
    )
    .map_err(map_write)?;
    event(
        c,
        ctx,
        "evidence_state",
        id,
        Some(&ev.memory_id),
        serde_json::json!({"from": ev.state.as_str(), "to": state.as_str(), "rev": ev.memory_rev}),
    )?;
    acc.evidence_ids.push(id.to_string());
    // Losing the only authorised support of the CURRENT revision flags the memory and, through the
    // engine, its dependents. Rejecting a bare assertion, or evidence that is not the last
    // relied-upon item, changes nothing: independent support is preserved.
    if state == EvidenceState::Rejected && ev.state.is_relied_upon() {
        let cur = crate::read::get_memory(c, ctx.ws, &ev.memory_id)?;
        if let Some(cur) = cur
            && cur.rev == ev.memory_rev
            && cur.body.status == Status::Active
        {
            let remaining: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM evidence WHERE workspace_id = ?1 AND memory_id = ?2 AND memory_rev = ?3 AND id <> ?4 AND state IN ('verified', 'user_approved')",
                    params![ctx.ws, ev.memory_id, ev.memory_rev as i64, id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if remaining == 0 {
                if !cur.marks.iter().any(|m| m.kind == Validity::NeedsReview) {
                    add_mark(
                        c,
                        ctx,
                        acc,
                        &ev.memory_id,
                        Validity::NeedsReview,
                        "evidence_rejected",
                        Some(&ev.memory_id),
                        Some(ev.memory_rev),
                        None,
                        0,
                        std::slice::from_ref(&ev.memory_id),
                    )?;
                }
                acc.seeds.push(Seed {
                    memory_id: ev.memory_id.clone(),
                    cause: Cause::NeedsReview,
                });
            }
        }
    }
    Ok(())
}

fn apply_add_relation(
    c: &Connection,
    ctx: &mut Ctx,
    acc: &mut Acc,
    r: &NewRelation,
) -> Result<(), StoreError> {
    let graph = SqlGraph { c, ws: ctx.ws };
    let (Some(s), Some(d)) = (graph.node(&r.src)?, graph.node(&r.dst)?) else {
        return Err(StoreError::NotFound);
    };
    for (id, want, got) in [(&r.src, r.src_rev, s.rev), (&r.dst, r.dst_rev, d.rev)] {
        if want != got {
            return Err(StoreError::Conflict {
                memory_id: id.clone(),
                expected: want,
                actual: got,
            });
        }
    }
    if s.status == Status::Archived || d.status == Status::Archived {
        return Err(StoreError::Invalid(
            "relations can only be created between active memories".into(),
        ));
    }
    let exists: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM relations WHERE workspace_id = ?1 AND kind = ?2 AND src_memory_id = ?3 AND dst_memory_id = ?4 AND removed_commit_seq IS NULL)",
            params![ctx.ws, r.kind.as_str(), r.src, r.dst],
            |row| row.get(0),
        )
        .map_err(db_err)?;
    if exists {
        return Err(StoreError::AlreadyExists(
            "that relation already exists".into(),
        ));
    }
    if r.kind.is_dependency() {
        if d.validity != Validity::Current {
            return Err(blocked(
                "SUPPORT_NOT_VALID",
                "a dependency needs a valid current support",
                vec![format!("{}: {}", r.dst, d.validity.as_str())],
            ));
        }
        if would_cycle(&graph, &r.src, &r.dst, 1000)? {
            return Err(blocked(
                "RELATION_CYCLE",
                "this dependency would create a cycle (or the dependency graph is too large to verify)",
                vec![r.src.clone(), r.dst.clone()],
            ));
        }
    }
    let bound = (r.bind_revision && r.kind.is_dependency()).then_some(r.dst_rev as i64);
    c.execute(
        "INSERT INTO relations(workspace_id, id, kind, src_memory_id, dst_memory_id, bound_rev, created_by, created_commit_seq, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![ctx.ws, r.id, r.kind.as_str(), r.src, r.dst, bound, ctx.principal, ctx.seq, ctx.now],
    )
    .map_err(map_write)?;
    event(
        c,
        ctx,
        "relation_added",
        &r.id,
        Some(&r.src),
        serde_json::json!({"kind": r.kind.as_str(), "src": r.src, "dst": r.dst, "bound_rev": bound}),
    )?;
    acc.relation_ids.push(r.id.clone());
    match r.kind {
        RelationKind::Supersedes => {
            add_mark(
                c,
                ctx,
                acc,
                &r.dst,
                Validity::Superseded,
                "superseded_by",
                Some(&r.src),
                None,
                Some(&r.id),
                0,
                &[r.src.clone(), r.dst.clone()],
            )?;
            acc.seeds.push(Seed {
                memory_id: r.dst.clone(),
                cause: Cause::Superseded,
            });
        }
        RelationKind::Contradicts => {
            add_mark(
                c,
                ctx,
                acc,
                &r.src,
                Validity::Disputed,
                "contradicted",
                Some(&r.dst),
                None,
                Some(&r.id),
                0,
                &[r.dst.clone(), r.src.clone()],
            )?;
            add_mark(
                c,
                ctx,
                acc,
                &r.dst,
                Validity::Disputed,
                "contradicted",
                Some(&r.src),
                None,
                Some(&r.id),
                0,
                &[r.src.clone(), r.dst.clone()],
            )?;
            acc.seeds.push(Seed {
                memory_id: r.src.clone(),
                cause: Cause::Disputed,
            });
            acc.seeds.push(Seed {
                memory_id: r.dst.clone(),
                cause: Cause::Disputed,
            });
        }
        _ => {}
    }
    Ok(())
}

fn apply_remove_relation(
    c: &Connection,
    ctx: &mut Ctx,
    acc: &mut Acc,
    id: &str,
) -> Result<(), StoreError> {
    let rel = crate::versioning::get_relation(c, ctx.ws, id)?.ok_or(StoreError::NotFound)?;
    if rel.removed_commit_id.is_some() {
        return Err(StoreError::NotFound);
    }
    c.execute(
        "UPDATE relations SET removed_commit_seq = ?3, removed_by = ?4, removed_at_us = ?5 WHERE workspace_id = ?1 AND id = ?2",
        params![ctx.ws, id, ctx.seq, ctx.principal, ctx.now],
    )
    .map_err(map_write)?;
    event(
        c,
        ctx,
        "relation_removed",
        id,
        Some(&rel.src),
        serde_json::json!({"kind": rel.kind.as_str(), "src": rel.src, "dst": rel.dst}),
    )?;
    acc.relation_ids.push(id.to_string());
    // disputes and supersessions end with their relation; review flags on dependents stay until revalidated
    if matches!(
        rel.kind,
        RelationKind::Supersedes | RelationKind::Contradicts
    ) {
        for m in [&rel.src, &rel.dst] {
            clear_marks(c, ctx, acc, m, Some(id), false, "relation_removed")?;
        }
    }
    Ok(())
}

/// Seeds the impact preview would have used, computed from the CURRENT state and the proposed ops.
fn preview_seeds(c: &Connection, m: &CommitRequest) -> Result<Vec<Seed>, StoreError> {
    let mut out = Vec::new();
    for op in &m.ops {
        if let CommitOp::Memory(MemoryChange::Update {
            memory_id,
            expected_rev,
            body,
            ..
        }) = op
        {
            let cur = crate::read::get_memory(c, &m.workspace_id, memory_id)?
                .ok_or(StoreError::NotFound)?;
            if cur.rev != *expected_rev {
                return Err(StoreError::Conflict {
                    memory_id: memory_id.clone(),
                    expected: *expected_rev,
                    actual: cur.rev,
                });
            }
            if let Some(s) = seed_for_change(memory_id, &cur.body, body, cur.rev + 1) {
                out.push(s);
            }
        }
    }
    Ok(out)
}

/// One commit with no content change that marks memories for review.
pub(crate) fn mark_needs_review(
    c: &Connection,
    ws: &str,
    by: &str,
    now_us: i64,
    memories: &[String],
    reason: &str,
) -> Result<(), StoreError> {
    let head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let (seq, commit_id) = (head + 1, new_id("c"));
    c.execute("INSERT INTO commits(workspace_id, seq, commit_id, parent_seq, principal_id, message, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![ws, seq, commit_id, (head > 0).then_some(head), by, "redaction", now_us]).map_err(map_write)?;
    c.execute(
        "UPDATE workspaces SET commit_head = ?2 WHERE id = ?1",
        params![ws, seq],
    )
    .map_err(map_write)?;
    let mut ctx = Ctx {
        ws,
        seq,
        commit_id,
        principal: by,
        now: now_us,
        ord: 0,
    };
    let mut acc = Acc::default();
    for m in memories {
        add_mark(
            c,
            &mut ctx,
            &mut acc,
            m,
            Validity::NeedsReview,
            reason,
            None,
            None,
            None,
            0,
            &[],
        )?;
    }
    Ok(())
}

/// What a merge adds to an ordinary commit of main, in the same transaction.
pub(crate) struct MergeExtra<'a> {
    /// Runs right after the commit row exists: the permanent second parent.
    pub parents: &'a dyn Fn(i64) -> Result<(), StoreError>,
    /// Labels the merged records must have.
    pub labels: &'a [(String, memory_core::event::Privacy)],
    /// Records whose support did not come along as the branch had it.
    pub reviews: &'a [memory_core::merge::Review],
}

pub(crate) fn exec_commit(
    c: &Connection,
    m: &CommitRequest,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<WriteOutcome, StoreError> {
    exec_commit_with(c, m, cfg, faults, None)
}

pub(crate) fn exec_commit_with(
    c: &Connection,
    m: &CommitRequest,
    cfg: SearchConfig,
    faults: &Faults,
    merge: Option<&MergeExtra>,
) -> Result<WriteOutcome, StoreError> {
    let ws = m.workspace_id.as_str();
    // the consent and the identity of a logical operation, before anything about it is answered
    if let Some(op) = &m.operation {
        crate::operations::admit(c, ws, &m.principal_id, op, &m.request_digest)?;
    } else if (m.idempotency_key.as_deref())
        .is_some_and(|k| k.starts_with(memory_core::operation::KEY_PREFIX))
    {
        return Err(StoreError::Invalid(
            "this idempotency key belongs to a logical operation".into(),
        ));
    }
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
            // a replay that returns the record to its creator is a disclosure like any other: a
            // principal revoked (or stripped of read) since the first attempt does not receive it.
            // Unrelated policy revisions do not matter: no gate is compared here.
            if let Some(il) = m.initial_label.as_ref().filter(|il| il.needs_read) {
                authorize_principal(c, ws, &m.principal_id, il.needs_read)?;
            }
            let outcome: CommitOutcome = serde_json::from_str(&json)
                .map_err(|e| StoreError::Internal(format!("corrupt stored result: {e}")))?;
            return Ok(WriteOutcome::Commit {
                outcome,
                replayed: true,
            });
        }
    }
    let head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?
        .ok_or(StoreError::NotFound)?;
    // 0b. the initial label (ADR-0052): conditions the service's decision rested on are checked
    // HERE, against the state this transaction sees; stale input fails closed and writes nothing
    let initial: Option<memory_core::event::Privacy> = match &m.initial_label {
        None => None,
        Some(il) => {
            let r = initial_label_for(c, ws, &m.principal_id, il)?;
            check_dependencies(c, ws, &m.ops, r.min_rank)?;
            Some(r.label)
        }
    };
    // 1. a preview token is re-validated against the CURRENT state inside this transaction
    if let Some(token) = &m.expect_impact {
        let seeds = preview_seeds(c, m)?;
        let plan = memory_core::deps::plan(&SqlGraph { c, ws }, &seeds, &m.limits, false).map_err(
            |e| match e {
                PlanError::Store(s) => s,
                PlanError::Overflow { .. } => StoreError::Internal("unexpected overflow".into()),
            },
        )?;
        if plan.token != *token {
            return Err(blocked(
                "STALE_PREVIEW",
                "the dependency closure changed since the preview: preview again before writing",
                vec![],
            ));
        }
    }
    // 2. commit row (one linear chain per workspace)
    let seq = head + 1;
    let commit_id = new_id("c");
    c.execute("INSERT INTO commits(workspace_id, seq, commit_id, parent_seq, principal_id, message, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![ws, seq, commit_id, (head > 0).then_some(head), m.principal_id, m.message, m.now_us]).map_err(map_write)?;
    c.execute(
        "UPDATE workspaces SET commit_head = ?2 WHERE id = ?1",
        params![ws, seq],
    )
    .map_err(map_write)?;
    if let Some(x) = merge {
        (x.parents)(seq)?;
    }
    faults.hit(Fault::AfterCommitRow)?;
    let mut ctx = Ctx {
        ws,
        seq,
        commit_id: commit_id.clone(),
        principal: &m.principal_id,
        now: m.now_us,
        ord: 0,
    };
    let mut acc = Acc::default();
    // 3. operations, in order
    for op in &m.ops {
        match op {
            CommitOp::Memory(ch) => apply_memory(c, &mut ctx, ch, cfg, faults, &mut acc, head)?,
            CommitOp::AddEvidence(e) => apply_evidence(c, &mut ctx, &mut acc, e)?,
            CommitOp::SetEvidenceState {
                evidence_id,
                state,
                note,
            } => apply_evidence_state(c, &mut ctx, &mut acc, evidence_id, *state, note)?,
            CommitOp::AddRelation(r) => apply_add_relation(c, &mut ctx, &mut acc, r)?,
            CommitOp::RemoveRelation { relation_id } => {
                apply_remove_relation(c, &mut ctx, &mut acc, relation_id)?
            }
        }
    }
    // 3b. the initial label rows, in the same transaction as the records they label. The triggers
    // `state_privacy_follows_ledger` / `state_privacy_on_create` keep the ranking metadata equal
    // to the ledger, so no separate step can disagree with it.
    if let Some(label) = initial.filter(|l| *l != memory_core::event::Privacy::LocalOnly) {
        for op in &m.ops {
            if let CommitOp::Memory(MemoryChange::Create { memory_id, .. }) = op {
                c.execute(
                    "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
                     SELECT ?1, COALESCE(MAX(rev), 0) + 1, 'label', ?2, ?3, ?4, ?5 FROM sharing_policy WHERE workspace_id = ?1",
                    params![ws, memory_id, label.as_str(), m.principal_id, m.now_us],
                )
                .map_err(map_write)?;
            }
        }
    }
    if let Some(x) = merge {
        for (id, label) in x.labels {
            c.execute(
                "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
                 SELECT ?1, COALESCE(MAX(rev), 0) + 1, 'label', ?2, ?3, ?4, ?5 FROM sharing_policy WHERE workspace_id = ?1",
                params![ws, id, label.as_str(), m.principal_id, m.now_us],
            )
            .map_err(map_write)?;
        }
        for r in x.reviews {
            let marked = SqlGraph { c, ws }
                .node(&r.memory_id)?
                .is_none_or(|n| n.has_review_mark || n.status == Status::Archived);
            if !marked {
                add_mark(
                    c,
                    &mut ctx,
                    &mut acc,
                    &r.memory_id,
                    Validity::NeedsReview,
                    &r.reason,
                    Some(&r.trigger),
                    None,
                    None,
                    0,
                    &[r.trigger.clone(), r.memory_id.clone()],
                )?;
                acc.seeds.push(Seed {
                    memory_id: r.memory_id.clone(),
                    cause: Cause::NeedsReview,
                });
            }
        }
    }
    // 4. dependency engine: affected dependents are flagged in THIS transaction (all or nothing)
    if !acc.seeds.is_empty() {
        let plan = memory_core::deps::plan(&SqlGraph { c, ws }, &acc.seeds, &m.limits, true).map_err(|e| match e {
            PlanError::Store(s) => s,
            PlanError::Overflow { limit, .. } => blocked(
                "DEPENDENCY_LIMIT_EXCEEDED",
                &format!("this change would affect too many dependent memories ({limit}); nothing was changed"),
                vec![],
            ),
        })?;
        for pm in plan.marks.iter().filter(|p| !p.already_marked) {
            add_mark(
                c,
                &mut ctx,
                &mut acc,
                &pm.memory_id,
                Validity::NeedsReview,
                &pm.reason,
                Some(&pm.trigger_memory_id),
                pm.trigger_rev,
                Some(&pm.relation_id),
                pm.depth,
                &pm.path,
            )?;
        }
    }
    faults.hit(Fault::AfterDependency)?;
    // 5. result + idempotency record
    let mut seen = std::collections::HashSet::new();
    let mut records = Vec::new();
    for id in &acc.memory_ids {
        if seen.insert(id.clone())
            && let Some(r) = crate::read::get_memory(c, ws, id)?
        {
            records.push(r);
        }
    }
    let evidence = acc
        .evidence_ids
        .iter()
        .filter_map(|id| crate::versioning::get_evidence(c, ws, id).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let relations = acc
        .relation_ids
        .iter()
        .filter_map(|id| crate::versioning::get_relation(c, ws, id).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let outcome = CommitOutcome {
        commit: CommitInfo {
            commit_id: ctx.commit_id.clone(),
            workspace_id: ws.to_string(),
            seq: seq as u64,
            parent_commit_id: parent_commit_id(c, ws, head)?,
            author: m.principal_id.clone(),
            message: m.message.clone(),
            created_at_us: m.now_us,
        },
        record: records.first().cloned(),
        records,
        evidence,
        relations,
        validity: acc.validity,
    };
    if let Some(key) = &m.idempotency_key {
        let json =
            serde_json::to_string(&outcome).map_err(|e| StoreError::Internal(e.to_string()))?;
        c.execute("INSERT INTO operations(workspace_id, principal_id, idempotency_key, request_digest, result_json, created_at_us) VALUES (?1,?2,?3,?4,?5,?6)", params![ws, m.principal_id, key, m.request_digest, json, m.now_us]).map_err(map_write)?;
    }
    if let Some(op) = &m.operation {
        crate::operations::complete(
            c,
            ws,
            &m.principal_id,
            op,
            &m.request_digest,
            memory_core::operation::OperationResult::Commit,
            &ctx.commit_id,
            m.now_us,
        )?;
    }
    faults.hit(Fault::AfterOperation)?;
    Ok(WriteOutcome::Commit {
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
