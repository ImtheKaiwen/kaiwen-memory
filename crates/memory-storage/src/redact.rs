//! Owner redaction (ADR-0033). One writer transaction: plan, check the plan token, record the
//! ledger entry, replace text with a fixed marker, finish the entry. Either all of it is durable or
//! none of it. Rows, identities, order and relations stay.
//!
//! Only linked records are touched. Records that merely may be derived are reported as candidates
//! for the owner to name; nothing is guessed.

use crate::migrate::db_err;
use crate::write::{Fault, Faults, blocked, map_write, mark_needs_review};
use memory_core::StoreError;
use memory_core::event::{CheckpointBody, RECOVERY_CHECKPOINT_TASK};
use memory_core::ids::{new_id, sha256_hex};
use memory_core::inbox::{RedactionReport, RedactionRequest, RedactionSpec};
use memory_core::search::SearchConfig;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const MARKER: &str = "[redacted]";

type Set = BTreeSet<String>;

fn column(
    c: &Connection,
    sql: &str,
    p: &[&dyn rusqlite::ToSql],
) -> Result<Vec<String>, StoreError> {
    c.prepare(sql)
        .and_then(|mut s| {
            s.query_map(p, |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(db_err)
}

fn exists(c: &Connection, table: &str, ws: &str, id: &str) -> Result<bool, StoreError> {
    c.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE workspace_id = ?1 AND id = ?2)"),
        params![ws, id],
        |r| r.get(0),
    )
    .map_err(db_err)
}

/// Everything one request reaches. `strict`: every named record must exist (not so when a ledger
/// entry is replayed into an older backup).
struct Plan {
    spec: RedactionSpec,
    commits: Set,
    operations: Set,
    candidate_memories: Set,
    candidate_events: Set,
    candidate_checkpoints: Set,
    dependents: Set,
    unidentified: Set,
}

fn plan(
    c: &Connection,
    ws: &str,
    mut spec: RedactionSpec,
    strict: bool,
) -> Result<Plan, StoreError> {
    let missing = || {
        if strict {
            Err(StoreError::NotFound)
        } else {
            Ok(())
        }
    };
    // sessions of the same client conversation go together
    let mut sessions = Set::new();
    let mut unidentified = Set::new();
    let none_named = spec.conversations.is_empty();
    for id in std::mem::take(&mut spec.sessions) {
        let found: Option<Option<String>> = c
            .query_row(
                "SELECT conversation_ref FROM sessions WHERE workspace_id = ?1 AND id = ?2",
                params![ws, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        match found {
            None => missing()?,
            Some(r) => {
                if r.is_none() && none_named {
                    unidentified.insert(id.clone());
                }
                spec.conversations.extend(r);
                sessions.insert(id);
            }
        }
    }
    for r in &spec.conversations {
        sessions.extend(column(
            c,
            "SELECT id FROM sessions WHERE workspace_id = ?1 AND conversation_ref = ?2",
            &[&ws, r],
        )?);
    }
    let mut memories = Set::new();
    for id in std::mem::take(&mut spec.memories) {
        if exists(c, "memories", ws, &id)? {
            memories.insert(id);
        } else {
            missing()?;
        }
    }
    let mut events = Set::new();
    for id in std::mem::take(&mut spec.events) {
        if exists(c, "events", ws, &id)? {
            events.insert(id);
        } else {
            missing()?;
        }
    }
    let mut checkpoints = Set::new();
    for id in std::mem::take(&mut spec.checkpoints) {
        if exists(c, "checkpoints", ws, &id)? {
            checkpoints.insert(id);
        } else {
            missing()?;
        }
    }
    for s in &sessions {
        events.extend(column(
            c,
            "SELECT id FROM events WHERE workspace_id = ?1 AND session_id = ?2",
            &[&ws, s],
        )?);
        checkpoints.extend(column(
            c,
            "SELECT id FROM checkpoints WHERE workspace_id = ?1 AND session_id = ?2",
            &[&ws, s],
        )?);
    }

    let (mut commits, mut operations) = (Set::new(), Set::new());
    for m in &memories {
        commits.extend(column(
            c,
            "SELECT CAST(commit_seq AS TEXT) FROM commit_changes WHERE workspace_id = ?1 AND memory_id = ?2
             UNION SELECT CAST(commit_seq AS TEXT) FROM commit_events WHERE workspace_id = ?1 AND memory_id = ?2",
            &[&ws, m],
        )?);
        operations.extend(column(
            c,
            "SELECT principal_id || '/' || idempotency_key FROM operations
             WHERE workspace_id = ?1 AND instr(result_json, '\"' || ?2 || '\"') > 0",
            &[&ws, m],
        )?);
    }
    // the events that produced a selected memory
    for seq in &commits {
        events.extend(column(
            c,
            "SELECT id FROM events WHERE workspace_id = ?1 AND processed_commit_seq = CAST(?2 AS INTEGER)",
            &[&ws, seq],
        )?);
    }
    let mut tags = Vec::new();
    for t in std::mem::take(&mut spec.tags) {
        let found: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tags WHERE workspace_id = ?1 AND CAST(commit_seq AS TEXT) || '/' || CAST(created_at_us AS TEXT) = ?2)",
                params![ws, t],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if found {
            tags.push(t);
        } else {
            missing()?;
        }
    }

    let mut candidate_memories = Set::new();
    let mut references: Vec<String> = sessions.iter().map(|s| format!("session:{s}")).collect();
    references.extend(events.iter().map(|e| format!("event:{e}")));
    for r in &references {
        candidate_memories.extend(column(
            c,
            "SELECT memory_id FROM evidence WHERE workspace_id = ?1 AND reference = ?2",
            &[&ws, r],
        )?);
    }
    for e in &events {
        candidate_memories.extend(column(
            c,
            "SELECT c.memory_id FROM events e JOIN commit_changes c ON c.workspace_id = e.workspace_id AND c.commit_seq = e.processed_commit_seq
             WHERE e.workspace_id = ?1 AND e.id = ?2",
            &[&ws, e],
        )?);
    }
    let (mut candidate_events, mut candidate_checkpoints, mut dependents) =
        (Set::new(), Set::new(), Set::new());
    for m in &memories {
        for r in column(
            c,
            "SELECT reference FROM evidence WHERE workspace_id = ?1 AND memory_id = ?2",
            &[&ws, m],
        )? {
            if let Some(e) = r.strip_prefix("event:")
                && !events.contains(e)
            {
                candidate_events.insert(e.to_string());
            }
        }
        candidate_checkpoints.extend(column(
            c,
            "SELECT id FROM checkpoints WHERE workspace_id = ?1 AND instr(body_json, ?2) > 0",
            &[&ws, m],
        )?);
    }
    let mut frontier: Vec<String> = memories.iter().cloned().collect();
    while let Some(m) = frontier.pop() {
        for src in column(
            c,
            "SELECT src_memory_id FROM relations WHERE workspace_id = ?1 AND dst_memory_id = ?2
             AND removed_commit_seq IS NULL AND kind IN ('depends_on', 'derived_from')",
            &[&ws, &m],
        )? {
            if !memories.contains(&src) && dependents.insert(src.clone()) {
                frontier.push(src);
            }
        }
    }
    candidate_memories.retain(|m| !memories.contains(m));
    candidate_checkpoints.retain(|x| !checkpoints.contains(x));

    spec.sessions = sessions.into_iter().collect();
    spec.conversations.sort();
    spec.conversations.dedup();
    spec.memories = memories.into_iter().collect();
    spec.events = events.into_iter().collect();
    spec.checkpoints = checkpoints.into_iter().collect();
    spec.tags = tags;
    Ok(Plan {
        spec,
        commits,
        operations,
        candidate_memories,
        candidate_events,
        candidate_checkpoints,
        dependents,
        unidentified,
    })
}

/// Binds a confirmation to what was shown: any new commit, event, checkpoint or link changes it.
fn token(c: &Connection, ws: &str, p: &Plan) -> Result<String, StoreError> {
    let head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let state = json!([
        ws,
        head,
        p.spec,
        p.commits,
        p.operations,
        p.candidate_memories,
        p.candidate_events,
        p.candidate_checkpoints,
        p.dependents
    ]);
    Ok(sha256_hex(state.to_string().as_bytes())[..32].to_string())
}

fn report(p: &Plan, token: String, redaction_id: Option<String>) -> RedactionReport {
    let list = |s: &Set| s.iter().cloned().collect::<Vec<_>>();
    RedactionReport {
        dry_run: redaction_id.is_none(),
        redaction_id,
        token,
        sessions: p.spec.sessions.clone(),
        events: p.spec.events.len() as u64,
        checkpoints: p.spec.checkpoints.len() as u64,
        memories: p.spec.memories.clone(),
        commits: p.commits.len() as u64,
        operations: p.operations.len() as u64,
        tags: p.spec.tags.len() as u64,
        derived_memories: list(&p.candidate_memories),
        candidate_events: list(&p.candidate_events),
        candidate_checkpoints: list(&p.candidate_checkpoints),
        dependents: list(&p.dependents),
        unidentified_sessions: list(&p.unidentified),
    }
}

/// Resolve tag names to the identifiers the ledger may keep.
fn spec_of(c: &Connection, ws: &str, r: &RedactionRequest) -> Result<RedactionSpec, StoreError> {
    let mut tags = Vec::new();
    for name in &r.tags {
        let t: Option<String> = c
            .query_row(
                "SELECT CAST(commit_seq AS TEXT) || '/' || CAST(created_at_us AS TEXT) FROM tags WHERE workspace_id = ?1 AND name = ?2",
                params![ws, name],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        tags.push(t.ok_or(StoreError::NotFound)?);
    }
    Ok(RedactionSpec {
        sessions: r.session_id.iter().cloned().collect(),
        conversations: r.conversations.clone(),
        memories: r.memory_ids.clone(),
        events: r.event_ids.clone(),
        checkpoints: r.checkpoint_ids.clone(),
        tags,
    })
}

/// `confirm` None: report only.
#[allow(clippy::too_many_arguments)]
pub(crate) fn request(
    c: &Connection,
    ws: &str,
    r: &RedactionRequest,
    confirm: Option<&str>,
    by: &str,
    now_us: i64,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<RedactionReport, StoreError> {
    let p = plan(c, ws, spec_of(c, ws, r)?, true)?;
    let current = token(c, ws, &p)?;
    let Some(confirm) = confirm else {
        return Ok(report(&p, current, None));
    };
    if confirm != current {
        return Err(blocked(
            "STALE_PLAN",
            "the records changed since this plan was made: make a new plan",
            Vec::new(),
        ));
    }
    let id = new_id("red");
    apply(c, ws, &id, &p, by, now_us, cfg, faults)?;
    Ok(report(&p, current, Some(id)))
}

/// Re-apply one ledger entry to a vault restored from an older backup.
pub(crate) fn replay(
    c: &Connection,
    ws: &str,
    id: &str,
    spec: RedactionSpec,
    by: &str,
    at_us: i64,
    cfg: SearchConfig,
) -> Result<(), StoreError> {
    let p = plan(c, ws, spec, false)?;
    apply(c, ws, id, &p, by, at_us, cfg, &Faults::default())
}

#[allow(clippy::too_many_arguments)]
fn apply(
    c: &Connection,
    ws: &str,
    id: &str,
    p: &Plan,
    by: &str,
    now_us: i64,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<(), StoreError> {
    let spec = &p.spec;
    let exec = |sql: &str, v: &[&dyn rusqlite::ToSql]| c.execute(sql, v).map_err(map_write);
    let ledger = serde_json::to_string(spec).map_err(|e| StoreError::Internal(e.to_string()))?;
    exec(
        "INSERT INTO redactions VALUES (?1, ?2, ?3, ?4, 'applying', ?5)",
        &[&id, &ws, &by, &now_us, &ledger],
    )?;
    for (kind, set) in [
        ("memory", spec.memories.iter().collect::<Vec<_>>()),
        ("event", spec.events.iter().collect()),
        ("checkpoint", spec.checkpoints.iter().collect()),
        ("tag", spec.tags.iter().collect()),
        ("commit", p.commits.iter().collect()),
        ("operation", p.operations.iter().collect()),
    ] {
        for r in set {
            exec(
                "INSERT INTO redaction_targets VALUES (?1, ?2, ?3, ?4)",
                &[&id, &ws, &kind, r],
            )?;
        }
    }
    for r in &spec.conversations {
        exec(
            "INSERT OR IGNORE INTO blocked_conversations VALUES (?1, ?2, ?3)",
            &[&ws, r, &now_us],
        )?;
    }
    for s in &spec.sessions {
        exec(
            "INSERT OR IGNORE INTO purged_sessions
             SELECT ?1, ?2, ?3, ?4,
                    (SELECT COUNT(*) FROM events WHERE workspace_id = ?1 AND session_id = ?2),
                    (SELECT COUNT(*) FROM checkpoints WHERE workspace_id = ?1 AND session_id = ?2)",
            &[&ws, s, &by, &now_us],
        )?;
    }
    for e in &spec.events {
        // pending and in-progress work is rejected: a processor holding it fails its transition
        exec(
            "UPDATE events SET state = 'rejected', updated_at_us = ?3 WHERE workspace_id = ?1 AND id = ?2 AND state NOT IN ('processed', 'rejected')",
            &[&ws, e, &now_us],
        )?;
        exec(
            "UPDATE events SET payload_json = NULL, payload_sha256 = '', source_ref = 'purged', client_version = NULL, reason = 'purged' WHERE workspace_id = ?1 AND id = ?2",
            &[&ws, e],
        )?;
    }
    for (column, refs) in [("event_id", &spec.events), ("memory_id", &spec.memories)] {
        for r in refs {
            exec(
                &format!(
                    "UPDATE memory_candidates SET state = 'purged', text = NULL, updated_at_us = ?3 WHERE workspace_id = ?1 AND {column} = ?2"
                ),
                &[&ws, r, &now_us],
            )?;
        }
    }
    faults.hit(Fault::DuringRedaction)?;
    // an empty recovery checkpoint is never offered as a summary
    let blank = serde_json::to_string(&CheckpointBody {
        task: RECOVERY_CHECKPOINT_TASK.into(),
        ..CheckpointBody::default()
    })
    .map_err(|e| StoreError::Internal(e.to_string()))?;
    let digest = sha256_hex(blank.as_bytes());
    for x in &spec.checkpoints {
        exec(
            "UPDATE checkpoints SET body_json = ?3, digest_sha256 = ?4 WHERE workspace_id = ?1 AND id = ?2",
            &[&ws, x, &blank, &digest],
        )?;
    }
    let marker_sha = sha256_hex(MARKER.as_bytes());
    for m in &spec.memories {
        let revisions: Vec<(i64, String)> = c
            .prepare("SELECT rev, evidence_json FROM memory_revisions WHERE workspace_id = ?1 AND memory_id = ?2")
            .and_then(|mut s| {
                s.query_map(params![ws, m], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .map_err(db_err)?;
        for (rev, evidence) in revisions {
            exec(
                "UPDATE memory_revisions SET title = ?4, content = ?4, evidence_json = ?5, content_sha256 = ?6 WHERE workspace_id = ?1 AND memory_id = ?2 AND rev = ?3",
                &[&ws, m, &rev, &MARKER, &scrubbed(&evidence)?, &marker_sha],
            )?;
        }
        let evidence: Option<String> = c
            .query_row(
                "SELECT evidence_json FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2",
                params![ws, m],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if let Some(evidence) = evidence {
            exec(
                "UPDATE current_state SET title = ?3, content = ?3, evidence_json = ?4, content_sha256 = ?5 WHERE workspace_id = ?1 AND memory_id = ?2",
                &[&ws, m, &MARKER, &scrubbed(&evidence)?, &marker_sha],
            )?;
        }
        exec(
            "UPDATE evidence SET digest_sha256 = NULL,
                    note = CASE WHEN note IS NULL THEN NULL ELSE ?3 END,
                    state_note = CASE WHEN state_note IS NULL THEN NULL ELSE ?3 END,
                    reference = CASE WHEN reference LIKE 'event:%' OR reference LIKE 'session:%' THEN reference ELSE ?3 END
             WHERE workspace_id = ?1 AND memory_id = ?2",
            &[&ws, m, &MARKER],
        )?;
        exec(
            "UPDATE validity_marks SET reason = ?3, clear_reason = CASE WHEN clear_reason IS NULL THEN NULL ELSE ?3 END
             WHERE workspace_id = ?1 AND (memory_id = ?2 OR trigger_memory_id = ?2)",
            &[&ws, m, &MARKER],
        )?;
    }
    for seq in &p.commits {
        exec(
            "UPDATE commits SET message = ?3 WHERE workspace_id = ?1 AND seq = CAST(?2 AS INTEGER)",
            &[&ws, seq, &MARKER],
        )?;
        let details: Vec<(i64, String)> = c
            .prepare("SELECT ord, detail_json FROM commit_events WHERE workspace_id = ?1 AND commit_seq = CAST(?2 AS INTEGER)")
            .and_then(|mut s| {
                s.query_map(params![ws, seq], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .map_err(db_err)?;
        for (ord, detail) in details {
            exec(
                "UPDATE commit_events SET detail_json = ?4 WHERE workspace_id = ?1 AND commit_seq = CAST(?2 AS INTEGER) AND ord = ?3",
                &[&ws, seq, &ord, &scrubbed(&detail)?],
            )?;
        }
    }
    for key in &p.operations {
        let (principal, idempotency) = key
            .split_once('/')
            .ok_or_else(|| StoreError::Internal("corrupt operation key".into()))?;
        let result: String = c
            .query_row(
                "SELECT result_json FROM operations WHERE workspace_id = ?1 AND principal_id = ?2 AND idempotency_key = ?3",
                params![ws, principal, idempotency],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        // the request digest goes too: a replay is refused instead of writing the text again
        exec(
            "UPDATE operations SET result_json = ?4, request_digest = 'redacted' WHERE workspace_id = ?1 AND principal_id = ?2 AND idempotency_key = ?3",
            &[&ws, &principal, &idempotency, &scrubbed(&result)?],
        )?;
    }
    for (n, t) in spec.tags.iter().enumerate() {
        exec(
            "UPDATE tags SET name = ?3, message = ?4 WHERE workspace_id = ?1 AND CAST(commit_seq AS TEXT) || '/' || CAST(created_at_us AS TEXT) = ?2",
            &[&ws, t, &format!("redacted-{id}-{n}"), &MARKER],
        )?;
    }
    // redacted memories and everything resting on them need review
    let marked: Vec<String> = spec.memories.iter().chain(&p.dependents).cloned().collect();
    if !marked.is_empty() {
        mark_needs_review(
            c,
            ws,
            by,
            now_us,
            &marked,
            "a source record was redacted by the owner",
        )?;
    }
    // vectors derive from the text: gone with it, every revision, every space
    crate::index::purge_memories(c, ws, &spec.memories)?;
    // dropping the index, not deleting rows, so that no old term stays in its segments
    if !spec.memories.is_empty() {
        crate::vault::reindex(c, cfg)?;
    }
    faults.hit(Fault::BeforeRedactionCommit)?;
    exec(
        "UPDATE redactions SET state = 'applied' WHERE id = ?1",
        &[&id],
    )?;
    Ok(())
}

/// The same JSON with every free-text field replaced. Identifiers and structure stay.
fn scrubbed(text: &str) -> Result<String, StoreError> {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(m) => {
                for (key, v) in m.iter_mut() {
                    let link = |s: &str| s.starts_with("event:") || s.starts_with("session:");
                    match (key.as_str(), &*v) {
                        ("digest_sha256" | "digest", _) => *v = Value::Null,
                        ("reference", Value::String(s)) if link(s) => {}
                        (
                            "title" | "content" | "message" | "note" | "state_note" | "reason"
                            | "reference" | "content_sha256",
                            Value::String(_),
                        ) => *v = Value::String(MARKER.into()),
                        _ => walk(v),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut v: Value = serde_json::from_str(text)
        .map_err(|_| StoreError::Internal("corrupt stored JSON".into()))?;
    walk(&mut v);
    Ok(v.to_string())
}
