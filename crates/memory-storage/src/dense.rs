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
use std::collections::HashSet;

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

    // eligibility FIRST: the set of records that may be scored, before any vector is read
    let rows = rank::eligible_rows(c, ws, e)?;
    let mut top = TopK::new(offset.saturating_add(limit));
    let mut covered: HashSet<i64> = HashSet::new();
    let mut unusable = 0u64;

    let mut st = c
        .prepare_cached(
            "SELECT s.rid, v.memory_id, s.commit_seq, v.vector FROM memory_vectors v
             JOIN current_state s ON s.workspace_id = v.workspace_id AND s.memory_id = v.memory_id AND s.rev = v.revision
             WHERE v.workspace_id = ?1 AND v.space_id = ?2 ORDER BY v.memory_id, v.chunk",
        )
        .map_err(db_err)?;
    let mut q = st.query(params![ws, space]).map_err(db_err)?;
    // chunks of one memory are adjacent (ORDER BY memory_id): keep the best of the current one
    let mut current: Option<Candidate> = None;
    while let Some(r) = q.next().map_err(db_err)? {
        let rid: i64 = r.get(0).map_err(db_err)?;
        if !rows.contains_key(&rid) {
            continue; // not eligible: not read, not scored, not counted
        }
        let blob = r
            .get_ref(3)
            .map_err(db_err)?
            .as_blob()
            .map_err(|_| StoreError::Internal("corrupt vector".into()))?;
        let Some(score) = query.cosine_blob(blob) else {
            unusable += 1;
            continue;
        };
        covered.insert(rid);
        let memory_id: String = r.get(1).map_err(db_err)?;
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
                    memory_id,
                    commit_seq: r.get::<_, i64>(2).map_err(db_err)? as u64,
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
        complete: covered.len() == rows.len(),
        unusable,
        hits,
    }))
}
