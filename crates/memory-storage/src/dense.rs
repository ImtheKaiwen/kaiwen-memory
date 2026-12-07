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
use std::sync::Arc;
use std::sync::atomic::Ordering as AtOrd;

use crate::segment::{self, Kernel, Mask, Segments};

/// Which exact engine answers. The SQLite scan is the reference oracle of M5-D; the segment
/// engines produce the same scores and the same order (see ADR-0045).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenseEngine {
    Sqlite,
    SegmentScalar,
    SegmentF32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DenseTuning {
    pub engine: DenseEngine,
    /// worker threads of the bounded scan pool; 1 means no pool
    pub threads: usize,
}

impl Default for DenseTuning {
    fn default() -> Self {
        Self {
            engine: DenseEngine::SegmentF32,
            threads: 1,
        }
    }
}

pub(crate) struct Runtime<'a> {
    pub segments: &'a Arc<Segments>,
    pub tuning: DenseTuning,
    pub pool: Option<Arc<rayon::ThreadPool>>,
    pub times: &'a std::sync::Mutex<Option<segment::ScanTimes>>,
    pub elig: &'a Arc<crate::eligibility::EligCache>,
}

/// `expected_space` is the space the query vector belongs to (its embedder's space id). It is
/// compared with the workspace's ACTIVE space; vectors of any other space are never read.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search(
    c: &Connection,
    ws: &str,
    expected_space: &str,
    query: &QueryVector,
    e: &Eligibility,
    limit: usize,
    offset: usize,
    rt: Option<&Runtime<'_>>,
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

    // M5-E: a verified segment of exactly this generation answers when there is one; otherwise
    // the SQLite scan below (the oracle) answers and a background build is requested. Either way
    // the eligible records are decided FIRST, from the canonical tables, before any vector is read.
    if let Some(rt) = rt
        && rt.tuning.engine != DenseEngine::Sqlite
    {
        let gen_epoch: Option<(i64, String)> = c
            .query_row(
                "SELECT generation, epoch FROM vector_generations WHERE workspace_id = ?1 AND space_id = ?2",
                params![ws, space],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        if let Some((generation, epoch)) = gen_epoch {
            match rt.segments.lease(ws, &space, generation as u64, &epoch) {
                Some(seg) => {
                    let t_eligible = std::time::Instant::now();
                    let compact = match crate::eligibility::generation(c, ws) {
                        // fresh metadata of exactly this generation, read in this snapshot
                        Some(g) => match rt.elig.get(ws, g) {
                            Some(snap) => snap.compact(e),
                            None => {
                                rt.elig.request_build(ws, g);
                                rank::eligible_compact(c, ws, e)?
                            }
                        },
                        None => rank::eligible_compact(c, ws, e)?,
                    };
                    let eligible_us = t_eligible.elapsed().as_micros();
                    let t_mask = std::time::Instant::now();
                    if let Some(mask) = Mask::from_compact(compact) {
                        let mask_us = t_mask.elapsed().as_micros();
                        let kernel = match rt.tuning.engine {
                            DenseEngine::SegmentScalar => Kernel::ScalarF64,
                            _ => Kernel::F32Rescore,
                        };
                        let out = segment::scan(
                            &seg,
                            query,
                            &mask,
                            kernel,
                            offset.saturating_add(limit),
                            rt.pool.as_deref(),
                        );
                        rt.segments.stats.segment_scans.fetch_add(1, AtOrd::Relaxed);
                        let t_load = std::time::Instant::now();
                        let mut times = out.times.clone();
                        let mut hits = Vec::new();
                        for cand in out.top.into_iter().skip(offset) {
                            let record =
                                read::get_memory(c, ws, &cand.memory_id)?.ok_or_else(|| {
                                    StoreError::Internal("ranked record is missing".into())
                                })?;
                            hits.push(SearchHit {
                                record,
                                score: cand.score,
                            });
                        }
                        times.eligible_us = eligible_us;
                        times.mask_us = mask_us;
                        times.load_us = t_load.elapsed().as_micros();
                        *rt.times.lock().unwrap_or_else(|e| e.into_inner()) = Some(times);
                        return Ok(DenseRead::Ready(DenseHits {
                            complete: out.damaged == 0 && out.covered == mask.count,
                            unusable: out.unusable,
                            hits,
                        }));
                    }
                }
                None => rt.segments.request_build(ws, &space),
            }
        }
    }
    let rows = rank::eligible_rows(c, ws, e)?;
    if let Some(rt) = rt {
        rt.segments.stats.sqlite_scans.fetch_add(1, AtOrd::Relaxed);
    }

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
    // chunks of the current revision seen for the memory being read, against the count the
    // revision was stored with: a missing chunk makes the record damaged
    let (mut seen, mut expected, mut cur_rid) = (0i64, 0i64, 0i64);
    let mut unusable = 0u64;
    let mut st = c
        .prepare_cached(
            "SELECT memory_id, revision, vector, chunk_count FROM memory_vectors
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
        let chunk_count: i64 = r.get(3).map_err(db_err)?;
        if cur_rid != rid {
            if cur_rid != 0 && seen != expected {
                damaged.insert(cur_rid);
            }
            (cur_rid, seen, expected) = (rid, 0, chunk_count);
        }
        seen += 1;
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
    if cur_rid != 0 && seen != expected {
        damaged.insert(cur_rid);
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
