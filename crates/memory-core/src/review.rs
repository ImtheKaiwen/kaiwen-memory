//! Which records that depend on a memory still await review (ADR-0038).
//!
//! Retrieval returns current records only, so a dependent flagged `needs_review` is absent from
//! ordinary results. This status says so explicitly, without delivering the dependent's text.
//!
//! The traversal sees ONLY what the caller may see: a withheld or out-of-project record is not
//! counted, not named, not walked through and does not use up a bound.

use crate::deps::DependencyGraph;
use crate::model::{MemoryRecord, Status};
use crate::store::StoreError;
use crate::validity::{RelationKind, Validity};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

pub const MAX_REVIEW_DEPTH: usize = 8;
pub const MAX_REVIEW_NODES: usize = 100;
pub const MAX_REVIEW_LISTED: usize = 10;

/// One consistent read of the workspace: everything read through it belongs to one transaction.
pub trait ReadView: DependencyGraph {
    fn head_seq(&self) -> Result<u64, StoreError>;
    fn record(&self, memory_id: &str) -> Result<Option<MemoryRecord>, StoreError>;
    /// [`crate::inbox::InboxReads::sharing_label`] on the view's own connection.
    fn sharing_label(
        &self,
        memory_id: &str,
        revision: u64,
    ) -> Result<crate::event::Privacy, StoreError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDependent {
    pub memory_id: String,
    /// The relation by which it was reached (to the memory itself at depth 1).
    pub relation: RelationKind,
    pub depth: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyReview {
    /// Dependents in `needs_review` that were found. A lower bound when `complete` is false.
    pub needs_review_count: usize,
    pub dependents: Vec<ReviewDependent>,
    /// True: every dependent the caller may see was examined and every one found is listed.
    pub complete: bool,
}

impl DependencyReview {
    pub fn unknown() -> Self {
        Self {
            needs_review_count: 0,
            dependents: Vec::new(),
            complete: false,
        }
    }

    pub fn is_clear(&self) -> bool {
        self.complete && self.needs_review_count == 0
    }
}

/// Project scope of a read: everything when no project is named, otherwise that project and the
/// records that belong to no project.
pub fn same_project<'a>(project: Option<&'a str>) -> impl Fn(Option<&str>) -> bool + 'a {
    move |p| project.is_none() || p.is_none() || p == project
}

/// Breadth-first over the explicit dependents of `root`, cycle safe and bounded.
pub fn review(
    view: &dyn ReadView,
    root: &str,
    in_scope: &dyn Fn(Option<&str>) -> bool,
    sees: &dyn Fn(&str) -> bool,
) -> Result<DependencyReview, StoreError> {
    let mut out = DependencyReview {
        needs_review_count: 0,
        dependents: Vec::new(),
        complete: true,
    };
    let mut seen = HashSet::from([root.to_string()]);
    let mut queue = VecDeque::from([(root.to_string(), 0usize)]);
    let mut examined = 0;
    while let Some((support, depth)) = queue.pop_front() {
        let mut edges = view.dependents(&support)?;
        edges.sort_by(|a, b| (&a.dependent, &a.relation_id).cmp(&(&b.dependent, &b.relation_id)));
        for edge in edges {
            if seen.contains(&edge.dependent) || !sees(&edge.dependent) {
                continue;
            }
            let Some(r) = view.record(&edge.dependent)? else {
                continue;
            };
            if !in_scope(r.body.project_id.as_deref()) || r.body.status == Status::Archived {
                continue;
            }
            if depth >= MAX_REVIEW_DEPTH || examined >= MAX_REVIEW_NODES {
                out.complete = false;
                return Ok(out);
            }
            examined += 1;
            seen.insert(edge.dependent.clone());
            if r.validity == Validity::NeedsReview {
                out.needs_review_count += 1;
                if out.dependents.len() < MAX_REVIEW_LISTED {
                    out.dependents.push(ReviewDependent {
                        memory_id: edge.dependent.clone(),
                        relation: edge.kind,
                        depth: depth as u32 + 1,
                    });
                } else {
                    out.complete = false;
                }
            }
            queue.push_back((edge.dependent, depth + 1));
        }
    }
    Ok(out)
}
