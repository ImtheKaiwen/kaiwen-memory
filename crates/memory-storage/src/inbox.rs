//! M3 persistence: event inbox, capture cursors, sessions, checkpoints, sharing policy, context
//! receipts and the consistent context snapshot. Writes run on the writer thread inside the
//! command's SAVEPOINT; they are durable before anything is acknowledged.

use crate::SqliteStore;
use crate::migrate::db_err;
use crate::prof::{end, span};
use crate::rank;
use crate::read;
use crate::write::{Faults, exec_commit, map_write};
use memory_core::StoreError;
use memory_core::capture::Cursor;
use memory_core::context::{DeliveryState, DepLink, Receipt, Snapshot, TermHits};
use memory_core::event::*;
use memory_core::inbox::*;
use memory_core::model::Principal;
use memory_core::operation::{OperationContext, OperationRecord, OperationResult};
use memory_core::search::SearchConfig;
use memory_core::store::WriteOutcome;
use memory_core::validity::RelationKind;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value};
use std::collections::BTreeSet;

const EVENT_COLS: &str = "workspace_id, id, principal_id, project_id, session_id, protocol, event_type, client_type, client_version, event_ts, ingested_at_us, source_kind, source_ref, source_offset, privacy, idempotency_key, payload_sha256, payload_json, state, attempts, reason, processed_commit_seq";
const SESSION_COLS: &str = "workspace_id, id, principal_id, project_id, client_type, state, revision, epoch, unsaved_events, checkpoint_requested, created_at_us, last_activity_us";
const CHECKPOINT_COLS: &str = "workspace_id, id, session_id, principal_id, project_id, number, session_revision, memory_commit_seq, trigger_kind, privacy, digest_sha256, body_json, created_at_us";
const MAX_SNAPSHOT_RECORDS: usize = 400;
/// Permitted records that cannot be delivered, listed per query only to be reported.
const MAX_REPORTED: usize = 50;

fn corrupt(what: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidParameterName(format!("corrupt {what} value in the vault"))
}

fn json_err(e: serde_json::Error) -> StoreError {
    StoreError::Internal(e.to_string())
}

fn blocked(code: &'static str, message: &str) -> StoreError {
    StoreError::Blocked {
        code,
        message: message.into(),
        items: Vec::new(),
    }
}

pub(crate) fn redaction_count(c: &Connection, ws: &str) -> Result<u64, StoreError> {
    c.query_row(
        "SELECT COUNT(*) FROM redactions WHERE workspace_id = ?1",
        [ws],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n as u64)
    .map_err(db_err)
}

/// Inside the writer's transaction: everything the package was authorized by still holds. The
/// transaction is serialized with every policy, grant, principal, session and redaction write.
fn receipt_is_current(
    c: &Connection,
    r: &Receipt,
    basis: &memory_core::inbox::ReceiptBasis,
) -> Result<(), StoreError> {
    let ws = r.workspace_id.as_str();
    let admin: Option<bool> = c
        .query_row(
            "SELECT is_admin FROM principals WHERE id = ?1 AND disabled_at_us IS NULL",
            [&r.principal_id],
            |x| x.get(0),
        )
        .optional()
        .map_err(db_err)?;
    let grant = match admin {
        Some(true) => Some(memory_core::model::Grant::FULL),
        Some(false) => crate::read::grant(c, &r.principal_id, ws)?,
        None => None,
    };
    let session = get_session(c, ws, &r.session_id)?;
    let current = grant == Some(basis.grant)
        && basis.grant.read
        && policy_revision(c, ws)? == r.policy_revision
        && session.is_some_and(|s| {
            s.principal_id == r.principal_id && s.epoch == r.epoch && s.state == basis.session_state
        })
        && redaction_count(c, ws)? == basis.redactions;
    if current {
        Ok(())
    } else {
        Err(blocked(
            "COMPILATION_STALE",
            "access, the sharing policy, the session or a redaction changed while the context was compiled: nothing was recorded",
        ))
    }
}

/// The workspaces that owe a redaction, as a JSON array for `json_each`.
pub(crate) fn owed_json(owed: &std::collections::BTreeSet<String>) -> Result<String, StoreError> {
    serde_json::to_string(owed).map_err(json_err)
}

fn event_from(r: &Row) -> rusqlite::Result<EventRecord> {
    let payload: Option<String> = r.get(17)?;
    Ok(EventRecord {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        principal_id: r.get(2)?,
        project_id: r.get(3)?,
        session_id: r.get(4)?,
        protocol: r.get(5)?,
        event_type: EventType::parse(&r.get::<_, String>(6)?).ok_or_else(|| corrupt("type"))?,
        client_type: r.get(7)?,
        client_version: r.get(8)?,
        event_ts: r.get(9)?,
        ingested_at_us: r.get(10)?,
        source_kind: r.get(11)?,
        source_ref: r.get(12)?,
        source_offset: r.get::<_, Option<i64>>(13)?.map(|v| v as u64),
        privacy: Privacy::parse(&r.get::<_, String>(14)?).ok_or_else(|| corrupt("privacy"))?,
        idempotency_key: r.get(15)?,
        payload_sha256: r.get(16)?,
        payload: payload
            .map(|p| serde_json::from_str(&p).map_err(|_| corrupt("payload")))
            .transpose()?,
        state: EventState::parse(&r.get::<_, String>(18)?).ok_or_else(|| corrupt("state"))?,
        attempts: r.get::<_, i64>(19)? as u32,
        reason: r.get(20)?,
        processed_commit_seq: r.get::<_, Option<i64>>(21)?.map(|v| v as u64),
    })
}

fn session_from(r: &Row) -> rusqlite::Result<Session> {
    Ok(Session {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        principal_id: r.get(2)?,
        project_id: r.get(3)?,
        client_type: r.get(4)?,
        state: SessionState::parse(&r.get::<_, String>(5)?).ok_or_else(|| corrupt("state"))?,
        revision: r.get::<_, i64>(6)? as u64,
        epoch: r.get::<_, i64>(7)? as u64,
        unsaved_events: r.get::<_, i64>(8)? as u64,
        checkpoint_requested: r.get::<_, i64>(9)? != 0,
        created_at_us: r.get(10)?,
        last_activity_us: r.get(11)?,
    })
}

fn checkpoint_from(r: &Row) -> rusqlite::Result<Checkpoint> {
    Ok(Checkpoint {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        session_id: r.get(2)?,
        principal_id: r.get(3)?,
        project_id: r.get(4)?,
        number: r.get::<_, i64>(5)? as u64,
        session_revision: r.get::<_, i64>(6)? as u64,
        memory_commit_seq: r.get::<_, i64>(7)? as u64,
        trigger: CheckpointTrigger::parse(&r.get::<_, String>(8)?)
            .ok_or_else(|| corrupt("trigger"))?,
        privacy: Privacy::parse(&r.get::<_, String>(9)?).ok_or_else(|| corrupt("privacy"))?,
        digest_sha256: r.get(10)?,
        body: serde_json::from_str(&r.get::<_, String>(11)?).map_err(|_| corrupt("checkpoint"))?,
        created_at_us: r.get(12)?,
    })
}

fn get_event(c: &Connection, ws: &str, id: &str) -> Result<Option<EventRecord>, StoreError> {
    c.query_row(
        &format!("SELECT {EVENT_COLS} FROM events WHERE workspace_id = ?1 AND id = ?2"),
        params![ws, id],
        event_from,
    )
    .optional()
    .map_err(db_err)
}

fn get_session(c: &Connection, ws: &str, id: &str) -> Result<Option<Session>, StoreError> {
    c.query_row(
        &format!("SELECT {SESSION_COLS} FROM sessions WHERE workspace_id = ?1 AND id = ?2"),
        params![ws, id],
        session_from,
    )
    .optional()
    .map_err(db_err)
}

fn cursor(c: &Connection, ws: &str, pr: &str, key: &str) -> Result<Option<Cursor>, StoreError> {
    c.query_row(
        "SELECT byte_offset, head_sha256, tail_sha256, file_born, generation, skipping FROM capture_cursors WHERE workspace_id = ?1 AND principal_id = ?2 AND source_key = ?3",
        params![ws, pr, key],
        |r| {
            Ok(Cursor {
                offset: r.get::<_, i64>(0)? as u64,
                head_sha256: r.get(1)?,
                tail_sha256: r.get(2)?,
                file_born: r.get(3)?,
                generation: r.get::<_, i64>(4)? as u64,
                skipping: r.get::<_, i64>(5)? != 0,
            })
        },
    )
    .optional()
    .map_err(db_err)
}

fn count(c: &Connection, sql: &str, args: &[&str]) -> Result<u64, StoreError> {
    c.query_row(sql, params_from_iter(args.iter()), |r| r.get::<_, i64>(0))
        .map(|n| n as u64)
        .map_err(db_err)
}

/// Lifecycle effects of a newly accepted event, in the same transaction as its acceptance.
fn session_effect(c: &Connection, e: &EventRecord) -> Result<(), StoreError> {
    let Some(sid) = &e.session_id else {
        return Ok(());
    };
    use EventType as T;
    let set = match e.event_type {
        T::UserMessageCaptured | T::AssistantMessageCaptured | T::ToolResultCaptured => {
            "unsaved_events = unsaved_events + 1"
        }
        T::CheckpointRequested => "checkpoint_requested = 1",
        T::ContextCompactionStarted => {
            "checkpoint_requested = MAX(checkpoint_requested, unsaved_events > 0)"
        }
        T::ContextCompactionCompleted => "epoch = epoch + 1, revision = revision + 1",
        T::SessionResumed => "state = 'active', epoch = epoch + 1, revision = revision + 1",
        T::SessionEnded => {
            "state = 'completed', revision = revision + 1, checkpoint_requested = MAX(checkpoint_requested, unsaved_events > 0)"
        }
        T::SessionStarted => "state = state",
    };
    c.execute(
        &format!(
            "UPDATE sessions SET {set}, last_activity_us = ?3 WHERE workspace_id = ?1 AND id = ?2"
        ),
        params![e.workspace_id, sid, e.ingested_at_us],
    )
    .map_err(map_write)?;
    Ok(())
}

const CANDIDATE_COLS: &str = "workspace_id, id, event_id, session_id, principal_id, project_id, span_start, span_end, text, kind, label, rule, generator, rules_version, class, state, reason, memory_id, created_at_us, expires_at_us";

fn candidate_from(r: &Row) -> rusqlite::Result<MemoryCandidate> {
    Ok(MemoryCandidate {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        event_id: r.get(2)?,
        session_id: r.get(3)?,
        principal_id: r.get(4)?,
        project_id: r.get(5)?,
        span_start: r.get::<_, i64>(6)? as u64,
        span_end: r.get::<_, i64>(7)? as u64,
        text: r.get(8)?,
        kind: r.get(9)?,
        label: r.get(10)?,
        rule: r.get(11)?,
        generator: r.get(12)?,
        rules_version: r.get(13)?,
        class: r.get(14)?,
        state: r.get(15)?,
        reason: r.get(16)?,
        memory_id: r.get(17)?,
        created_at_us: r.get(18)?,
        expires_at_us: r.get(19)?,
    })
}

/// A pending candidate over the quota is recorded as rejected, without its text.
fn insert_candidate(
    c: &Connection,
    k: &MemoryCandidate,
    max_pending: u64,
    now: i64,
) -> Result<(), StoreError> {
    let (mut state, mut reason, mut text) = (k.state.clone(), k.reason.clone(), k.text.clone());
    if state == "pending"
        && count(
            c,
            "SELECT COUNT(*) FROM memory_candidates WHERE workspace_id = ?1 AND state = 'pending'",
            &[&k.workspace_id],
        )? >= max_pending
    {
        (state, reason, text) = (
            "rejected".into(),
            Some("pending quota reached".into()),
            None,
        );
    }
    c.execute(
        &format!("INSERT INTO memory_candidates({CANDIDATE_COLS}, updated_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"),
        params![
            k.workspace_id, k.id, k.event_id, k.session_id, k.principal_id, k.project_id,
            k.span_start as i64, k.span_end as i64, text, k.kind, k.label, k.rule, k.generator,
            k.rules_version, k.class, state, reason, k.memory_id, k.created_at_us, k.expires_at_us,
            now
        ],
    )
    .map_err(map_write)?;
    Ok(())
}

/// `existing` is the count BEFORE the insert; checked inside the writer transaction.
fn within_quota(existing: u64, max: u64, message: &str) -> Result<(), StoreError> {
    if existing >= max {
        return Err(blocked("QUOTA_EXCEEDED", message));
    }
    Ok(())
}

fn accept(
    c: &Connection,
    events: &[EventRecord],
    advance: Option<&CursorAdvance>,
    limits: &EventLimits,
    operation: Option<&OperationContext>,
) -> Result<M3Outcome, StoreError> {
    if let Some(op) = operation {
        let [e] = events else {
            return Err(StoreError::Invalid("an operation is one event".into()));
        };
        crate::operations::admit(c, &e.workspace_id, &e.principal_id, op, &e.payload_sha256)?;
    }
    if let Some(a) = advance {
        let now = cursor(c, &a.workspace_id, &a.principal_id, &a.source_key)?;
        if now != a.expected {
            return Err(blocked(
                "CAPTURE_CONFLICT",
                "the source cursor moved: another capture ran concurrently, retry",
            ));
        }
    }
    let mut out = Vec::with_capacity(events.len());
    let mut inserted: Vec<&EventRecord> = Vec::new();
    for e in events {
        let prior: Option<(String, String, String)> = c
            .query_row(
                "SELECT id, payload_sha256, state FROM events WHERE workspace_id = ?1 AND principal_id = ?2 AND idempotency_key = ?3",
                params![e.workspace_id, e.principal_id, e.idempotency_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(db_err)?;
        if let Some((id, sha, state)) = prior {
            // a purged event keeps no digest: its key alone is recognised, and nothing is written
            if !sha.is_empty() && sha != e.payload_sha256 {
                return Err(StoreError::IdempotencyMismatch);
            }
            let state = EventState::parse(&state)
                .ok_or_else(|| StoreError::Internal("corrupt event state".into()))?;
            out.push((id, state, true));
            continue;
        }
        if let Some(sid) = &e.session_id {
            let purged: bool = c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM purged_sessions WHERE workspace_id = ?1 AND session_id = ?2)",
                    params![e.workspace_id, sid],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if purged {
                return Err(blocked("SESSION_PURGED", "the session was purged"));
            }
        }
        let payload = e
            .payload
            .as_ref()
            .map(|p| serde_json::to_string(p).map_err(json_err))
            .transpose()?;
        c.execute(
            &format!("INSERT INTO events({EVENT_COLS}, updated_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?11)"),
            params![
                e.workspace_id, e.id, e.principal_id, e.project_id, e.session_id, e.protocol,
                e.event_type.as_str(), e.client_type, e.client_version, e.event_ts, e.ingested_at_us,
                e.source_kind, e.source_ref, e.source_offset.map(|v| v as i64), e.privacy.as_str(),
                e.idempotency_key, e.payload_sha256, payload, e.state.as_str(), 0i64, e.reason,
                Option::<i64>::None
            ],
        )
        .map_err(map_write)?;
        if e.state == EventState::Accepted {
            session_effect(c, e)?;
        }
        if let Some(op) = operation {
            crate::operations::complete(
                c,
                &e.workspace_id,
                &e.principal_id,
                op,
                &e.payload_sha256,
                OperationResult::Event,
                &e.id,
                e.ingested_at_us,
            )?;
        }
        inserted.push(e);
        out.push((e.id.clone(), e.state, false));
    }
    // quotas are checked after insertion so that a pure replay never fails on a full inbox
    if let Some(first) = inserted.first() {
        let pending = count(
            c,
            "SELECT COUNT(*) FROM events WHERE workspace_id = ?1 AND principal_id = ?2 AND state IN ('accepted','processing','quarantined')",
            &[&first.workspace_id, &first.principal_id],
        )?;
        if pending > limits.max_pending_per_principal {
            return Err(blocked(
                "EVENT_QUOTA_EXCEEDED",
                "too many unfinished events for this principal: process or reject some first",
            ));
        }
        let retained = count(
            c,
            "SELECT COUNT(*) FROM events WHERE workspace_id = ?1 AND payload_json IS NOT NULL",
            &[&first.workspace_id],
        )?;
        if retained > limits.max_retained_per_workspace {
            return Err(blocked(
                "EVENT_QUOTA_EXCEEDED",
                "the workspace event inbox is full",
            ));
        }
    }
    if let Some(a) = advance {
        let n = &a.next;
        c.execute(
            "INSERT INTO capture_cursors(workspace_id, principal_id, source_key, byte_offset, head_sha256, tail_sha256, file_born, generation, skipping, updated_at_us)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(workspace_id, principal_id, source_key) DO UPDATE SET byte_offset=?4, head_sha256=?5, tail_sha256=?6, file_born=?7, generation=?8, skipping=?9, updated_at_us=?10",
            params![a.workspace_id, a.principal_id, a.source_key, n.offset as i64, n.head_sha256, n.tail_sha256, n.file_born, n.generation as i64, n.skipping as i64, memory_core::time::now_us()],
        )
        .map_err(map_write)?;
    }
    Ok(M3Outcome::Accepted(out))
}

/// The checkpoint `op` saved, as it is now.
fn saved_checkpoint(
    c: &Connection,
    ws: &str,
    op: &OperationRecord,
) -> Result<M3Outcome, StoreError> {
    if op.result != OperationResult::Checkpoint {
        return Err(StoreError::Internal("unexpected operation result".into()));
    }
    let checkpoint = c
        .query_row(
            &format!(
                "SELECT {CHECKPOINT_COLS} FROM checkpoints WHERE workspace_id = ?1 AND id = ?2"
            ),
            params![ws, op.result_ref],
            checkpoint_from,
        )
        .optional()
        .map_err(db_err)?
        .ok_or_else(crate::operations::already_committed)?;
    Ok(M3Outcome::Checkpoint {
        checkpoint: Box::new(checkpoint),
        created: false,
    })
}

fn create_checkpoint(c: &Connection, d: &CheckpointDraft) -> Result<M3Outcome, StoreError> {
    let ws = d.workspace_id.as_str();
    if let Some((op, digest)) = &d.operation
        && let Some(done) = crate::operations::admit(c, ws, &d.principal_id, op, digest)?
    {
        return saved_checkpoint(c, ws, &done);
    }
    let session = get_session(c, ws, &d.session_id)?.ok_or(StoreError::NotFound)?;
    let head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let latest = c
        .query_row(
            &format!("SELECT {CHECKPOINT_COLS} FROM checkpoints WHERE workspace_id = ?1 AND session_id = ?2 ORDER BY number DESC LIMIT 1"),
            params![ws, d.session_id],
            checkpoint_from,
        )
        .optional()
        .map_err(db_err)?;
    let mut number = 1;
    let mut created = true;
    let mut id = d.id.clone();
    if let Some(l) = latest {
        number = l.number + 1;
        // nothing changed since the last one: do not create a redundant checkpoint
        if l.digest_sha256 == d.digest_sha256 && l.memory_commit_seq == head as u64 {
            created = false;
            id = l.id;
        }
    }
    if created {
        within_quota(
            count(
                c,
                "SELECT COUNT(*) FROM checkpoints WHERE workspace_id = ?1",
                &[ws],
            )?,
            d.quota,
            "the workspace checkpoint quota is reached (quotas.max_checkpoints_per_workspace)",
        )?;
        c.execute(
            &format!("INSERT INTO checkpoints({CHECKPOINT_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)"),
            params![
                ws, id, d.session_id, d.principal_id, session.project_id, number as i64,
                session.revision as i64, head, d.trigger.as_str(), d.privacy.as_str(), d.digest_sha256,
                serde_json::to_string(&d.body).map_err(json_err)?, d.now_us
            ],
        )
        .map_err(map_write)?;
    }
    c.execute(
        "UPDATE sessions SET unsaved_events = 0, checkpoint_requested = 0, last_activity_us = ?3 WHERE workspace_id = ?1 AND id = ?2",
        params![ws, d.session_id, d.now_us],
    )
    .map_err(map_write)?;
    // content decides whether a new checkpoint is needed; the operation decides whether this save
    // already happened. Two operations with the same content may name one checkpoint.
    if let Some((op, digest)) = &d.operation {
        crate::operations::complete(
            c,
            ws,
            &d.principal_id,
            op,
            digest,
            OperationResult::Checkpoint,
            &id,
            d.now_us,
        )?;
    }
    let checkpoint = c
        .query_row(
            &format!(
                "SELECT {CHECKPOINT_COLS} FROM checkpoints WHERE workspace_id = ?1 AND id = ?2"
            ),
            params![ws, id],
            checkpoint_from,
        )
        .map_err(db_err)?;
    Ok(M3Outcome::Checkpoint {
        checkpoint: Box::new(checkpoint),
        created,
    })
}

fn transition(
    c: &Connection,
    ws: &str,
    id: &str,
    from: EventState,
    to: EventState,
    reason: Option<&str>,
    now: i64,
) -> Result<(), StoreError> {
    // an operator retry starts a fresh attempt budget
    let reset = from == EventState::Quarantined && to == EventState::Accepted;
    let n = c
        .execute(
            "UPDATE events SET state = ?4, reason = ?5, updated_at_us = ?6, attempts = CASE WHEN ?7 THEN 0 ELSE attempts END
             WHERE workspace_id = ?1 AND id = ?2 AND state = ?3",
            params![ws, id, from.as_str(), to.as_str(), reason, now, reset],
        )
        .map_err(map_write)?;
    if n != 1 {
        return Err(blocked(
            "EVENT_STATE_CONFLICT",
            "the event is not in the expected state",
        ));
    }
    Ok(())
}

pub(crate) fn exec(
    c: &Connection,
    cmd: &M3Command,
    cfg: SearchConfig,
    faults: &Faults,
    owed: &std::collections::BTreeSet<String>,
) -> Result<WriteOutcome, StoreError> {
    let out = match cmd {
        M3Command::AcceptEvents {
            events,
            cursor,
            limits,
            operation,
        } => accept(c, events, cursor.as_ref(), limits, operation.as_ref())?,
        M3Command::ClaimEvents {
            workspace_id,
            limit,
            now_us,
        } => {
            // a payload an owed redaction covers is not handed to the processor
            let ids: Vec<(String, String)> = {
                let mut st = c
                    .prepare_cached(
                        "SELECT workspace_id, id FROM events WHERE state = 'accepted' AND (?1 IS NULL OR workspace_id = ?1) AND workspace_id NOT IN (SELECT value FROM json_each(?3)) ORDER BY ingested_at_us, rowid LIMIT ?2",
                    )
                    .map_err(db_err)?;
                st.query_map(
                    params![workspace_id, *limit as i64, owed_json(owed)?],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(db_err)?
                .collect::<Result<_, _>>()
                .map_err(db_err)?
            };
            let mut claimed = Vec::with_capacity(ids.len());
            for (ws, id) in ids {
                c.execute(
                    "UPDATE events SET state = 'processing', attempts = attempts + 1, updated_at_us = ?3 WHERE workspace_id = ?1 AND id = ?2",
                    params![ws, id, now_us],
                )
                .map_err(map_write)?;
                claimed.push(get_event(c, &ws, &id)?.ok_or(StoreError::NotFound)?);
            }
            M3Outcome::Claimed(claimed)
        }
        M3Command::FinishEvent {
            workspace_id,
            event_id,
            commit,
            checkpoint,
            candidates,
            labels,
            max_pending,
            now_us,
        } => {
            // state change first: a second processor of the same event fails here and its
            // savepoint (including any commit) is rolled back
            transition(
                c,
                workspace_id,
                event_id,
                EventState::Processing,
                EventState::Processed,
                None,
                *now_us,
            )?;
            if commit.is_some() || checkpoint.is_some() {
                crate::operations::event_may_commit(c, workspace_id, event_id)?;
            }
            let mut seq = None;
            if let Some(req) = commit {
                match exec_commit(c, req, cfg, faults)? {
                    WriteOutcome::Commit { outcome, .. } => seq = Some(outcome.commit.seq),
                    _ => return Err(StoreError::Internal("unexpected outcome".into())),
                }
            }
            if let Some(d) = checkpoint {
                create_checkpoint(c, d)?;
            }
            if let Some(s) = seq {
                // `processed` is terminal for the state column only
                c.execute(
                    "UPDATE events SET processed_commit_seq = ?3 WHERE workspace_id = ?1 AND id = ?2",
                    params![workspace_id, event_id, s as i64],
                )
                .map_err(map_write)?;
            }
            for k in candidates {
                insert_candidate(c, k, *max_pending, *now_us)?;
            }
            for (memory, label, by) in labels {
                c.execute(
                    "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
                     SELECT ?1, COALESCE(MAX(rev), 0) + 1, 'label', ?2, ?3, ?4, ?5 FROM sharing_policy WHERE workspace_id = ?1",
                    params![workspace_id, memory, label, by, now_us],
                )
                .map_err(map_write)?;
            }
            M3Outcome::Finished(seq)
        }
        M3Command::ResolveCandidate {
            workspace_id,
            id,
            state,
            memory_id,
            commit,
            now_us,
        } => {
            if let Some(req) = commit {
                match exec_commit(c, req, cfg, faults)? {
                    WriteOutcome::Commit { .. } => {}
                    _ => return Err(StoreError::Internal("unexpected outcome".into())),
                }
            }
            let n = c
                .execute(
                    "UPDATE memory_candidates SET state = ?3, memory_id = ?4, text = NULL, updated_at_us = ?5
                     WHERE workspace_id = ?1 AND id = ?2 AND state = 'pending' AND expires_at_us > ?5",
                    params![workspace_id, id, state, memory_id, now_us],
                )
                .map_err(map_write)?;
            if n != 1 {
                return Err(blocked(
                    "CANDIDATE_STATE_CONFLICT",
                    "the candidate is no longer pending",
                ));
            }
            M3Outcome::Done
        }
        M3Command::TransitionEvent {
            workspace_id,
            event_id,
            from,
            to,
            reason,
            now_us,
        } => {
            transition(
                c,
                workspace_id,
                event_id,
                *from,
                *to,
                reason.as_deref(),
                *now_us,
            )?;
            M3Outcome::Done
        }
        M3Command::RecoverProcessing {
            max_attempts,
            now_us,
        } => {
            let n = c
                .execute(
                    "UPDATE events SET state = CASE WHEN attempts >= ?1 THEN 'quarantined' ELSE 'accepted' END,
                         reason = 'processing was interrupted', updated_at_us = ?2 WHERE state = 'processing'",
                    params![max_attempts, now_us],
                )
                .map_err(map_write)?;
            M3Outcome::Count(n as u64)
        }
        M3Command::Maintain {
            purge_before_us,
            idle_before_us,
            now_us,
        } => {
            let n = c
                .execute(
                    "UPDATE events SET payload_json = NULL, updated_at_us = ?2 WHERE state IN ('processed','rejected') AND payload_json IS NOT NULL AND updated_at_us < ?1",
                    params![purge_before_us, now_us],
                )
                .map_err(map_write)?;
            c.execute(
                "UPDATE memory_candidates SET state = 'expired', text = NULL, updated_at_us = ?1 WHERE state = 'pending' AND expires_at_us <= ?1",
                [now_us],
            )
            .map_err(map_write)?;
            c.execute(
                "UPDATE sessions SET state = 'interrupted', revision = revision + 1 WHERE state = 'active' AND last_activity_us < ?1",
                [idle_before_us],
            )
            .map_err(map_write)?;
            M3Outcome::Count(n as u64)
        }
        M3Command::Redact {
            workspace_id,
            request,
            confirm,
            by,
            now_us,
        } => M3Outcome::Redacted(crate::redact::request(
            c,
            workspace_id,
            request,
            confirm.as_deref(),
            by,
            *now_us,
            cfg,
            faults,
        )?),
        M3Command::CreateSession(s, conversation, quotas) => {
            if let Some(r) = conversation {
                let purged: bool = c
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM blocked_conversations WHERE workspace_id = ?1 AND conversation_ref = ?2)",
                        params![s.workspace_id, r],
                        |r| r.get(0),
                    )
                    .map_err(db_err)?;
                if purged {
                    return Err(blocked(
                        "CONVERSATION_PURGED",
                        "this conversation was purged and is not accepted again",
                    ));
                }
            }
            within_quota(
                count(
                    c,
                    "SELECT COUNT(*) FROM sessions WHERE workspace_id = ?1 AND principal_id = ?2 AND state = 'active'",
                    &[&s.workspace_id, &s.principal_id],
                )?,
                quotas.max_active_sessions_per_principal,
                "too many active sessions for this principal: end some first",
            )?;
            within_quota(
                count(
                    c,
                    "SELECT COUNT(*) FROM sessions WHERE workspace_id = ?1",
                    &[&s.workspace_id],
                )?,
                quotas.max_sessions_per_workspace,
                "the workspace session quota is reached (quotas.max_sessions_per_workspace)",
            )?;
            c.execute(
                &format!("INSERT INTO sessions({SESSION_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"),
                params![
                    s.workspace_id, s.id, s.principal_id, s.project_id, s.client_type, s.state.as_str(),
                    s.revision as i64, s.epoch as i64, s.unsaved_events as i64, s.checkpoint_requested,
                    s.created_at_us, s.last_activity_us
                ],
            )
            .map_err(map_write)?;
            if let Some(r) = conversation {
                c.execute(
                    "UPDATE sessions SET conversation_ref = ?3 WHERE workspace_id = ?1 AND id = ?2",
                    params![s.workspace_id, s.id, r],
                )
                .map_err(map_write)?;
            }
            M3Outcome::Session(s.clone())
        }
        M3Command::UpdateSession {
            workspace_id,
            session_id,
            state,
            new_epoch,
            now_us,
        } => {
            let n = c
                .execute(
                    "UPDATE sessions SET state = COALESCE(?3, state), epoch = epoch + ?4, revision = revision + 1, last_activity_us = ?5,
                         checkpoint_requested = CASE WHEN ?3 IN ('completed','interrupted') THEN MAX(checkpoint_requested, unsaved_events > 0) ELSE checkpoint_requested END
                     WHERE workspace_id = ?1 AND id = ?2",
                    params![workspace_id, session_id, state.map(|s| s.as_str()), *new_epoch as i64, now_us],
                )
                .map_err(map_write)?;
            if n != 1 {
                return Err(StoreError::NotFound);
            }
            M3Outcome::Session(
                get_session(c, workspace_id, session_id)?.ok_or(StoreError::NotFound)?,
            )
        }
        M3Command::CreateCheckpoint(d) => create_checkpoint(c, d)?,
        M3Command::ReplayCheckpoint {
            workspace_id: ws,
            principal_id,
            operation,
            request_digest,
        } => match crate::operations::admit(c, ws, principal_id, operation, request_digest)? {
            Some(done) => saved_checkpoint(c, ws, &done)?,
            None => return Err(StoreError::NotFound),
        },
        M3Command::SetPolicy {
            workspace_id,
            subject_kind,
            subject,
            value,
            changed_by,
            now_us,
        } => {
            let rev: i64 = c
                .query_row(
                    "SELECT COALESCE(MAX(rev), 0) + 1 FROM sharing_policy WHERE workspace_id = ?1",
                    [workspace_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            c.execute(
                "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![workspace_id, rev, subject_kind, subject, value, changed_by, now_us],
            )
            .map_err(map_write)?;
            M3Outcome::Policy(rev as u64)
        }
        M3Command::SaveReceipt(save) => {
            let memory_core::inbox::ReceiptSave {
                receipt: r,
                basis,
                quota,
            } = &**save;
            receipt_is_current(c, r, basis)?;
            within_quota(
                count(
                    c,
                    "SELECT COUNT(*) FROM context_receipts WHERE workspace_id = ?1",
                    &[&r.workspace_id],
                )?,
                *quota,
                "the workspace receipt quota is reached (quotas.max_receipts_per_workspace)",
            )?;
            c.execute(
                "INSERT INTO context_receipts(workspace_id, id, principal_id, session_id, epoch, state, created_at_us, receipt_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![r.workspace_id, r.id, r.principal_id, r.session_id, r.epoch as i64, r.state.as_str(), r.created_at_us, serde_json::to_string(r).map_err(json_err)?],
            )
            .map_err(map_write)?;
            M3Outcome::Done
        }
        M3Command::SetReceiptState {
            workspace_id,
            context_id,
            from,
            to,
        } => {
            let n = c
                .execute(
                    "UPDATE context_receipts SET state = ?4 WHERE workspace_id = ?1 AND id = ?2 AND state = ?3",
                    params![workspace_id, context_id, from.as_str(), to.as_str()],
                )
                .map_err(map_write)?;
            if n != 1 {
                return Err(blocked(
                    "DELIVERY_STATE_CONFLICT",
                    "the context is not in the expected delivery state",
                ));
            }
            M3Outcome::Done
        }
    };
    Ok(WriteOutcome::M3(out))
}

fn rows<T>(
    c: &Connection,
    sql: &str,
    args: Vec<Value>,
    f: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, StoreError> {
    let mut st = c.prepare(sql).map_err(db_err)?;
    st.query_map(params_from_iter(args), f)
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
}

pub(crate) fn policy_revision(c: &Connection, ws: &str) -> Result<u64, StoreError> {
    c.query_row(
        "SELECT COALESCE(MAX(rev), 0) FROM sharing_policy WHERE workspace_id = ?1",
        [ws],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v as u64)
    .map_err(db_err)
}

fn policy(c: &Connection, ws: &str) -> Result<SharingPolicy, StoreError> {
    let mut p = SharingPolicy::default();
    let entries = rows(
        c,
        "SELECT rev, subject_kind, subject, value FROM sharing_policy WHERE workspace_id = ?1 ORDER BY rev",
        vec![ws.to_string().into()],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        },
    )?;
    for (rev, kind, subject, value) in entries {
        p.revision = rev as u64;
        match kind.as_str() {
            "provider" => {
                p.providers.insert(subject, value);
            }
            "binding" => {
                p.bindings.insert(subject, value);
            }
            _ => {
                // an unreadable label is the most restrictive one
                p.labels.insert(
                    subject,
                    Privacy::parse(&value).unwrap_or(Privacy::LocalOnly),
                );
            }
        }
    }
    Ok(p)
}

/// Revision, providers and bindings. Cost follows the history of providers and bindings only,
/// not the number of labelled records.
pub(crate) fn routes(c: &Connection, ws: &str) -> Result<SharingPolicy, StoreError> {
    let mut p = SharingPolicy {
        revision: policy_revision(c, ws)?,
        ..SharingPolicy::default()
    };
    // bounded by the revision read above: the ledger is append-only, so both agree
    let mut st = c
        .prepare_cached(
            "SELECT subject_kind, subject, value FROM sharing_policy INDEXED BY idx_policy_subject
             WHERE workspace_id = ?1 AND subject_kind IN ('provider', 'binding') AND rev <= ?2
             ORDER BY subject_kind, subject, rev",
        )
        .map_err(db_err)?;
    let mut found = st.query(params![ws, p.revision as i64]).map_err(db_err)?;
    while let Some(r) = found.next().map_err(db_err)? {
        let kind: String = r.get(0).map_err(db_err)?;
        let map = if kind == "provider" {
            &mut p.providers
        } else {
            &mut p.bindings
        };
        map.insert(r.get(1).map_err(db_err)?, r.get(2).map_err(db_err)?);
    }
    Ok(p)
}

/// The index is named: SQLite otherwise walks the primary key `(workspace_id, rev)` for the
/// ordering, which reads the ledger instead of one subject's rows.
const LABEL_AT_SQL: &str = "SELECT value FROM sharing_policy INDEXED BY idx_policy_subject
     WHERE workspace_id = ?1 AND subject_kind = 'label' AND subject = ?2 AND rev <= ?3
     ORDER BY rev DESC LIMIT 1";

pub(crate) fn label_at(
    c: &Connection,
    ws: &str,
    memory_id: &str,
    revision: u64,
) -> Result<Privacy, StoreError> {
    let value: Option<String> = c
        .prepare_cached(LABEL_AT_SQL)
        .map_err(db_err)?
        .query_row(params![ws, memory_id, revision as i64], |r| r.get(0))
        .optional()
        .map_err(db_err)?;
    // no label, or an unreadable one, is the most restrictive one
    Ok(value
        .and_then(|v| Privacy::parse(&v))
        .unwrap_or(Privacy::LocalOnly))
}

/// `elig`: the materialized eligibility metadata; without a fresh snapshot SQLite decides.
fn snapshot(
    c: &Connection,
    ws: &str,
    q: &SnapshotQuery,
    elig: Option<&std::sync::Arc<crate::eligibility::EligCache>>,
) -> Result<Snapshot, StoreError> {
    let _total = span!("outer:snapshot");
    let head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let mut snap = Snapshot {
        head_seq: head as u64,
        policy: routes(c, ws)?,
        ..Snapshot::default()
    };
    let w = || Value::from(ws.to_string());
    // what the destination may be told about: permitted and in scope, whatever its state
    let (permitted, permitted_args) = rank::permitted_sql(ws, &q.eligibility);
    let g = span!("outer:snap_ranker_new");
    let ranker = rank::Ranker::new_with(c, ws, &q.eligibility, elig)?;
    end!(g);
    // (eligible, not eligible), each under its own limit: eligibility is applied first, so that
    // records that cannot be delivered take no place of records that can
    let listed = |index: &str, extra: &str, limit: usize, others: usize, more: Vec<Value>| {
        let _g = span!("outer:snap_listed");
        let mut args = permitted_args.clone();
        args.extend(more);
        // the index yields the order, so reading stops as soon as both lists are full
        let sql = format!(
            "SELECT s.rid, s.memory_id FROM current_state s INDEXED BY {index}              WHERE {permitted} {extra} ORDER BY s.updated_at_us DESC, s.memory_id"
        );
        let mut st = c.prepare_cached(&sql).map_err(db_err)?;
        let mut found = st.query(params_from_iter(args)).map_err(db_err)?;
        let (mut yes, mut no) = (Vec::new(), Vec::new());
        while yes.len() < limit || no.len() < others {
            let Some(r) = found.next().map_err(db_err)? else {
                break;
            };
            let (list, max) = if ranker.contains(r.get(0).map_err(db_err)?) {
                (&mut yes, limit)
            } else {
                (&mut no, others)
            };
            if list.len() < max {
                list.push(r.get::<_, String>(1).map_err(db_err)?);
            }
        }
        Ok::<_, StoreError>((yes, no))
    };
    // pinned records are mandatory context: they are loaded first and never silently cut off
    let (pinned, pinned_withheld) = listed(
        "idx_current_pinned",
        "AND s.pinned = 1",
        MAX_SNAPSHOT_RECORDS + 1,
        MAX_REPORTED,
        Vec::new(),
    )?;
    // more undeliverable pinned records exist than are listed
    let unlisted_pinned = pinned_withheld.len() == MAX_REPORTED;
    let mut ids: Vec<String> = pinned.clone();
    ids.extend(q.ids.iter().cloned());
    let searched = !q.fts.is_empty() || !q.expansions.is_empty();
    if searched {
        // statistics, limits and fallback evidence come from the eligible records only
        let g = span!("outer:snap_rank_fts");
        for hit in ranker.rank(&q.fts, q.fts_limit)? {
            ids.push(hit.memory_id.clone());
            snap.scores.insert(hit.memory_id, hit.score);
        }
        end!(g);
        let g = span!("outer:snap_rank_expansions");
        for (exact, prefix) in &q.expansions {
            let hits = TermHits {
                exact: ranker
                    .rank(std::slice::from_ref(exact), q.fts_limit)?
                    .into_iter()
                    .map(|h| h.memory_id)
                    .collect(),
                prefix: ranker
                    .rank(std::slice::from_ref(prefix), q.fts_limit)?
                    .into_iter()
                    .map(|h| (h.memory_id, h.score))
                    .collect(),
            };
            ids.extend(hits.exact.iter().cloned());
            ids.extend(hits.prefix.iter().map(|h| h.0.clone()));
            snap.term_hits.push(hits);
        }
        end!(g);
    }
    let mut kinds_withheld = Vec::new();
    for k in &q.kinds {
        let (yes, no) = listed(
            "idx_current_kind",
            "AND s.kind = ?",
            50,
            MAX_REPORTED,
            vec![Value::from(k.as_str().to_string())],
        )?;
        ids.extend(yes);
        kinds_withheld.extend(no);
    }
    // reported as exclusions only; loaded last
    ids.extend(pinned_withheld.iter().cloned());
    ids.extend(kinds_withheld);
    if searched {
        let _g = span!("outer:snap_withheld");
        let mut clauses = q.fts.clone();
        clauses.extend(q.expansions.iter().map(|e| e.1.clone()));
        for hit in ranker
            .withheld(ws, &q.eligibility)?
            .rank(&clauses, q.fts_limit)?
        {
            ids.push(hit.memory_id.clone());
            snap.withheld_matches.insert(hit.memory_id);
        }
    }
    // load candidates, then their explicit supports (bounded)
    let _load = span!("outer:snap_load");
    let mut queue = ids;
    let mut seen = BTreeSet::new();
    let mut i = 0;
    while i < queue.len() && snap.records.len() < MAX_SNAPSHOT_RECORDS {
        let id = queue[i].clone();
        i += 1;
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(record) = read::get_memory(c, ws, &id)? else {
            continue;
        };
        let seq: i64 = c
            .query_row(
                "SELECT commit_seq FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2",
                params![ws, id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        snap.order.insert(id.clone(), seq);
        snap.records.insert(id.clone(), record);
        let deps = rows(
            c,
            "SELECT dst_memory_id, kind FROM relations WHERE workspace_id = ?1 AND src_memory_id = ?2 AND removed_commit_seq IS NULL AND kind IN ('depends_on','derived_from') ORDER BY dst_memory_id",
            vec![w(), id.clone().into()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        for (dst, kind) in deps {
            queue.insert(i, dst.clone());
            snap.dependencies.push(DepLink {
                src: id.clone(),
                dst,
                kind: RelationKind::parse(&kind)
                    .ok_or_else(|| StoreError::Internal("corrupt relation kind".into()))?,
            });
        }
    }
    // the labels of the loaded records, from the same read transaction
    for id in snap.records.keys() {
        let label = label_at(c, ws, id, snap.policy.revision)?;
        snap.policy.labels.insert(id.clone(), label);
    }
    snap.unreported_pinned = unlisted_pinned
        || pinned_withheld
            .iter()
            .any(|id| !snap.records.contains_key(id));
    if pinned.iter().any(|id| !snap.records.contains_key(id)) {
        return Err(StoreError::Invalid(
            "too many pinned records to guarantee complete mandatory context: unpin some".into(),
        ));
    }
    Ok(snap)
}

impl InboxReads for SqliteStore {
    fn principal(&self, id: &str) -> Result<Option<Principal>, StoreError> {
        let lease = self.readers.get()?;
        lease
            .conn()
            .query_row(
                "SELECT id, name, kind, is_admin FROM principals WHERE id = ?1 AND disabled_at_us IS NULL",
                [id],
                |r| {
                    Ok(Principal {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        kind: memory_core::model::PrincipalKind::parse(&r.get::<_, String>(2)?)
                            .ok_or_else(|| corrupt("kind"))?,
                        is_admin: r.get::<_, i64>(3)? != 0,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }
    fn get_event(&self, ws: &str, id: &str) -> Result<Option<EventRecord>, StoreError> {
        self.content(ws, || get_event(self.readers.get()?.conn(), ws, id))
    }
    fn list_events(
        &self,
        ws: &str,
        principal_id: Option<&str>,
        state: Option<EventState>,
        limit: usize,
    ) -> Result<Vec<EventRecord>, StoreError> {
        self.content(ws, || {
            rows(
                self.readers.get()?.conn(),
                &format!(
                    "SELECT {EVENT_COLS} FROM events WHERE workspace_id = ?1 AND (?2 IS NULL OR principal_id = ?2) AND (?3 IS NULL OR state = ?3) ORDER BY ingested_at_us DESC, rowid DESC LIMIT ?4"
                ),
                vec![
                    ws.to_string().into(),
                    principal_id.map(str::to_string).into(),
                    state.map(|s| s.as_str().to_string()).into(),
                    (limit as i64).into(),
                ],
                event_from,
            )
        })
    }
    fn capture_cursor(
        &self,
        ws: &str,
        principal_id: &str,
        source_key: &str,
    ) -> Result<Option<Cursor>, StoreError> {
        cursor(self.readers.get()?.conn(), ws, principal_id, source_key)
    }
    fn get_session(&self, ws: &str, id: &str) -> Result<Option<Session>, StoreError> {
        get_session(self.readers.get()?.conn(), ws, id)
    }
    fn list_sessions(
        &self,
        ws: &str,
        principal_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Session>, StoreError> {
        rows(
            self.readers.get()?.conn(),
            &format!(
                "SELECT {SESSION_COLS} FROM sessions WHERE workspace_id = ?1 AND (?2 IS NULL OR principal_id = ?2) ORDER BY last_activity_us DESC, id LIMIT ?3"
            ),
            vec![
                ws.to_string().into(),
                principal_id.map(str::to_string).into(),
                (limit as i64).into(),
            ],
            session_from,
        )
    }
    fn get_candidate(&self, ws: &str, id: &str) -> Result<Option<MemoryCandidate>, StoreError> {
        self.content(ws, || {
            self.readers
                .get()?
                .conn()
                .query_row(
                    &format!("SELECT {CANDIDATE_COLS} FROM memory_candidates WHERE workspace_id = ?1 AND id = ?2"),
                    params![ws, id],
                    candidate_from,
                )
                .optional()
                .map_err(db_err)
        })
    }
    fn held_statements(
        &self,
        ws: &str,
        principal_id: &str,
        session_id: Option<&str>,
    ) -> Result<bool, StoreError> {
        self.readers
            .get()?
            .conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM memory_candidates WHERE workspace_id = ?1 AND principal_id = ?2 \
                 AND (?3 IS NULL OR session_id = ?3) AND state IN ('pending', 'rejected', 'expired')) \
                 OR EXISTS(SELECT 1 FROM events WHERE workspace_id = ?1 AND principal_id = ?2 \
                 AND (?3 IS NULL OR session_id = ?3) AND event_type = 'USER_MESSAGE_CAPTURED' \
                 AND state IN ('accepted', 'processing', 'quarantined'))",
                params![ws, principal_id, session_id],
                |r| r.get(0),
            )
            .map_err(db_err)
    }
    fn operation_recorded(
        &self,
        ws: &str,
        principal_id: &str,
        key: &str,
    ) -> Result<bool, StoreError> {
        self.readers
            .get()?
            .conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM operations WHERE workspace_id = ?1 AND principal_id = ?2 AND idempotency_key = ?3)",
                params![ws, principal_id, key],
                |r| r.get(0),
            )
            .map_err(db_err)
    }
    fn list_candidates(
        &self,
        ws: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryCandidate>, StoreError> {
        self.content(ws, || {
            rows(
                self.readers.get()?.conn(),
                &format!(
                    "SELECT {CANDIDATE_COLS} FROM memory_candidates WHERE workspace_id = ?1 AND (?2 IS NULL OR state = ?2) ORDER BY created_at_us DESC, id LIMIT ?3"
                ),
                vec![
                    ws.to_string().into(),
                    state.map_or(Value::Null, |s| s.to_string().into()),
                    (limit as i64).into(),
                ],
                candidate_from,
            )
        })
    }
    fn get_checkpoint(&self, ws: &str, id: &str) -> Result<Option<Checkpoint>, StoreError> {
        self.content(ws, || {
            let lease = self.readers.get()?;
            lease
                .conn()
                .query_row(
                    &format!(
                        "SELECT {CHECKPOINT_COLS} FROM checkpoints WHERE workspace_id = ?1 AND id = ?2"
                    ),
                    params![ws, id],
                    checkpoint_from,
                )
                .optional()
                .map_err(db_err)
        })
    }
    fn list_checkpoints(
        &self,
        ws: &str,
        session_id: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Checkpoint>, StoreError> {
        self.content(ws, || {
            rows(
                self.readers.get()?.conn(),
                &format!(
                    "SELECT {CHECKPOINT_COLS} FROM checkpoints WHERE workspace_id = ?1 AND (?2 IS NULL OR session_id = ?2) AND (?3 IS NULL OR project_id = ?3) ORDER BY created_at_us DESC, number DESC LIMIT ?4"
                ),
                vec![
                    ws.to_string().into(),
                    session_id.map(str::to_string).into(),
                    project_id.map(str::to_string).into(),
                    (limit as i64).into(),
                ],
                checkpoint_from,
            )
        })
    }
    fn latest_checkpoint(
        &self,
        ws: &str,
        project_id: Option<&str>,
        privacy: &[Privacy],
        without_task: Option<&str>,
    ) -> Result<Option<Checkpoint>, StoreError> {
        self.content(ws, || {
            let allowed = privacy
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join(",");
            Ok(rows(
                self.readers.get()?.conn(),
                &format!(
                    "SELECT {CHECKPOINT_COLS} FROM checkpoints WHERE workspace_id = ?1 AND (?2 IS NULL OR project_id = ?2) AND instr(?3, ',' || privacy || ',') > 0 AND (?4 IS NULL OR json_extract(body_json, '$.task') IS NOT ?4) ORDER BY created_at_us DESC, number DESC LIMIT 1"
                ),
                vec![
                    ws.to_string().into(),
                    project_id.map(str::to_string).into(),
                    format!(",{allowed},").into(),
                    without_task.map(str::to_string).into(),
                ],
                checkpoint_from,
            )?
            .pop())
        })
    }
    fn sharing_policy(&self, ws: &str) -> Result<SharingPolicy, StoreError> {
        policy(self.readers.get()?.conn(), ws)
    }
    fn sharing_routes(&self, ws: &str) -> Result<SharingPolicy, StoreError> {
        routes(self.readers.get()?.conn(), ws)
    }
    fn policy_gate(&self, ws: &str, principal_id: &str) -> Result<u64, StoreError> {
        crate::write::policy_gate(self.readers.get()?.conn(), ws, principal_id)
    }
    fn sharing_label(
        &self,
        ws: &str,
        memory_id: &str,
        revision: u64,
    ) -> Result<Privacy, StoreError> {
        label_at(self.readers.get()?.conn(), ws, memory_id, revision)
    }
    fn get_receipt(&self, ws: &str, id: &str) -> Result<Option<Receipt>, StoreError> {
        self.content(ws, || {
            let lease = self.readers.get()?;
            let row: Option<(String, String)> = lease
                .conn()
                .query_row(
                    "SELECT receipt_json, state FROM context_receipts WHERE workspace_id = ?1 AND id = ?2",
                    params![ws, id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(db_err)?;
            row.map(|(json, state)| {
                let mut r: Receipt = serde_json::from_str(&json).map_err(json_err)?;
                r.state = DeliveryState::parse(&state)
                    .ok_or_else(|| StoreError::Internal("corrupt delivery state".into()))?;
                Ok(r)
            })
            .transpose()
        })
    }
    fn redaction_count(&self, ws: &str) -> Result<u64, StoreError> {
        self.basis_hook.run();
        // gated: an answer is not finished while a redaction is owed
        self.content(ws, || redaction_count(self.readers.get()?.conn(), ws))
    }
    fn context_snapshot(&self, ws: &str, q: &SnapshotQuery) -> Result<Snapshot, StoreError> {
        self.read_hook.run();
        self.content(ws, || {
            let lease = self.readers.get()?;
            // one read transaction: every row comes from the same WAL snapshot
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            let out = snapshot(&tx, ws, q, Some(&self.elig));
            drop(tx);
            out
        })
    }
}

#[cfg(test)]
mod policy_plan {
    use super::LABEL_AT_SQL;

    #[test]
    fn one_label_is_found_by_subject_not_by_reading_the_ledger() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        crate::migrate::apply(&mut c).unwrap();
        let plan: String = c
            .query_row(
                &format!("EXPLAIN QUERY PLAN {LABEL_AT_SQL}"),
                rusqlite::params!["w", "m", 1],
                |r| r.get(3),
            )
            .unwrap();
        assert!(
            plan.contains("idx_policy_subject (workspace_id=? AND subject_kind=? AND subject=?"),
            "{plan}"
        );
    }
}
