//! M5-H first slice: bounded, as-of traversal of the typed relation graph (ADR-0021 relations,
//! DEPENDENCY-ENGINE). Pure: the graph and the visibility rule are given, so every contract here is
//! testable without a database.
//!
//! Contracts:
//! - **As-of**: a relation exists at commit `N` iff `created_commit_seq <= N` and it was not
//!   removed at or before `N`; a memory exists at `N` iff it has a revision at or before `N`.
//!   The result describes the graph as it was, never as it is.
//! - **Structure only**: nodes are identifiers, depth and the revision number as of `N`; edges are
//!   relation identifiers, kinds and endpoints. No title, content, evidence or note is returned, so
//!   a historical query cannot bring back content that was redacted or revised away.
//! - **Current authorization applies**: a node the caller cannot see now is neither returned nor
//!   expanded, and its edges are dropped *before* any budget is counted, so a hidden record cannot
//!   change what a visible one reaches, its order, or whether the result is truncated.
//! - **Bounded**: depth, node and edge budgets are hard-capped; cycles are cut by a visited set; a
//!   cut is reported (`truncated`), never silent. Order is deterministic.

use crate::store::StoreError;
use crate::validity::{RelationKind, Validity};
use serde::Serialize;
use std::collections::{BTreeSet, VecDeque};

pub const HARD_MAX_DEPTH: u32 = 8;
pub const HARD_MAX_NODES: usize = 200;
pub const HARD_MAX_EDGES: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphDirection {
    /// Follow `src -> dst` (what the seed needs).
    Out,
    /// Follow `dst -> src` (what rests on the seed).
    In,
    Both,
}

#[derive(Clone, Debug)]
pub struct GraphQuery {
    pub direction: GraphDirection,
    /// Empty = every kind.
    pub kinds: Vec<RelationKind>,
    pub max_depth: u32,
    pub max_nodes: usize,
    pub max_edges: usize,
}

impl Default for GraphQuery {
    fn default() -> Self {
        Self {
            direction: GraphDirection::Both,
            kinds: Vec::new(),
            max_depth: 2,
            max_nodes: 50,
            max_edges: 200,
        }
    }
}

impl GraphQuery {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_depth == 0 || self.max_depth > HARD_MAX_DEPTH {
            return Err(format!("max_depth must be 1 to {HARD_MAX_DEPTH}"));
        }
        if self.max_nodes == 0 || self.max_nodes > HARD_MAX_NODES {
            return Err(format!("max_nodes must be 1 to {HARD_MAX_NODES}"));
        }
        if self.max_edges == 0 || self.max_edges > HARD_MAX_EDGES {
            return Err(format!("max_edges must be 1 to {HARD_MAX_EDGES}"));
        }
        let distinct: std::collections::BTreeSet<&str> =
            self.kinds.iter().map(|k| k.as_str()).collect();
        if distinct.len() != self.kinds.len() {
            return Err("kinds must not repeat".into());
        }
        Ok(())
    }
}

/// A validity mark that was active at the queried commit. Never the reason text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsOfMark {
    pub kind: Validity,
    /// The memory whose change or relation caused the mark.
    pub trigger: Option<String>,
    /// The propagation path (memory ids).
    pub path: Vec<String>,
}

/// The validity a reader may be shown: only marks whose trigger AND path the reader may see are
/// counted, so a record the reader cannot see cannot change what a visible one shows (a hidden
/// record that contradicts, supersedes or is depended on leaves no trace). The strongest counted
/// mark wins: superseded > disputed > needs_review > current.
pub fn visible_validity(marks: &[AsOfMark], sees: &dyn Fn(&str) -> bool) -> Validity {
    let counted = |k: Validity| {
        marks.iter().any(|m| {
            m.kind == k && m.trigger.as_deref().is_none_or(sees) && m.path.iter().all(|p| sees(p))
        })
    };
    if counted(Validity::Superseded) {
        Validity::Superseded
    } else if counted(Validity::Disputed) {
        Validity::Disputed
    } else if counted(Validity::NeedsReview) {
        Validity::NeedsReview
    } else {
        Validity::Current
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AsOfEdge {
    pub relation_id: String,
    pub kind: RelationKind,
    pub src: String,
    pub dst: String,
    pub bound_rev: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub depth: u32,
    /// Revision of the memory as of the query commit.
    pub rev: u64,
    /// Effective validity as of the query commit (the kind of the strongest mark then; never the
    /// reason or the trigger). A node the caller cannot see is never in the view.
    pub validity: Validity,
    /// Whether the memory was archived as of the query commit (an archive and a revert are
    /// revisions, so this is the status of that revision).
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GraphView {
    /// The commit the answer describes, as the caller may be told it: the exact sequence number
    /// for an unrestricted caller and for a commit a restricted caller named itself (and may
    /// see); `None` for a restricted caller asking for `head`, whose sequence number would count
    /// commits it may not see. The snapshot boundary itself is always the exact commit.
    pub as_of_seq: Option<u64>,
    pub seed: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<AsOfEdge>,
    /// Why the result is not the whole reachable graph, if it is not: the FIRST cut met in
    /// traversal order (`max_depth`, `max_nodes` or `max_edges`). Only eligible records ever
    /// cause a cut.
    pub truncated: Option<&'static str>,
}

impl AsOfEdge {
    fn order_key(&self) -> (&'static str, &str) {
        (self.kind.as_str(), &self.relation_id)
    }
}

impl Ord for AsOfEdge {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order_key().cmp(&other.order_key())
    }
}

impl PartialOrd for AsOfEdge {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Which relations of a node a scan is interested in. Applied by the store, BEFORE any row limit.
#[derive(Clone, Copy, Debug)]
pub struct EdgeScan<'a> {
    pub direction: GraphDirection,
    /// Empty = every kind.
    pub kinds: &'a [RelationKind],
}

/// Keyset position of a scan: `(kind, relation id)` of the last row already seen.
pub type After<'a> = Option<(&'a str, &'a str)>;

/// Rows a scan reads per page, and the most ELIGIBLE (visible, existing) matching rows one node may
/// have. A node beyond the cap is refused, never silently cut: a cut would let the order of the
/// rows decide what is reached. Hidden rows are not counted, so they can never make a call fail
/// (they still cost time: see the report).
pub const SCAN_PAGE: usize = 128;
pub const HARD_MAX_NODE_RELATIONS: usize = 20_000;

/// The graph as it was at one commit. Implemented by the store; faked in tests.
pub trait AsOfGraph {
    /// Revision of `id` as of the commit, or `None` if it did not exist then.
    fn rev_as_of(&self, id: &str) -> Result<Option<u64>, StoreError>;
    /// Whether `id` was archived as of the commit. Only called for nodes the caller may see.
    fn archived_as_of(&self, id: &str) -> Result<bool, StoreError>;
    /// The marks active on `id` as of the commit. Only called for nodes the caller may see.
    fn marks_as_of(&self, id: &str) -> Result<Vec<AsOfMark>, StoreError>;
    /// The next page (at most `limit`) of the relations touching `id` that existed at the commit
    /// and match `scan`, strictly after `after`, in `(kind, relation id)` order.
    fn edges_as_of(
        &self,
        id: &str,
        scan: &EdgeScan,
        after: After,
        limit: usize,
    ) -> Result<Vec<AsOfEdge>, StoreError>;
}

/// Breadth-first, deterministic, bounded. `seed` must already be visible and existing; the caller
/// checks that (a refusal that does not reveal which of the two failed).
pub fn traverse(
    g: &dyn AsOfGraph,
    as_of_seq: u64,
    seed: &str,
    seed_rev: u64,
    q: &GraphQuery,
    sees: &dyn Fn(&str) -> bool,
) -> Result<GraphView, StoreError> {
    let mut nodes = vec![GraphNode {
        id: seed.to_string(),
        depth: 0,
        rev: seed_rev,
        validity: visible_validity(&g.marks_as_of(seed)?, sees),
        archived: g.archived_as_of(seed)?,
    }];
    let mut known: BTreeSet<String> = BTreeSet::from([seed.to_string()]);
    let mut edges: Vec<AsOfEdge> = Vec::new();
    let mut seen_edges: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<(String, u32)> = VecDeque::from([(seed.to_string(), 0)]);
    let mut truncated = None;
    'nodes: while let Some((id, depth)) = queue.pop_front() {
        // nothing can be added once the edge budget is full and a cut is already reported
        if edges.len() >= q.max_edges && truncated.is_some() {
            break;
        }
        let scan = EdgeScan {
            direction: q.direction,
            kinds: &q.kinds,
        };
        let mut after: Option<(String, String)> = None;
        let mut read = 0usize;
        loop {
            let page = g.edges_as_of(
                &id,
                &scan,
                after.as_ref().map(|(k, i)| (k.as_str(), i.as_str())),
                SCAN_PAGE,
            )?;
            let last = page.len() < SCAN_PAGE;
            for e in page {
                after = Some((e.kind.as_str().to_string(), e.relation_id.clone()));
                let other = if e.src == id { &e.dst } else { &e.src };
                // eligibility first: nothing below may depend on a record the caller cannot see
                if !sees(other) {
                    continue;
                }
                // the cap counts ELIGIBLE rows only: hidden relations can never make a call fail
                read += 1;
                if read > HARD_MAX_NODE_RELATIONS {
                    return Err(StoreError::Invalid(
                        "a record has too many visible relations to traverse".into(),
                    ));
                }
                if seen_edges.contains(&e.relation_id) {
                    continue;
                }
                let Some(rev) = (if known.contains(other) {
                    Some(0) // already admitted, so it exists; the revision is not needed again
                } else {
                    g.rev_as_of(other)?
                }) else {
                    continue; // the neighbour did not exist yet at that commit
                };
                // the edge budget is checked BEFORE a node is admitted: no orphan nodes
                if edges.len() >= q.max_edges {
                    truncated.get_or_insert("max_edges");
                    continue 'nodes;
                }
                if !known.contains(other) {
                    if depth + 1 > q.max_depth {
                        truncated.get_or_insert("max_depth");
                        continue;
                    }
                    if nodes.len() >= q.max_nodes {
                        truncated.get_or_insert("max_nodes");
                        continue;
                    }
                    known.insert(other.clone());
                    nodes.push(GraphNode {
                        id: other.clone(),
                        depth: depth + 1,
                        rev,
                        validity: visible_validity(&g.marks_as_of(other)?, sees),
                        archived: g.archived_as_of(other)?,
                    });
                    queue.push_back((other.clone(), depth + 1));
                }
                seen_edges.insert(e.relation_id.clone());
                edges.push(e);
            }
            if last {
                break;
            }
        }
    }
    edges.sort();
    Ok(GraphView {
        as_of_seq: Some(as_of_seq),
        seed: seed.to_string(),
        nodes,
        edges,
        truncated,
    })
}
