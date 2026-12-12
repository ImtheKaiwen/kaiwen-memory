//! WP-03 (M5-H, R-21/R-22): exact historical lexical retrieval and graph-assisted historical
//! compilation against a real vault with a known sequence of commits. Synthetic Turkish/English
//! text only. Functional, experimental evaluation: no retrieval-quality claim.

mod dense_common;
use dense_common::*;

use memory_core::context::{PackKind, Profile};
use memory_core::event::Privacy;
use memory_core::history::{Expansion, HistoryLimits};
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{CompileInput, HistoricalQuery, HistoricalSearch, NewMemory, ServiceError};

fn head(v: &Vault) -> u64 {
    v.sql_scalar(&format!(
        "SELECT commit_head FROM workspaces WHERE id = '{}'",
        v.ws
    )) as u64
}

fn q(text: &str, at: u64) -> HistoricalQuery {
    HistoricalQuery {
        query: text.into(),
        as_of: at.to_string(),
        project_id: None,
        limit: 20,
        include_historical: false,
        limits: HistoryLimits::default(),
    }
}

fn search(v: &Vault, p: &Principal, text: &str, at: &str) -> HistoricalSearch {
    let mut r = q(text, 0);
    r.as_of = at.into();
    v.svc.search_as_of(p, &v.ws, &r).unwrap()
}

fn ids(s: &HistoricalSearch) -> Vec<String> {
    s.hits.iter().map(|h| h.memory_id.clone()).collect()
}

fn input(v: &Vault, p: &Principal, query: &str) -> CompileInput {
    let s = v
        .svc
        .create_session(p, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap();
    CompileInput {
        session_id: s.id,
        query: Some(query.into()),
        project_id: Some(v.project.clone()),
        profile: Profile::Task,
        budget_tokens: None,
        max_bytes: None,
        destination: None,
        include_historical: false,
        base_context_id: None,
    }
}

#[test]
fn content_updates_creation_archive_and_revert_are_answered_per_commit() {
    let v = Vault::new();
    v.add("kettle", "kettle and tea");
    let before_creation = head(&v);
    let fener = v.add("fener", "Fener lambası yağ ile yanar");
    let created = head(&v);
    v.revise(&fener, "Fener lambası gaz ile yanar");
    let revised = head(&v);
    // the old text is found at the old commit only, with the old revision
    let old = search(&v, &v.owner, "yağ", &created.to_string());
    assert_eq!(ids(&old), vec![fener.clone()]);
    assert_eq!(old.hits[0].rev, 1);
    assert!(old.hits[0].content.contains("yağ"));
    assert!(
        search(&v, &v.owner, "yağ", &revised.to_string())
            .hits
            .is_empty()
    );
    let new = search(&v, &v.owner, "gaz", "head");
    assert_eq!(
        (new.hits[0].rev, new.hits[0].content.contains("gaz")),
        (2, true)
    );
    // before creation: absent (not an error); after archival: absent; after revert: back
    assert!(
        search(&v, &v.owner, "fener", &before_creation.to_string())
            .hits
            .is_empty()
    );
    v.archive(&fener);
    let archived = head(&v);
    assert!(
        search(&v, &v.owner, "fener", &archived.to_string())
            .hits
            .is_empty()
    );
    v.svc
        .revert_memory(&v.owner, &v.ws, &fener, 2, 3, true, None, None, None)
        .unwrap();
    let reverted = search(&v, &v.owner, "fener", "head");
    assert_eq!(ids(&reverted), vec![fener.clone()]);
    assert_eq!(reverted.hits[0].rev, 4, "the revert is a new revision");
    // the earlier commits are unchanged by everything that came later
    assert_eq!(search(&v, &v.owner, "yağ", &created.to_string()), old);
}

#[test]
fn at_the_head_the_historical_ranking_equals_the_present_ranking_exactly() {
    let v = Vault::new();
    for (t, b) in [
        ("lighthouse", "The lighthouse lantern was refilled with oil"),
        ("lantern", "lantern lantern harbour"),
        ("fener", "Fener lambası yağ ile dolduruldu"),
        ("harbour", "harbour wall and lantern storage"),
        ("tea", "Çay demleme tarifi"),
        ("oil", "oil storm lantern"),
    ] {
        v.add(t, b);
    }
    for query in [
        "lantern",
        "lantern oil",
        "harbour wall",
        "yağ",
        "\"lantern harbour\"",
    ] {
        let present = v
            .svc
            .search(&v.owner, &v.ws, query, None, Some(50), None)
            .unwrap();
        let past = search(&v, &v.owner, query, "head");
        let a: Vec<(String, f64)> = present
            .items
            .iter()
            .map(|h| (h.record.id.clone(), h.score))
            .collect();
        let b: Vec<(String, f64)> = past
            .hits
            .iter()
            .map(|h| (h.memory_id.clone(), h.score))
            .collect();
        assert_eq!(a.len(), b.len(), "{query}");
        for ((ia, sa), (ib, sb)) in a.iter().zip(&b) {
            assert_eq!(ia, ib, "{query}: same order");
            assert!((sa - sb).abs() < 1e-9, "{query}: {sa} vs {sb}");
        }
    }
}

#[test]
fn dependency_eligibility_follows_the_support_at_each_commit() {
    let v = Vault::new();
    let support = v.add("tide table", "high water at noon");
    let dependent = v.add("schedule", "lantern schedule follows the tide");
    v.relate(RelationKind::DependsOn, &dependent, &support);
    let supported = head(&v);
    v.archive(&support);
    let unsupported = head(&v);
    assert_eq!(
        ids(&search(&v, &v.owner, "lantern", &supported.to_string())),
        vec![dependent.clone()]
    );
    assert!(
        search(&v, &v.owner, "lantern", &unsupported.to_string())
            .hits
            .is_empty(),
        "a record whose support was archived is not usable at that commit"
    );
}

#[test]
fn a_restricted_reader_never_sees_or_is_influenced_by_hidden_records() {
    let v = Vault::new();
    let visible = v.add("visible", "lantern harbour visible");
    v.add("other", "kettle");
    let before = search(&v, &v.agent, "lantern", "head");
    assert_eq!(ids(&before), vec![visible.clone()]);
    assert_eq!(before.as_of_seq, None, "no number for head");
    // a hidden record matching far better: no change in order, scores or universe
    let hidden = v.add_to(
        &v.ws,
        Some(&v.project.clone()),
        "hidden",
        "lantern lantern lantern harbour",
        false,
    );
    let after = search(&v, &v.agent, "lantern", "head");
    assert_eq!(after, before);
    assert!(ids(&search(&v, &v.owner, "lantern", "head")).contains(&hidden));
    // a visible record resting on a hidden support is not usable, and nothing names the support
    let rests = v.add("rests", "lantern rests on hidden");
    v.relate(RelationKind::DependsOn, &rests, &hidden);
    let s = search(&v, &v.agent, "lantern", "head");
    assert!(!ids(&s).contains(&rests));
    assert!(!serde_json::to_string(&s).unwrap().contains(&hidden));
    assert!(ids(&search(&v, &v.owner, "lantern", "head")).contains(&rests));
    // a hidden commit and an unknown one are the same NotFound for the agent
    let hidden_commit = head(&v);
    let e1 = v
        .svc
        .search_as_of(&v.agent, &v.ws, &q("lantern", hidden_commit))
        .unwrap_err();
    let e2 = v
        .svc
        .search_as_of(&v.agent, &v.ws, &q("lantern", 999_999))
        .unwrap_err();
    assert!(matches!(e1, ServiceError::NotFound) && matches!(e2, ServiceError::NotFound));
}

#[test]
fn redaction_reaches_every_historical_query() {
    let v = Vault::new();
    let secret = v.add("secret", "zebra-marker lantern");
    let at = head(&v);
    assert_eq!(
        ids(&search(&v, &v.owner, "lantern", &at.to_string())),
        vec![secret.clone()]
    );
    v.redact(&secret);
    for when in [at.to_string(), "head".to_string()] {
        let s = search(&v, &v.owner, "lantern", &when);
        assert!(s.hits.is_empty(), "{when}");
        assert!(!serde_json::to_string(&s).unwrap().contains("zebra"));
        // not even as an emptied placeholder: its existence is not a search result
        assert!(
            search(&v, &v.owner, "redacted", &when).hits.is_empty(),
            "{when}"
        );
    }
}

#[test]
fn oversized_snapshots_are_refused_never_truncated() {
    let v = Vault::new();
    for i in 0..5 {
        v.add(&format!("r{i}"), "lantern");
    }
    let mut r = q("lantern", head(&v));
    r.limits = HistoryLimits {
        max_records: 3,
        max_relations: 100,
    };
    match v.svc.search_as_of(&v.owner, &v.ws, &r) {
        Err(ServiceError::Blocked { code, .. }) => assert_eq!(code, "HISTORY_LIMIT_EXCEEDED"),
        other => panic!("{other:?}"),
    }
    r.limits.max_records = 5;
    assert_eq!(v.svc.search_as_of(&v.owner, &v.ws, &r).unwrap().ranked, 5);
}

fn expansion(depth: usize, nodes: usize) -> Expansion {
    Expansion {
        depth,
        max_nodes: nodes,
        ..Default::default()
    }
}

#[test]
fn graph_expansion_follows_the_snapshot_handles_cycles_and_reports_limits() {
    let v = Vault::new();
    let seed = v.add("seed", "lantern seed");
    let x = v.add("x", "kettle x");
    let y = v.add("y", "kettle y");
    let z = v.add("z", "kettle z");
    v.relate(RelationKind::RelatedTo, &seed, &x);
    let only_x = head(&v);
    v.relate(RelationKind::RelatedTo, &x, &y);
    v.relate(RelationKind::RelatedTo, &y, &z);
    v.relate(RelationKind::RelatedTo, &z, &x); // a cycle
    let compile = |at: &str, e: Option<&Expansion>| {
        v.svc
            .compile_context_as_of(
                &v.owner,
                &v.ws,
                input(&v, &v.owner, "lantern"),
                at,
                e,
                &HistoryLimits::default(),
            )
            .unwrap()
    };
    let reasons = |c: &memory_core::Compiled| {
        c.receipt
            .items
            .iter()
            .map(|i| (i.memory_id.clone(), i.reason.clone()))
            .collect::<Vec<_>>()
    };
    // without expansion: the lexical hit only
    assert_eq!(compile("head", None).receipt.items.len(), 1);
    // at the early commit only x was related
    let early = compile(&only_x.to_string(), Some(&expansion(3, 20)));
    assert_eq!(
        reasons(&early),
        vec![
            (seed.clone(), "query_match".to_string()),
            (x.clone(), "graph_neighbor".to_string())
        ]
    );
    // at the head the cycle is walked once, deterministically
    let now = compile("head", Some(&expansion(3, 20)));
    let again = compile("head", Some(&expansion(3, 20)));
    assert_eq!(now.text, again.text);
    let got: Vec<String> = now
        .receipt
        .items
        .iter()
        .map(|i| i.memory_id.clone())
        .collect();
    assert_eq!(got.len(), 4, "{got:?}");
    assert!(got.contains(&z));
    let b = now.receipt.retrieval.clone().unwrap();
    assert_eq!(
        (b.strategy.as_str(), b.dense.as_str()),
        ("historical", "unavailable")
    );
    assert_eq!(b.snapshot_seq, Some(head(&v)));
    assert!(now.receipt.complete);
    // a node limit is reported and makes the package incomplete
    let cut = compile("head", Some(&expansion(3, 1)));
    assert!(
        cut.receipt
            .retrieval
            .unwrap()
            .expansion
            .unwrap()
            .contains("truncated=max_nodes")
    );
    assert!(!cut.receipt.complete);
    assert_eq!(cut.receipt.items.len(), 2);
}

#[test]
fn a_historical_package_uses_the_revisions_of_its_commit_and_replays_exactly() {
    let v = Vault::new();
    let fener = v.add("fener", "Fener lambası yağ ile yanar");
    let pinned = v
        .svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                project_id: Some(v.project.clone()),
                title: "kural".into(),
                content: "Liman kaydına atıf yap".into(),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    let at = head(&v);
    v.revise(&fener, "Fener lambası gaz ile yanar");
    let c = v
        .svc
        .compile_context_as_of(
            &v.owner,
            &v.ws,
            input(&v, &v.owner, "fener"),
            &at.to_string(),
            None,
            &HistoryLimits::default(),
        )
        .unwrap();
    assert_eq!(c.receipt.kind, PackKind::Full);
    assert!(
        c.text.contains("yağ") && !c.text.contains("gaz"),
        "{}",
        c.text
    );
    let item = c
        .receipt
        .items
        .iter()
        .find(|i| i.memory_id == fener)
        .unwrap();
    assert_eq!(item.rev, 1);
    assert!(
        c.receipt
            .items
            .iter()
            .any(|i| i.memory_id == pinned && i.mandatory)
    );
    let replay = v
        .svc
        .replay_context(&v.owner, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(replay.text, c.text);
    // a delta is refused for a historical package
    let mut with_base = input(&v, &v.owner, "fener");
    with_base.base_context_id = Some(c.receipt.id.clone());
    assert!(
        v.svc
            .compile_context_as_of(
                &v.owner,
                &v.ws,
                with_base,
                "head",
                None,
                &HistoryLimits::default()
            )
            .is_err()
    );
    // a restricted agent compiles the same commit without the hidden pinned record's content
    let agent_c = v.svc.compile_context_as_of(
        &v.agent,
        &v.ws,
        input(&v, &v.agent, "fener"),
        "head",
        None,
        &HistoryLimits::default(),
    );
    if let Ok(ac) = agent_c {
        assert!(
            ac.receipt.items.iter().all(|i| i.memory_id != pinned) || {
                // the pinned record was created by the owner without a label: local only
                v.svc
                    .sharing_policy(&v.owner, &v.ws)
                    .unwrap()
                    .label(&pinned)
                    != Privacy::LocalOnly
            }
        );
    }
}

/// A small ablation harness: the same synthetic queries with and without graph expansion at one
/// commit. Labels are synthetic and written with the vault; the numbers are reported, not judged.
#[test]
fn graph_ablation_harness_reports_both_arms() {
    let v = Vault::new();
    let lamp = v.add("lantern", "lantern maintenance log");
    let oil = v.add("oil supply", "monthly delivery schedule");
    let tide = v.add("tide table", "high water times");
    let tea = v.add("tea", "Çay demleme tarifi");
    v.relate(RelationKind::RelatedTo, &lamp, &oil);
    v.relate(RelationKind::RelatedTo, &oil, &tide);
    // (query, the records labelled relevant)
    let cases: Vec<(&str, Vec<String>)> = vec![
        ("lantern", vec![lamp.clone(), oil.clone()]),
        ("tide", vec![tide.clone()]),
        ("çay", vec![tea.clone()]),
    ];
    let recall = |e: Option<&Expansion>| -> Vec<f64> {
        cases
            .iter()
            .map(|(query, relevant)| {
                let c = v
                    .svc
                    .compile_context_as_of(
                        &v.owner,
                        &v.ws,
                        input(&v, &v.owner, query),
                        "head",
                        e,
                        &HistoryLimits::default(),
                    )
                    .unwrap();
                let got: Vec<&str> = c
                    .receipt
                    .items
                    .iter()
                    .map(|i| i.memory_id.as_str())
                    .collect();
                relevant
                    .iter()
                    .filter(|r| got.contains(&r.as_str()))
                    .count() as f64
                    / relevant.len() as f64
            })
            .collect()
    };
    let lexical = recall(None);
    let graph = recall(Some(&expansion(1, 20)));
    eprintln!("WP03 ablation (synthetic, 3 queries) recall lexical={lexical:?} graph={graph:?}");
    assert_eq!(lexical.len(), graph.len());
    // the harness is deterministic
    assert_eq!(recall(Some(&expansion(1, 20))), graph);
}

#[test]
fn a_policy_change_during_a_historical_read_is_never_mixed_into_the_answer() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let v = Vault::new();
    let a = v.add("a", "lantern alpha");
    v.add("b", "lantern beta");
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let (seen, path, ws, owner) = (
        calls.clone(),
        v.dir.path().join("vault.db"),
        v.ws.clone(),
        v.owner.id.clone(),
    );
    // after the first snapshot, before its validity check: the agent loses access to `a`
    let target = a.clone();
    v.store.read_hook().set(Some(Box::new(move || {
        if seen.fetch_add(1, Ordering::SeqCst) == 1 {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute(
                "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
                 SELECT ?1, MAX(rev) + 1, 'label', ?2, 'local_only', ?3, 1 FROM sharing_policy WHERE workspace_id = ?1",
                [&ws, &target, &owner],
            )
            .unwrap();
        }
    })));
    let s = search(&v, &v.agent, "lantern", "head");
    v.store.read_hook().set(None);
    assert!(
        calls.load(Ordering::SeqCst) >= 4,
        "the read was taken again"
    );
    assert!(
        !ids(&s).contains(&a),
        "the narrowed record is not returned: {:?}",
        ids(&s)
    );
    assert_eq!(s.hits.len(), 1);
}

#[test]
fn the_historical_snapshot_queries_use_indexes() {
    let v = Vault::new();
    v.add("a", "lantern");
    let c = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
    for (name, sql) in [
        ("records", memory_storage::history_sql::RECORDS_AS_OF_SQL),
        (
            "relations",
            memory_storage::history_sql::RELATIONS_AS_OF_SQL,
        ),
        ("marks", memory_storage::history_sql::MARKS_AT_SQL),
    ] {
        let mut st = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let plan: Vec<String> = st
            .query_map(rusqlite::params![v.ws, 1i64], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        eprintln!("WP03 plan {name}: {plan:?}");
        assert!(
            plan.iter()
                .all(|l| !l.starts_with("SCAN ") || l.contains("USING")),
            "{name}: {plan:?}"
        );
    }
}

// ------------------------------------------------------------- review findings

#[test]
fn a_restricted_reader_cannot_count_hidden_records_through_the_limits() {
    let v = Vault::new();
    v.add("visible", "lantern visible");
    for i in 0..6 {
        v.add_to(
            &v.ws,
            Some(&v.project.clone()),
            &format!("h{i}"),
            "hidden",
            false,
        );
    }
    let mut r = q("lantern", head(&v));
    r.as_of = "head".into();
    // the agent sees one record: a limit of 1 is not exceeded, however many are hidden
    r.limits = HistoryLimits {
        max_records: 1,
        max_relations: 0,
    };
    let s = v.svc.search_as_of(&v.agent, &v.ws, &r).unwrap();
    assert_eq!(s.hits.len(), 1);
    // the owner sees all seven: refused
    assert!(matches!(
        v.svc.search_as_of(&v.owner, &v.ws, &r),
        Err(ServiceError::Blocked { .. })
    ));
}

#[test]
fn a_restricted_historical_receipt_carries_no_head_number() {
    let v = Vault::new();
    v.add("lamp", "lantern lamp");
    let compile = |p: &Principal| {
        v.svc
            .compile_context_as_of(
                p,
                &v.ws,
                input(&v, p, "lantern"),
                "head",
                None,
                &HistoryLimits::default(),
            )
            .unwrap()
    };
    let a = compile(&v.agent);
    // the internal identity is exact; what the caller is told is withheld, not replaced
    assert_eq!(a.receipt.head_seq, head(&v));
    assert_eq!(a.commit_seq, None);
    assert_eq!(a.receipt.retrieval.unwrap().snapshot_seq, None);
    let o = compile(&v.owner);
    assert_eq!(o.receipt.head_seq, head(&v));
    assert_eq!(o.commit_seq, Some(head(&v)));
    assert_eq!(o.receipt.retrieval.unwrap().snapshot_seq, Some(head(&v)));
}

#[test]
fn a_visible_pinned_record_without_its_support_is_reported_not_silently_dropped() {
    let v = Vault::new();
    let support = v.add("support", "tide table");
    let pinned = v
        .svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                project_id: Some(v.project.clone()),
                title: "rule".into(),
                content: "always follow the tide table".into(),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    v.relate(RelationKind::DependsOn, &pinned, &support);
    v.archive(&support);
    let c = v
        .svc
        .compile_context_as_of(
            &v.owner,
            &v.ws,
            input(&v, &v.owner, "lantern"),
            "head",
            None,
            &HistoryLimits::default(),
        )
        .unwrap();
    assert!(c.receipt.items.iter().all(|i| i.memory_id != pinned));
    assert!(
        !c.receipt.complete,
        "a missing mandatory record makes the package incomplete"
    );
    assert!(
        c.receipt.exclusions.iter().any(|e| e.memory_id == pinned),
        "{:?}",
        c.receipt.exclusions
    );
}

#[test]
fn a_project_filter_keeps_records_that_rest_on_a_shared_support() {
    let v = Vault::new();
    let shared = v.add_to(&v.ws, None, "shared", "workspace wide tide table", true);
    let local = v.add("local", "lantern schedule");
    v.relate(RelationKind::DependsOn, &local, &shared);
    let mut r = q("lantern", head(&v));
    r.project_id = Some(v.project.clone());
    let s = v.svc.search_as_of(&v.owner, &v.ws, &r).unwrap();
    assert_eq!(ids(&s), vec![local]);
}

// ------------------------------------------------------------- remaining WP-03 cases

#[test]
fn supersession_contradiction_and_relation_removal_are_answered_per_commit() {
    let v = Vault::new();
    let old = v.add("old rule", "lantern rule one");
    let new = v.add("new rule", "kettle rule two");
    let a = v.add("claim a", "compass claim");
    let b = v.add("claim b", "kettle counterclaim");
    let before = head(&v).to_string();
    v.relate(RelationKind::Supersedes, &new, &old);
    v.relate(RelationKind::Contradicts, &b, &a);
    let after = head(&v).to_string();
    // before: both usable; after: neither, unless history is asked for, and then labelled
    assert_eq!(
        ids(&search(&v, &v.owner, "lantern", &before)),
        vec![old.clone()]
    );
    assert_eq!(
        ids(&search(&v, &v.owner, "compass", &before)),
        vec![a.clone()]
    );
    assert!(search(&v, &v.owner, "lantern", &after).hits.is_empty());
    assert!(search(&v, &v.owner, "compass", &after).hits.is_empty());
    for (text, id, validity) in [
        ("lantern", &old, memory_core::validity::Validity::Superseded),
        ("compass", &a, memory_core::validity::Validity::Disputed),
    ] {
        let mut r = q(text, head(&v));
        r.include_historical = true;
        let s = v.svc.search_as_of(&v.owner, &v.ws, &r).unwrap();
        assert_eq!(ids(&s), vec![id.clone()]);
        assert_eq!(s.hits[0].validity, validity);
    }
    // a dependency on a hidden support blocks the record only while the relation exists
    let hidden = v.add_to(
        &v.ws,
        Some(&v.project.clone()),
        "hidden",
        "owner only",
        false,
    );
    let rests = v.add("rests", "harbour note");
    let rel = v
        .svc
        .add_relation(
            &v.owner,
            &v.ws,
            memory_core::RelationInput {
                kind: RelationKind::DependsOn,
                src: rests.clone(),
                dst: hidden.clone(),
                track: memory_core::Track::Identity,
            },
            None,
        )
        .unwrap()
        .value
        .id;
    assert!(search(&v, &v.agent, "harbour", "head").hits.is_empty());
    let with_relation = head(&v).to_string();
    v.svc.remove_relation(&v.owner, &v.ws, &rel, None).unwrap();
    assert_eq!(
        ids(&search(&v, &v.agent, "harbour", "head")),
        vec![rests.clone()]
    );
    // the owner may use it at both commits (it sees the support)
    assert_eq!(
        ids(&search(&v, &v.owner, "harbour", &with_relation)),
        vec![rests]
    );
}

#[test]
fn a_revision_bound_and_an_identity_bound_dependency_differ_after_the_support_changes() {
    let v = Vault::new();
    let support = v.add("support", "tide table one");
    let bound = v.add("bound", "lantern bound");
    let loose = v.add("loose", "lantern loose");
    v.relate(RelationKind::DependsOn, &bound, &support); // to the revision
    v.svc
        .add_relation(
            &v.owner,
            &v.ws,
            memory_core::RelationInput {
                kind: RelationKind::DependsOn,
                src: loose.clone(),
                dst: support.clone(),
                track: memory_core::Track::Identity,
            },
            None,
        )
        .unwrap();
    let before = head(&v).to_string();
    v.revise(&support, "tide table two");
    let mut both = vec![bound.clone(), loose.clone()];
    both.sort();
    let mut was = ids(&search(&v, &v.owner, "lantern", &before));
    was.sort();
    assert_eq!(was, both);
    // what the present search says about the same head is the reference
    let present: Vec<String> = v
        .svc
        .search(&v.owner, &v.ws, "lantern", None, Some(50), None)
        .unwrap()
        .items
        .iter()
        .map(|h| h.record.id.clone())
        .collect();
    let now = ids(&search(&v, &v.owner, "lantern", "head"));
    assert_eq!(now, present);
    assert!(
        !now.contains(&bound),
        "the revision it was bound to is gone"
    );
}

#[test]
fn concurrent_writes_never_change_the_answer_for_an_earlier_commit() {
    let v = Vault::new();
    let a = v.add("a", "lantern first text");
    let b = v.add("b", "lantern second");
    v.relate(RelationKind::RelatedTo, &a, &b);
    let at = head(&v).to_string();
    let want = search(&v, &v.owner, "lantern", &at);
    std::thread::scope(|s| {
        let writer = s.spawn(|| {
            for i in 0..15 {
                v.revise(&a, &format!("lantern rewritten {i}"));
                // not shared: a label would move the policy revision, and a policy that keeps
                // moving is (rightly) answered with POLICY_CHANGING, not with a result
                v.add_to(
                    &v.ws,
                    Some(&v.project),
                    &format!("new {i}"),
                    "lantern lantern lantern",
                    false,
                );
            }
        });
        while !writer.is_finished() {
            assert_eq!(search(&v, &v.owner, "lantern", &at), want);
        }
        writer.join().unwrap();
    });
    assert_eq!(search(&v, &v.owner, "lantern", &at), want);
}

/// Runs `sql` once, at the `nth` historical read (0: before the snapshot, 1: between the
/// snapshot and its re-check), and returns the agent's answer and how many reads ran.
fn raced(
    v: &Vault,
    nth: usize,
    sql: Vec<String>,
) -> (Result<HistoricalSearch, ServiceError>, usize) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let (seen, path) = (calls.clone(), v.dir.path().join("vault.db"));
    v.store.read_hook().set(Some(Box::new(move || {
        if seen.fetch_add(1, Ordering::SeqCst) == nth {
            let c = rusqlite::Connection::open(&path).unwrap();
            for x in &sql {
                c.execute(x, []).unwrap();
            }
        }
    })));
    let mut r = q("lantern", 0);
    r.as_of = "head".into();
    let out = v.svc.search_as_of(&v.agent, &v.ws, &r);
    v.store.read_hook().set(None);
    (out, calls.load(Ordering::SeqCst))
}

#[test]
fn a_redaction_or_a_revocation_during_the_read_wins() {
    let v = Vault::new();
    let gone = v.add("gone", "lantern zebra-marker");
    let stays = v.add("stays", "lantern stays");
    // a redaction target appears after the snapshot (the text was already read): read again
    let (s, calls) = raced(
        &v,
        1,
        vec![
            format!(
                "INSERT INTO redactions(id, workspace_id, redacted_by, at_us, state, spec_json) VALUES ('red_race', '{}', '{}', 1, 'applying', '{{}}')",
                v.ws, v.owner.id
            ),
            format!(
                "INSERT INTO redaction_targets(redaction_id, workspace_id, kind, ref) VALUES ('red_race', '{}', 'memory', '{gone}')",
                v.ws
            ),
        ],
    );
    let s = s.unwrap();
    assert!(calls >= 4, "the read was taken again: {calls}");
    assert_eq!(ids(&s), vec![stays]);
    assert!(!serde_json::to_string(&s).unwrap().contains("zebra"));
    // the grant is withdrawn while the snapshot is read: no answer at all
    let (denied, _) = raced(
        &v,
        0,
        vec![format!(
            "UPDATE grants SET can_read = 0, can_write = 0 WHERE workspace_id = '{}' AND principal_id = '{}'",
            v.ws, v.agent.id
        )],
    );
    assert!(denied.is_err());
}
