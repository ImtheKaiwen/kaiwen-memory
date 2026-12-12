//! M5-B (ADR-0042): storage of the derived vector index. Every write here runs on the store's
//! writer, inside its own savepoint; the job of a revision is created in the transaction of the
//! commit that makes it. Vectors are never read without an eligibility.

use crate::migrate::db_err;
use crate::rank;
use crate::write::{Fault, Faults, map_write};
use memory_core::StoreError;
use memory_core::index::*;
use memory_core::search::Eligibility;
use memory_core::store::WriteOutcome;
use rusqlite::{Connection, OptionalExtension, params};

/// A record the index covers: active, and not an emptied (redacted) one.
const INDEXABLE: &str = "s.status = 'active' AND s.fts_tokens IS NOT NULL";

fn done(o: IndexOutcome) -> Result<WriteOutcome, StoreError> {
    Ok(WriteOutcome::Index(o))
}

pub(crate) fn exec(
    c: &Connection,
    cmd: &IndexCommand,
    faults: &Faults,
    owed: &std::collections::BTreeSet<String>,
) -> Result<WriteOutcome, StoreError> {
    match cmd {
        IndexCommand::CreateSpace {
            workspace_id: ws,
            spec,
            now_us,
        } => {
            spec.validate()?;
            let id = spec.id();
            let known: bool = c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM embedding_space_state WHERE workspace_id = ?1 AND space_id = ?2)",
                    params![ws, id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if known {
                return Err(StoreError::AlreadyExists(
                    "this embedding space already exists in the workspace".into(),
                ));
            }
            c.execute(
                "INSERT OR IGNORE INTO embedding_spaces(id, model, model_sha256, precision, dimension, pooling, prompt_template, chunking_version, normalization, created_at_us)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![id, spec.model, spec.model_sha256, spec.precision, spec.dimension, spec.pooling, spec.prompt_template, spec.chunking_version, spec.normalization, now_us],
            )
            .map_err(map_write)?;
            c.execute(
                "INSERT INTO embedding_space_state(workspace_id, space_id, state, created_at_us) VALUES (?1,?2,'building',?3)",
                params![ws, id, now_us],
            )
            .map_err(map_write)?;
            enqueue_all(c, ws, &id)?;
            done(IndexOutcome::Status(status(c, ws, &id)?))
        }
        IndexCommand::Activate {
            workspace_id: ws,
            space_id,
            now_us,
        } => {
            state_of(c, ws, space_id)?.ok_or(StoreError::NotFound)?;
            let st = status(c, ws, space_id)?;
            if !st.complete {
                return Err(StoreError::Invalid(format!(
                    "the space is incomplete: {} of {} records lack vectors",
                    st.expected - st.indexed,
                    st.expected
                )));
            }
            c.execute(
                "UPDATE embedding_space_state SET state = 'retired' WHERE workspace_id = ?1 AND state = 'active' AND space_id <> ?2",
                params![ws, space_id],
            )
            .map_err(map_write)?;
            c.execute(
                "UPDATE embedding_space_state SET state = 'active', activated_at_us = ?3 WHERE workspace_id = ?1 AND space_id = ?2",
                params![ws, space_id, now_us],
            )
            .map_err(map_write)?;
            done(IndexOutcome::Done)
        }
        IndexCommand::Discard {
            workspace_id: ws,
            space_id,
        } => {
            match state_of(c, ws, space_id)? {
                None => return Err(StoreError::NotFound),
                Some(SpaceState::Active) => {
                    return Err(StoreError::Invalid(
                        "the active space cannot be discarded: activate another one first".into(),
                    ));
                }
                Some(_) => {}
            }
            clear_space(c, ws, space_id)?;
            c.execute(
                "DELETE FROM embedding_space_state WHERE workspace_id = ?1 AND space_id = ?2",
                params![ws, space_id],
            )
            .map_err(map_write)?;
            c.execute(
                "DELETE FROM embedding_spaces WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM embedding_space_state WHERE space_id = ?1)",
                [space_id],
            )
            .map_err(map_write)?;
            done(IndexOutcome::Done)
        }
        IndexCommand::Rebuild {
            workspace_id: ws,
            space_id,
        } => {
            state_of(c, ws, space_id)?.ok_or(StoreError::NotFound)?;
            clear_space(c, ws, space_id)?;
            enqueue_all(c, ws, space_id)?;
            done(IndexOutcome::Done)
        }
        IndexCommand::RetryDead {
            workspace_id: ws,
            space_id,
        } => {
            let n = c
                .execute(
                    "UPDATE index_jobs SET state = 'pending', attempts = 0, not_before_us = 0, error_code = NULL
                     WHERE workspace_id = ?1 AND space_id = ?2 AND state = 'dead'",
                    params![ws, space_id],
                )
                .map_err(map_write)?;
            done(IndexOutcome::Count(n as u64))
        }
        IndexCommand::Reconcile { workspace_id: ws } => {
            done(IndexOutcome::Report(reconcile(c, ws)?))
        }
        IndexCommand::Claim {
            space_id,
            worker,
            now_us,
            lease_us,
            max,
        } => done(IndexOutcome::Jobs(claim(
            c, space_id, worker, *now_us, *lease_us, *max, owed,
        )?)),
        IndexCommand::CompleteBatch { items } => {
            let mut out = Vec::with_capacity(items.len());
            for (job, vectors) in items {
                // an item that does not fit its space is refused without touching the others
                c.execute_batch("SAVEPOINT index_item").map_err(map_write)?;
                match complete(c, job, vectors, faults) {
                    Ok(r) => {
                        c.execute_batch("RELEASE index_item").map_err(map_write)?;
                        out.push(r);
                    }
                    Err(StoreError::Invalid(_)) => {
                        c.execute_batch("ROLLBACK TO index_item; RELEASE index_item")
                            .map_err(map_write)?;
                        out.push(Completion::Rejected);
                    }
                    Err(e) => return Err(e),
                }
            }
            done(IndexOutcome::Completions(out))
        }
        IndexCommand::Fail {
            job,
            error_code,
            now_us,
        } => {
            fail(c, job, error_code, *now_us)?;
            done(IndexOutcome::Done)
        }
    }
}

fn state_of(c: &Connection, ws: &str, space: &str) -> Result<Option<SpaceState>, StoreError> {
    let s: Option<String> = c
        .query_row(
            "SELECT state FROM embedding_space_state WHERE workspace_id = ?1 AND space_id = ?2",
            params![ws, space],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    Ok(s.and_then(|s| SpaceState::parse(&s)))
}

fn clear_space(c: &Connection, ws: &str, space: &str) -> Result<(), StoreError> {
    crate::segment::note_purge(c, ws)?;
    for table in ["memory_vectors", "index_jobs"] {
        c.execute(
            &format!("DELETE FROM {table} WHERE workspace_id = ?1 AND space_id = ?2"),
            params![ws, space],
        )
        .map_err(map_write)?;
    }
    Ok(())
}

fn enqueue_all(c: &Connection, ws: &str, space: &str) -> Result<u64, StoreError> {
    let n = c
        .execute(
            &format!(
                "INSERT OR REPLACE INTO index_jobs(workspace_id, memory_id, revision, space_id, state)
                 SELECT s.workspace_id, s.memory_id, s.rev, ?2, 'pending' FROM current_state s
                 WHERE s.workspace_id = ?1 AND {INDEXABLE}"
            ),
            params![ws, space],
        )
        .map_err(map_write)?;
    Ok(n as u64)
}

/// Called by the commit that creates a revision, in its transaction. Costs one lookup when the
/// workspace has no space.
pub(crate) fn on_revision(
    c: &Connection,
    ws: &str,
    memory_id: &str,
    rev: u64,
    active: bool,
) -> Result<(), StoreError> {
    if !active {
        // archived: nothing of it stays in any space
        return purge_memories(c, ws, std::slice::from_ref(&memory_id.to_string()));
    }
    let spaces: Vec<String> = c
        .prepare_cached(
            "SELECT space_id FROM embedding_space_state WHERE workspace_id = ?1 AND state <> 'retired'",
        )
        .map_err(db_err)?
        .query_map([ws], |r| r.get(0))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    for space in spaces {
        c.execute(
            "DELETE FROM index_jobs WHERE workspace_id = ?1 AND memory_id = ?2 AND space_id = ?3",
            params![ws, memory_id, space],
        )
        .map_err(map_write)?;
        c.execute(
            "INSERT INTO index_jobs(workspace_id, memory_id, revision, space_id, state) VALUES (?1,?2,?3,?4,'pending')",
            params![ws, memory_id, rev as i64, space],
        )
        .map_err(map_write)?;
    }
    Ok(())
}

/// Remove vectors and jobs of records, every revision, every space. Used by archive, redaction
/// and restore-time redaction.
pub(crate) fn purge_memories(
    c: &Connection,
    ws: &str,
    memory_ids: &[String],
) -> Result<(), StoreError> {
    crate::segment::note_purge(c, ws)?;
    for id in memory_ids {
        for table in ["memory_vectors", "index_jobs"] {
            c.prepare_cached(&format!(
                "DELETE FROM {table} WHERE workspace_id = ?1 AND memory_id = ?2"
            ))
            .and_then(|mut s| s.execute(params![ws, id]))
            .map_err(map_write)?;
        }
    }
    Ok(())
}

fn is_current(c: &Connection, ws: &str, memory: &str, rev: i64) -> Result<bool, StoreError> {
    c.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM current_state s WHERE s.workspace_id = ?1 AND s.memory_id = ?2 AND s.rev = ?3 AND {INDEXABLE})"
        ),
        params![ws, memory, rev],
        |r| r.get(0),
    )
    .map_err(db_err)
}

fn claim(
    c: &Connection,
    space: &str,
    worker: &str,
    now: i64,
    lease: i64,
    max: usize,
    owed: &std::collections::BTreeSet<String>,
) -> Result<Vec<IndexJob>, StoreError> {
    let due: Vec<(String, String, i64)> = c
        .prepare_cached(
            "SELECT workspace_id, memory_id, revision FROM index_jobs
             WHERE space_id = ?1 AND ((state = 'pending' AND not_before_us <= ?2) OR (state = 'leased' AND lease_until_us < ?2))
               AND workspace_id NOT IN (SELECT value FROM json_each(?4))
             ORDER BY not_before_us, workspace_id, memory_id LIMIT ?3",
        )
        .map_err(db_err)?
        .query_map(params![space, now, max as i64, crate::inbox::owed_json(owed)?], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    let mut jobs = Vec::new();
    for (ws, memory, rev) in due {
        let live = state_of(c, &ws, space)?.is_some_and(|s| s != SpaceState::Retired);
        if !live || !is_current(c, &ws, &memory, rev)? {
            c.execute(
                "DELETE FROM index_jobs WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4",
                params![ws, memory, rev, space],
            )
            .map_err(map_write)?;
            continue;
        }
        let (title, content): (String, String) = c
            .query_row(
                "SELECT title, content FROM memory_revisions WHERE workspace_id = ?1 AND memory_id = ?2 AND rev = ?3",
                params![ws, memory, rev],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db_err)?;
        c.execute(
            "UPDATE index_jobs SET state = 'leased', lease_owner = ?5, lease_until_us = ?6, attempts = attempts + 1
             WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4",
            params![ws, memory, rev, space, worker, now.saturating_add(lease)],
        )
        .map_err(map_write)?;
        let attempt: i64 = c
            .query_row(
                "SELECT attempts FROM index_jobs WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4",
                params![ws, memory, rev, space],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        jobs.push(IndexJob {
            workspace_id: ws,
            memory_id: memory,
            revision: rev as u64,
            space_id: space.to_string(),
            title,
            content,
            attempt: attempt as u32,
            worker: worker.to_string(),
        });
    }
    Ok(jobs)
}

/// The job row if this attempt still holds it.
fn holds(c: &Connection, job: &IndexJob) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM index_jobs WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4
                       AND state = 'leased' AND lease_owner = ?5 AND attempts = ?6)",
        params![
            job.workspace_id,
            job.memory_id,
            job.revision as i64,
            job.space_id,
            job.worker,
            job.attempt
        ],
        |r| r.get(0),
    )
    .map_err(db_err)
}

fn complete(
    c: &Connection,
    job: &IndexJob,
    vectors: &[Vec<f32>],
    faults: &Faults,
) -> Result<Completion, StoreError> {
    if !holds(c, job)? {
        return Ok(Completion::LeaseLost);
    }
    let (ws, memory, rev, space) = (
        &job.workspace_id,
        &job.memory_id,
        job.revision as i64,
        &job.space_id,
    );
    if !is_current(c, ws, memory, rev)? {
        c.execute(
            "DELETE FROM index_jobs WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4",
            params![ws, memory, rev, space],
        )
        .map_err(map_write)?;
        return Ok(Completion::Obsolete);
    }
    let dimension: u32 = c
        .query_row(
            "SELECT dimension FROM embedding_spaces WHERE id = ?1",
            [space],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if vectors.is_empty()
        || vectors.len() > MAX_CHUNKS
        || vectors
            .iter()
            .any(|v| v.len() != dimension as usize || v.iter().any(|x| !x.is_finite()))
    {
        return Err(StoreError::Invalid(
            "vectors do not match the dimension of the space".into(),
        ));
    }
    // older revisions of the record leave the space; so do earlier results of this one
    c.execute(
        "DELETE FROM memory_vectors WHERE workspace_id = ?1 AND memory_id = ?2 AND space_id = ?3",
        params![ws, memory, space],
    )
    .map_err(map_write)?;
    for (chunk, v) in vectors.iter().enumerate() {
        c.execute(
            "INSERT INTO memory_vectors(workspace_id, memory_id, revision, space_id, chunk, vector, chunk_count) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![ws, memory, rev, space, chunk as i64, encode_vector(v), vectors.len() as i64],
        )
        .map_err(map_write)?;
    }
    faults.hit(Fault::AfterVectors)?;
    c.execute(
        "UPDATE index_jobs SET state = 'done', lease_owner = NULL, lease_until_us = NULL, error_code = NULL
         WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4",
        params![ws, memory, rev, space],
    )
    .map_err(map_write)?;
    Ok(Completion::Stored {
        chunks: vectors.len(),
    })
}

fn fail(c: &Connection, job: &IndexJob, code: &str, now: i64) -> Result<(), StoreError> {
    if !holds(c, job)? {
        return Ok(());
    }
    // a code, never text that could carry a record's content
    let code: String = code
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
        .take(48)
        .collect();
    let dead = job.attempt >= MAX_ATTEMPTS;
    let delay_us = 1_000_000i64 << job.attempt.min(6);
    c.execute(
        "UPDATE index_jobs SET state = ?5, lease_owner = NULL, lease_until_us = NULL, error_code = ?6, not_before_us = ?7
         WHERE workspace_id = ?1 AND memory_id = ?2 AND revision = ?3 AND space_id = ?4",
        params![
            job.workspace_id,
            job.memory_id,
            job.revision as i64,
            job.space_id,
            if dead { "dead" } else { "pending" },
            code,
            now.saturating_add(delay_us)
        ],
    )
    .map_err(map_write)?;
    Ok(())
}

fn reconcile(c: &Connection, ws: &str) -> Result<ReconcileReport, StoreError> {
    let spaces: Vec<(String, String)> = c
        .prepare("SELECT space_id, state FROM embedding_space_state WHERE workspace_id = ?1")
        .map_err(db_err)?
        .query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    let mut report = ReconcileReport::default();
    for (space, state) in spaces {
        let stale = format!(
            "NOT EXISTS (SELECT 1 FROM current_state s WHERE s.workspace_id = x.workspace_id AND s.memory_id = x.memory_id AND s.rev = x.revision AND {INDEXABLE})"
        );
        for table in ["memory_vectors", "index_jobs"] {
            let n = c
                .execute(
                    &format!("DELETE FROM {table} AS x WHERE x.workspace_id = ?1 AND x.space_id = ?2 AND {stale}"),
                    params![ws, space],
                )
                .map_err(map_write)?;
            report.removed += n as u64;
        }
        if state == "retired" {
            continue;
        }
        let has_vectors = "EXISTS (SELECT 1 FROM memory_vectors v WHERE v.workspace_id = s.workspace_id AND v.memory_id = s.memory_id AND v.revision = s.rev AND v.space_id = ?2)";
        // finished on paper, but the vectors are gone
        let reset = c
            .execute(
                "UPDATE index_jobs SET state = 'pending', attempts = 0, not_before_us = 0
                     WHERE workspace_id = ?1 AND space_id = ?2 AND state = 'done' AND NOT EXISTS (
                         SELECT 1 FROM memory_vectors v WHERE v.workspace_id = index_jobs.workspace_id AND v.memory_id = index_jobs.memory_id AND v.revision = index_jobs.revision AND v.space_id = index_jobs.space_id)",
                params![ws, space],
            )
            .map_err(map_write)?;
        let missing = c
            .execute(
                &format!(
                    "INSERT OR IGNORE INTO index_jobs(workspace_id, memory_id, revision, space_id, state)
                     SELECT s.workspace_id, s.memory_id, s.rev, ?2, 'pending' FROM current_state s
                     WHERE s.workspace_id = ?1 AND {INDEXABLE} AND NOT {has_vectors}"
                ),
                params![ws, space],
            )
            .map_err(map_write)?;
        report.enqueued += (reset + missing) as u64;
    }
    Ok(report)
}

// ------------------------------------------------------------------------------------ reads

pub(crate) fn status(c: &Connection, ws: &str, space: &str) -> Result<SpaceStatus, StoreError> {
    let (state, dimension): (String, u32) = c
        .query_row(
            "SELECT st.state, sp.dimension FROM embedding_space_state st JOIN embedding_spaces sp ON sp.id = st.space_id
             WHERE st.workspace_id = ?1 AND st.space_id = ?2",
            params![ws, space],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db_err)?
        .ok_or(StoreError::NotFound)?;
    let expected: i64 = c
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM current_state s WHERE s.workspace_id = ?1 AND {INDEXABLE}"
            ),
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let indexed: i64 = c
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM current_state s WHERE s.workspace_id = ?1 AND {INDEXABLE} AND EXISTS (
                     SELECT 1 FROM memory_vectors v WHERE v.workspace_id = s.workspace_id AND v.memory_id = s.memory_id AND v.revision = s.rev AND v.space_id = ?2)"
            ),
            params![ws, space],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let count = |state: &str| -> Result<u64, StoreError> {
        c.query_row(
            "SELECT COUNT(*) FROM index_jobs WHERE workspace_id = ?1 AND space_id = ?2 AND state = ?3",
            params![ws, space, state],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n as u64)
        .map_err(db_err)
    };
    Ok(SpaceStatus {
        space_id: space.to_string(),
        state: SpaceState::parse(&state)
            .ok_or_else(|| StoreError::Internal("corrupt space state".into()))?,
        dimension,
        expected: expected as u64,
        indexed: indexed as u64,
        pending: count("pending")?,
        leased: count("leased")?,
        dead: count("dead")?,
        complete: indexed == expected,
    })
}

pub(crate) fn statuses(c: &Connection, ws: &str) -> Result<Vec<SpaceStatus>, StoreError> {
    let ids: Vec<String> = c
        .prepare("SELECT space_id FROM embedding_space_state WHERE workspace_id = ?1 ORDER BY created_at_us, space_id")
        .map_err(db_err)?
        .query_map([ws], |r| r.get(0))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    ids.iter().map(|id| status(c, ws, id)).collect()
}

pub(crate) fn eligible(
    c: &Connection,
    ws: &str,
    space: Option<&str>,
    e: &Eligibility,
) -> Result<EligibleVectors, StoreError> {
    let space_id: String = match space {
        Some(s) => {
            state_of(c, ws, s)?.ok_or(StoreError::NotFound)?;
            s.to_string()
        }
        None => match c
            .query_row(
                "SELECT space_id FROM embedding_space_state WHERE workspace_id = ?1 AND state = 'active'",
                [ws],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
        {
            Some(s) => s,
            // nothing to read: lexical channels answer alone
            None => {
                return Ok(EligibleVectors {
                    space_id: String::new(),
                    complete: false,
                    vectors: Vec::new(),
                });
            }
        },
    };
    // Completeness is judged over the records this request may see and nothing else: a record in
    // another project, a stricter privacy class or an unshared state must not change it, or the
    // flag would reveal that such a record exists and is not yet indexed.
    let rows = rank::eligible_rows(c, ws, e)?;
    let mut covered: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut st = c
        .prepare(
            "SELECT s.rid, v.memory_id, v.revision, v.chunk, v.vector FROM memory_vectors v
             JOIN current_state s ON s.workspace_id = v.workspace_id AND s.memory_id = v.memory_id AND s.rev = v.revision
             WHERE v.workspace_id = ?1 AND v.space_id = ?2 ORDER BY v.memory_id, v.chunk",
        )
        .map_err(db_err)?;
    let mut out = Vec::new();
    let mut q = st.query(params![ws, space_id]).map_err(db_err)?;
    while let Some(r) = q.next().map_err(db_err)? {
        let rid: i64 = r.get(0).map_err(db_err)?;
        if !rows.contains_key(&rid) {
            continue;
        }
        covered.insert(rid);
        let blob: Vec<u8> = r.get(4).map_err(db_err)?;
        out.push(StoredVector {
            memory_id: r.get(1).map_err(db_err)?,
            revision: r.get::<_, i64>(2).map_err(db_err)? as u64,
            chunk: r.get::<_, i64>(3).map_err(db_err)? as u32,
            vector: decode_vector(&blob)
                .ok_or_else(|| StoreError::Internal("corrupt vector".into()))?,
        });
    }
    Ok(EligibleVectors {
        space_id,
        complete: covered.len() == rows.len(),
        vectors: out,
    })
}

/// Rows of the derived index that no longer belong to a current, indexable revision, and jobs
/// that wait for an administrator.
pub(crate) fn health(c: &Connection) -> Result<(i64, i64), StoreError> {
    let stale: i64 = c
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM memory_vectors x WHERE NOT EXISTS (SELECT 1 FROM current_state s WHERE s.workspace_id = x.workspace_id AND s.memory_id = x.memory_id AND s.rev = x.revision AND {INDEXABLE})"
            ),
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let dead: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM index_jobs WHERE state = 'dead'",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    Ok((stale, dead))
}
