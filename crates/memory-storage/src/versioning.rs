//! M2 reads and shared SQL helpers: dependency graph over SQLite, record enrichment (validity,
//! marks, evidence summary), commit log, evidence, relations and tags.

use crate::migrate::db_err;
use memory_core::StoreError;
use memory_core::deps::{DepEdge, DependencyGraph, NodeState};
use memory_core::model::*;
use memory_core::validity::*;
use rusqlite::{Connection, OptionalExtension, Row, params};

fn bad(what: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidParameterName(format!("corrupt {what} value in the vault"))
}

fn kind_of<T>(v: Option<T>, what: &str) -> rusqlite::Result<T> {
    v.ok_or_else(|| bad(what))
}

/// The explicit dependency graph of one workspace (reverse adjacency is indexed).
pub struct SqlGraph<'a> {
    pub c: &'a Connection,
    pub ws: &'a str,
}

impl DependencyGraph for SqlGraph<'_> {
    fn dependents(&self, support: &str) -> Result<Vec<DepEdge>, StoreError> {
        let mut st = self
            .c
            .prepare_cached(
                "SELECT id, kind, src_memory_id, bound_rev FROM relations
                 WHERE workspace_id = ?1 AND dst_memory_id = ?2 AND removed_commit_seq IS NULL
                   AND kind IN ('depends_on', 'derived_from')",
            )
            .map_err(db_err)?;
        let rows = st
            .query_map(params![self.ws, support], |r| {
                Ok(DepEdge {
                    relation_id: r.get(0)?,
                    kind: kind_of(
                        RelationKind::parse(&r.get::<_, String>(1)?),
                        "relation kind",
                    )?,
                    dependent: r.get(2)?,
                    bound_rev: r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                })
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    fn supports_of(&self, dependent: &str) -> Result<Vec<DepEdge>, StoreError> {
        let mut st = self
            .c
            .prepare_cached(
                "SELECT id, kind, dst_memory_id, bound_rev FROM relations
                 WHERE workspace_id = ?1 AND src_memory_id = ?2 AND removed_commit_seq IS NULL
                   AND kind IN ('depends_on', 'derived_from')",
            )
            .map_err(db_err)?;
        let rows = st
            .query_map(params![self.ws, dependent], |r| {
                Ok(DepEdge {
                    relation_id: r.get(0)?,
                    kind: kind_of(
                        RelationKind::parse(&r.get::<_, String>(1)?),
                        "relation kind",
                    )?,
                    dependent: r.get(2)?,
                    bound_rev: r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                })
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    fn node(&self, id: &str) -> Result<Option<NodeState>, StoreError> {
        self.c
            .query_row(
                "SELECT s.rev, s.status, s.validity,
                        EXISTS(SELECT 1 FROM validity_marks m WHERE m.workspace_id = s.workspace_id AND m.memory_id = s.memory_id AND m.kind = 'needs_review' AND m.cleared_commit_seq IS NULL)
                 FROM current_state s WHERE s.workspace_id = ?1 AND s.memory_id = ?2",
                params![self.ws, id],
                |r| {
                    Ok(NodeState {
                        rev: r.get::<_, i64>(0)? as u64,
                        status: kind_of(Status::parse(&r.get::<_, String>(1)?), "status")?,
                        validity: kind_of(Validity::parse(&r.get::<_, String>(2)?), "validity")?,
                        has_review_mark: r.get::<_, i64>(3)? != 0,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }
}

impl memory_core::review::ReadView for SqlGraph<'_> {
    fn head_seq(&self) -> Result<u64, StoreError> {
        self.c
            .query_row(
                "SELECT commit_head FROM workspaces WHERE id = ?1",
                [self.ws],
                |r| r.get::<_, i64>(0),
            )
            .map(|v| v as u64)
            .map_err(db_err)
    }
    fn record(&self, memory_id: &str) -> Result<Option<MemoryRecord>, StoreError> {
        crate::read::get_memory(self.c, self.ws, memory_id)
    }
    fn sharing_label(
        &self,
        memory_id: &str,
        revision: u64,
    ) -> Result<memory_core::event::Privacy, StoreError> {
        crate::inbox::label_at(self.c, self.ws, memory_id, revision)
    }
}

/// Fill validity details of records: active marks and the evidence summary of the CURRENT revision.
pub fn enrich(c: &Connection, records: &mut [MemoryRecord]) -> Result<(), StoreError> {
    let mut marks = c
        .prepare_cached(
            "SELECT id, kind, reason, trigger_memory_id, trigger_rev, relation_id, depth, path_json, created_at_us
             FROM validity_marks WHERE workspace_id = ?1 AND memory_id = ?2 AND cleared_commit_seq IS NULL
             ORDER BY created_at_us, id",
        )
        .map_err(db_err)?;
    let mut ev = c
        .prepare_cached(
            "SELECT kind, state, COUNT(*) FROM evidence WHERE workspace_id = ?1 AND memory_id = ?2 AND memory_rev = ?3 GROUP BY kind, state",
        )
        .map_err(db_err)?;
    for r in records.iter_mut() {
        let rows = marks
            .query_map(params![r.workspace_id, r.id], |row| {
                Ok(ValidityMark {
                    id: row.get(0)?,
                    kind: kind_of(Validity::parse(&row.get::<_, String>(1)?), "mark kind")?,
                    reason: row.get(2)?,
                    trigger_memory_id: row.get(3)?,
                    trigger_rev: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                    relation_id: row.get(5)?,
                    depth: row.get::<_, i64>(6)? as u32,
                    path: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(),
                    created_at_us: row.get(8)?,
                })
            })
            .map_err(db_err)?;
        r.marks = rows.collect::<Result<_, _>>().map_err(db_err)?;
        r.validity = [
            Validity::Superseded,
            Validity::Disputed,
            Validity::NeedsReview,
        ]
        .into_iter()
        .find(|v| r.marks.iter().any(|m| m.kind == *v))
        .unwrap_or(Validity::Current);
        let mut s = EvidenceSummary::default();
        let rows = ev
            .query_map(params![r.workspace_id, r.id, r.rev as i64], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? as u32,
                ))
            })
            .map_err(db_err)?;
        for row in rows {
            let (kind, state, n) = row.map_err(db_err)?;
            s.total += n;
            match EvidenceState::parse(&state) {
                Some(EvidenceState::Asserted) => s.asserted += n,
                Some(EvidenceState::IntegrityChecked) => s.integrity_checked += n,
                Some(EvidenceState::Verified) => {
                    s.verified += n;
                    if EvidenceKind::parse(&kind).is_some_and(EvidenceKind::is_tool_evidence) {
                        s.tool_verified = true;
                    }
                }
                Some(EvidenceState::UserApproved) => s.user_approved += n,
                Some(EvidenceState::Rejected) => s.rejected += n,
                None => {}
            }
        }
        r.evidence_summary = s;
    }
    Ok(())
}

// ----------------------------------------------------------------------------- commits

fn commit_info(r: &Row, o: usize) -> rusqlite::Result<CommitInfo> {
    // commit_id, workspace_id, seq, parent_commit_id, principal_id, message, created_at_us
    Ok(CommitInfo {
        commit_id: r.get(o)?,
        workspace_id: r.get(o + 1)?,
        seq: r.get::<_, i64>(o + 2)? as u64,
        parent_commit_id: r.get(o + 3)?,
        author: r.get(o + 4)?,
        message: r.get(o + 5)?,
        created_at_us: r.get(o + 6)?,
    })
}

const COMMIT_COLS: &str =
    "c.commit_id, c.workspace_id, c.seq, p.commit_id, c.principal_id, c.message, c.created_at_us";
const COMMIT_FROM: &str = "FROM commits c LEFT JOIN commits p ON p.workspace_id = c.workspace_id AND p.seq = c.parent_seq";

fn fill(c: &Connection, ws: &str, info: CommitInfo) -> Result<CommitSummary, StoreError> {
    let mut ch = c
        .prepare_cached(
            "SELECT x.memory_id, x.op, x.before_rev, x.after_rev, r.title FROM commit_changes x
             JOIN memory_revisions r ON r.workspace_id = x.workspace_id AND r.memory_id = x.memory_id AND r.rev = x.after_rev
             WHERE x.workspace_id = ?1 AND x.commit_seq = ?2 ORDER BY x.memory_id",
        )
        .map_err(db_err)?;
    let changes = ch
        .query_map(params![ws, info.seq as i64], |r| {
            Ok(CommitChange {
                memory_id: r.get(0)?,
                op: kind_of(ChangeOp::parse(&r.get::<_, String>(1)?), "op")?,
                before_rev: r.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                after_rev: r.get::<_, i64>(3)? as u64,
                title: r.get(4)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db_err)?;
    let mut ev = c
        .prepare_cached(
            "SELECT kind, ref_id, memory_id, detail_json FROM commit_events WHERE workspace_id = ?1 AND commit_seq = ?2 ORDER BY ord",
        )
        .map_err(db_err)?;
    let events = ev
        .query_map(params![ws, info.seq as i64], |r| {
            Ok(CommitEvent {
                kind: r.get(0)?,
                ref_id: r.get(1)?,
                memory_id: r.get(2)?,
                detail: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
            })
        })
        .map_err(db_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db_err)?;
    Ok(CommitSummary {
        commit: info,
        changes,
        events,
    })
}

pub fn list_commits(
    c: &Connection,
    ws: &str,
    memory_id: Option<&str>,
    before_seq: Option<u64>,
    limit: usize,
) -> Result<Vec<CommitSummary>, StoreError> {
    let mut sql = format!("SELECT {COMMIT_COLS} {COMMIT_FROM} WHERE c.workspace_id = ?1");
    let mut args: Vec<rusqlite::types::Value> = vec![ws.to_string().into()];
    if let Some(m) = memory_id {
        args.push(m.to_string().into());
        sql.push_str(&format!(
            " AND (EXISTS(SELECT 1 FROM commit_changes x WHERE x.workspace_id = c.workspace_id AND x.commit_seq = c.seq AND x.memory_id = ?{0})
               OR EXISTS(SELECT 1 FROM commit_events e WHERE e.workspace_id = c.workspace_id AND e.commit_seq = c.seq AND e.memory_id = ?{0}))",
            args.len()
        ));
    }
    if let Some(b) = before_seq {
        args.push((b as i64).into());
        sql.push_str(&format!(" AND c.seq < ?{}", args.len()));
    }
    args.push((limit as i64).into());
    sql.push_str(&format!(" ORDER BY c.seq DESC LIMIT ?{}", args.len()));
    let mut st = c.prepare_cached(&sql).map_err(db_err)?;
    let infos = st
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            commit_info(r, 0)
        })
        .map_err(db_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db_err)?;
    infos.into_iter().map(|i| fill(c, ws, i)).collect()
}

pub fn get_commit(c: &Connection, ws: &str, seq: u64) -> Result<Option<CommitSummary>, StoreError> {
    let info = c
        .query_row(
            &format!("SELECT {COMMIT_COLS} {COMMIT_FROM} WHERE c.workspace_id = ?1 AND c.seq = ?2"),
            params![ws, seq as i64],
            |r| commit_info(r, 0),
        )
        .optional()
        .map_err(db_err)?;
    info.map(|i| fill(c, ws, i)).transpose()
}

pub fn resolve_commit(
    c: &Connection,
    ws: &str,
    reference: &str,
) -> Result<Option<u64>, StoreError> {
    if reference.eq_ignore_ascii_case("head") {
        let h: i64 = c
            .query_row(
                "SELECT commit_head FROM workspaces WHERE id = ?1",
                [ws],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        return Ok((h > 0).then_some(h as u64));
    }
    if reference.bytes().all(|b| b.is_ascii_digit()) && !reference.is_empty() {
        let Ok(n) = reference.parse::<i64>() else {
            return Ok(None);
        };
        return c
            .query_row(
                "SELECT seq FROM commits WHERE workspace_id = ?1 AND seq = ?2",
                params![ws, n],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map(|o| o.map(|v| v as u64))
            .map_err(db_err);
    }
    let by_id: Option<i64> = c
        .query_row(
            "SELECT seq FROM commits WHERE workspace_id = ?1 AND commit_id = ?2",
            params![ws, reference],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    if let Some(s) = by_id {
        return Ok(Some(s as u64));
    }
    c.query_row(
        "SELECT commit_seq FROM tags WHERE workspace_id = ?1 AND name = ?2",
        params![ws, reference],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .map(|o| o.map(|v| v as u64))
    .map_err(db_err)
}

// ----------------------------------------------------------------------------- evidence

const EV_COLS: &str = "e.workspace_id, e.id, e.memory_id, e.memory_rev, e.kind, e.reference, e.digest_sha256, e.note, e.source_kind, e.author_principal, e.created_at_us, c.commit_id, e.state, e.state_by, e.state_at_us, e.state_note";
const EV_FROM: &str =
    "FROM evidence e JOIN commits c ON c.workspace_id = e.workspace_id AND c.seq = e.commit_seq";

fn evidence_from(r: &Row) -> rusqlite::Result<EvidenceRecord> {
    Ok(EvidenceRecord {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        memory_id: r.get(2)?,
        memory_rev: r.get::<_, i64>(3)? as u64,
        kind: kind_of(
            EvidenceKind::parse(&r.get::<_, String>(4)?),
            "evidence kind",
        )?,
        reference: r.get(5)?,
        digest_sha256: r.get(6)?,
        note: r.get(7)?,
        source_kind: kind_of(SourceKind::parse(&r.get::<_, String>(8)?), "source kind")?,
        author: r.get(9)?,
        created_at_us: r.get(10)?,
        commit_id: r.get(11)?,
        state: kind_of(
            EvidenceState::parse(&r.get::<_, String>(12)?),
            "evidence state",
        )?,
        state_by: r.get(13)?,
        state_at_us: r.get(14)?,
        state_note: r.get(15)?,
    })
}

pub fn get_evidence(
    c: &Connection,
    ws: &str,
    id: &str,
) -> Result<Option<EvidenceRecord>, StoreError> {
    c.query_row(
        &format!("SELECT {EV_COLS} {EV_FROM} WHERE e.workspace_id = ?1 AND e.id = ?2"),
        params![ws, id],
        evidence_from,
    )
    .optional()
    .map_err(db_err)
}

pub fn list_evidence(
    c: &Connection,
    ws: &str,
    memory_id: Option<&str>,
    rev: Option<u64>,
) -> Result<Vec<EvidenceRecord>, StoreError> {
    let mut sql = format!("SELECT {EV_COLS} {EV_FROM} WHERE e.workspace_id = ?1");
    let mut args: Vec<rusqlite::types::Value> = vec![ws.to_string().into()];
    if let Some(m) = memory_id {
        args.push(m.to_string().into());
        sql.push_str(&format!(" AND e.memory_id = ?{}", args.len()));
    }
    if let Some(r) = rev {
        args.push((r as i64).into());
        sql.push_str(&format!(" AND e.memory_rev = ?{}", args.len()));
    }
    sql.push_str(" ORDER BY e.memory_id, e.memory_rev, e.created_at_us, e.id LIMIT 1000");
    let mut st = c.prepare_cached(&sql).map_err(db_err)?;
    let rows = st
        .query_map(rusqlite::params_from_iter(args.iter()), evidence_from)
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

// ----------------------------------------------------------------------------- relations

const REL_COLS: &str = "r.workspace_id, r.id, r.kind, r.src_memory_id, r.dst_memory_id, r.bound_rev, r.created_by, r.created_at_us, c.commit_id, rc.commit_id, r.removed_by, r.removed_at_us";
const REL_FROM: &str = "FROM relations r JOIN commits c ON c.workspace_id = r.workspace_id AND c.seq = r.created_commit_seq LEFT JOIN commits rc ON rc.workspace_id = r.workspace_id AND rc.seq = r.removed_commit_seq";

fn relation_from(r: &Row) -> rusqlite::Result<Relation> {
    Ok(Relation {
        workspace_id: r.get(0)?,
        id: r.get(1)?,
        kind: kind_of(
            RelationKind::parse(&r.get::<_, String>(2)?),
            "relation kind",
        )?,
        src: r.get(3)?,
        dst: r.get(4)?,
        bound_rev: r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
        created_by: r.get(6)?,
        created_at_us: r.get(7)?,
        created_commit_id: r.get(8)?,
        removed_commit_id: r.get(9)?,
        removed_by: r.get(10)?,
        removed_at_us: r.get(11)?,
    })
}

pub fn get_relation(c: &Connection, ws: &str, id: &str) -> Result<Option<Relation>, StoreError> {
    c.query_row(
        &format!("SELECT {REL_COLS} {REL_FROM} WHERE r.workspace_id = ?1 AND r.id = ?2"),
        params![ws, id],
        relation_from,
    )
    .optional()
    .map_err(db_err)
}

pub fn list_relations(
    c: &Connection,
    ws: &str,
    memory_id: Option<&str>,
    include_removed: bool,
) -> Result<Vec<Relation>, StoreError> {
    let mut sql = format!("SELECT {REL_COLS} {REL_FROM} WHERE r.workspace_id = ?1");
    let mut args: Vec<rusqlite::types::Value> = vec![ws.to_string().into()];
    if let Some(m) = memory_id {
        args.push(m.to_string().into());
        sql.push_str(&format!(
            " AND (r.src_memory_id = ?{0} OR r.dst_memory_id = ?{0})",
            args.len()
        ));
    }
    if !include_removed {
        sql.push_str(" AND r.removed_commit_seq IS NULL");
    }
    sql.push_str(" ORDER BY r.created_at_us, r.id LIMIT 1000");
    let mut st = c.prepare_cached(&sql).map_err(db_err)?;
    let rows = st
        .query_map(rusqlite::params_from_iter(args.iter()), relation_from)
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

pub fn list_tags(c: &Connection, ws: &str) -> Result<Vec<Tag>, StoreError> {
    let mut st = c
        .prepare_cached(
            "SELECT t.name, c.commit_id, t.commit_seq, t.created_by, t.created_at_us, t.message FROM tags t
             JOIN commits c ON c.workspace_id = t.workspace_id AND c.seq = t.commit_seq
             WHERE t.workspace_id = ?1 ORDER BY t.name COLLATE NOCASE",
        )
        .map_err(db_err)?;
    let rows = st
        .query_map([ws], |r| {
            Ok(Tag {
                name: r.get(0)?,
                commit_id: r.get(1)?,
                commit_seq: r.get::<_, i64>(2)? as u64,
                created_by: r.get(3)?,
                created_at_us: r.get(4)?,
                message: r.get(5)?,
            })
        })
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

/// The query of [`marks_as_of`] (exposed for the plan test only).
#[doc(hidden)]
pub const MARKS_AS_OF_SQL: &str = "SELECT kind, trigger_memory_id, path_json FROM validity_marks
     WHERE workspace_id = ?1 AND memory_id = ?2 AND created_commit_seq <= ?3
       AND (cleared_commit_seq IS NULL OR cleared_commit_seq > ?3)
     ORDER BY created_commit_seq, id";

/// The marks that were active on a memory as of a commit sequence (created at or before it, not
/// cleared at or before it): their kind, the memory that triggered them and the path of the
/// propagation. NOT the reason. The caller decides which of them the reader may count, because a
/// mark whose trigger or path is hidden must not influence what a visible memory shows.
pub fn marks_as_of(
    c: &Connection,
    ws: &str,
    id: &str,
    seq: u64,
) -> Result<Vec<memory_core::graph::AsOfMark>, StoreError> {
    let mut st = c.prepare_cached(MARKS_AS_OF_SQL).map_err(db_err)?;
    let rows = st
        .query_map(params![ws, id, seq as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(db_err)?;
    let mut out = Vec::new();
    for row in rows {
        let (kind, trigger, path) = row.map_err(db_err)?;
        out.push(memory_core::graph::AsOfMark {
            kind: Validity::parse(&kind)
                .ok_or_else(|| StoreError::Internal("unknown validity mark kind".into()))?,
            trigger,
            path: serde_json::from_str(&path)
                .map_err(|e| StoreError::Internal(format!("unreadable mark path: {e}")))?,
        });
    }
    Ok(out)
}

/// Revision of a memory as of a commit sequence; `None` if it had no revision yet.
pub fn memory_rev_as_of(
    c: &Connection,
    ws: &str,
    id: &str,
    seq: u64,
) -> Result<Option<u64>, StoreError> {
    let v: Option<i64> = c
        .query_row(
            "SELECT MAX(rev) FROM memory_revisions WHERE workspace_id = ?1 AND memory_id = ?2 AND commit_seq <= ?3",
            params![ws, id, seq as i64],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    Ok(v.map(|v| v as u64))
}

/// Whether the revision of a memory current at a commit sequence was archived (an archive and a
/// revert are ordinary revisions, so history answers this exactly). `false` if it did not exist.
pub fn memory_archived_as_of(
    c: &Connection,
    ws: &str,
    id: &str,
    seq: u64,
) -> Result<bool, StoreError> {
    let status: Option<String> = c
        .query_row(
            "SELECT status FROM memory_revisions WHERE workspace_id = ?1 AND memory_id = ?2 AND commit_seq <= ?3
             ORDER BY rev DESC LIMIT 1",
            params![ws, id, seq as i64],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    Ok(status.as_deref() == Some("archived"))
}

/// The query of [`relations_as_of`] (exposed for the plan test only).
#[doc(hidden)]
pub fn relations_as_of_sql(scan: &memory_core::graph::EdgeScan) -> String {
    use memory_core::graph::GraphDirection::{Both, In, Out};
    let kinds = if scan.kinds.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = scan
            .kinds
            .iter()
            .map(|k| format!("'{}'", k.as_str()))
            .collect();
        format!(" AND kind IN ({})", list.join(","))
    };
    // one index-ordered scan per direction; `both` merges two of them (a relation cannot join a
    // memory to itself, so no row appears twice)
    let half = |touching: &str| {
        format!(
            "SELECT id, kind, src_memory_id, dst_memory_id, bound_rev FROM relations
             WHERE workspace_id = ?1 AND {touching} = ?2{kinds}
               AND created_commit_seq <= ?3 AND (removed_commit_seq IS NULL OR removed_commit_seq > ?3)
               AND (kind > ?5 OR (kind = ?5 AND id > ?6))"
        )
    };
    match scan.direction {
        Out => format!("{} ORDER BY kind, id LIMIT ?4", half("src_memory_id")),
        In => format!("{} ORDER BY kind, id LIMIT ?4", half("dst_memory_id")),
        Both => format!(
            "{} UNION ALL {} ORDER BY 2, 1 LIMIT ?4",
            half("src_memory_id"),
            half("dst_memory_id")
        ),
    }
}

/// Relations touching a memory that existed at a commit sequence: created at or before it and not
/// removed at or before it. Stable `(kind, id)` order.
pub fn relations_as_of(
    c: &Connection,
    ws: &str,
    id: &str,
    seq: u64,
    scan: &memory_core::graph::EdgeScan,
    after: memory_core::graph::After,
    limit: usize,
) -> Result<Vec<memory_core::graph::AsOfEdge>, StoreError> {
    // direction, kinds and the keyset position are conditions of the query: they are applied
    // BEFORE the row limit, so a page can never be filled with rows the caller does not want
    let (ak, ai) = after.unwrap_or(("", ""));
    let sql = relations_as_of_sql(scan);
    let mut st = c.prepare_cached(&sql).map_err(db_err)?;
    let rows = st
        .query_map(params![ws, id, seq as i64, limit as i64, ak, ai], |r| {
            let kind: String = r.get(1)?;
            Ok(memory_core::graph::AsOfEdge {
                relation_id: r.get(0)?,
                kind: RelationKind::parse(&kind).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        1,
                        rusqlite::types::Type::Text,
                        "unknown relation kind".into(),
                    )
                })?,
                src: r.get(2)?,
                dst: r.get(3)?,
                bound_rev: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
            })
        })
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}
