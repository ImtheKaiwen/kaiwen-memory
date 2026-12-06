//! M5-D (ADR-0044): exact dense retrieval over the derived vector index.
//!
//! One read snapshot decides which records may be ranked ([`rank::eligible_rows`], the same
//! eligibility as lexical search), streams their vectors once, scores each with the exact cosine
//! and keeps a bounded top-K of memories. Vectors of records outside the eligibility are never
//! scored, counted or compared; no vector leaves this function.

use crate::migrate::db_err;
use crate::{rank, read};
use memory_core::StoreError;
use memory_core::dense::{Candidate, DenseHits, DenseRead, QueryVector, TopK, Unavailable};
use memory_core::model::SearchHit;
use memory_core::search::Eligibility;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

/// `expected_space` is the space the query vector belongs to (its embedder's space id). It is
/// compared with the workspace's ACTIVE space; vectors of any other space are never read.
pub(crate) fn search(
    c: &Connection,
    ws: &str,
    expected_space: &str,
    query: &QueryVector,
    e: &Eligibility,
    limit: usize,
    offset: usize,
) -> Result<DenseRead, StoreError> {
    let active: Option<String> = c
        .query_row(
            "SELECT space_id FROM embedding_space_state WHERE workspace_id = ?1 AND state = 'active'",
            [ws],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    let Some(space) = active else {
        return Ok(DenseRead::Unavailable(Unavailable::NoActiveSpace));
    };
    if space != expected_space {
        return Ok(DenseRead::Unavailable(Unavailable::SpaceMismatch));
    }
    let dimension: i64 = c
        .query_row(
            "SELECT dimension FROM embedding_spaces WHERE id = ?1",
            [&space],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if dimension != query.dimension() as i64 {
        return Ok(DenseRead::Unavailable(Unavailable::SpaceMismatch));
    }

    // eligibility FIRST: the set of records that may be scored, before any vector is read. Only
    // these records' identifiers, current revisions and commits are kept (not their vectors).
    let rows = rank::eligible_rows(c, ws, e)?;
    let mut current_of: HashMap<String, (i64, i64, u64)> = HashMap::with_capacity(rows.len());
    {
        let mut st = c
            .prepare_cached(
                "SELECT rid, memory_id, rev, commit_seq FROM current_state WHERE workspace_id = ?1",
            )
            .map_err(db_err)?;
        let mut q = st.query([ws]).map_err(db_err)?;
        while let Some(r) = q.next().map_err(db_err)? {
            let rid: i64 = r.get(0).map_err(db_err)?;
            if rows.contains_key(&rid) {
                current_of.insert(
                    r.get(1).map_err(db_err)?,
                    (
                        rid,
                        r.get(2).map_err(db_err)?,
                        r.get::<_, i64>(3).map_err(db_err)? as u64,
                    ),
                );
            }
        }
    }

    // One pass over the vectors of the workspace in primary-key order (memory identifier first, so
    // the chunks of a memory are adjacent). A vector is read only when its memory is eligible and
    // it belongs to the memory's CURRENT revision; it is scored in place and dropped.
    let mut top = TopK::new(offset.saturating_add(limit));
    let mut covered: HashSet<i64> = HashSet::new();
    // eligible records with at least one unusable chunk vector: never complete, even when other
    // chunks of the record were scored
    let mut damaged: HashSet<i64> = HashSet::new();
    let mut unusable = 0u64;
    let mut st = c
        .prepare_cached(
            "SELECT memory_id, revision, vector FROM memory_vectors
             WHERE workspace_id = ?1 AND space_id = ?2 ORDER BY memory_id",
        )
        .map_err(db_err)?;
    let mut q = st.query(params![ws, space]).map_err(db_err)?;
    let mut current: Option<Candidate> = None;
    while let Some(r) = q.next().map_err(db_err)? {
        let memory_id = r.get_ref(0).map_err(db_err)?.as_str().map_err(corrupt)?;
        let Some(&(rid, rev, commit_seq)) = current_of.get(memory_id) else {
            continue; // not eligible: not read, not scored, not counted
        };
        if r.get::<_, i64>(1).map_err(db_err)? != rev {
            continue; // a vector of an older revision never stands in for the current one
        }
        let blob = r.get_ref(2).map_err(db_err)?.as_blob().map_err(corrupt)?;
        let Some(score) = query.cosine_blob(blob) else {
            unusable += 1;
            damaged.insert(rid);
            continue;
        };
        covered.insert(rid);
        match &mut current {
            Some(best) if best.memory_id == memory_id => {
                if score > best.score {
                    best.score = score;
                }
            }
            _ => {
                if let Some(done) = current.take() {
                    top.offer(done);
                }
                current = Some(Candidate {
                    memory_id: memory_id.to_string(),
                    commit_seq,
                    score,
                });
            }
        }
    }
    if let Some(done) = current.take() {
        top.offer(done);
    }

    let mut hits = Vec::new();
    for cand in top.into_sorted().into_iter().skip(offset) {
        let record = read::get_memory(c, ws, &cand.memory_id)?
            .ok_or_else(|| StoreError::Internal("ranked record is missing".into()))?;
        hits.push(SearchHit {
            record,
            score: cand.score,
        });
    }
    Ok(DenseRead::Ready(DenseHits {
        // every eligible record has stored vectors for its current revision and none of them is
        // unusable (a partly corrupted record is incomplete although it can still be scored)
        complete: damaged.is_empty() && covered.len() == rows.len(),
        unusable,
        hits,
    }))
}

fn corrupt(_: rusqlite::types::FromSqlError) -> StoreError {
    StoreError::Internal("corrupt vector row".into())
}
