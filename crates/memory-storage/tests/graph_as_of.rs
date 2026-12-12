//! M5-H first slice against a real vault: relations as of a commit, current redaction and
//! authorization applied to a historical query. Synthetic data only.

use memory_core::graph::{GraphDirection, GraphQuery};
use memory_core::inbox::RedactionRequest;
use memory_core::validity::RelationKind;
use memory_core::{
    Limits, MemoryService, NewMemory, Principal, RelationInput, ServiceError, Track,
};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use tempfile::TempDir;

struct Fx {
    _dir: TempDir,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    Fx {
        _dir: dir,
        store,
        svc,
        owner,
        ws,
    }
}

impl Fx {
    fn memory(&self, title: &str) -> String {
        self.svc
            .create_memory(
                &self.owner,
                &self.ws,
                NewMemory {
                    title: title.into(),
                    content: format!("{title} zzsecretbody"),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id
    }
    fn relate(&self, kind: RelationKind, src: &str, dst: &str) -> (String, u64) {
        let w = self
            .svc
            .add_relation(
                &self.owner,
                &self.ws,
                RelationInput {
                    kind,
                    src: src.into(),
                    dst: dst.into(),
                    track: Track::Identity,
                },
                None,
            )
            .unwrap();
        (w.value.id, w.commit.unwrap().seq)
    }
    fn head(&self) -> u64 {
        self.svc
            .log(&self.owner, &self.ws, None, Some(1), None)
            .unwrap()
            .items[0]
            .commit
            .seq
    }
    fn graph(&self, seed: &str, at: &str) -> Result<memory_core::graph::GraphView, ServiceError> {
        self.svc.graph_as_of(
            &self.owner,
            &self.ws,
            seed,
            at,
            &GraphQuery {
                direction: GraphDirection::Both,
                ..Default::default()
            },
        )
    }
}

#[test]
fn the_graph_follows_history_through_adds_and_removals() {
    let f = fx();
    let (a, b, c) = (f.memory("a"), f.memory("b"), f.memory("c"));
    let before = f.head();
    let (r1, s1) = f.relate(RelationKind::DependsOn, &a, &b);
    let (_r2, s2) = f.relate(RelationKind::Supports, &c, &a);
    f.svc.remove_relation(&f.owner, &f.ws, &r1, None).unwrap();
    let after_removal = f.head();
    let at = |seq: u64| f.graph(&a, &seq.to_string()).unwrap();
    assert_eq!(at(before).nodes.len(), 1, "no relation yet");
    assert_eq!(
        at(s1)
            .nodes
            .iter()
            .map(|n| n.id.clone())
            .collect::<Vec<_>>(),
        [a.clone(), b.clone()]
    );
    assert_eq!(at(s2).nodes.len(), 3);
    let now = at(after_removal);
    assert_eq!(
        now.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        [a.as_str(), c.as_str()],
        "the removed relation is gone from the present, still present in the past"
    );
    assert_eq!(f.graph(&a, "head").unwrap(), now);
    assert_eq!(at(s2).edges.len(), 2);
}

#[test]
fn a_memory_that_did_not_exist_yet_is_not_found_not_empty() {
    let f = fx();
    let a = f.memory("a");
    let early = f.head();
    let late = f.memory("late");
    assert!(f.graph(&late, &early.to_string()).is_err());
    assert!(matches!(
        f.graph(&late, &early.to_string()),
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        f.graph("mem_unknown", "head"),
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(f.graph(&a, "999999"), Err(ServiceError::NotFound)));
    assert!(f.graph(&a, "head").is_ok());
}

#[test]
fn a_historical_query_never_brings_redacted_content_back() {
    let f = fx();
    let (a, b) = (f.memory("a"), f.memory("b"));
    let (_r, s) = f.relate(RelationKind::DependsOn, &a, &b);
    let before = serde_json::to_string(&f.graph(&a, &s.to_string()).unwrap()).unwrap();
    let report = f
        .svc
        .redact(
            &f.owner,
            &f.ws,
            RedactionRequest {
                memory_ids: vec![b.clone()],
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .0;
    f.svc
        .redact(
            &f.owner,
            &f.ws,
            RedactionRequest {
                memory_ids: vec![b.clone()],
                ..Default::default()
            },
            Some(&report.token),
        )
        .unwrap();
    let after = serde_json::to_string(&f.graph(&a, &s.to_string()).unwrap()).unwrap();
    for text in [&before, &after] {
        assert!(!text.contains("zzsecretbody"), "{text}");
        assert!(!text.contains("title"), "{text}");
    }
    // structure is exactly what the redaction keeps: identities and relations stay
    assert_eq!(before, after);
}

#[test]
fn filters_and_paging_reach_a_relation_behind_more_rows_than_a_page() {
    // 140 `contradicts` relations sort before the single `supports` one: more than a scan page
    // (128) and more rows than the default edge budget has room for if they were counted
    let f = fx();
    let a = f.memory("a");
    let wanted = f.memory("wanted");
    f.relate(RelationKind::Supports, &a, &wanted);
    for i in 0..140 {
        let m = f.memory(&format!("m{i}"));
        f.relate(RelationKind::Contradicts, &a, &m);
    }
    let q = GraphQuery {
        kinds: vec![RelationKind::Supports],
        max_edges: 5,
        ..Default::default()
    };
    let v = f.svc.graph_as_of(&f.owner, &f.ws, &a, "head", &q).unwrap();
    assert_eq!(
        v.nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>(),
        [a.clone(), wanted.clone()]
    );
    assert_eq!(v.truncated, None);
    // without a kind filter the same graph is cut by the edge budget and says so
    let v = f
        .svc
        .graph_as_of(
            &f.owner,
            &f.ws,
            &a,
            "head",
            &GraphQuery {
                max_edges: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(v.edges.len(), 5);
    assert_eq!(v.truncated, Some("max_edges"));
}

#[test]
fn the_keyset_continues_across_pages_in_the_real_store() {
    // 140 visible `supports` relations: the scan needs a second page (128 + 12), so the SQL
    // keyset `after` position is used for real
    let f = fx();
    let a = f.memory("a");
    let mut expected = vec![a.clone()];
    let mut relation_ids = Vec::new();
    for i in 0..140 {
        let m = f.memory(&format!("n{i}"));
        let (r, _) = f.relate(RelationKind::Supports, &a, &m);
        expected.push(m);
        relation_ids.push(r);
    }
    let v = f
        .svc
        .graph_as_of(
            &f.owner,
            &f.ws,
            &a,
            "head",
            &GraphQuery {
                direction: GraphDirection::Out,
                max_nodes: 200,
                max_edges: 200,
                max_depth: 1,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(v.nodes.len(), 141);
    assert_eq!(v.edges.len(), 140);
    assert_eq!(v.truncated, None);
    let mut got: Vec<_> = v.edges.iter().map(|e| e.relation_id.clone()).collect();
    got.sort();
    relation_ids.sort();
    assert_eq!(
        got, relation_ids,
        "no row lost or repeated at the page boundary"
    );
}

#[test]
fn the_as_of_query_uses_the_relation_indexes_and_needs_no_sort() {
    use memory_core::graph::EdgeScan;
    let f = fx();
    let conn = rusqlite::Connection::open(f._dir.path().join("vault.db")).unwrap();
    for direction in [
        GraphDirection::Out,
        GraphDirection::In,
        GraphDirection::Both,
    ] {
        for kinds in [
            vec![],
            vec![RelationKind::Supports, RelationKind::DependsOn],
        ] {
            let scan = EdgeScan {
                direction,
                kinds: &kinds,
            };
            let sql = memory_storage::relations_as_of_sql(&scan);
            let mut st = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let plan: Vec<String> = st
                .query_map(rusqlite::params!["w", "m", 1i64, 10i64, "", ""], |r| {
                    r.get::<_, String>(3)
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            let all = plan.join(" | ");
            assert!(
                all.contains("idx_relations_asof"),
                "{direction:?} {kinds:?}: {all}"
            );
            if format!("{direction:?}") == "Both" {
                assert!(
                    all.contains("idx_relations_asof_src")
                        && all.contains("idx_relations_asof_dst"),
                    "both halves must use an index: {all}"
                );
            }
            assert!(
                !all.contains("SCAN relations"),
                "{direction:?} {kinds:?}: {all}"
            );
            assert!(
                !all.contains("TEMP B-TREE"),
                "{direction:?} {kinds:?}: {all}"
            );
        }
    }
}

/// An agent that may read the workspace but whose destination is restricted.
fn restricted_agent(f: &Fx) -> Principal {
    use memory_core::{Grant, PrincipalKind};
    let c = f
        .svc
        .create_principal(&f.owner, "reader", PrincipalKind::Agent, false)
        .unwrap();
    let g = Grant {
        read: true,
        write: false,
        verify: false,
        admin: false,
    };
    f.svc
        .set_grant(&f.owner, &f.ws, &c.principal.id, g)
        .unwrap();
    // bound to a trusted provider: it may read `trusted_agents` records, never `local_only` ones
    f.svc
        .set_provider(&f.owner, &f.ws, "vendor-a", "trusted")
        .unwrap();
    f.svc
        .set_binding(&f.owner, &f.ws, &c.principal.id, "vendor-a")
        .unwrap();
    f.svc.authenticate(&c.token).unwrap()
}

fn share(f: &Fx, id: &str, p: memory_core::event::Privacy) {
    f.svc.set_sharing(&f.owner, &f.ws, id, p).unwrap();
}

#[test]
fn a_restricted_agent_sees_neither_hidden_nodes_nor_hidden_triggers_nor_hidden_commits() {
    use memory_core::event::Privacy;
    use memory_core::validity::Validity;
    let f = fx();
    let visible = f.memory("visible");
    let other = f.memory("other visible");
    let hidden = f.memory("hidden");
    share(&f, &visible, Privacy::TrustedAgents);
    share(&f, &other, Privacy::TrustedAgents);
    share(&f, &hidden, Privacy::LocalOnly);
    let agent = restricted_agent(&f);
    let q = GraphQuery::default();
    // a visible edge, a hidden edge, and a hidden record that disputes the visible one
    let (_, c_vis) = f.relate(RelationKind::RelatedTo, &visible, &other);
    let (_, c_hid_rel) = f.relate(RelationKind::RelatedTo, &visible, &hidden);
    let (contradiction, c_contra) = f.relate(RelationKind::Contradicts, &hidden, &visible);
    // a commit the agent MAY see, made while the hidden dispute is active
    let third = f.memory("third visible");
    share(&f, &third, Privacy::TrustedAgents);
    let (_, c_vis2) = f.relate(RelationKind::RelatedTo, &visible, &third);
    f.svc
        .remove_relation(&f.owner, &f.ws, &contradiction, None)
        .unwrap();
    let after_removal = f.head();

    // the owner sees the dispute at the commit it was created; the agent never does
    let owner_view = f
        .svc
        .graph_as_of(&f.owner, &f.ws, &visible, &c_contra.to_string(), &q)
        .unwrap();
    assert_eq!(owner_view.nodes[0].validity, Validity::Disputed);
    let at_head = f
        .svc
        .graph_as_of(&agent, &f.ws, &visible, "head", &q)
        .unwrap();
    assert_eq!(
        at_head.nodes.len(),
        3,
        "the seed and the two visible neighbours"
    );
    assert!(at_head.nodes.iter().all(|n| n.id != hidden));
    assert!(
        at_head
            .nodes
            .iter()
            .all(|n| n.validity == Validity::Current)
    );
    let text = serde_json::to_string(&at_head).unwrap();
    assert!(
        !text.contains(&hidden) && !text.contains(&contradiction),
        "{text}"
    );

    // naming a commit that touched a hidden record is the same NotFound as an unknown one
    for hidden_commit in [c_hid_rel, c_contra, after_removal] {
        let r = f
            .svc
            .graph_as_of(&agent, &f.ws, &visible, &hidden_commit.to_string(), &q);
        assert!(
            matches!(r, Err(memory_core::ServiceError::NotFound)),
            "{hidden_commit}: {r:?}"
        );
    }
    let unknown = f.svc.graph_as_of(&agent, &f.ws, &visible, "999999", &q);
    assert!(matches!(unknown, Err(memory_core::ServiceError::NotFound)));
    // a commit the agent may see is answered
    let ok = f
        .svc
        .graph_as_of(&agent, &f.ws, &visible, &c_vis.to_string(), &q)
        .unwrap();
    assert!(ok.nodes.iter().all(|n| n.id != hidden));
    // while the hidden dispute is active, the owner sees `disputed`, the agent does not
    let owner_then = f
        .svc
        .graph_as_of(&f.owner, &f.ws, &visible, &c_vis2.to_string(), &q)
        .unwrap();
    assert_eq!(owner_then.nodes[0].validity, Validity::Disputed);
    let agent_then = f
        .svc
        .graph_as_of(&agent, &f.ws, &visible, &c_vis2.to_string(), &q)
        .unwrap();
    assert!(
        agent_then
            .nodes
            .iter()
            .all(|n| n.validity == Validity::Current),
        "{agent_then:?}"
    );
    // the hidden seed is NotFound, as an unknown seed is
    let r = f.svc.graph_as_of(&agent, &f.ws, &hidden, "head", &q);
    assert!(matches!(r, Err(memory_core::ServiceError::NotFound)));
}

#[test]
fn validity_is_the_validity_of_that_commit_and_exposes_no_reason() {
    use memory_core::MemoryPatch;
    use memory_core::validity::Validity;
    let f = fx();
    let support = f.memory("support");
    let dependent = f.memory("dependent");
    // a revision-bound dependency: a semantic change of the support flags the dependent
    let (_, before_flag) = {
        let w = f
            .svc
            .add_relation(
                &f.owner,
                &f.ws,
                RelationInput {
                    kind: RelationKind::DependsOn,
                    src: dependent.clone(),
                    dst: support.clone(),
                    track: Track::Revision,
                },
                None,
            )
            .unwrap();
        (w.value.id, f.head())
    };
    f.svc
        .update_memory(
            &f.owner,
            &f.ws,
            &support,
            MemoryPatch {
                expected_revision: 1,
                content: Some("changed zzsecretbody2".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let flagged = f.head();
    f.svc
        .revalidate_memory(&f.owner, &f.ws, &dependent, 1, None, None)
        .unwrap();
    let after_revalidation = f.head();
    let at = |seq: u64| {
        let v = f.graph(&dependent, &seq.to_string()).unwrap();
        v.nodes
            .iter()
            .find(|n| n.id == dependent)
            .map(|n| n.validity)
            .unwrap()
    };
    assert_eq!(at(before_flag), Validity::Current, "before the change");
    assert_eq!(
        at(flagged),
        Validity::NeedsReview,
        "at the commit that flagged it"
    );
    assert_eq!(
        at(after_revalidation),
        Validity::Current,
        "after the revalidation"
    );
    // the support is seen from the dependent's graph too, and stays current throughout
    let v = f.graph(&dependent, "head").unwrap();
    assert!(v.nodes.iter().all(|n| n.validity == Validity::Current));
    // nothing but the kind: no reason, trigger or path text in the serialized view
    let text = serde_json::to_string(&f.graph(&dependent, &flagged.to_string()).unwrap()).unwrap();
    for leak in [
        "support_changed",
        "trigger",
        "path",
        "reason",
        "zzsecretbody",
    ] {
        assert!(!text.contains(leak), "{leak}: {text}");
    }
}

#[test]
fn the_validity_as_of_query_uses_its_index() {
    let f = fx();
    let conn = rusqlite::Connection::open(f._dir.path().join("vault.db")).unwrap();
    let mut st = conn
        .prepare(&format!(
            "EXPLAIN QUERY PLAN {}",
            memory_storage::MARKS_AS_OF_SQL
        ))
        .unwrap();
    let plan: Vec<String> = st
        .query_map(rusqlite::params!["w", "m", 1i64], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let all = plan.join(" | ");
    assert!(all.contains("idx_marks_asof"), "{all}");
    assert!(!all.contains("SCAN validity_marks"), "{all}");
}

/// The dependency closure of a record as of a commit is a bounded, directed, kind-filtered
/// as-of query; no separate machinery. It is structure only and NEVER decides whether a record is
/// usable (that is the canonical dependency validity, which this view does not replace).
#[test]
fn a_dependency_closure_as_of_a_commit_ignores_later_dependencies_and_is_never_silently_cut() {
    let f = fx();
    let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(|t| f.memory(t));
    f.relate(RelationKind::DependsOn, &a, &b);
    f.relate(RelationKind::DependsOn, &b, &c);
    let (a_e, _) = f.relate(RelationKind::DependsOn, &a, &e);
    f.relate(RelationKind::RelatedTo, &a, &d); // not a dependency
    let n = f.head();
    f.relate(RelationKind::DependsOn, &c, &d); // a later dependency
    f.svc.remove_relation(&f.owner, &f.ws, &a_e, None).unwrap(); // a later removal
    let closure = |at: &str, max_nodes: usize| {
        f.svc
            .graph_as_of(
                &f.owner,
                &f.ws,
                &a,
                at,
                &GraphQuery {
                    direction: GraphDirection::Out,
                    kinds: vec![RelationKind::DependsOn],
                    max_depth: 8,
                    max_nodes,
                    max_edges: 100,
                },
            )
            .unwrap()
    };
    let ids = |v: &memory_core::graph::GraphView| {
        let mut x: Vec<String> = v.nodes.iter().map(|n| n.id.clone()).collect();
        x.sort();
        x
    };
    let mut then = vec![a.clone(), b.clone(), c.clone(), e.clone()];
    then.sort();
    assert_eq!(ids(&closure(&n.to_string(), 50)), then);
    let mut now = vec![a.clone(), b.clone(), c.clone(), d.clone()];
    now.sort();
    assert_eq!(ids(&closure("head", 50)), now);
    // a closure that does not fit says so
    let cut = closure(&n.to_string(), 2);
    assert_eq!(cut.nodes.len(), 2);
    assert!(
        cut.truncated.is_some(),
        "an incomplete closure must be flagged"
    );
}

#[test]
fn archive_and_revert_history_is_answered_per_commit() {
    let f = fx();
    let a = f.memory("a");
    let b = f.memory("b");
    f.relate(RelationKind::RelatedTo, &a, &b);
    let at = |id: &str, seq: u64| {
        let v = f
            .svc
            .graph_as_of(
                &f.owner,
                &f.ws,
                &a,
                &seq.to_string(),
                &GraphQuery::default(),
            )
            .unwrap();
        v.nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| (n.rev, n.archived))
    };
    let live = f.head();
    let archived = f
        .svc
        .archive_memory(&f.owner, &f.ws, &b, 1, None, None)
        .unwrap();
    let archived_at = archived.commit.as_ref().unwrap().seq;
    // reverting to revision 1 is a new revision that is active again
    f.svc
        .revert_memory(&f.owner, &f.ws, &b, 1, 2, true, None, None, None)
        .unwrap();
    let reverted_at = f.head();
    assert_eq!(at(&b, live), Some((1, false)));
    assert_eq!(
        at(&b, archived_at),
        Some((2, true)),
        "archived at its own commit"
    );
    assert_eq!(
        at(&b, reverted_at),
        Some((3, false)),
        "active again after the revert"
    );
    // the answer for an earlier commit does not change when later ones are made
    assert_eq!(at(&b, live), Some((1, false)));
    // the seed itself
    let seed = f
        .svc
        .graph_as_of(
            &f.owner,
            &f.ws,
            &a,
            &live.to_string(),
            &GraphQuery::default(),
        )
        .unwrap();
    assert!(!seed.nodes[0].archived);
}

#[test]
fn a_restricted_head_answer_never_exposes_the_real_commit_count() {
    use memory_core::event::Privacy;
    let f = fx();
    let visible = f.memory("visible");
    let other = f.memory("other visible");
    share(&f, &visible, Privacy::TrustedAgents);
    share(&f, &other, Privacy::TrustedAgents);
    f.relate(RelationKind::RelatedTo, &visible, &other);
    let agent = restricted_agent(&f);
    let q = GraphQuery::default();
    let view = |p: &Principal, at: &str| f.svc.graph_as_of(p, &f.ws, &visible, at, &q).unwrap();
    // `head`: no number for the restricted caller, the exact one for the owner
    assert_eq!(view(&agent, "head").as_of_seq, None);
    assert_eq!(view(&f.owner, "head").as_of_seq, Some(f.head()));
    // a visible commit the agent names itself is echoed back exactly
    let named = f
        .svc
        .log(&agent, &f.ws, None, Some(1), None)
        .unwrap()
        .items
        .first()
        .map(|c| c.commit.seq)
        .expect("the agent sees a commit");
    assert_eq!(view(&agent, &named.to_string()).as_of_seq, Some(named));
    // hidden-only commits change nothing observable in the restricted head answer
    let before = serde_json::to_value(view(&agent, "head")).unwrap();
    let h1 = f.memory("hidden one");
    let h2 = f.memory("hidden two");
    share(&f, &h1, Privacy::LocalOnly);
    share(&f, &h2, Privacy::LocalOnly);
    f.relate(RelationKind::RelatedTo, &h1, &h2);
    assert_eq!(serde_json::to_value(view(&agent, "head")).unwrap(), before);
    assert_eq!(view(&f.owner, "head").as_of_seq, Some(f.head()));
}

#[test]
fn hidden_history_beyond_any_scan_boundary_leaves_restricted_head_metadata_unchanged() {
    use memory_core::event::Privacy;
    let f = fx();
    let visible = f.memory("visible");
    share(&f, &visible, Privacy::TrustedAgents);
    let agent = restricted_agent(&f);
    let q = GraphQuery::default();
    let head = || {
        serde_json::to_value(
            f.svc
                .graph_as_of(&agent, &f.ws, &visible, "head", &q)
                .unwrap(),
        )
        .unwrap()
    };
    let before = head();
    let start = f.head();
    // more hidden commits than the 2,000 the old scan looked at (created local_only: one
    // commit each, none of them visible to the agent)
    for i in 0..2_005 {
        f.svc
            .create_memory(
                &f.owner,
                &f.ws,
                NewMemory {
                    title: format!("hidden {i}"),
                    content: "owner only".into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
    }
    assert!(f.head() >= start + 2_005);
    assert_eq!(head(), before, "the hidden activity is not observable");
    assert_eq!(head()["as_of_seq"], serde_json::Value::Null);
}

#[test]
fn a_sharing_policy_change_during_a_traversal_never_yields_a_mixed_answer() {
    use memory_core::event::Privacy;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let f = fx();
    let a = f.memory("a");
    let b = f.memory("b");
    share(&f, &a, Privacy::TrustedAgents);
    share(&f, &b, Privacy::TrustedAgents);
    f.relate(RelationKind::RelatedTo, &a, &b);
    let agent = restricted_agent(&f);
    let q = GraphQuery::default();
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    f.store.read_hook().set(Some(Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    })));
    f.svc.graph_as_of(&agent, &f.ws, &a, "head", &q).unwrap();
    let baseline = calls.swap(0, Ordering::SeqCst);
    // the sharing policy gains a revision after the first read of the next query
    let path = f._dir.path().join("vault.db");
    let (seen, ws, owner) = (calls.clone(), f.ws.clone(), f.owner.id.clone());
    f.store.read_hook().set(Some(Box::new(move || {
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute(
                "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us) SELECT ?1, MAX(rev) + 1, 'provider', 'unrelated', 'trusted', ?2, 1 FROM sharing_policy WHERE workspace_id = ?1",
                [&ws, &owner],
            )
            .unwrap();
        }
    })));
    let view = f.svc.graph_as_of(&agent, &f.ws, &a, "head", &q).unwrap();
    f.store.read_hook().set(None);
    assert!(
        calls.load(Ordering::SeqCst) > baseline,
        "the traversal was recomputed under the new revision"
    );
    assert_eq!(view.nodes.len(), 2);
}
