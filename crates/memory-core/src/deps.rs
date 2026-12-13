//! The dependency engine: a deterministic, model-independent rule evaluator.
//!
//! It never decides truth. Given a change to a *support* memory it finds the memories that
//! explicitly declared a necessary dependency (`depends_on`, `derived_from`) on it and flags them
//! `needs_review` (conservatively), then does the same for their dependents, transitively.
//!
//! Semantics (documented in docs/DEPENDENCY-ENGINE.md):
//! * AND semantics: a dependent needs ALL of its supports; one invalid support flags it.
//! * Revision-bound edge (`bound_rev = N`): invalidated by a *semantic* change of the support
//!   (a revision newer than N), by archiving, supersession, dispute, or the support itself needing
//!   review. Identity-level edge (`None`): ignores ordinary edits and is invalidated only when the
//!   support stops being a valid current memory.
//! * Metadata-only edits (importance, pinned, verification, message) never propagate.
//! * Traversal is breadth-first with a visited set (cycles terminate, every node is flagged once)
//!   and hard bounds. Exceeding a bound is an error when enforcing (the write is refused: records
//!   are never left falsely current) and a reported truncation when previewing.
//! * `related_to`, `supports`, `contradicts` and `supersedes` are not dependency edges here.

use crate::StoreError;
use crate::ids::sha256_hex;
use crate::model::{RevisionBody, Status};
use crate::validity::{RelationKind, Validity};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyLimits {
    pub max_nodes: usize,
    pub max_depth: usize,
}

impl Default for DependencyLimits {
    fn default() -> Self {
        Self {
            max_nodes: 500,
            max_depth: 16,
        }
    }
}

/// An explicit dependency edge as seen from the support: `dependent` needs the support.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepEdge {
    pub relation_id: String,
    pub dependent: String,
    pub kind: RelationKind,
    pub bound_rev: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeState {
    pub rev: u64,
    pub status: Status,
    pub validity: Validity,
    /// Already carries an active `needs_review` mark.
    pub has_review_mark: bool,
}

/// Read access to the dependency graph (indexed reverse adjacency). Implemented by the storage
/// layer over a transaction (write path) or a read snapshot (preview).
pub trait DependencyGraph {
    /// Active dependency edges whose TARGET is `support`.
    fn dependents(&self, support: &str) -> Result<Vec<DepEdge>, StoreError>;
    /// Active dependency edges whose SOURCE is `dependent`; in the returned edges the `dependent`
    /// field holds the TARGET (the support) id.
    fn supports_of(&self, dependent: &str) -> Result<Vec<DepEdge>, StoreError>;
    fn node(&self, id: &str) -> Result<Option<NodeState>, StoreError>;
}

/// What happened to a support memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// A new revision with semantic changes was written.
    Changed {
        new_rev: u64,
    },
    Archived,
    Superseded,
    Disputed,
    /// The support itself is now `needs_review` (transitive step, or lost evidence).
    NeedsReview,
}

impl Cause {
    pub fn reason(self) -> &'static str {
        match self {
            Cause::Changed { .. } => "support_changed",
            Cause::Archived => "support_archived",
            Cause::Superseded => "support_superseded",
            Cause::Disputed => "support_disputed",
            Cause::NeedsReview => "support_needs_review",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    pub memory_id: String,
    pub cause: Cause,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedMark {
    pub memory_id: String,
    pub reason: String,
    pub trigger_memory_id: String,
    pub trigger_rev: Option<u64>,
    pub relation_id: String,
    pub depth: u32,
    pub path: Vec<String>,
    /// The memory already has an active `needs_review` mark: nothing new is written, but the
    /// traversal continued through it.
    pub already_marked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisitedNode {
    pub memory_id: String,
    pub depth: u32,
    pub rev: u64,
    pub validity: Validity,
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Plan {
    pub marks: Vec<PlannedMark>,
    pub visited: Vec<VisitedNode>,
    /// Dependents reached through an edge of a seed (depth 1), whether or not they were affected.
    pub direct: Vec<String>,
    /// Edges examined but NOT affected (for example identity-level edges on an ordinary edit).
    pub unaffected: Vec<(String, String)>,
    pub truncated: bool,
    /// Canonical digest of everything the evaluation looked at: a preview token.
    pub token: String,
}

#[derive(Debug)]
pub enum PlanError {
    Overflow { visited: usize, limit: String },
    Store(StoreError),
}

impl From<StoreError> for PlanError {
    fn from(e: StoreError) -> Self {
        PlanError::Store(e)
    }
}

/// Fields whose change alters what a memory MEANS. Everything else is metadata.
pub fn is_semantic_change(old: &RevisionBody, new: &RevisionBody) -> bool {
    old.kind != new.kind
        || old.title != new.title
        || old.content != new.content
        || old.valid_from != new.valid_from
        || old.valid_to != new.valid_to
        || old.status != new.status
}

/// The seed (if any) that a revision change creates for the dependency engine.
pub fn seed_for_change(
    memory_id: &str,
    old: &RevisionBody,
    new: &RevisionBody,
    new_rev: u64,
) -> Option<Seed> {
    let cause = if new.status == Status::Archived {
        if old.status == Status::Archived {
            return None;
        }
        Cause::Archived
    } else if is_semantic_change(old, new) {
        Cause::Changed { new_rev }
    } else {
        return None;
    };
    Some(Seed {
        memory_id: memory_id.to_string(),
        cause,
    })
}

fn affects(bound: Option<u64>, cause: Cause) -> bool {
    match cause {
        Cause::Changed { new_rev } => bound.is_some_and(|b| new_rev > b),
        _ => true,
    }
}

/// Breadth-first, bounded, cycle-safe traversal of the reverse dependency graph.
/// `enforce`: exceeding a bound returns `Overflow`; otherwise the result is marked `truncated`.
pub fn plan(
    g: &dyn DependencyGraph,
    seeds: &[Seed],
    lim: &DependencyLimits,
    enforce: bool,
) -> Result<Plan, PlanError> {
    let mut out = Plan::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, Cause, u32, Vec<String>)> = VecDeque::new();
    let mut nodes: HashMap<String, VisitedNode> = HashMap::new();
    let mut edges_seen: Vec<(String, Option<u64>, String)> = Vec::new();
    // One commit can give a memory several causes. A plain change only reaches dependents bound to
    // an older revision; every other cause reaches all of them, so it wins.
    let changed_only = |id: &str| {
        seeds
            .iter()
            .filter(|s| s.memory_id == id)
            .all(|s| matches!(s.cause, Cause::Changed { .. }))
    };
    let mut seeded: HashSet<&str> = HashSet::new();
    for s in seeds {
        let changed = matches!(s.cause, Cause::Changed { .. });
        if changed != changed_only(&s.memory_id) || !seeded.insert(&s.memory_id) {
            continue;
        }
        // a memory that only changed may itself rest on another seed: it is not `seen`, so that it
        // can still be flagged (and then passes that on)
        if !changed {
            seen.insert(s.memory_id.clone());
        }
        queue.push_back((s.memory_id.clone(), s.cause, 0, vec![s.memory_id.clone()]));
    }
    let only_changed = seeded.iter().filter(|id| !seen.contains(**id)).count();
    let seed_ids: Vec<String> = seeds.iter().map(|s| s.memory_id.clone()).collect();
    'bfs: while let Some((node, cause, depth, path)) = queue.pop_front() {
        let mut deps = g.dependents(&node)?;
        deps.sort_by(|a, b| {
            a.dependent
                .cmp(&b.dependent)
                .then(a.relation_id.cmp(&b.relation_id))
        });
        for e in deps {
            edges_seen.push((e.relation_id.clone(), e.bound_rev, format!("{:?}", cause)));
            if depth == 0 && !out.direct.contains(&e.dependent) {
                out.direct.push(e.dependent.clone());
            }
            if !affects(e.bound_rev, cause) {
                out.unaffected.push((node.clone(), e.dependent.clone()));
                continue;
            }
            // (a record never flags itself, should a cycle exist)
            if seen.contains(&e.dependent) || path.contains(&e.dependent) {
                continue;
            }
            let Some(state) = g.node(&e.dependent)? else {
                continue;
            };
            if state.status == Status::Archived {
                // history: an archived dependent keeps its record and is not flagged
                continue;
            }
            let next_depth = depth + 1;
            if next_depth as usize > lim.max_depth || seen.len() + only_changed >= lim.max_nodes {
                if enforce {
                    return Err(PlanError::Overflow {
                        visited: seen.len(),
                        limit: format!(
                            "at most {} memories / depth {} may be affected by one change",
                            lim.max_nodes, lim.max_depth
                        ),
                    });
                }
                out.truncated = true;
                break 'bfs;
            }
            seen.insert(e.dependent.clone());
            let mut p = path.clone();
            p.push(e.dependent.clone());
            nodes.insert(
                e.dependent.clone(),
                VisitedNode {
                    memory_id: e.dependent.clone(),
                    depth: next_depth,
                    rev: state.rev,
                    validity: state.validity,
                    archived: false,
                },
            );
            out.marks.push(PlannedMark {
                memory_id: e.dependent.clone(),
                reason: cause.reason().to_string(),
                trigger_memory_id: path[0].clone(),
                trigger_rev: match cause {
                    Cause::Changed { new_rev } => Some(new_rev),
                    _ => None,
                },
                relation_id: e.relation_id.clone(),
                depth: next_depth,
                path: p.clone(),
                already_marked: state.has_review_mark,
            });
            queue.push_back((e.dependent, Cause::NeedsReview, next_depth, p));
        }
    }
    // seeds are part of the visited set so a preview token covers them too
    for id in &seed_ids {
        if let Some(st) = g.node(id)? {
            nodes.insert(
                id.clone(),
                VisitedNode {
                    memory_id: id.clone(),
                    depth: 0,
                    rev: st.rev,
                    validity: st.validity,
                    archived: st.status == Status::Archived,
                },
            );
        }
    }
    out.visited = {
        let mut v: Vec<VisitedNode> = nodes.into_values().collect();
        v.sort_by(|a, b| a.depth.cmp(&b.depth).then(a.memory_id.cmp(&b.memory_id)));
        v
    };
    edges_seen.sort();
    let canon = serde_json::json!({
        "seeds": seeds.iter().map(|s| (&s.memory_id, format!("{:?}", s.cause))).collect::<Vec<_>>(),
        "nodes": out.visited,
        "edges": edges_seen,
        "marks": out.marks.iter().map(|m| (&m.memory_id, &m.reason, m.already_marked)).collect::<Vec<_>>(),
        "truncated": out.truncated,
    });
    out.token = sha256_hex(canon.to_string().as_bytes());
    Ok(out)
}

/// Would adding the dependency edge `dependent -> support` create a cycle among dependency edges?
/// (Walks the supports of `support` looking for `dependent`; bounded, visited-set protected.)
pub fn would_cycle(
    g: &dyn DependencyGraph,
    dependent: &str,
    support: &str,
    max_nodes: usize,
) -> Result<bool, StoreError> {
    if dependent == support {
        return Ok(true);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec![support.to_string()];
    while let Some(n) = stack.pop() {
        if !seen.insert(n.clone()) {
            continue;
        }
        if seen.len() > max_nodes {
            // too large to prove acyclic: refuse conservatively
            return Ok(true);
        }
        for e in g.supports_of(&n)? {
            // `supports_of(n)` yields edges n -> X, the dependent field holds X's id
            if e.dependent == dependent {
                return Ok(true);
            }
            stack.push(e.dependent);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct G {
        /// support -> dependents
        rev: BTreeMap<String, Vec<DepEdge>>,
        fwd: BTreeMap<String, Vec<DepEdge>>,
        nodes: BTreeMap<String, NodeState>,
    }

    impl G {
        fn node(mut self, id: &str, rev: u64) -> Self {
            self.nodes.insert(
                id.into(),
                NodeState {
                    rev,
                    status: Status::Active,
                    validity: Validity::Current,
                    has_review_mark: false,
                },
            );
            self
        }
        /// `dependent` depends on `support`
        fn dep(mut self, dependent: &str, support: &str, bound: Option<u64>) -> Self {
            let id = format!("r_{dependent}_{support}");
            self.rev.entry(support.into()).or_default().push(DepEdge {
                relation_id: id.clone(),
                dependent: dependent.into(),
                kind: RelationKind::DependsOn,
                bound_rev: bound,
            });
            self.fwd.entry(dependent.into()).or_default().push(DepEdge {
                relation_id: id,
                dependent: support.into(),
                kind: RelationKind::DependsOn,
                bound_rev: bound,
            });
            self
        }
    }

    impl DependencyGraph for G {
        fn dependents(&self, s: &str) -> Result<Vec<DepEdge>, StoreError> {
            Ok(self.rev.get(s).cloned().unwrap_or_default())
        }
        fn supports_of(&self, d: &str) -> Result<Vec<DepEdge>, StoreError> {
            Ok(self.fwd.get(d).cloned().unwrap_or_default())
        }
        fn node(&self, id: &str) -> Result<Option<NodeState>, StoreError> {
            Ok(self.nodes.get(id).cloned())
        }
    }

    fn seed(id: &str, cause: Cause) -> Vec<Seed> {
        vec![Seed {
            memory_id: id.into(),
            cause,
        }]
    }

    fn ids(p: &Plan) -> Vec<&str> {
        p.marks.iter().map(|m| m.memory_id.as_str()).collect()
    }

    #[test]
    fn transitive_propagation_follows_only_dependency_edges() {
        // d1 <- d2 <- d3 (each depends on the previous), x is unrelated, A is the changed support
        let g = G::default()
            .node("A", 2)
            .node("d1", 1)
            .node("d2", 1)
            .node("d3", 1)
            .node("x", 1)
            .dep("d1", "A", Some(1))
            .dep("d2", "d1", Some(1))
            .dep("d3", "d2", None);
        let p = plan(
            &g,
            &seed("A", Cause::Changed { new_rev: 2 }),
            &DependencyLimits::default(),
            true,
        )
        .unwrap();
        assert_eq!(ids(&p), ["d1", "d2", "d3"]);
        assert_eq!(p.marks[0].reason, "support_changed");
        assert_eq!(p.marks[1].reason, "support_needs_review");
        assert_eq!(p.marks[2].path, ["A", "d1", "d2", "d3"]);
        assert_eq!(p.direct, ["d1"]);
        assert!(!p.visited.iter().any(|v| v.memory_id == "x"));
    }

    #[test]
    fn identity_level_edges_ignore_ordinary_edits_but_not_removal() {
        let g = G::default().node("A", 2).node("d", 1).dep("d", "A", None);
        let edit = plan(
            &g,
            &seed("A", Cause::Changed { new_rev: 2 }),
            &DependencyLimits::default(),
            true,
        )
        .unwrap();
        assert!(edit.marks.is_empty());
        assert_eq!(edit.unaffected, [("A".to_string(), "d".to_string())]);
        let gone = plan(
            &g,
            &seed("A", Cause::Archived),
            &DependencyLimits::default(),
            true,
        )
        .unwrap();
        assert_eq!(ids(&gone), ["d"]);
        assert_eq!(gone.marks[0].reason, "support_archived");
    }

    #[test]
    fn a_revision_bound_edge_is_not_affected_by_older_or_equal_revisions() {
        let g = G::default()
            .node("A", 3)
            .node("d", 1)
            .dep("d", "A", Some(3));
        let p = plan(
            &g,
            &seed("A", Cause::Changed { new_rev: 3 }),
            &DependencyLimits::default(),
            true,
        )
        .unwrap();
        assert!(p.marks.is_empty());
    }

    #[test]
    fn cycles_terminate_and_flag_each_node_once() {
        let g = G::default()
            .node("A", 2)
            .node("b", 1)
            .node("c", 1)
            .dep("b", "A", Some(1))
            .dep("c", "b", Some(1))
            .dep("A", "c", Some(1));
        let p = plan(
            &g,
            &seed("A", Cause::Changed { new_rev: 2 }),
            &DependencyLimits::default(),
            true,
        )
        .unwrap();
        assert_eq!(
            ids(&p),
            ["b", "c"],
            "the origin is not flagged by its own change"
        );
        assert!(would_cycle(&g, "A", "b", 100).unwrap());
        assert!(would_cycle(&g, "x", "x", 100).unwrap());
        assert!(!would_cycle(&g, "z", "A", 100).unwrap());
    }

    #[test]
    fn bounds_fail_safely_when_enforced_and_truncate_when_previewing() {
        let mut g = G::default().node("A", 2);
        for i in 0..10 {
            let id = format!("d{i:02}");
            g = g.node(&id, 1).dep(&id, "A", Some(1));
        }
        let lim = DependencyLimits {
            max_nodes: 5,
            max_depth: 16,
        };
        assert!(matches!(
            plan(&g, &seed("A", Cause::Changed { new_rev: 2 }), &lim, true),
            Err(PlanError::Overflow { .. })
        ));
        let p = plan(&g, &seed("A", Cause::Changed { new_rev: 2 }), &lim, false).unwrap();
        assert!(p.truncated && p.marks.len() < 10);
        // depth bound
        let mut chain = G::default().node("A", 2);
        let mut prev = "A".to_string();
        for i in 0..6 {
            let id = format!("c{i}");
            chain = chain.node(&id, 1).dep(&id, &prev, Some(1));
            prev = id;
        }
        let lim = DependencyLimits {
            max_nodes: 100,
            max_depth: 3,
        };
        assert!(
            plan(
                &chain,
                &seed("A", Cause::Changed { new_rev: 2 }),
                &lim,
                true
            )
            .is_err()
        );
    }

    #[test]
    fn archived_dependents_are_history_and_are_not_flagged_but_flagged_ones_do_not_duplicate() {
        let mut g = G::default()
            .node("A", 2)
            .node("old", 1)
            .node("d", 1)
            .dep("old", "A", Some(1))
            .dep("d", "A", Some(1));
        g.nodes.get_mut("old").unwrap().status = Status::Archived;
        g.nodes.get_mut("d").unwrap().has_review_mark = true;
        let p = plan(
            &g,
            &seed("A", Cause::Changed { new_rev: 2 }),
            &DependencyLimits::default(),
            true,
        )
        .unwrap();
        assert_eq!(ids(&p), ["d"]);
        assert!(p.marks[0].already_marked);
    }

    #[test]
    fn the_token_changes_when_the_closure_changes_and_is_stable_otherwise() {
        let g1 = G::default()
            .node("A", 2)
            .node("d", 1)
            .dep("d", "A", Some(1));
        let g2 = G::default()
            .node("A", 2)
            .node("d", 1)
            .node("e", 1)
            .dep("d", "A", Some(1))
            .dep("e", "d", Some(1));
        let s = seed("A", Cause::Changed { new_rev: 2 });
        let a = plan(&g1, &s, &DependencyLimits::default(), true)
            .unwrap()
            .token;
        assert_eq!(
            a,
            plan(&g1, &s, &DependencyLimits::default(), true)
                .unwrap()
                .token
        );
        assert_ne!(
            a,
            plan(&g2, &s, &DependencyLimits::default(), true)
                .unwrap()
                .token
        );
    }

    #[test]
    fn metadata_changes_are_not_semantic() {
        use crate::model::*;
        let b = RevisionBody {
            project_id: None,
            kind: MemoryKind::Note,
            title: "t".into(),
            content: "c".into(),
            status: Status::Active,
            importance: 50,
            pinned: false,
            verification: Verification::Unverified,
            source_kind: SourceKind::User,
            evidence: vec![],
            valid_from: None,
            valid_to: None,
        };
        let mut m = b.clone();
        m.importance = 90;
        m.pinned = true;
        m.verification = Verification::UserConfirmed;
        assert!(!is_semantic_change(&b, &m));
        for f in [
            |x: &mut RevisionBody| x.content = "d".into(),
            |x: &mut RevisionBody| x.title = "u".into(),
            |x: &mut RevisionBody| x.kind = MemoryKind::Decision,
            |x: &mut RevisionBody| x.valid_to = Some("2030-01-01T00:00:00Z".into()),
        ] {
            let mut c = b.clone();
            f(&mut c);
            assert!(is_semantic_change(&b, &c));
        }
    }
}
