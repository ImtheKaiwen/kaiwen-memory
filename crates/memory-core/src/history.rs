//! M5-H, WP-03: the data of ONE historical snapshot (the workspace as of a commit of `main`) and
//! the pure decisions made on it: canonical eligibility and bounded graph expansion. Storage
//! reads a snapshot in one read transaction; the application service applies the CURRENT
//! authorization and redaction and ranks exactly (BM25 over the eligible universe only).
//!
//! Correctness first: everything is exact over the snapshot, or the request is refused with
//! `HISTORY_LIMIT_EXCEEDED`. Nothing is silently truncated and called exact.

use crate::event::SharingPolicy;
use crate::graph::AsOfMark;
use crate::model::{MemoryKind, SourceKind, Status, Verification};
use crate::search::Normalization;
use crate::validity::{RelationKind, Validity};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A snapshot is identified by its branch and commit. `main` is the only branch historical
/// retrieval supports (ADR-0054 branches are not implemented).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SnapshotId {
    pub branch: &'static str,
    pub seq: u64,
}

impl SnapshotId {
    pub fn main(seq: u64) -> Self {
        Self {
            branch: "main",
            seq,
        }
    }
}

/// Work limits of one historical read. A snapshot larger than these is refused, never cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryLimits {
    pub max_records: usize,
    pub max_relations: usize,
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self {
            max_records: 5_000,
            max_relations: 20_000,
        }
    }
}

/// The server-fixed work bounds of one historical read: what may be SCANNED in SQLite and what
/// may be LOADED into memory. A caller cannot change them. They count every row, hidden ones
/// included: a refusal therefore tells a restricted caller that the workspace is larger than a
/// cap. That is a known disclosure limit of historical retrieval (it blocks its exposure through
/// a public adapter), accepted because an unbounded read is worse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryCaps {
    pub records: usize,
    pub relations: usize,
    /// Validity marks active at the commit.
    pub marks: usize,
    /// Rows of the revision, relation and mark tables of the workspace, each: the as-of queries
    /// walk them whatever the commit is.
    pub scanned_rows: usize,
    /// Bytes of titles, contents and mark paths held in memory.
    pub text_bytes: usize,
}

impl HistoryCaps {
    pub const HARD: Self = Self {
        records: 20_000,
        relations: 100_000,
        marks: 100_000,
        scanned_rows: 500_000,
        text_bytes: 256 << 20,
    };
}

/// The revision of one memory that existed at the snapshot commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistRecord {
    pub memory_id: String,
    pub rev: u64,
    pub commit_seq: u64,
    pub project_id: Option<String>,
    pub kind: MemoryKind,
    pub title: String,
    pub content: String,
    pub status: Status,
    pub importance: u8,
    pub pinned: bool,
    pub verification: Verification,
    pub source_kind: SourceKind,
    pub content_sha256: String,
    /// An applied redaction targets this memory NOW: it is never used, whatever its
    /// historical text says.
    pub redacted: bool,
    /// Validity marks active at the snapshot commit.
    pub marks: Vec<AsOfMark>,
}

/// A relation that existed at the snapshot commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistRelation {
    pub id: String,
    pub kind: RelationKind,
    pub src: String,
    pub dst: String,
    pub bound_rev: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct HistoricalSnapshot {
    pub id: SnapshotId,
    /// The workspace head when the snapshot was read (not disclosed to restricted callers).
    pub head_seq: u64,
    /// The CURRENT sharing policy, read in the same transaction, with the labels of every
    /// record of the snapshot.
    pub policy: SharingPolicy,
    pub normalization: Normalization,
    pub records: BTreeMap<String, HistRecord>,
    /// Ordered by `(kind, id)`.
    pub relations: Vec<HistRelation>,
}

#[derive(Clone, Debug)]
pub enum HistoricalRead {
    Snapshot(Box<HistoricalSnapshot>),
    /// More than a cap allows: refused, nothing is returned.
    TooLarge {
        what: &'static str,
        limit: usize,
    },
}

/// The canonical validity of a record at the snapshot: every mark counts, hidden or not. It
/// decides whether the record may be USED; it is never shown to a reader who cannot see every
/// mark's cause.
pub fn canonical_validity(marks: &[AsOfMark]) -> Validity {
    crate::graph::visible_validity(marks, &|_| true)
}

/// Why a record is not eligible. Never returned to a caller with any hidden detail: the service
/// maps every hidden-caused reason to plain absence or to the generic
/// `required_support_unavailable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ineligible {
    Hidden,
    Redacted,
    OutOfScope,
    Archived,
    NotCurrent,
    /// A record it depends on (transitively) cannot be delivered with it.
    SupportUnavailable,
}

/// The eligibility of every record of a snapshot for one reader.
///
/// `sees`: the CURRENT authorization (a hidden record is never eligible and never satisfies a
/// dependency). `in_scope`: workspace/project scope. `historical`: non-current records may be
/// used (shown as historical). A record is unusable if a record it depends on, directly or not,
/// is not deliverable: a hidden or redacted support makes it unusable exactly like a missing one,
/// whatever a filtered view of the graph shows.
pub fn eligibility(
    snap: &HistoricalSnapshot,
    sees: &dyn Fn(&str) -> bool,
    in_scope: &dyn Fn(&HistRecord) -> bool,
    support_in_scope: &dyn Fn(&HistRecord) -> bool,
    historical: bool,
) -> BTreeMap<String, Result<(), Ineligible>> {
    let deliverable = |r: &HistRecord, scope: &dyn Fn(&HistRecord) -> bool| {
        sees(&r.memory_id) && !r.redacted && scope(r) && r.status == Status::Active
    };
    let own = |r: &HistRecord| -> Result<(), Ineligible> {
        if !sees(&r.memory_id) {
            return Err(Ineligible::Hidden);
        }
        if r.redacted {
            return Err(Ineligible::Redacted);
        }
        if !in_scope(r) {
            return Err(Ineligible::OutOfScope);
        }
        if r.status != Status::Active {
            return Err(Ineligible::Archived);
        }
        if !historical && canonical_validity(&r.marks) != Validity::Current {
            return Err(Ineligible::NotCurrent);
        }
        Ok(())
    };
    // a support must itself be deliverable AND current (a dependency on a non-current record is
    // not satisfied, as in the lexical compiler); a support that did not exist at the commit is
    // not deliverable either
    // (judged by the scope a SUPPORT may come from: a project record may rest on a shared one)
    let support_ok = |id: &str| {
        snap.records.get(id).is_some_and(|r| {
            deliverable(r, support_in_scope) && canonical_validity(&r.marks) == Validity::Current
        })
    };
    let mut out: BTreeMap<String, Result<(), Ineligible>> = snap
        .records
        .values()
        .map(|r| (r.memory_id.clone(), own(r)))
        .collect();
    // dependants of an unavailable support, transitively
    let mut bad: VecDeque<String> = VecDeque::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for rel in snap.relations.iter().filter(|r| r.kind.is_dependency()) {
        if !support_ok(&rel.dst) && seen.insert(rel.src.clone()) {
            bad.push_back(rel.src.clone());
        }
    }
    while let Some(id) = bad.pop_front() {
        if let Some(e) = out.get_mut(&id)
            && e.is_ok()
        {
            *e = Err(Ineligible::SupportUnavailable);
        }
        for rel in snap
            .relations
            .iter()
            .filter(|r| r.kind.is_dependency() && r.dst == id)
        {
            if seen.insert(rel.src.clone()) {
                bad.push_back(rel.src.clone());
            }
        }
    }
    out
}

/// Limits of a graph expansion around retrieval hits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expansion {
    pub depth: usize,
    pub max_nodes: usize,
    pub max_edges: usize,
    /// Relation kinds followed; empty: all kinds.
    pub kinds: Vec<RelationKind>,
}

impl Default for Expansion {
    fn default() -> Self {
        Self {
            depth: 1,
            max_nodes: 20,
            max_edges: 200,
            kinds: Vec::new(),
        }
    }
}

pub const MAX_EXPANSION_DEPTH: usize = 4;
pub const MAX_EXPANSION_NODES: usize = 200;
pub const MAX_EXPANSION_EDGES: usize = 2_000;

/// Records reached by expansion, best first, with the depth they were reached at, and the first
/// limit that cut the expansion (if any).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Expanded {
    pub order: Vec<(String, usize)>,
    pub truncated: Option<&'static str>,
}

/// Deterministic breadth-first expansion from `seeds` (in their rank order) over the snapshot's
/// relations, in both directions, ordered by `(kind, relation id)`. Only `admit`ted records (the
/// reader's ELIGIBLE records) are counted, expanded or returned, and only edges between two
/// admitted records are walked or counted: a hidden or ineligible record changes no order, no
/// limit and no result. Cycles end at the visited set. Seeds are not returned.
pub fn expand(
    relations: &[HistRelation],
    seeds: &[String],
    admit: &dyn Fn(&str) -> bool,
    x: &Expansion,
) -> Expanded {
    let mut out = Expanded::default();
    let follows = |k: RelationKind| x.kinds.is_empty() || x.kinds.contains(&k);
    let mut visited: BTreeSet<String> = seeds.iter().filter(|s| admit(s)).cloned().collect();
    let mut frontier: Vec<String> = seeds.iter().filter(|s| admit(s)).cloned().collect();
    let mut edges = 0usize;
    for depth in 1..=x.depth {
        let mut next = Vec::new();
        for node in &frontier {
            // the snapshot's relations are already ordered by (kind, id)
            for rel in relations.iter().filter(|r| follows(r.kind)) {
                let other = if rel.src == *node {
                    &rel.dst
                } else if rel.dst == *node {
                    &rel.src
                } else {
                    continue;
                };
                if !admit(other) {
                    continue;
                }
                if edges >= x.max_edges {
                    out.truncated.get_or_insert("max_edges");
                    return out;
                }
                edges += 1;
                if visited.contains(other) {
                    continue;
                }
                if out.order.len() >= x.max_nodes {
                    out.truncated.get_or_insert("max_nodes");
                    return out;
                }
                visited.insert(other.clone());
                out.order.push((other.clone(), depth));
                next.push(other.clone());
            }
        }
        if next.is_empty() {
            return out;
        }
        frontier = next;
    }
    // more could be reached beyond the depth limit
    let beyond = frontier.iter().any(|n| {
        relations.iter().filter(|r| follows(r.kind)).any(|r| {
            let other = if r.src == *n {
                &r.dst
            } else if r.dst == *n {
                &r.src
            } else {
                return false;
            };
            admit(other) && !visited.contains(other)
        })
    });
    if beyond {
        out.truncated.get_or_insert("max_depth");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(id: &str, kind: RelationKind, src: &str, dst: &str) -> HistRelation {
        HistRelation {
            id: id.into(),
            kind,
            src: src.into(),
            dst: dst.into(),
            bound_rev: None,
        }
    }

    #[test]
    fn expansion_is_deterministic_bounded_cycle_safe_and_blind_to_hidden_records() {
        let k = RelationKind::RelatedTo;
        // a -> b -> c -> a (cycle), a -> h (hidden) -> d
        let rels = vec![
            rel("r1", k, "a", "b"),
            rel("r2", k, "b", "c"),
            rel("r3", k, "c", "a"),
            rel("r4", k, "a", "h"),
            rel("r5", k, "h", "d"),
        ];
        let admit = |id: &str| id != "h";
        let x = Expansion {
            depth: 4,
            ..Default::default()
        };
        let e = expand(&rels, &["a".into()], &admit, &x);
        assert_eq!(e.order, vec![("b".into(), 1), ("c".into(), 1)]);
        assert_eq!(
            e.truncated, None,
            "the cycle ends; d is reachable only through h"
        );
        // the hidden record changes nothing: same result without it
        let without: Vec<HistRelation> = rels
            .iter()
            .filter(|r| r.id <= "r3".into())
            .cloned()
            .collect();
        assert_eq!(expand(&without, &["a".into()], &admit, &x), e);
        // limits are reported, never silent
        let one = Expansion {
            depth: 4,
            max_nodes: 1,
            ..Default::default()
        };
        assert_eq!(
            expand(&rels, &["a".into()], &admit, &one).truncated,
            Some("max_nodes")
        );
        let shallow = Expansion {
            depth: 1,
            ..Default::default()
        };
        let chain = vec![rel("r1", k, "a", "b"), rel("r2", k, "b", "c")];
        assert_eq!(
            expand(&chain, &["a".into()], &|_| true, &shallow).truncated,
            Some("max_depth")
        );
    }
}
