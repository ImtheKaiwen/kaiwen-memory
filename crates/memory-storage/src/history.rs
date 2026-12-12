//! WP-03: the workspace as of a commit, read in ONE read transaction, and the exact historical
//! BM25 reference. Nothing here decides eligibility or authorization (the application service
//! does); nothing is cached, copied to disk or indexed per commit.

use crate::migrate::db_err;
use crate::rank::{Tokenizer, docsize_total};
use memory_core::StoreError;
use memory_core::event::SharingPolicy;
use memory_core::graph::AsOfMark;
use memory_core::history::{
    HistRecord, HistRelation, HistoricalRead, HistoricalSnapshot, HistoryCaps, SnapshotId,
};
use memory_core::model::{MemoryKind, SourceKind, Status, Verification};
use memory_core::search::{Clause, Normalization};
use memory_core::validity::{RelationKind, Validity};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn corrupt(what: &str) -> StoreError {
    StoreError::Internal(format!("corrupt {what}"))
}

/// The latest revision of every memory at or before `seq` (the plan uses the revisions primary
/// key per memory).
pub const RECORDS_AS_OF_SQL: &str =
    "SELECT r.memory_id, r.rev, r.commit_seq, r.project_id, r.kind, r.title, r.content,
            r.status, r.importance, r.pinned, r.verification, r.source_kind, r.content_sha256
     FROM memory_revisions r
     JOIN (SELECT memory_id, MAX(rev) AS rev FROM memory_revisions
           WHERE workspace_id = ?1 AND commit_seq <= ?2 GROUP BY memory_id) m
       ON m.memory_id = r.memory_id AND m.rev = r.rev
     WHERE r.workspace_id = ?1
     ORDER BY r.memory_id";

pub const RELATIONS_AS_OF_SQL: &str =
    "SELECT id, kind, src_memory_id, dst_memory_id, bound_rev FROM relations
     WHERE workspace_id = ?1 AND created_commit_seq <= ?2
       AND (removed_commit_seq IS NULL OR removed_commit_seq > ?2)
     ORDER BY kind, id";

pub const MARKS_AT_SQL: &str =
    "SELECT memory_id, kind, trigger_memory_id, path_json FROM validity_marks
     WHERE workspace_id = ?1 AND created_commit_seq <= ?2
       AND (cleared_commit_seq IS NULL OR cleared_commit_seq > ?2)
     ORDER BY memory_id, created_commit_seq, id";

pub(crate) fn snapshot(
    c: &Connection,
    ws: &str,
    seq: u64,
    caps: &HistoryCaps,
) -> Result<HistoricalRead, StoreError> {
    let s = seq as i64;
    let too_large = |what, limit| Ok(HistoricalRead::TooLarge { what, limit });
    // the work first. Every as-of query below walks the workspace's rows of its table whatever
    // `seq` is, and so would a count: each count stops one row after its cap.
    let more_than = |table: &str, cap: usize| -> Result<bool, StoreError> {
        c.query_row(
            &format!(
                "SELECT COUNT(*) FROM (SELECT 1 FROM {table} WHERE workspace_id = ?1 LIMIT ?2)"
            ),
            params![ws, cap as i64 + 1],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n as usize > cap)
        .map_err(db_err)
    };
    for (table, what) in [
        ("memory_revisions", "stored revisions"),
        ("relations", "stored relations"),
        ("validity_marks", "stored validity marks"),
    ] {
        if more_than(table, caps.scanned_rows)? {
            return too_large(what, caps.scanned_rows);
        }
    }
    // then the size of the answer, before anything is loaded
    let counted = |sql: &str| -> Result<usize, StoreError> {
        c.query_row(sql, params![ws, s], |r| r.get::<_, i64>(0))
            .map(|n| n as usize)
            .map_err(db_err)
    };
    for (sql, what, cap) in [
        (
            "SELECT COUNT(DISTINCT memory_id) FROM memory_revisions WHERE workspace_id = ?1 AND commit_seq <= ?2",
            "records",
            caps.records,
        ),
        (
            "SELECT COUNT(*) FROM relations WHERE workspace_id = ?1 AND created_commit_seq <= ?2
               AND (removed_commit_seq IS NULL OR removed_commit_seq > ?2)",
            "relations",
            caps.relations,
        ),
        (
            "SELECT COUNT(*) FROM validity_marks WHERE workspace_id = ?1 AND created_commit_seq <= ?2
               AND (cleared_commit_seq IS NULL OR cleared_commit_seq > ?2)",
            "validity marks",
            caps.marks,
        ),
    ] {
        if counted(sql)? > cap {
            return too_large(what, cap);
        }
    }
    let mut redacted = c
        .prepare_cached(
            "SELECT 1 FROM redaction_targets WHERE workspace_id = ?1 AND kind = 'memory' AND ref = ?2",
        )
        .map_err(db_err)?;
    // text is counted as it is loaded: the read stops at the cap
    let mut bytes = 0usize;
    let mut marks: BTreeMap<String, Vec<AsOfMark>> = BTreeMap::new();
    {
        let mut st = c.prepare_cached(MARKS_AT_SQL).map_err(db_err)?;
        let mut rows = st.query(params![ws, s]).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let id: String = r.get(0).map_err(db_err)?;
            let kind: String = r.get(1).map_err(db_err)?;
            let path: String = r.get(3).map_err(db_err)?;
            bytes += path.len();
            if bytes > caps.text_bytes {
                return too_large("bytes of text", caps.text_bytes);
            }
            marks.entry(id).or_default().push(AsOfMark {
                kind: Validity::parse(&kind).ok_or_else(|| corrupt("validity mark"))?,
                trigger: r.get(2).map_err(db_err)?,
                path: serde_json::from_str(&path).map_err(|_| corrupt("mark path"))?,
            });
        }
    }
    let mut out = BTreeMap::new();
    {
        let mut st = c.prepare_cached(RECORDS_AS_OF_SQL).map_err(db_err)?;
        let mut rows = st.query(params![ws, s]).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let id: String = r.get(0).map_err(db_err)?;
            let text = |i: usize| r.get::<_, String>(i).map_err(db_err);
            let rec = HistRecord {
                memory_id: id.clone(),
                rev: r.get::<_, i64>(1).map_err(db_err)? as u64,
                commit_seq: r.get::<_, i64>(2).map_err(db_err)? as u64,
                project_id: r.get(3).map_err(db_err)?,
                kind: MemoryKind::parse(&text(4)?).ok_or_else(|| corrupt("kind"))?,
                title: text(5)?,
                content: text(6)?,
                status: Status::parse(&text(7)?).ok_or_else(|| corrupt("status"))?,
                importance: r.get::<_, i64>(8).map_err(db_err)?.clamp(0, 100) as u8,
                pinned: r.get::<_, i64>(9).map_err(db_err)? != 0,
                verification: Verification::parse(&text(10)?)
                    .ok_or_else(|| corrupt("verification"))?,
                source_kind: SourceKind::parse(&text(11)?).ok_or_else(|| corrupt("source"))?,
                content_sha256: text(12)?,
                redacted: redacted.exists(params![ws, id]).map_err(db_err)?,
                marks: marks.remove(&id).unwrap_or_default(),
            };
            bytes += rec.title.len() + rec.content.len();
            if bytes > caps.text_bytes {
                return too_large("bytes of text", caps.text_bytes);
            }
            out.insert(id, rec);
        }
    }
    let mut rels = Vec::new();
    {
        let mut st = c.prepare_cached(RELATIONS_AS_OF_SQL).map_err(db_err)?;
        let mut rows = st.query(params![ws, s]).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let kind: String = r.get(1).map_err(db_err)?;
            rels.push(HistRelation {
                id: r.get(0).map_err(db_err)?,
                kind: RelationKind::parse(&kind).ok_or_else(|| corrupt("relation kind"))?,
                src: r.get(2).map_err(db_err)?,
                dst: r.get(3).map_err(db_err)?,
                bound_rev: r
                    .get::<_, Option<i64>>(4)
                    .map_err(db_err)?
                    .map(|v| v as u64),
            });
        }
    }
    let head_seq: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    // the CURRENT policy and every label, from this same transaction
    let mut policy: SharingPolicy = crate::inbox::routes(c, ws)?;
    for id in out.keys() {
        let label = crate::inbox::label_at(c, ws, id, policy.revision)?;
        policy.labels.insert(id.clone(), label);
    }
    let name = crate::vault::meta_get(c, "fts_normalization")?.unwrap_or_default();
    let normalization =
        Normalization::parse(&name).ok_or_else(|| corrupt("index normalisation"))?;
    Ok(HistoricalRead::Snapshot(Box::new(HistoricalSnapshot {
        id: SnapshotId::main(seq),
        head_seq: head_seq as u64,
        policy,
        normalization,
        records: out,
        relations: rels,
    })))
}

/// The index's BM25 over exactly `docs`, through a private in-memory FTS5 table built the way
/// the vault's index is (scope token, normalised title and body, same tokenizer), scored by the
/// same code as current ranking. Nothing of the vault is read or written.
pub(crate) fn bm25_over(
    ws: &str,
    normalization: Normalization,
    docs: &[(String, String, String)],
    clauses: &[Clause],
) -> Result<HashMap<String, f64>, StoreError> {
    if docs.is_empty() || clauses.is_empty() {
        return Ok(HashMap::new());
    }
    let tokenize = normalization.fts_tokenizer();
    let c = Connection::open_in_memory().map_err(db_err)?;
    c.execute_batch(&format!(
        "CREATE VIRTUAL TABLE t USING fts5(scope, title, body, tokenize = '{tokenize}');
         CREATE VIRTUAL TABLE v USING fts5vocab(t, instance);"
    ))
    .map_err(db_err)?;
    let scope = memory_core::search::scope_token(ws);
    let mut lengths: HashMap<i64, i64> = HashMap::new();
    for (i, (_, title, body)) in docs.iter().enumerate() {
        let rid = i as i64 + 1;
        c.execute(
            "INSERT INTO t(rowid, scope, title, body) VALUES (?1, ?2, ?3, ?4)",
            params![
                rid,
                scope,
                memory_core::search::normalize(title, normalization),
                memory_core::search::normalize(body, normalization)
            ],
        )
        .map_err(db_err)?;
        let blob: Vec<u8> = c
            .query_row("SELECT sz FROM t_docsize WHERE id = ?1", [rid], |r| {
                r.get(0)
            })
            .map_err(db_err)?;
        lengths.insert(rid, docsize_total(&blob));
    }
    let tokenizer = Tokenizer::new(tokenize)?;
    let scores = crate::rank::score(&c, "v", &tokenizer, clauses, &lengths)?;
    Ok(scores
        .into_iter()
        .map(|(rid, s)| (docs[(rid - 1) as usize].0.clone(), s))
        .collect())
}

pub(crate) fn redaction_targets(
    c: &Connection,
    ws: &str,
    ids: &[String],
) -> Result<BTreeSet<String>, StoreError> {
    let mut st = c
        .prepare_cached(
            "SELECT 1 FROM redaction_targets WHERE workspace_id = ?1 AND kind = 'memory' AND ref = ?2",
        )
        .map_err(db_err)?;
    let mut out = BTreeSet::new();
    for id in ids {
        if st.exists(params![ws, id]).map_err(db_err)? {
            out.insert(id.clone());
        }
    }
    Ok(out)
}
