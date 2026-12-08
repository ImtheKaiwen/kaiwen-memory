//! Read queries (run on pooled read-only connections). Every query is parameterised and every
//! memory query is qualified by `workspace_id`.

use crate::migrate::db_err;
use crate::prof::{end, span};
use crate::rank;
use crate::versioning::enrich;
use memory_core::StoreError;
use memory_core::model::*;
use memory_core::search::{Clause, Eligibility};
use memory_core::store::ListQuery;
use memory_core::validity::{EvidenceSummary, Validity};
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

const STATE_COLS: &str = "s.workspace_id, s.memory_id, s.project_id, s.rev, s.kind, s.title, s.content, s.status, s.importance, s.pinned, s.verification, s.source_kind, s.evidence_json, s.valid_from, s.valid_to, s.author_principal, s.created_at_us, s.updated_at_us, s.content_sha256, c.commit_id, (SELECT pa.kind FROM principals pa WHERE pa.id = s.author_principal)";

fn parse<T>(v: Option<T>, what: &str) -> rusqlite::Result<T> {
    v.ok_or_else(|| {
        rusqlite::Error::InvalidParameterName(format!("corrupt {what} value in the vault"))
    })
}

pub(crate) fn body_from(r: &Row, o: usize) -> rusqlite::Result<RevisionBody> {
    // columns from offset o: project_id, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to
    let evidence: Vec<Evidence> = serde_json::from_str(&r.get::<_, String>(o + 9)?)
        .map_err(|e| rusqlite::Error::InvalidParameterName(e.to_string()))?;
    Ok(RevisionBody {
        project_id: r.get(o)?,
        kind: parse(MemoryKind::parse(&r.get::<_, String>(o + 1)?), "kind")?,
        title: r.get(o + 2)?,
        content: r.get(o + 3)?,
        status: parse(Status::parse(&r.get::<_, String>(o + 4)?), "status")?,
        importance: r.get::<_, i64>(o + 5)? as u8,
        pinned: r.get::<_, i64>(o + 6)? != 0,
        verification: parse(
            Verification::parse(&r.get::<_, String>(o + 7)?),
            "verification",
        )?,
        source_kind: parse(
            SourceKind::parse(&r.get::<_, String>(o + 8)?),
            "source_kind",
        )?,
        evidence,
        valid_from: r.get(o + 10)?,
        valid_to: r.get(o + 11)?,
    })
}

fn record_from(r: &Row) -> rusqlite::Result<MemoryRecord> {
    // workspace_id, memory_id, project_id, rev, kind, title, content, status, importance, pinned, verification, source_kind, evidence_json, valid_from, valid_to, author, created, updated, sha, commit_id
    let evidence: Vec<Evidence> = serde_json::from_str(&r.get::<_, String>(12)?)
        .map_err(|e| rusqlite::Error::InvalidParameterName(e.to_string()))?;
    Ok(MemoryRecord {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        rev: r.get::<_, i64>(3)? as u64,
        body: RevisionBody {
            project_id: r.get(2)?,
            kind: parse(MemoryKind::parse(&r.get::<_, String>(4)?), "kind")?,
            title: r.get(5)?,
            content: r.get(6)?,
            status: parse(Status::parse(&r.get::<_, String>(7)?), "status")?,
            importance: r.get::<_, i64>(8)? as u8,
            pinned: r.get::<_, i64>(9)? != 0,
            verification: parse(
                Verification::parse(&r.get::<_, String>(10)?),
                "verification",
            )?,
            source_kind: parse(SourceKind::parse(&r.get::<_, String>(11)?), "source_kind")?,
            evidence,
            valid_from: r.get(13)?,
            valid_to: r.get(14)?,
        },
        author: r.get(15)?,
        created_at_us: r.get(16)?,
        updated_at_us: r.get(17)?,
        content_sha256: r.get(18)?,
        commit_id: r.get(19)?,
        author_kind: parse(SourceKind::parse(&r.get::<_, String>(20)?), "author kind")?,
        validity: Validity::Current,
        marks: Vec::new(),
        evidence_summary: EvidenceSummary::default(),
    })
}

pub fn authenticate(c: &Connection, token_sha256: &str) -> Result<Option<Principal>, StoreError> {
    c.query_row(
        "SELECT id, name, kind, is_admin FROM principals WHERE token_sha256 = ?1 AND disabled_at_us IS NULL
           AND (token_expires_at_us IS NULL OR token_expires_at_us > ?2)",
        rusqlite::params![token_sha256, memory_core::time::now_us()],
        |r| {
            Ok(Principal {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: parse(PrincipalKind::parse(&r.get::<_, String>(2)?), "kind")?,
                is_admin: r.get::<_, i64>(3)? != 0,
            })
        },
    )
    .optional()
    .map_err(db_err)
}

pub fn workspace(c: &Connection, id: &str) -> Result<Option<Workspace>, StoreError> {
    c.query_row(
        "SELECT id, name, created_by, created_at_us FROM workspaces WHERE id = ?1",
        [id],
        |r| {
            Ok(Workspace {
                id: r.get(0)?,
                name: r.get(1)?,
                created_by: r.get(2)?,
                created_at_us: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(db_err)
}

pub fn grant(c: &Connection, principal_id: &str, ws: &str) -> Result<Option<Grant>, StoreError> {
    c.query_row("SELECT can_read, can_write, can_verify, can_admin FROM grants WHERE workspace_id = ?1 AND principal_id = ?2", params![ws, principal_id], |r| {
        Ok(Grant { read: r.get::<_, i64>(0)? != 0, write: r.get::<_, i64>(1)? != 0, verify: r.get::<_, i64>(2)? != 0, admin: r.get::<_, i64>(3)? != 0 })
    })
    .optional()
    .map_err(db_err)
}

pub fn list_workspaces(c: &Connection, p: &Principal) -> Result<Vec<Workspace>, StoreError> {
    let sql = if p.is_admin {
        "SELECT id, name, created_by, created_at_us FROM workspaces ORDER BY name COLLATE NOCASE, id"
    } else {
        "SELECT w.id, w.name, w.created_by, w.created_at_us FROM workspaces w JOIN grants g ON g.workspace_id = w.id WHERE g.principal_id = ?1 AND g.can_read = 1 ORDER BY w.name COLLATE NOCASE, w.id"
    };
    let mut st = c.prepare_cached(sql).map_err(db_err)?;
    let f = |r: &Row| {
        Ok(Workspace {
            id: r.get(0)?,
            name: r.get(1)?,
            created_by: r.get(2)?,
            created_at_us: r.get(3)?,
        })
    };
    let rows = if p.is_admin {
        st.query_map([], f)
    } else {
        st.query_map([&p.id], f)
    }
    .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

pub fn principal_exists(c: &Connection, id: &str) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM principals WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )
    .map_err(db_err)
}

pub fn project(c: &Connection, ws: &str, id: &str) -> Result<Option<Project>, StoreError> {
    c.query_row("SELECT workspace_id, id, name, created_by, created_at_us FROM projects WHERE workspace_id = ?1 AND id = ?2", params![ws, id], |r| {
        Ok(Project { workspace_id: r.get(0)?, id: r.get(1)?, name: r.get(2)?, created_by: r.get(3)?, created_at_us: r.get(4)? })
    })
    .optional()
    .map_err(db_err)
}

pub fn list_projects(c: &Connection, ws: &str) -> Result<Vec<Project>, StoreError> {
    let mut st = c.prepare_cached("SELECT workspace_id, id, name, created_by, created_at_us FROM projects WHERE workspace_id = ?1 ORDER BY name COLLATE NOCASE, id").map_err(db_err)?;
    let rows = st
        .query_map([ws], |r| {
            Ok(Project {
                workspace_id: r.get(0)?,
                id: r.get(1)?,
                name: r.get(2)?,
                created_by: r.get(3)?,
                created_at_us: r.get(4)?,
            })
        })
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

fn state_join() -> String {
    format!(
        "SELECT {STATE_COLS} FROM current_state s JOIN commits c ON c.workspace_id = s.workspace_id AND c.seq = s.commit_seq"
    )
}

pub fn get_memory(c: &Connection, ws: &str, id: &str) -> Result<Option<MemoryRecord>, StoreError> {
    let sql = format!(
        "{} WHERE s.workspace_id = ?1 AND s.memory_id = ?2",
        state_join()
    );
    let mut rec = c
        .prepare_cached(&sql)
        .map_err(db_err)?
        .query_row(params![ws, id], record_from)
        .optional()
        .map_err(db_err)?;
    if let Some(r) = rec.as_mut() {
        enrich(c, std::slice::from_mut(r))?;
    }
    Ok(rec)
}

/// Newest first, deterministic: `(updated_at_us DESC, memory_id DESC)`, keyset-paginated.
pub fn list_memories(
    c: &Connection,
    ws: &str,
    q: &ListQuery,
) -> Result<Vec<MemoryRecord>, StoreError> {
    let mut sql = format!("{} WHERE s.workspace_id = ?1", state_join());
    let mut args: Vec<rusqlite::types::Value> = vec![ws.to_string().into()];
    if let Some(st) = q.status {
        args.push(st.as_str().to_string().into());
        sql.push_str(&format!(" AND s.status = ?{}", args.len()));
    }
    if let Some(v) = q.validity.as_sql() {
        args.push(v.to_string().into());
        sql.push_str(&format!(" AND s.validity = ?{}", args.len()));
    }
    if let Some(p) = &q.project_id {
        args.push(p.clone().into());
        sql.push_str(&format!(" AND s.project_id = ?{}", args.len()));
    }
    if let Some((t, id)) = &q.after {
        args.push((*t).into());
        args.push(id.clone().into());
        sql.push_str(&format!(
            " AND (s.updated_at_us < ?{0} OR (s.updated_at_us = ?{0} AND s.memory_id < ?{1}))",
            args.len() - 1,
            args.len()
        ));
    }
    args.push((q.limit as i64).into());
    sql.push_str(&format!(
        " ORDER BY s.updated_at_us DESC, s.memory_id DESC LIMIT ?{}",
        args.len()
    ));
    let mut st = c.prepare_cached(&sql).map_err(db_err)?;
    let rows = st
        .query_map(params_from_iter(args.iter()), record_from)
        .map_err(db_err)?;
    let mut out: Vec<MemoryRecord> = rows.collect::<Result<_, _>>().map_err(db_err)?;
    enrich(c, &mut out)?;
    Ok(out)
}

pub fn history(c: &Connection, ws: &str, id: &str) -> Result<Vec<RevisionEntry>, StoreError> {
    let mut st = c
        .prepare_cached(
            "SELECT r.rev, x.op, x.before_rev, c.commit_id, c.seq, p.commit_id, c.principal_id, c.message, c.created_at_us, c.workspace_id,
                    r.project_id, r.kind, r.title, r.content, r.status, r.importance, r.pinned, r.verification, r.source_kind, r.evidence_json, r.valid_from, r.valid_to, r.content_sha256,
                    (SELECT pa.kind FROM principals pa WHERE pa.id = c.principal_id)
             FROM memory_revisions r
             JOIN commit_changes x ON x.workspace_id = r.workspace_id AND x.commit_seq = r.commit_seq AND x.memory_id = r.memory_id
             JOIN commits c ON c.workspace_id = r.workspace_id AND c.seq = r.commit_seq
             LEFT JOIN commits p ON p.workspace_id = c.workspace_id AND p.seq = c.parent_seq
             WHERE r.workspace_id = ?1 AND r.memory_id = ?2 ORDER BY r.rev",
        )
        .map_err(db_err)?;
    let rows = st
        .query_map(params![ws, id], |r| {
            Ok(RevisionEntry {
                rev: r.get::<_, i64>(0)? as u64,
                op: parse(ChangeOp::parse(&r.get::<_, String>(1)?), "op")?,
                before_rev: r.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                commit: CommitInfo {
                    commit_id: r.get(3)?,
                    workspace_id: r.get(9)?,
                    seq: r.get::<_, i64>(4)? as u64,
                    parent_commit_id: r.get(5)?,
                    author: r.get(6)?,
                    message: r.get(7)?,
                    created_at_us: r.get(8)?,
                },
                body: body_from(r, 10)?,
                content_sha256: r.get(22)?,
                author_kind: parse(SourceKind::parse(&r.get::<_, String>(23)?), "author kind")?,
            })
        })
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

/// The exact search of [`search_with`], first page only, with the IDF share of every hit
/// computed by the same ranker, so from the same eligible rows of the same snapshot.
pub(crate) fn search_with_shares(
    c: &Connection,
    ws: &str,
    clauses: &[Clause],
    eligibility: &Eligibility,
    limit: usize,
    elig: Option<&std::sync::Arc<crate::eligibility::EligCache>>,
) -> Result<(Vec<SearchHit>, Vec<f64>), StoreError> {
    let ranker = rank::Ranker::new_with(c, ws, eligibility, elig)?;
    let shares = ranker.shares(clauses)?;
    let (mut hits, mut of_hits) = (Vec::new(), Vec::new());
    for ranked in ranker.rank(clauses, limit)? {
        let record = get_memory(c, ws, &ranked.memory_id)?
            .ok_or_else(|| StoreError::Internal("ranked record is missing".into()))?;
        of_hits.push(shares.get(&ranked.rid).copied().unwrap_or(0.0));
        hits.push(SearchHit {
            record,
            score: ranked.score,
        });
    }
    Ok((hits, of_hits))
}

/// BM25-ranked full-text search over the eligible records of one workspace (ADR-0041).
/// As [`search`], deciding eligibility from fresh materialized metadata when `elig` has it.
pub(crate) fn search_with(
    c: &Connection,
    ws: &str,
    clauses: &[Clause],
    eligibility: &Eligibility,
    limit: usize,
    offset: usize,
    elig: Option<&std::sync::Arc<crate::eligibility::EligCache>>,
) -> Result<Vec<SearchHit>, StoreError> {
    let _total = span!("outer:search_with");
    let g = span!("outer:ranker_new");
    let ranker = rank::Ranker::new_with(c, ws, eligibility, elig)?;
    end!(g);
    let g = span!("outer:rank");
    let top = ranker.rank(clauses, offset.saturating_add(limit))?;
    end!(g);
    let _hydrate = span!("hydrate");
    let mut hits = Vec::new();
    for ranked in top.into_iter().skip(offset) {
        let record = get_memory(c, ws, &ranked.memory_id)?
            .ok_or_else(|| StoreError::Internal("ranked record is missing".into()))?;
        hits.push(SearchHit {
            record,
            score: ranked.score,
        });
    }
    Ok(hits)
}
