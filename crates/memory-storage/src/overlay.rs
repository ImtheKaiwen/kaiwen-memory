//! The effective state of a branch at one of its commits (ADR-0054, option B): the branch's own
//! revisions and relations up to that commit over main AS OF the branch's immutable base. Point
//! reads for writes and merges, and one bounded snapshot for lists and search. Main's queries never
//! come here.

use crate::migrate::db_err;
use crate::versioning;
use memory_core::StoreError;
use memory_core::branch::{Branch, BranchRecord};
use memory_core::deps::{DepEdge, DependencyGraph, NodeState};
use memory_core::event::Privacy;
use memory_core::graph::AsOfMark;
use memory_core::history::{
    HistRecord, HistRelation, HistoricalRead, HistoryCaps, SnapshotId, canonical_validity,
};
use memory_core::model::*;
use memory_core::validity::{EvidenceSummary, Relation, RelationKind, Validity};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn corrupt(what: &str) -> StoreError {
    StoreError::Internal(format!("corrupt {what}"))
}

fn bad(what: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidParameterName(format!("corrupt {what}"))
}

/// `project_id .. valid_to` in one order for both revision tables (aliased `r`).
pub(crate) const BODY: &str = "r.project_id, r.kind, r.title, r.content, r.status, r.importance, r.pinned, r.verification, r.source_kind, r.evidence_json, r.valid_from, r.valid_to";

pub(crate) fn body_from(r: &Row, at: usize) -> rusqlite::Result<RevisionBody> {
    let s = |i: usize| r.get::<_, String>(at + i);
    Ok(RevisionBody {
        project_id: r.get(at)?,
        kind: MemoryKind::parse(&s(1)?).ok_or_else(|| bad("kind"))?,
        title: s(2)?,
        content: s(3)?,
        status: Status::parse(&s(4)?).ok_or_else(|| bad("status"))?,
        importance: r.get::<_, i64>(at + 5)?.clamp(0, 100) as u8,
        pinned: r.get::<_, i64>(at + 6)? != 0,
        verification: Verification::parse(&s(7)?).ok_or_else(|| bad("verification"))?,
        source_kind: SourceKind::parse(&s(8)?).ok_or_else(|| bad("source"))?,
        evidence: serde_json::from_str(&s(9)?).map_err(|_| bad("evidence"))?,
        valid_from: r.get(at + 10)?,
        valid_to: r.get(at + 11)?,
    })
}

/// A memory named by an applied redaction.
pub(crate) fn redacted(c: &Connection, ws: &str, id: &str) -> Result<bool, StoreError> {
    c.prepare_cached(
        "SELECT 1 FROM redaction_targets WHERE workspace_id = ?1 AND kind = 'memory' AND ref = ?2",
    )
    .and_then(|mut s| s.exists(params![ws, id]))
    .map_err(db_err)
}

fn on_main(c: &Connection, ws: &str, id: &str) -> Result<bool, StoreError> {
    c.prepare_cached("SELECT 1 FROM memories WHERE workspace_id = ?1 AND id = ?2")
        .and_then(|mut s| s.exists(params![ws, id]))
        .map_err(db_err)
}

/// One branch at one of its commits (`seq` 0: exactly the base).
pub(crate) struct Overlay<'a> {
    pub c: &'a Connection,
    pub ws: &'a str,
    pub branch: &'a str,
    pub base: u64,
    pub seq: u64,
}

impl<'a> Overlay<'a> {
    pub(crate) fn new(c: &'a Connection, b: &'a Branch, seq: u64) -> Self {
        Self {
            c,
            ws: &b.workspace_id,
            branch: &b.id,
            base: b.base_seq,
            seq,
        }
    }

    /// The branch's own latest revision of a record at this commit.
    fn own_rev(&self, id: &str) -> Result<Option<u64>, StoreError> {
        self.c
            .prepare_cached(
                "SELECT MAX(rev) FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 AND memory_id = ?3 AND commit_seq <= ?4",
            )
            .and_then(|mut s| {
                s.query_row(params![self.ws, self.branch, id, self.seq as i64], |r| {
                    r.get::<_, Option<i64>>(0)
                })
            })
            .map(|v| v.map(|v| v as u64))
            .map_err(db_err)
    }

    /// The main revision of a record at the base.
    pub(crate) fn base_rev(&self, id: &str) -> Result<Option<u64>, StoreError> {
        versioning::memory_rev_as_of(self.c, self.ws, id, self.base)
    }

    /// The body of revision `rev` as THIS branch numbers it: its own revision, else the base's.
    pub(crate) fn body_at(&self, id: &str, rev: u64) -> Result<Option<RevisionBody>, StoreError> {
        let own = self
            .c
            .query_row(
                &format!("SELECT {BODY} FROM branch_revisions r WHERE workspace_id = ?1 AND branch_id = ?2 AND memory_id = ?3 AND rev = ?4 AND commit_seq <= ?5"),
                params![self.ws, self.branch, id, rev as i64, self.seq as i64],
                |r| body_from(r, 0),
            )
            .optional()
            .map_err(db_err)?;
        if own.is_some() || self.base_rev(id)?.is_none_or(|b| rev > b) {
            return Ok(own);
        }
        main_body(self.c, self.ws, id, rev)
    }

    /// The label the branch shows a record under: never wider than main's current one, nor than
    /// the one its branch text was written under.
    pub(crate) fn label(&self, id: &str) -> Result<Privacy, StoreError> {
        let mut st = self
            .c
            .prepare_cached(
                "SELECT DISTINCT label FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 AND memory_id = ?3 AND commit_seq <= ?4",
            )
            .map_err(db_err)?;
        let own: Vec<String> = st
            .query_map(params![self.ws, self.branch, id, self.seq as i64], |r| {
                r.get(0)
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        let mut label = None;
        if on_main(self.c, self.ws, id)? || own.is_empty() {
            label = Some(main_label(self.c, self.ws, id)?);
        }
        for l in own {
            // an unreadable label is the most restrictive one
            let l = Privacy::parse(&l).unwrap_or(Privacy::LocalOnly);
            label = Some(label.map_or(l, |m: Privacy| if l.rank() < m.rank() { l } else { m }));
        }
        Ok(label.unwrap_or(Privacy::LocalOnly))
    }

    fn removed(&self, relation: &str) -> Result<bool, StoreError> {
        self.c
            .prepare_cached(
                "SELECT 1 FROM branch_relation_removals WHERE workspace_id = ?1 AND branch_id = ?2 AND relation_id = ?3 AND removed_seq <= ?4",
            )
            .and_then(|mut s| {
                s.exists(params![self.ws, self.branch, relation, self.seq as i64])
            })
            .map_err(db_err)
    }

    /// Effective relations that touch `id`, in a fixed order.
    pub(crate) fn relations_of(&self, id: &str) -> Result<Vec<HistRelation>, StoreError> {
        let mut out: BTreeMap<String, HistRelation> = BTreeMap::new();
        for end in ["src_memory_id", "dst_memory_id"] {
            let mut st = self
                .c
                .prepare_cached(&format!(
                    "SELECT id, kind, src_memory_id, dst_memory_id, bound_rev FROM relations
                     WHERE workspace_id = ?1 AND {end} = ?2 AND created_commit_seq <= ?3
                       AND (removed_commit_seq IS NULL OR removed_commit_seq > ?3)"
                ))
                .map_err(db_err)?;
            for r in st
                .query_map(params![self.ws, id, self.base as i64], rel_from)
                .map_err(db_err)?
            {
                let r = r.map_err(db_err)?;
                out.insert(r.id.clone(), r);
            }
            let mut st = self
                .c
                .prepare_cached(&format!(
                    "SELECT id, kind, src_memory_id, dst_memory_id, bound_rev FROM branch_relations
                     WHERE workspace_id = ?1 AND branch_id = ?4 AND {end} = ?2 AND created_seq <= ?3"
                ))
                .map_err(db_err)?;
            for r in st
                .query_map(params![self.ws, id, self.seq as i64, self.branch], rel_from)
                .map_err(db_err)?
            {
                let r = r.map_err(db_err)?;
                out.insert(r.id.clone(), r);
            }
        }
        let mut v = Vec::new();
        for (_, r) in out {
            if !self.removed(&r.id)? {
                v.push(r);
            }
        }
        Ok(v)
    }

    /// One effective relation by id, with who made it.
    pub(crate) fn relation(&self, id: &str) -> Result<Option<Relation>, StoreError> {
        if self.removed(id)? {
            return Ok(None);
        }
        if let Some(r) = branch_relation(self.c, self.ws, self.branch, id, self.seq)? {
            return Ok(Some(r));
        }
        let at_base: bool = self
            .c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM relations WHERE workspace_id = ?1 AND id = ?2 AND created_commit_seq <= ?3
                   AND (removed_commit_seq IS NULL OR removed_commit_seq > ?3))",
                params![self.ws, id, self.base as i64],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if !at_base {
            return Ok(None);
        }
        Ok(versioning::get_relation(self.c, self.ws, id)?.map(|mut r| {
            // what main did to it after the base is not part of this snapshot
            (r.removed_commit_id, r.removed_by, r.removed_at_us) = (None, None, None);
            r
        }))
    }

    /// Validity of the EFFECTIVE branch state: superseded and disputed follow from the effective
    /// relations (a relation removed on the branch no longer marks anything there); review marks
    /// are those open at the base plus those the branch's own changes caused.
    pub(crate) fn marks(&self, id: &str) -> Result<Vec<AsOfMark>, StoreError> {
        let mut out: Vec<AsOfMark> = versioning::marks_as_of(self.c, self.ws, id, self.base)?
            .into_iter()
            .filter(|m| m.kind == Validity::NeedsReview)
            .collect();
        let mut st = self
            .c
            .prepare_cached(
                "SELECT trigger_memory_id, path_json FROM branch_marks WHERE workspace_id = ?1 AND branch_id = ?2 AND memory_id = ?3 AND created_seq <= ?4 ORDER BY created_seq",
            )
            .map_err(db_err)?;
        for r in st
            .query_map(params![self.ws, self.branch, id, self.seq as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(db_err)?
        {
            let (trigger, path) = r.map_err(db_err)?;
            out.push(AsOfMark {
                kind: Validity::NeedsReview,
                trigger: Some(trigger),
                path: serde_json::from_str(&path).map_err(|_| corrupt("mark path"))?,
            });
        }
        for r in self.relations_of(id)? {
            out.extend(relation_mark(&r, id));
        }
        Ok(out)
    }

    pub(crate) fn record(&self, id: &str) -> Result<Option<BranchRecord>, StoreError> {
        let own = self.own_rev(id)?;
        let found = match own {
            Some(rev) => self
                .c
                .query_row(
                    &format!(
                        "SELECT {BODY}, r.author_principal, p.kind, r.recorded_at_us, r.content_sha256, b.commit_id, r.rev,
                                (SELECT MIN(x.recorded_at_us) FROM branch_revisions x WHERE x.workspace_id = r.workspace_id AND x.branch_id = r.branch_id AND x.memory_id = r.memory_id)
                         FROM branch_revisions r
                         JOIN branch_commits b ON b.workspace_id = r.workspace_id AND b.branch_id = r.branch_id AND b.seq = r.commit_seq
                         JOIN principals p ON p.id = r.author_principal
                         WHERE r.workspace_id = ?1 AND r.branch_id = ?2 AND r.memory_id = ?3 AND r.rev = ?4"
                    ),
                    params![self.ws, self.branch, id, rev as i64],
                    |r| record_from(r, self.ws, id),
                )
                .optional()
                .map_err(db_err)?,
            None => match self.base_rev(id)? {
                Some(rev) => main_record(self.c, self.ws, id, rev)?,
                None => None,
            },
        };
        let Some(mut record) = found else {
            return Ok(None);
        };
        let marks = self.marks(id)?;
        record.validity = canonical_validity(&marks);
        if own.is_some()
            && let Some(first) = main_created_at(self.c, self.ws, id, self.base)?
        {
            record.created_at_us = first;
        }
        Ok(Some(BranchRecord {
            label: self.label(id)?,
            on_branch: own.is_some(),
            redacted: redacted(self.c, self.ws, id)?,
            marks,
            record,
        }))
    }

    /// The whole effective state, bounded like any historical read.
    pub(crate) fn snapshot(&self, caps: &HistoryCaps) -> Result<HistoricalRead, StoreError> {
        let mut snap = match crate::history::snapshot(self.c, self.ws, self.base, caps)? {
            HistoricalRead::Snapshot(s) => s,
            large => return Ok(large),
        };
        let too_large = |what, limit| Ok(HistoricalRead::TooLarge { what, limit });
        let rows: i64 = self
            .c
            .query_row(
                "SELECT (SELECT COUNT(*) FROM (SELECT 1 FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 LIMIT ?3))
                      + (SELECT COUNT(*) FROM (SELECT 1 FROM branch_relations WHERE workspace_id = ?1 AND branch_id = ?2 LIMIT ?3))
                      + (SELECT COUNT(*) FROM (SELECT 1 FROM branch_marks WHERE workspace_id = ?1 AND branch_id = ?2 LIMIT ?3))",
                params![self.ws, self.branch, caps.scanned_rows as i64 + 1],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if rows as usize > caps.scanned_rows {
            return too_large("stored branch rows", caps.scanned_rows);
        }
        // relations first: they decide the derived marks
        let removed: BTreeSet<String> = self.ids(
            "SELECT relation_id FROM branch_relation_removals WHERE workspace_id = ?1 AND branch_id = ?2 AND removed_seq <= ?3",
        )?;
        let mut st = self
            .c
            .prepare_cached(
                "SELECT id, kind, src_memory_id, dst_memory_id, bound_rev FROM branch_relations WHERE workspace_id = ?1 AND branch_id = ?2 AND created_seq <= ?3 ORDER BY kind, id",
            )
            .map_err(db_err)?;
        for r in st
            .query_map(params![self.ws, self.branch, self.seq as i64], rel_from)
            .map_err(db_err)?
        {
            snap.relations.push(r.map_err(db_err)?);
        }
        snap.relations.retain(|r| !removed.contains(&r.id));
        snap.relations
            .sort_by(|a, b| (a.kind.as_str(), &a.id).cmp(&(b.kind.as_str(), &b.id)));
        if snap.relations.len() > caps.relations {
            return too_large("relations", caps.relations);
        }
        // records
        let mut bytes: usize = snap
            .records
            .values()
            .map(|r| r.title.len() + r.content.len())
            .sum();
        let mut st = self
            .c
            .prepare_cached(&format!(
                "SELECT {BODY}, r.memory_id, r.rev, r.commit_seq, r.content_sha256 FROM branch_revisions r
                 JOIN (SELECT memory_id, MAX(rev) AS rev FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 AND commit_seq <= ?3 GROUP BY memory_id) m
                   ON m.memory_id = r.memory_id AND m.rev = r.rev
                 WHERE r.workspace_id = ?1 AND r.branch_id = ?2 ORDER BY r.memory_id"
            ))
            .map_err(db_err)?;
        let mut rows = st
            .query(params![self.ws, self.branch, self.seq as i64])
            .map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let b = body_from(r, 0).map_err(db_err)?;
            let id: String = r.get(12).map_err(db_err)?;
            bytes += b.title.len() + b.content.len();
            if bytes > caps.text_bytes {
                return too_large("bytes of text", caps.text_bytes);
            }
            let marks = snap
                .records
                .remove(&id)
                .map(|r| r.marks)
                .unwrap_or_default();
            let rec = HistRecord {
                rev: r.get::<_, i64>(13).map_err(db_err)? as u64,
                // newer than every base revision in every ordering that uses it
                commit_seq: self.base + r.get::<_, i64>(14).map_err(db_err)? as u64,
                project_id: b.project_id,
                kind: b.kind,
                title: b.title,
                content: b.content,
                status: b.status,
                importance: b.importance,
                pinned: b.pinned,
                verification: b.verification,
                source_kind: b.source_kind,
                content_sha256: r.get(15).map_err(db_err)?,
                redacted: redacted(self.c, self.ws, &id)?,
                marks,
                memory_id: id.clone(),
            };
            snap.policy.labels.insert(id.clone(), self.label(&id)?);
            snap.records.insert(id, rec);
        }
        if snap.records.len() > caps.records {
            return too_large("records", caps.records);
        }
        // validity of the effective state, never the base's copied
        for r in snap.records.values_mut() {
            r.marks.retain(|m| m.kind == Validity::NeedsReview);
        }
        let mut st = self
            .c
            .prepare_cached(
                "SELECT memory_id, trigger_memory_id, path_json FROM branch_marks WHERE workspace_id = ?1 AND branch_id = ?2 AND created_seq <= ?3 ORDER BY memory_id, created_seq",
            )
            .map_err(db_err)?;
        let mut rows = st
            .query(params![self.ws, self.branch, self.seq as i64])
            .map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let id: String = r.get(0).map_err(db_err)?;
            let path: String = r.get(2).map_err(db_err)?;
            if let Some(rec) = snap.records.get_mut(&id) {
                rec.marks.push(AsOfMark {
                    kind: Validity::NeedsReview,
                    trigger: Some(r.get(1).map_err(db_err)?),
                    path: serde_json::from_str(&path).map_err(|_| corrupt("mark path"))?,
                });
            }
        }
        for rel in &snap.relations {
            for end in [&rel.src, &rel.dst] {
                if let (Some(m), Some(rec)) = (relation_mark(rel, end), snap.records.get_mut(end)) {
                    rec.marks.push(m);
                }
            }
        }
        snap.id = SnapshotId {
            branch: self.branch.to_string(),
            seq: self.seq,
        };
        Ok(HistoricalRead::Snapshot(snap))
    }

    fn ids(&self, sql: &str) -> Result<BTreeSet<String>, StoreError> {
        self.c
            .prepare_cached(sql)
            .and_then(|mut s| {
                s.query_map(params![self.ws, self.branch, self.seq as i64], |r| r.get(0))?
                    .collect()
            })
            .map_err(db_err)
    }
}

/// The mark an effective relation puts on one of its ends, as the write engine would.
fn relation_mark(r: &HistRelation, id: &str) -> Option<AsOfMark> {
    let (kind, other) = match r.kind {
        RelationKind::Supersedes if r.dst == id => (Validity::Superseded, &r.src),
        RelationKind::Contradicts if r.dst == id => (Validity::Disputed, &r.src),
        RelationKind::Contradicts if r.src == id => (Validity::Disputed, &r.dst),
        _ => return None,
    };
    Some(AsOfMark {
        kind,
        trigger: Some(other.clone()),
        path: vec![other.clone(), id.to_string()],
    })
}

impl DependencyGraph for Overlay<'_> {
    fn dependents(&self, support: &str) -> Result<Vec<DepEdge>, StoreError> {
        Ok(self
            .relations_of(support)?
            .into_iter()
            .filter(|r| r.kind.is_dependency() && r.dst == support)
            .map(|r| DepEdge {
                relation_id: r.id,
                dependent: r.src,
                kind: r.kind,
                bound_rev: r.bound_rev,
            })
            .collect())
    }
    fn supports_of(&self, dependent: &str) -> Result<Vec<DepEdge>, StoreError> {
        Ok(self
            .relations_of(dependent)?
            .into_iter()
            .filter(|r| r.kind.is_dependency() && r.src == dependent)
            .map(|r| DepEdge {
                relation_id: r.id,
                dependent: r.dst,
                kind: r.kind,
                bound_rev: r.bound_rev,
            })
            .collect())
    }
    fn node(&self, id: &str) -> Result<Option<NodeState>, StoreError> {
        Ok(self.record(id)?.map(|r| NodeState {
            rev: r.record.rev,
            status: r.record.body.status,
            validity: r.record.validity,
            has_review_mark: r.marks.iter().any(|m| m.kind == Validity::NeedsReview),
        }))
    }
}

pub(crate) fn rel_from(r: &Row) -> rusqlite::Result<HistRelation> {
    Ok(HistRelation {
        id: r.get(0)?,
        kind: RelationKind::parse(&r.get::<_, String>(1)?).ok_or_else(|| bad("relation kind"))?,
        src: r.get(2)?,
        dst: r.get(3)?,
        bound_rev: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
    })
}

pub(crate) fn branch_relation(
    c: &Connection,
    ws: &str,
    branch: &str,
    id: &str,
    seq: u64,
) -> Result<Option<Relation>, StoreError> {
    c.query_row(
        "SELECT l.id, l.kind, l.src_memory_id, l.dst_memory_id, l.bound_rev, l.created_by, b.created_at_us, b.commit_id
         FROM branch_relations l JOIN branch_commits b ON b.workspace_id = l.workspace_id AND b.branch_id = l.branch_id AND b.seq = l.created_seq
         WHERE l.workspace_id = ?1 AND l.branch_id = ?2 AND l.id = ?3 AND l.created_seq <= ?4",
        params![ws, branch, id, seq as i64],
        |r| {
            let h = rel_from(r)?;
            Ok(Relation {
                workspace_id: ws.to_string(),
                id: h.id,
                kind: h.kind,
                src: h.src,
                dst: h.dst,
                bound_rev: h.bound_rev,
                created_by: r.get(5)?,
                created_at_us: r.get(6)?,
                created_commit_id: r.get(7)?,
                removed_commit_id: None,
                removed_by: None,
                removed_at_us: None,
            })
        },
    )
    .optional()
    .map_err(db_err)
}

/// Main's label of a record NOW.
pub(crate) fn main_label(c: &Connection, ws: &str, id: &str) -> Result<Privacy, StoreError> {
    let rev = crate::inbox::policy_revision(c, ws)?;
    crate::inbox::label_at(c, ws, id, rev)
}

pub(crate) fn main_body(
    c: &Connection,
    ws: &str,
    id: &str,
    rev: u64,
) -> Result<Option<RevisionBody>, StoreError> {
    c.query_row(
        &format!("SELECT {BODY} FROM memory_revisions r WHERE workspace_id = ?1 AND memory_id = ?2 AND rev = ?3"),
        params![ws, id, rev as i64],
        |r| body_from(r, 0),
    )
    .optional()
    .map_err(db_err)
}

fn main_created_at(
    c: &Connection,
    ws: &str,
    id: &str,
    base: u64,
) -> Result<Option<i64>, StoreError> {
    c.query_row(
        "SELECT MIN(recorded_at_us) FROM memory_revisions WHERE workspace_id = ?1 AND memory_id = ?2 AND commit_seq <= ?3",
        params![ws, id, base as i64],
        |r| r.get(0),
    )
    .map_err(db_err)
}

/// One stored revision of main as a record (validity is the caller's business).
fn main_record(
    c: &Connection,
    ws: &str,
    id: &str,
    rev: u64,
) -> Result<Option<MemoryRecord>, StoreError> {
    c.query_row(
        &format!(
            "SELECT {BODY}, r.author_principal, p.kind, r.recorded_at_us, r.content_sha256, b.commit_id, r.rev,
                    (SELECT MIN(x.recorded_at_us) FROM memory_revisions x WHERE x.workspace_id = r.workspace_id AND x.memory_id = r.memory_id)
             FROM memory_revisions r
             JOIN commits b ON b.workspace_id = r.workspace_id AND b.seq = r.commit_seq
             JOIN principals p ON p.id = r.author_principal
             WHERE r.workspace_id = ?1 AND r.memory_id = ?2 AND r.rev = ?3"
        ),
        params![ws, id, rev as i64],
        |r| record_from(r, ws, id),
    )
    .optional()
    .map_err(db_err)
}

fn record_from(r: &Row, ws: &str, id: &str) -> rusqlite::Result<MemoryRecord> {
    let kind: String = r.get(13)?;
    Ok(MemoryRecord {
        workspace_id: ws.to_string(),
        id: id.to_string(),
        rev: r.get::<_, i64>(17)? as u64,
        body: body_from(r, 0)?,
        author: r.get(12)?,
        author_kind: SourceKind::parse(&kind).ok_or_else(|| bad("author kind"))?,
        created_at_us: r.get(18)?,
        updated_at_us: r.get(14)?,
        commit_id: r.get(16)?,
        content_sha256: r.get(15)?,
        validity: Validity::Current,
        marks: Vec::new(),
        evidence_summary: EvidenceSummary::default(),
    })
}

/// Every stored revision of a record the branch shows at its commit: main's up to the base, then
/// the branch's own.
pub(crate) fn revisions(o: &Overlay, id: &str) -> Result<(Vec<RevisionEntry>, usize), StoreError> {
    let mut out: Vec<RevisionEntry> = Vec::new();
    if let Some(base) = o.base_rev(id)? {
        out = crate::read::history(o.c, o.ws, id)?
            .into_iter()
            .filter(|e| e.rev <= base)
            .collect();
    }
    let of_base = out.len();
    let mut st = o
        .c
        .prepare_cached(&format!(
            "SELECT {BODY}, r.rev, r.op, b.seq, b.commit_id, b.principal_id, b.message, b.created_at_us, p.kind, r.content_sha256
             FROM branch_revisions r
             JOIN branch_commits b ON b.workspace_id = r.workspace_id AND b.branch_id = r.branch_id AND b.seq = r.commit_seq
             JOIN principals p ON p.id = r.author_principal
             WHERE r.workspace_id = ?1 AND r.branch_id = ?2 AND r.memory_id = ?3 AND r.commit_seq <= ?4 ORDER BY r.rev"
        ))
        .map_err(db_err)?;
    let rows = st
        .query_map(params![o.ws, o.branch, id, o.seq as i64], |r| {
            let rev = r.get::<_, i64>(12)? as u64;
            let op: String = r.get(13)?;
            let kind: String = r.get(19)?;
            Ok(RevisionEntry {
                rev,
                op: ChangeOp::parse(&op).ok_or_else(|| bad("operation"))?,
                before_rev: (rev > 1).then(|| rev - 1),
                commit: CommitInfo {
                    commit_id: r.get(15)?,
                    workspace_id: o.ws.to_string(),
                    seq: r.get::<_, i64>(14)? as u64,
                    parent_commit_id: None,
                    author: r.get(16)?,
                    message: r.get(17)?,
                    created_at_us: r.get(18)?,
                },
                body: body_from(r, 0)?,
                author_kind: SourceKind::parse(&kind).ok_or_else(|| bad("author kind"))?,
                content_sha256: r.get(20)?,
            })
        })
        .map_err(db_err)?;
    for r in rows {
        out.push(r.map_err(db_err)?);
    }
    Ok((out, of_base))
}
