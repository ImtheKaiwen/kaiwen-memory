//! M5-I (ADR-0054): one commit on a branch. The rules are those of a main commit (expected revision,
//! relation checks, dependency propagation, idempotency, all or nothing), applied to the branch's
//! EFFECTIVE state. Main is read, never written.

use crate::branch_access::{caller, changed, creation_label, min_rank, narrower, open, visible};
use crate::migrate::db_err;
use crate::overlay::{self, Overlay};
use crate::write::{Fault, Faults, blocked, map_write};
use memory_core::StoreError;
use memory_core::branch::*;
use memory_core::deps::{Cause, PlanError, Seed, seed_for_change, would_cycle};
use memory_core::event::Privacy;
use memory_core::ids::{new_id, sha256_hex};
use memory_core::model::*;
use memory_core::store::NewRelation;
use memory_core::validity::{RelationKind, Validity};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;

/// A finished request with this key, if any: `(result_seq, result_ref)`.
pub(crate) fn replay(
    c: &Connection,
    ws: &str,
    principal: &str,
    branch: &str,
    key: Option<&str>,
    digest: &str,
) -> Result<Option<(u64, Option<String>)>, StoreError> {
    let Some(key) = key else { return Ok(None) };
    let prior: Option<(String, String, i64, Option<String>)> = c
        .query_row(
            "SELECT branch_id, request_digest, result_seq, result_ref FROM branch_operations WHERE workspace_id = ?1 AND principal_id = ?2 AND idempotency_key = ?3",
            params![ws, principal, key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(db_err)?;
    match prior {
        None => Ok(None),
        Some((b, d, seq, r)) if b == branch && d == digest => Ok(Some((seq as u64, r))),
        Some(_) => Err(StoreError::IdempotencyMismatch),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn remember(
    c: &Connection,
    ws: &str,
    principal: &str,
    branch: &str,
    key: Option<&str>,
    digest: &str,
    seq: u64,
    result_ref: Option<&str>,
    now: i64,
    merge: bool,
) -> Result<(), StoreError> {
    if let Some(key) = key {
        c.execute(
            "INSERT INTO branch_operations(workspace_id, principal_id, idempotency_key, branch_id, request_digest, result_seq, result_ref, created_at_us, kind) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![ws, principal, key, branch, digest, seq as i64, result_ref, now, if merge { "merge" } else { "commit" }],
        )
        .map_err(map_write)?;
    }
    Ok(())
}

pub(crate) fn info(
    c: &Connection,
    ws: &str,
    branch: &str,
    seq: u64,
) -> Result<BranchCommitInfo, StoreError> {
    c.query_row(
        "SELECT commit_id, principal_id, message, created_at_us FROM branch_commits WHERE workspace_id = ?1 AND branch_id = ?2 AND seq = ?3",
        params![ws, branch, seq as i64],
        |r| {
            Ok(BranchCommitInfo {
                branch_id: branch.to_string(),
                seq,
                commit_id: r.get(0)?,
                author: r.get(1)?,
                message: r.get(2)?,
                created_at_us: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(db_err)?
    .ok_or(StoreError::NotFound)
}

/// The reference names a purged session or one of its events.
pub(crate) fn purged(c: &Connection, ws: &str, reference: &str) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM purged_sessions p WHERE p.workspace_id = ?1 AND ?2 = 'session:' || p.session_id)
             OR EXISTS(SELECT 1 FROM events e JOIN purged_sessions p ON p.workspace_id = e.workspace_id AND p.session_id = e.session_id
                       WHERE e.workspace_id = ?1 AND ?2 = 'event:' || e.id)",
        params![ws, reference],
        |r| r.get(0),
    )
    .map_err(db_err)
}

fn refuse_redacted(c: &Connection, ws: &str, id: &str) -> Result<(), StoreError> {
    if overlay::redacted(c, ws, id)? {
        return Err(blocked(
            "MEMORY_REDACTED",
            "the record was redacted: it takes no further change on any branch",
            vec![],
        ));
    }
    Ok(())
}

/// Commit row, revision or relation, review marks and idempotency record, all or nothing.
pub(crate) fn commit(
    c: &Connection,
    m: &BranchCommitRequest,
    faults: &Faults,
) -> Result<BranchOutcome, StoreError> {
    let ws = m.workspace_id.as_str();
    let who = caller(c, ws, &m.principal_id)?;
    let b = visible(c, ws, &who, &m.branch_id)?;
    if !who.grant.write || who.grant != m.grant {
        return Err(changed());
    }
    let rank = min_rank(c, ws, &who)?;
    if let Some((seq, r)) = replay(
        c,
        ws,
        &who.id,
        &b.id,
        m.idempotency_key.as_deref(),
        &m.request_digest,
    )? {
        let relation = matches!(
            m.op,
            BranchOp::AddRelation(_) | BranchOp::RemoveRelation { .. }
        );
        let (memory_id, relation_id) = if relation { (None, r) } else { (r, None) };
        return Ok(BranchOutcome::Committed {
            commit: info(c, ws, &b.id, seq)?,
            memory_id,
            relation_id,
            replayed: true,
        });
    }
    open(&b)?;
    let seq = b.head_seq + 1;
    let before = Overlay::new(c, &b, b.head_seq);
    let after = Overlay::new(c, &b, seq);
    // a record the caller may not see is a record that does not exist
    let sees = |id: &str| -> Result<bool, StoreError> { Ok(before.label(id)?.rank() >= rank) };
    c.execute(
        "INSERT INTO branch_commits(workspace_id, branch_id, seq, commit_id, principal_id, message, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![ws, b.id, seq as i64, new_id("bc"), who.id, m.message, m.now_us],
    )
    .map_err(map_write)?;
    c.execute(
        "UPDATE branches SET head_seq = ?3 WHERE workspace_id = ?1 AND id = ?2",
        params![ws, b.id, seq as i64],
    )
    .map_err(map_write)?;
    faults.hit(Fault::AfterCommitRow)?;
    let mut touched: BTreeSet<String> = BTreeSet::new();
    let mut seeds: Vec<Seed> = Vec::new();
    let (mut memory_id, mut relation_id) = (None, None);
    match &m.op {
        BranchOp::Create {
            memory_id: id,
            body,
        } => {
            let label = narrower(creation_label(c, ws, &who.id)?, m.label_cap);
            c.execute(
                "INSERT INTO branch_memories(workspace_id, memory_id, branch_id, created_seq) VALUES (?1,?2,?3,?4)",
                params![ws, id, b.id, seq as i64],
            )
            .map_err(map_write)?;
            insert_revision(c, m, id, 1, seq, ChangeOp::Create, label, body, &[])?;
            touched.insert(id.clone());
            memory_id = Some(id.clone());
        }
        BranchOp::Update {
            memory_id: id,
            expected_rev,
            op,
            body,
        } => {
            if !sees(id)? {
                return Err(StoreError::NotFound);
            }
            refuse_redacted(c, ws, id)?;
            let cur = before.record(id)?.ok_or(StoreError::NotFound)?;
            if cur.record.rev != *expected_rev {
                return Err(StoreError::Conflict {
                    memory_id: id.clone(),
                    expected: *expected_rev,
                    actual: cur.record.rev,
                });
            }
            let (rev, old) = (expected_rev + 1, &cur.record.body);
            insert_revision(c, m, id, rev, seq, *op, cur.label, body, &old.evidence)?;
            seeds.extend(seed_for_change(id, old, body, rev));
            touched.insert(id.clone());
            memory_id = Some(id.clone());
        }
        BranchOp::AddRelation(r) => {
            for id in [&r.src, &r.dst] {
                if !sees(id)? {
                    return Err(StoreError::NotFound);
                }
                refuse_redacted(c, ws, id)?;
            }
            add_relation(c, &before, &who.id, r, seq, &mut seeds)?;
            touched.extend([r.src.clone(), r.dst.clone()]);
            relation_id = Some(r.id.clone());
        }
        BranchOp::RemoveRelation { relation_id: id } => {
            let r = before.relation(id)?.ok_or(StoreError::NotFound)?;
            if !sees(&r.src)? || !sees(&r.dst)? {
                return Err(StoreError::NotFound);
            }
            c.execute(
                "INSERT INTO branch_relation_removals(workspace_id, branch_id, relation_id, removed_seq, removed_by) VALUES (?1,?2,?3,?4,?5)",
                params![ws, b.id, id, seq as i64, who.id],
            )
            .map_err(map_write)?;
            touched.extend([r.src, r.dst]);
            relation_id = Some(id.clone());
        }
    }
    for id in &touched {
        c.execute(
            "INSERT INTO branch_commit_memories(workspace_id, branch_id, seq, memory_id) VALUES (?1,?2,?3,?4)",
            params![ws, b.id, seq as i64, id],
        )
        .map_err(map_write)?;
    }
    faults.hit(Fault::AfterRevision)?;
    propagate(c, m, &after, &seeds)?;
    faults.hit(Fault::AfterDependency)?;
    remember(
        c,
        ws,
        &who.id,
        &b.id,
        m.idempotency_key.as_deref(),
        &m.request_digest,
        seq,
        memory_id.as_deref().or(relation_id.as_deref()),
        m.now_us,
        false,
    )?;
    faults.hit(Fault::AfterOperation)?;
    Ok(BranchOutcome::Committed {
        commit: info(c, ws, &b.id, seq)?,
        memory_id,
        relation_id,
        replayed: false,
    })
}

/// The dependency engine over the branch's effective state, in this transaction.
fn propagate(
    c: &Connection,
    m: &BranchCommitRequest,
    after: &Overlay,
    seeds: &[Seed],
) -> Result<(), StoreError> {
    if seeds.is_empty() {
        return Ok(());
    }
    let plan = memory_core::deps::plan(after, seeds, &m.limits, true).map_err(|e| match e {
        PlanError::Store(s) => s,
        PlanError::Overflow { limit, .. } => blocked(
            "DEPENDENCY_LIMIT_EXCEEDED",
            &format!(
                "this change would affect too many dependent memories ({limit}); nothing was changed"
            ),
            vec![],
        ),
    })?;
    for pm in plan.marks.iter().filter(|p| !p.already_marked) {
        c.execute(
            "INSERT INTO branch_marks(workspace_id, branch_id, memory_id, created_seq, reason, trigger_memory_id, path_json) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                after.ws,
                after.branch,
                pm.memory_id,
                after.seq as i64,
                pm.reason,
                pm.trigger_memory_id,
                serde_json::to_string(&pm.path).map_err(|e| StoreError::Internal(e.to_string()))?
            ],
        )
        .map_err(map_write)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_revision(
    c: &Connection,
    m: &BranchCommitRequest,
    id: &str,
    rev: u64,
    seq: u64,
    op: ChangeOp,
    label: Privacy,
    body: &RevisionBody,
    known: &[Evidence],
) -> Result<(), StoreError> {
    // like the evidence registry of main: nothing new may cite a purged session or its events
    for e in body.evidence.iter().filter(|e| !known.contains(e)) {
        if purged(c, &m.workspace_id, &e.reference)? {
            return Err(StoreError::Invalid("session was purged".into()));
        }
    }
    let evidence =
        serde_json::to_string(&body.evidence).map_err(|e| StoreError::Internal(e.to_string()))?;
    c.execute(
        "INSERT INTO branch_revisions(workspace_id, branch_id, memory_id, rev, commit_seq, op, label, project_id, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to, author_principal, recorded_at_us, content_sha256)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        params![
            m.workspace_id, m.branch_id, id, rev as i64, seq as i64, op.as_str(), label.as_str(),
            body.project_id, body.kind.as_str(), body.title, body.content, body.status.as_str(),
            body.importance as i64, body.pinned as i64, body.verification.as_str(), body.source_kind.as_str(),
            evidence, body.valid_from, body.valid_to, m.principal_id, m.now_us,
            sha256_hex(body.content.as_bytes())
        ],
    )
    .map_err(map_write)?;
    Ok(())
}

/// The rules of `write::apply_add_relation`, over the branch's effective state.
fn add_relation(
    c: &Connection,
    before: &Overlay,
    by: &str,
    r: &NewRelation,
    seq: u64,
    seeds: &mut Vec<Seed>,
) -> Result<(), StoreError> {
    let (Some(s), Some(d)) = (before.record(&r.src)?, before.record(&r.dst)?) else {
        return Err(StoreError::NotFound);
    };
    for (id, want, got) in [
        (&r.src, r.src_rev, s.record.rev),
        (&r.dst, r.dst_rev, d.record.rev),
    ] {
        if want != got {
            return Err(StoreError::Conflict {
                memory_id: id.clone(),
                expected: want,
                actual: got,
            });
        }
    }
    if [&s, &d]
        .iter()
        .any(|x| x.record.body.status == Status::Archived)
    {
        return Err(StoreError::Invalid(
            "relations can only be created between active memories".into(),
        ));
    }
    if before
        .relations_of(&r.src)?
        .iter()
        .any(|x| x.kind == r.kind && x.src == r.src && x.dst == r.dst)
    {
        return Err(StoreError::AlreadyExists(
            "that relation already exists".into(),
        ));
    }
    if r.kind.is_dependency() {
        if d.record.validity != Validity::Current {
            return Err(blocked(
                "SUPPORT_NOT_VALID",
                "a dependency needs a valid current support",
                vec![format!("{}: {}", r.dst, d.record.validity.as_str())],
            ));
        }
        if would_cycle(before, &r.src, &r.dst, 1000)? {
            return Err(blocked(
                "RELATION_CYCLE",
                "this dependency would create a cycle (or the dependency graph is too large to verify)",
                vec![r.src.clone(), r.dst.clone()],
            ));
        }
    }
    let bound = (r.bind_revision && r.kind.is_dependency()).then_some(r.dst_rev as i64);
    c.execute(
        "INSERT INTO branch_relations(workspace_id, branch_id, id, kind, src_memory_id, dst_memory_id, bound_rev, created_by, created_seq) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![before.ws, before.branch, r.id, r.kind.as_str(), r.src, r.dst, bound, by, seq as i64],
    )
    .map_err(map_write)?;
    let mut seed = |id: &String, cause| {
        seeds.push(Seed {
            memory_id: id.clone(),
            cause,
        })
    };
    match r.kind {
        RelationKind::Supersedes => seed(&r.dst, Cause::Superseded),
        RelationKind::Contradicts => {
            seed(&r.src, Cause::Disputed);
            seed(&r.dst, Cause::Disputed);
        }
        _ => {}
    }
    Ok(())
}
