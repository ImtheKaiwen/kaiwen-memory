//! M5-H first slice: the bounded as-of traversal over a synthetic graph (no database).

use memory_core::graph::*;
use memory_core::store::StoreError;
use memory_core::validity::RelationKind;
use std::collections::BTreeMap;

#[derive(Clone)]
struct Rel {
    id: &'static str,
    kind: RelationKind,
    src: &'static str,
    dst: &'static str,
    created: u64,
    removed: Option<u64>,
}

struct Fake {
    memories: BTreeMap<&'static str, u64>, // id -> first commit
    rels: Vec<Rel>,
    at: u64,
    marks: BTreeMap<&'static str, Vec<memory_core::graph::AsOfMark>>,
}

impl AsOfGraph for Fake {
    fn rev_as_of(&self, id: &str) -> Result<Option<u64>, StoreError> {
        Ok(self.memories.get(id).filter(|c| **c <= self.at).map(|_| 1))
    }
    fn archived_as_of(&self, _id: &str) -> Result<bool, StoreError> {
        Ok(false)
    }
    fn marks_as_of(&self, id: &str) -> Result<Vec<memory_core::graph::AsOfMark>, StoreError> {
        Ok(self.marks.get(id).cloned().unwrap_or_default())
    }
    fn edges_as_of(
        &self,
        id: &str,
        scan: &EdgeScan,
        after: After,
        limit: usize,
    ) -> Result<Vec<AsOfEdge>, StoreError> {
        let mut v: Vec<AsOfEdge> = self
            .rels
            .iter()
            .filter(|r| match scan.direction {
                GraphDirection::Out => r.src == id,
                GraphDirection::In => r.dst == id,
                GraphDirection::Both => r.src == id || r.dst == id,
            })
            .filter(|r| scan.kinds.is_empty() || scan.kinds.contains(&r.kind))
            .filter(|r| r.created <= self.at && r.removed.is_none_or(|x| x > self.at))
            .map(|r| AsOfEdge {
                relation_id: r.id.into(),
                kind: r.kind,
                src: r.src.into(),
                dst: r.dst.into(),
                bound_rev: None,
            })
            .collect();
        v.sort();
        // keyset position and page size are applied AFTER the filters, like the real store
        v.retain(|e| after.is_none_or(|(k, i)| (e.kind.as_str(), e.relation_id.as_str()) > (k, i)));
        v.truncate(limit);
        Ok(v)
    }
}

fn rel(id: &'static str, kind: RelationKind, src: &'static str, dst: &'static str) -> Rel {
    Rel {
        id,
        kind,
        src,
        dst,
        created: 1,
        removed: None,
    }
}

fn graph(ids: &[&'static str], rels: Vec<Rel>, at: u64) -> Fake {
    Fake {
        memories: ids.iter().map(|i| (*i, 1)).collect(),
        rels,
        at,
        marks: BTreeMap::new(),
    }
}

fn run(g: &Fake, seed: &str, q: &GraphQuery, hidden: &[&str]) -> GraphView {
    traverse(g, g.at, seed, 1, q, &|id| !hidden.contains(&id)).unwrap()
}

fn ids(v: &GraphView) -> Vec<&str> {
    v.nodes.iter().map(|n| n.id.as_str()).collect()
}

use RelationKind::*;

#[test]
fn a_cycle_terminates_and_every_edge_appears_once() {
    let g = graph(
        &["a", "b", "c"],
        vec![
            rel("r1", DependsOn, "a", "b"),
            rel("r2", DependsOn, "b", "c"),
            rel("r3", DependsOn, "c", "a"),
        ],
        1,
    );
    let v = run(&g, "a", &GraphQuery::default(), &[]);
    assert_eq!(ids(&v), ["a", "b", "c"]);
    assert_eq!(v.edges.len(), 3);
    assert_eq!(v.truncated, None);
}

#[test]
fn direction_and_kind_filters_apply() {
    let g = graph(
        &["a", "b", "c"],
        vec![
            rel("r1", DependsOn, "a", "b"),
            rel("r2", Supports, "c", "a"),
        ],
        1,
    );
    let q = |d, kinds: Vec<RelationKind>| GraphQuery {
        direction: d,
        kinds,
        ..Default::default()
    };
    assert_eq!(
        ids(&run(&g, "a", &q(GraphDirection::Out, vec![]), &[])),
        ["a", "b"]
    );
    assert_eq!(
        ids(&run(&g, "a", &q(GraphDirection::In, vec![]), &[])),
        ["a", "c"]
    );
    assert_eq!(
        ids(&run(&g, "a", &q(GraphDirection::Both, vec![Supports]), &[])),
        ["a", "c"]
    );
}

#[test]
fn the_graph_is_the_graph_of_that_commit_not_of_today() {
    let mut rels = vec![rel("r1", DependsOn, "a", "b")];
    rels[0].created = 2;
    rels[0].removed = Some(5);
    let mut g = graph(&["a", "b"], rels, 1);
    g.memories.insert("b", 2); // b is created at commit 2
    for (at, expect) in [(1, 1), (2, 2), (4, 2), (5, 1), (9, 1)] {
        g.at = at;
        assert_eq!(
            run(&g, "a", &GraphQuery::default(), &[]).nodes.len(),
            expect,
            "at {at}"
        );
    }
    // a relation whose endpoint did not exist yet is not followed
    let mut early = graph(&["a", "b"], vec![rel("r1", DependsOn, "a", "b")], 1);
    early.memories.insert("b", 3);
    assert_eq!(ids(&run(&early, "a", &GraphQuery::default(), &[])), ["a"]);
}

#[test]
fn budgets_are_hard_and_a_cut_is_reported() {
    let names: Vec<&'static str> = vec!["a", "b", "c", "d", "e", "f"];
    let chain = vec![
        rel("r1", DependsOn, "a", "b"),
        rel("r2", DependsOn, "b", "c"),
        rel("r3", DependsOn, "c", "d"),
        rel("r4", DependsOn, "d", "e"),
        rel("r5", DependsOn, "e", "f"),
    ];
    let g = graph(&names, chain, 1);
    let q = GraphQuery {
        max_depth: 2,
        ..Default::default()
    };
    let v = run(&g, "a", &q, &[]);
    assert_eq!(ids(&v), ["a", "b", "c"]);
    assert_eq!(v.truncated, Some("max_depth"));
    let q = GraphQuery {
        max_depth: 8,
        max_nodes: 3,
        ..Default::default()
    };
    let v = run(&g, "a", &q, &[]);
    assert_eq!(v.nodes.len(), 3);
    assert_eq!(v.truncated, Some("max_nodes"));
    let star = graph(
        &["a", "b", "c", "d"],
        vec![
            rel("r1", Supports, "a", "b"),
            rel("r2", Supports, "a", "c"),
            rel("r3", Supports, "a", "d"),
        ],
        1,
    );
    let q = GraphQuery {
        max_edges: 2,
        ..Default::default()
    };
    let v = run(&star, "a", &q, &[]);
    assert_eq!(v.edges.len(), 2);
    assert_eq!(v.truncated, Some("max_edges"));
    // query validation: zero and beyond-the-hard-cap are refused
    for bad in [
        GraphQuery {
            max_depth: 0,
            ..Default::default()
        },
        GraphQuery {
            max_depth: HARD_MAX_DEPTH + 1,
            ..Default::default()
        },
        GraphQuery {
            max_nodes: HARD_MAX_NODES + 1,
            ..Default::default()
        },
        GraphQuery {
            max_edges: 0,
            ..Default::default()
        },
    ] {
        assert!(bad.validate().is_err());
    }
    assert!(GraphQuery::default().validate().is_ok());
}

#[test]
fn a_hidden_record_changes_nothing_a_visible_one_reaches() {
    // interference: with or without the hidden records, the visible view is IDENTICAL, including
    // order, truncation and budgets, however many hidden neighbours compete for them.
    let visible = graph(
        &["a", "b", "c"],
        vec![
            rel("r1", DependsOn, "a", "b"),
            rel("r9", DependsOn, "b", "c"),
        ],
        1,
    );
    let with = graph(
        &["a", "b", "c", "h1", "h2", "h3", "h4"],
        vec![
            rel("r0", DependsOn, "a", "h1"),
            rel("r1", DependsOn, "a", "b"),
            rel("r2", Supports, "a", "h2"),
            rel("r3", Supports, "h3", "a"),
            rel("r4", DependsOn, "h1", "c"), // a path to c THROUGH a hidden record
            rel("r8", RelatedTo, "b", "h4"),
            rel("r9", DependsOn, "b", "c"),
        ],
        1,
    );
    let hidden = ["h1", "h2", "h3", "h4"];
    for q in [
        GraphQuery::default(),
        GraphQuery {
            max_nodes: 2,
            ..Default::default()
        },
        GraphQuery {
            max_edges: 1,
            ..Default::default()
        },
        GraphQuery {
            max_depth: 1,
            ..Default::default()
        },
    ] {
        assert_eq!(
            run(&with, "a", &q, &hidden),
            run(&visible, "a", &q, &[]),
            "{q:?}"
        );
    }
}

#[test]
fn output_is_deterministic_whatever_the_order_the_store_returns() {
    let rels = vec![
        rel("r3", Supports, "a", "d"),
        rel("r1", DependsOn, "a", "b"),
        rel("r2", DependsOn, "a", "c"),
    ];
    let g1 = graph(&["a", "b", "c", "d"], rels.clone(), 1);
    let mut rev = rels;
    rev.reverse();
    let g2 = graph(&["a", "b", "c", "d"], rev, 1);
    assert_eq!(
        run(&g1, "a", &GraphQuery::default(), &[]),
        run(&g2, "a", &GraphQuery::default(), &[])
    );
}

#[test]
fn only_structure_is_ever_serialized() {
    let g = graph(&["a", "b"], vec![rel("r1", DependsOn, "a", "b")], 1);
    let v = run(&g, "a", &GraphQuery::default(), &[]);
    let json = serde_json::to_value(&v).unwrap();
    let keys: std::collections::BTreeSet<_> = json.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        keys,
        ["as_of_seq", "edges", "nodes", "seed", "truncated"]
            .into_iter()
            .map(String::from)
            .collect()
    );
    for n in json["nodes"].as_array().unwrap() {
        let k: std::collections::BTreeSet<_> = n.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            k,
            ["archived", "depth", "id", "rev", "validity"]
                .map(String::from)
                .into_iter()
                .collect()
        );
    }
    for e in json["edges"].as_array().unwrap() {
        let k: std::collections::BTreeSet<_> = e.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            k,
            ["bound_rev", "dst", "kind", "relation_id", "src"]
                .map(String::from)
                .into_iter()
                .collect()
        );
    }
}

fn hidden_names(n: usize) -> Vec<&'static str> {
    (0..n)
        .map(|i| &*Box::leak(format!("h{i:05}").into_boxed_str()))
        .collect()
}

fn many_hidden_before_one_visible(n: usize) -> (Fake, Fake, Vec<&'static str>) {
    // `contradicts` sorts before `supports`: every hidden row precedes the one visible edge
    let hidden = hidden_names(n);
    let mut ids = vec!["a", "b"];
    ids.extend(hidden.iter().copied());
    let mut rels = vec![rel("z1", Supports, "a", "b")];
    for (i, h) in hidden.iter().enumerate() {
        let id: &'static str = Box::leak(format!("r{i:05}").into_boxed_str());
        rels.push(rel(id, Contradicts, "a", h));
    }
    (
        graph(&ids, rels, 1),
        graph(&["a", "b"], vec![rel("z1", Supports, "a", "b")], 1),
        hidden,
    )
}

#[test]
fn hundreds_of_hidden_neighbours_cannot_push_a_visible_edge_out_of_the_result() {
    // more hidden rows than any page or edge budget: the visible edge must still be found and
    // the view must equal the one of a vault that never had the hidden records
    let (with, without, hidden) = many_hidden_before_one_visible(400);
    for q in [
        GraphQuery::default(),
        GraphQuery {
            max_edges: 1,
            ..Default::default()
        },
        GraphQuery {
            max_nodes: 2,
            ..Default::default()
        },
    ] {
        let got = run(&with, "a", &q, &hidden);
        assert_eq!(got, run(&without, "a", &q, &[]), "{q:?}");
        assert_eq!(ids(&got), ["a", "b"]);
        assert_eq!(got.truncated, None);
    }
}

#[test]
fn filters_apply_before_the_row_limit() {
    // 300 edges of another kind, and 300 incoming edges, sort before the one that is wanted
    let (with, _, _) = many_hidden_before_one_visible(300);
    let q = GraphQuery {
        kinds: vec![Supports],
        ..Default::default()
    };
    assert_eq!(ids(&run(&with, "a", &q, &[])), ["a", "b"]);
    let names = hidden_names(300);
    let mut rels = vec![rel("z1", DependsOn, "a", "b")];
    for (i, h) in names.iter().enumerate() {
        let id: &'static str = Box::leak(format!("q{i:05}").into_boxed_str());
        rels.push(rel(id, Contradicts, h, "a"));
    }
    let mut all = vec!["a", "b"];
    all.extend(names.iter().copied());
    let g = graph(&all, rels, 1);
    let q = GraphQuery {
        direction: GraphDirection::Out,
        ..Default::default()
    };
    let v = run(&g, "a", &q, &[]);
    assert_eq!(ids(&v), ["a", "b"]);
    assert_eq!(v.truncated, None, "an incoming edge is not an outgoing one");
}

#[test]
fn the_edge_budget_is_checked_before_a_node_is_admitted() {
    let g = graph(
        &["a", "b", "c"],
        vec![
            rel("r1", DependsOn, "a", "b"),
            rel("r2", DependsOn, "b", "c"),
        ],
        1,
    );
    let q = GraphQuery {
        max_edges: 1,
        ..Default::default()
    };
    let v = run(&g, "a", &q, &[]);
    assert_eq!(
        ids(&v),
        ["a", "b"],
        "no node without the edge that reaches it"
    );
    assert_eq!(v.edges.len(), 1);
    assert_eq!(v.truncated, Some("max_edges"));
}

#[test]
fn a_node_with_more_relations_than_the_cap_is_refused_not_cut() {
    let n = HARD_MAX_NODE_RELATIONS + 1;
    let hidden = hidden_names(n);
    let mut ids_all = vec!["a"];
    ids_all.extend(hidden.iter().copied());
    let rels = hidden
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let id: &'static str = Box::leak(format!("w{i:06}").into_boxed_str());
            rel(id, RelatedTo, "a", h)
        })
        .collect();
    let g = graph(&ids_all, rels, 1);
    let r = traverse(&g, 1, "a", 1, &GraphQuery::default(), &|_| true);
    assert!(matches!(r, Err(StoreError::Invalid(_))), "{r:?}");
    // the same rows, all hidden: no error, an empty view (hidden rows cannot fail a call)
    let r = traverse(&g, 1, "a", 1, &GraphQuery::default(), &|id| id == "a").unwrap();
    assert_eq!(r.nodes.len(), 1);
    assert_eq!(r.truncated, None)
}

#[test]
fn duplicate_kinds_are_refused() {
    let q = GraphQuery {
        kinds: vec![Supports, Supports],
        ..Default::default()
    };
    assert!(q.validate().is_err());
}

#[test]
fn a_hidden_mark_trigger_cannot_change_what_a_visible_node_shows() {
    use memory_core::graph::AsOfMark;
    use memory_core::validity::Validity;
    let mut g = graph(&["a", "h"], vec![], 1);
    g.marks.insert(
        "a",
        vec![
            // disputed by a hidden record: must not show
            AsOfMark {
                kind: Validity::Disputed,
                trigger: Some("h".into()),
                path: vec![],
            },
            // needs review because of a visible one: shows
            AsOfMark {
                kind: Validity::NeedsReview,
                trigger: Some("a".into()),
                path: vec![],
            },
        ],
    );
    let v = run(&g, "a", &GraphQuery::default(), &["h"]);
    assert_eq!(v.nodes[0].validity, Validity::NeedsReview);
    // a path through a hidden record hides the mark too
    g.marks.insert(
        "a",
        vec![AsOfMark {
            kind: Validity::Superseded,
            trigger: Some("a".into()),
            path: vec!["a".into(), "h".into()],
        }],
    );
    assert_eq!(
        run(&g, "a", &GraphQuery::default(), &["h"]).nodes[0].validity,
        Validity::Current
    );
    // unrestricted: strongest wins
    g.marks.insert(
        "a",
        vec![
            AsOfMark {
                kind: Validity::NeedsReview,
                trigger: None,
                path: vec![],
            },
            AsOfMark {
                kind: Validity::Superseded,
                trigger: Some("h".into()),
                path: vec![],
            },
            AsOfMark {
                kind: Validity::Disputed,
                trigger: None,
                path: vec![],
            },
        ],
    );
    assert_eq!(
        run(&g, "a", &GraphQuery::default(), &[]).nodes[0].validity,
        Validity::Superseded
    );
}
