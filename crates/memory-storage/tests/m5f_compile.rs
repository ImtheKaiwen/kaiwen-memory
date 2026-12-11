//! P1: the experimental hybrid path of the Context Compiler, against the real store and service.
//! Synthetic text and the deterministic fake embedder (no linguistic meaning): these tests are
//! about eligibility, one snapshot, mandatory and dependency handling, provenance, fallback,
//! delta compatibility and replay, not about retrieval quality.

mod dense_common;
use dense_common::*;

use memory_core::abstention::KeepAll;
use memory_core::context::{DeliveryState, PackKind, Profile};
use memory_core::dense::{FakeQueryEmbedder, QueryEmbedder};
use memory_core::event::Privacy;
use memory_core::index::{EmbedError, SpaceSpec};
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{
    CompileInput, Compiled, DenseOnly, FusionOptions, FusionRule, HybridCompile, NewMemory,
    OnIncompleteIndex,
};
use std::time::Duration;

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

fn hybrid<'a>(e: &'a dyn QueryEmbedder, dense_only: DenseOnly) -> HybridCompile<'a> {
    HybridCompile {
        embedder: e,
        options: FusionOptions {
            identifier_protection: false,
            ..Default::default()
        },
        dense_only,
        qualification: &KeepAll,
    }
}

fn run(v: &Vault, p: &Principal, query: &str, h: &HybridCompile) -> Compiled {
    v.svc
        .compile_context_hybrid(p, &v.ws, input(v, p, query), h)
        .unwrap()
}

fn ids(c: &Compiled) -> Vec<String> {
    c.receipt
        .items
        .iter()
        .map(|i| i.memory_id.clone())
        .collect()
}

const RECORDS: &[(&str, &str)] = &[
    ("r0", "lantern harbour compass"),
    ("r1", "lantern harbour"),
    ("r2", "the compass was repaired last spring"),
    ("r3", "kettle and tea"),
    ("r4", "harbour wall"),
    ("r5", "an unrelated note about ledgers"),
];

fn filled() -> Vault {
    let v = Vault::new();
    for (t, b) in RECORDS {
        v.add(t, b);
    }
    v.index();
    v
}

#[test]
fn the_lexical_compiler_is_unchanged_and_carries_no_retrieval_block() {
    let v = filled();
    let c = v
        .svc
        .compile_context(&v.owner, &v.ws, input(&v, &v.owner, QUERY))
        .unwrap();
    assert!(c.receipt.retrieval.is_none());
    assert!(c.receipt.items.iter().all(|i| i.provenance.is_none()));
}

#[test]
fn a_hybrid_compilation_delivers_fused_candidates_and_records_provenance_not_scores() {
    let v = filled();
    let c = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    let block = c.receipt.retrieval.clone().expect("a retrieval block");
    assert_eq!(block.strategy, "fused");
    assert_eq!(block.rule, "plain-1");
    assert_eq!(block.dense, "used");
    assert_eq!(block.dense_complete, Some(true));
    assert_eq!(block.abstained, Some(false));
    assert_eq!(block.used_space.as_deref(), Some(v.space_id().as_str()));
    assert!(!c.receipt.items.is_empty());
    for i in &c.receipt.items {
        let p = i.provenance.expect("an optional record carries its ranks");
        assert!(p.lexical_rank.is_some() && p.lexical_counted, "{i:?}");
    }
    // no query text, score or vector is stored anywhere in the receipt
    let json = serde_json::to_string(&c.receipt).unwrap();
    assert!(!json.contains(QUERY) && !json.contains("score"), "{json}");
    // the dense-only record (a nearest neighbour with no lexical match) is not delivered
    assert!(!c.text.contains("kettle and tea"), "{}", c.text);
    // the receipt can be read back with the same block
    let back = v
        .svc
        .inspect_receipt(&v.owner, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(back.receipt.retrieval, c.receipt.retrieval);
    assert!(back.receipt.items.iter().all(|i| i.provenance.is_some()));
}

#[test]
fn a_dense_only_candidate_enters_only_when_the_synthetic_strategy_says_so() {
    let v = filled();
    let excluded = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    let included = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Include));
    assert!(!excluded.text.contains("kettle and tea"));
    assert!(
        included.text.contains("kettle and tea"),
        "{}",
        included.text
    );
    let dense_only: Vec<_> = included
        .receipt
        .items
        .iter()
        .filter(|i| i.provenance.is_some_and(|p| p.lexical_rank.is_none()))
        .collect();
    assert!(!dense_only.is_empty());
}

#[test]
fn hidden_records_change_no_ranking_selection_budget_or_abstention() {
    // two vaults with identical visible records; one also holds many hidden (local_only) records
    // that match the query better than anything visible
    let plain = filled();
    let with_hidden = filled();
    for i in 0..8 {
        with_hidden.add_to(
            &with_hidden.ws,
            Some(&with_hidden.project.clone()),
            &format!("hidden {i}"),
            "lantern harbour compass lantern harbour compass",
            false,
        );
    }
    with_hidden.index();
    let a = run(
        &plain,
        &plain.agent,
        QUERY,
        &hybrid(&plain.query, DenseOnly::Include),
    );
    let b = run(
        &with_hidden,
        &with_hidden.agent,
        QUERY,
        &hybrid(&with_hidden.query, DenseOnly::Include),
    );
    let shape = |c: &Compiled, v: &Vault| {
        let mut out = c.receipt.items.clone();
        // ids differ between vaults; compare by title order and provenance
        out.iter_mut().for_each(|i| {
            i.memory_id = v
                .svc
                .get_memory(&v.owner, &v.ws, &i.memory_id)
                .unwrap()
                .body
                .title;
            i.label.clear();
        });
        (
            out,
            c.receipt.retrieval.clone(),
            c.receipt.complete,
            c.text.len(),
        )
    };
    let (sa, sb) = (shape(&a, &plain), shape(&b, &with_hidden));
    assert_eq!(sa.0, sb.0, "items, order and provenance");
    assert_eq!(sa.1, sb.1, "the retrieval block, including abstention");
    assert_eq!(sa.2, sb.2);
    assert!(!b.text.contains("hidden"), "{}", b.text);
    // the receipt's exclusions never name a hidden record
    assert!(b.receipt.exclusions.iter().all(|e| {
        with_hidden
            .svc
            .get_memory(&with_hidden.owner, &with_hidden.ws, &e.memory_id)
            .map(|m| !m.body.title.starts_with("hidden"))
            .unwrap_or(true)
    }));
}

#[test]
fn mandatory_and_dependency_records_do_not_depend_on_retrieval() {
    let v = filled();
    let pinned = v
        .svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                project_id: Some(v.project.clone()),
                title: "pinned rule".into(),
                content: "zzqx wholly unrelated to the query".into(),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    v.svc
        .set_sharing(&v.owner, &v.ws, &pinned, Privacy::Shareable)
        .unwrap();
    let support = v.add("support", "qqzz base fact nobody asked about");
    let top = v.add("topic", "lantern harbour compass depends on a base");
    v.relate(RelationKind::DependsOn, &top, &support);
    v.index();
    let c = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    let by = |id: &str| c.receipt.items.iter().find(|i| i.memory_id == id).cloned();
    let m = by(&pinned).expect("pinned is delivered whatever the query");
    assert!(m.mandatory && m.provenance.is_none());
    let s = by(&support).expect("a support comes with the record that needs it");
    assert!(s.reason.starts_with("dependency_of:") && s.provenance.is_none());
    assert!(by(&top).unwrap().provenance.is_some());
    // a query that nothing matches abstains, and the mandatory record is still there
    let none = run(
        &v,
        &v.owner,
        "zzzzzz",
        &hybrid(&v.query, DenseOnly::Exclude),
    );
    let block = none.receipt.retrieval.clone().unwrap();
    assert_eq!(block.abstained, Some(true));
    assert_eq!(ids(&none), vec![pinned.clone()], "{:?}", none.receipt.items);
    assert!(none.receipt.items[0].mandatory);
}

struct Failing(FakeQueryEmbedder);
impl QueryEmbedder for Failing {
    fn space(&self) -> &SpaceSpec {
        self.0.space()
    }
    fn embed_query(&self, _: &str, _: Duration) -> Result<Vec<f32>, EmbedError> {
        Err(EmbedError {
            code: "inference_busy",
            retryable: true,
        })
    }
}

#[test]
fn an_unavailable_dense_channel_gives_the_lexical_package_and_says_so() {
    let v = filled();
    let lexical = v
        .svc
        .compile_context(&v.owner, &v.ws, input(&v, &v.owner, QUERY))
        .unwrap();
    let failing = Failing(FakeQueryEmbedder(v.embedder.clone()));
    let c = run(&v, &v.owner, QUERY, &hybrid(&failing, DenseOnly::Exclude));
    let b = c.receipt.retrieval.clone().unwrap();
    assert_eq!(
        (b.dense.as_str(), b.fallback_reason.as_deref()),
        ("unavailable", Some("inference_busy"))
    );
    assert_eq!(b.dense_complete, Some(false));
    assert_eq!(
        ids(&c),
        ids(&lexical),
        "the lexical order, not an abstention"
    );
    assert!(c.receipt.items.iter().all(|i| i.provenance.is_none()));
    // an incomplete index is refused the same way under the default policy
    let id = v.add("late", "lantern late arrival");
    let _ = id; // not indexed: the dense channel is incomplete
    let late = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    let lb = late.receipt.retrieval.unwrap();
    assert_eq!(lb.dense, "incomplete_refused");
    assert_eq!(
        lb.fallback_reason.as_deref(),
        Some("dense_index_incomplete")
    );
}

#[test]
fn a_changed_retrieval_gives_a_full_package_with_retrieval_changed() {
    let v = filled();
    let s = v
        .svc
        .create_session(&v.owner, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap();
    let mk = |base: Option<String>| CompileInput {
        session_id: s.id.clone(),
        base_context_id: base,
        ..input_for(&v, &s.id)
    };
    let fused = hybrid(&v.query, DenseOnly::Exclude);
    let base = v
        .svc
        .compile_context_hybrid(&v.owner, &v.ws, mk(None), &fused)
        .unwrap();
    for state in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
        v.svc
            .report_delivery(&v.owner, &v.ws, &base.receipt.id, state)
            .unwrap();
    }
    // the same retrieval: a delta
    let same = v
        .svc
        .compile_context_hybrid(&v.owner, &v.ws, mk(Some(base.receipt.id.clone())), &fused)
        .unwrap();
    assert_eq!(
        same.receipt.kind,
        PackKind::Delta,
        "{:?}",
        same.receipt.fallback_reason
    );
    // the lexical compiler, a channel that failed, another rule: each a full package
    let lexical = v
        .svc
        .compile_context(&v.owner, &v.ws, mk(Some(base.receipt.id.clone())))
        .unwrap();
    assert_eq!(lexical.receipt.kind, PackKind::Full);
    assert_eq!(
        lexical.receipt.fallback_reason.as_deref(),
        Some("retrieval_changed")
    );
    let failing = Failing(FakeQueryEmbedder(v.embedder.clone()));
    let down = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(Some(base.receipt.id.clone())),
            &hybrid(&failing, DenseOnly::Exclude),
        )
        .unwrap();
    assert_eq!(
        down.receipt.fallback_reason.as_deref(),
        Some("retrieval_changed")
    );
    let evidence = HybridCompile {
        options: FusionOptions {
            rule: FusionRule::LexicalEvidence,
            on_incomplete: OnIncompleteIndex::LexicalOnly,
            identifier_protection: false,
            ..Default::default()
        },
        ..hybrid(&v.query, DenseOnly::Exclude)
    };
    let other = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(Some(base.receipt.id.clone())),
            &evidence,
        )
        .unwrap();
    assert_eq!(
        other.receipt.fallback_reason.as_deref(),
        Some("retrieval_changed")
    );
}

fn input_for(v: &Vault, session: &str) -> CompileInput {
    CompileInput {
        session_id: session.into(),
        query: Some(QUERY.into()),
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
fn replay_never_embeds_searches_or_ranks_and_narrowing_withholds_provenance() {
    let v = filled();
    let c = run(&v, &v.agent, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    // replay takes no embedder at all: it renders the recorded items
    let replay = v
        .svc
        .replay_context(&v.agent, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(replay.fidelity, "exact");
    assert_eq!(replay.text, c.text);
    // unchanged permissions: provenance is shown
    let same = v
        .svc
        .inspect_receipt(&v.agent, &v.ws, &c.receipt.id)
        .unwrap();
    assert!(same.receipt.items.iter().all(|i| i.provenance.is_some()));
    assert!(same.receipt.retrieval.as_ref().unwrap().abstained.is_some());
    // a delivered record is withdrawn: every rank, `abstained` and `dense_complete` go with it
    let first = c.receipt.items[0].memory_id.clone();
    v.svc
        .set_sharing(&v.owner, &v.ws, &first, Privacy::LocalOnly)
        .unwrap();
    let narrowed = v
        .svc
        .inspect_receipt(&v.agent, &v.ws, &c.receipt.id)
        .unwrap();
    assert!(narrowed.redacted);
    assert!(
        narrowed
            .receipt
            .items
            .iter()
            .all(|i| i.provenance.is_none())
    );
    let b = narrowed.receipt.retrieval.unwrap();
    assert_eq!((b.abstained, b.dense_complete), (None, None));
    assert!(b.withheld.is_some());
}

#[test]
fn a_commit_between_the_candidate_read_and_the_snapshot_is_never_mixed() {
    let v = filled();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let path = v.dir.path().join("vault.db");
    let (seen, ws) = (calls.clone(), v.ws.clone());
    // hybrid_search runs the hook twice, the compiler's snapshot once: move the head after the
    // candidates were read
    v.store.read_hook().set(Some(Box::new(move || {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2 {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute(
                "UPDATE workspaces SET commit_head = commit_head + 1 WHERE id = ?1",
                [&ws],
            )
            .unwrap();
        }
    })));
    let c = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    v.store.read_hook().set(None);
    // the candidates were read again against the new head: the receipt names that head
    let head = v.sql_scalar(&format!(
        "SELECT commit_head FROM workspaces WHERE id = '{}'",
        v.ws
    ));
    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) > 3,
        "a retry happened"
    );
    assert_eq!(c.receipt.head_seq as i64, head);
}

#[test]
fn a_match_with_an_undeliverable_support_is_not_a_candidate_and_is_reported_like_the_lexical_compiler()
 {
    let v = filled();
    let a = v.add(
        "needs a hidden base",
        "lantern harbour compass depends on it",
    );
    let hidden_base = v.add_to(
        &v.ws,
        Some(&v.project.clone()),
        "hidden base",
        "unrelated zzyy",
        false,
    );
    v.relate(RelationKind::DependsOn, &a, &hidden_base);
    v.index();
    let lexical = v
        .svc
        .compile_context(&v.agent, &v.ws, input(&v, &v.agent, QUERY))
        .unwrap();
    let fused = run(&v, &v.agent, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    assert!(!ids(&fused).contains(&a), "compile eligibility removes it");
    assert!(
        fused
            .receipt
            .exclusions
            .iter()
            .any(|e| e.memory_id == a && e.reason == "required_support_unavailable"),
        "{:?}",
        fused.receipt.exclusions
    );
    assert_eq!(fused.receipt.exclusions, lexical.receipt.exclusions);
    assert!(!fused.receipt.complete && !lexical.receipt.complete);
}

#[test]
fn a_delta_needs_the_same_dense_only_and_identifier_parameters() {
    let v = filled();
    let s = v
        .svc
        .create_session(&v.owner, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap();
    let mk = |base: Option<String>| CompileInput {
        base_context_id: base,
        ..input_for(&v, &s.id)
    };
    let base = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(None),
            &hybrid(&v.query, DenseOnly::Exclude),
        )
        .unwrap();
    for state in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
        v.svc
            .report_delivery(&v.owner, &v.ws, &base.receipt.id, state)
            .unwrap();
    }
    let with = |dense_only, identifiers| HybridCompile {
        options: FusionOptions {
            identifier_protection: identifiers,
            ..Default::default()
        },
        ..hybrid(&v.query, dense_only)
    };
    for changed in [
        with(DenseOnly::Include, false),
        with(DenseOnly::Exclude, true),
    ] {
        let c = v
            .svc
            .compile_context_hybrid(&v.owner, &v.ws, mk(Some(base.receipt.id.clone())), &changed)
            .unwrap();
        assert_eq!(
            c.receipt.fallback_reason.as_deref(),
            Some("retrieval_changed")
        );
    }
}

#[test]
fn archiving_a_delivered_record_withholds_provenance_like_a_permission_change() {
    let v = filled();
    let c = run(&v, &v.agent, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    let first = c.receipt.items[0].memory_id.clone();
    let rev = v.revision(&first);
    v.svc
        .archive_memory(&v.owner, &v.ws, &first, rev, None, None)
        .unwrap();
    let view = v
        .svc
        .inspect_receipt(&v.agent, &v.ws, &c.receipt.id)
        .unwrap();
    assert!(view.receipt.items.iter().all(|i| i.provenance.is_none()));
    let b = view.receipt.retrieval.unwrap();
    assert_eq!(b.withheld.as_deref(), Some("provenance_withheld"));
    assert_eq!((b.abstained, b.dense_complete), (None, None));
}

#[test]
fn a_dacc_5_receipt_still_replays_exactly_an_unknown_version_does_not_and_a_baseline_is_incompatible()
 {
    let v = filled();
    let sess = v
        .svc
        .create_session(&v.owner, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap();
    let c = v
        .svc
        .compile_context(&v.owner, &v.ws, input_for(&v, &sess.id))
        .unwrap();
    let set = |from: &str, to: &str| {
        let conn = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
        // a receipt written by an older compiler cannot be produced any other way: the trigger is
        // dropped on this synthetic test database only
        conn.execute("DROP TRIGGER IF EXISTS receipts_body_immutable", [])
            .unwrap();
        let n = conn
            .execute(
                "UPDATE context_receipts SET receipt_json = replace(receipt_json, ?1, ?2) WHERE id = ?3",
                [
                    format!("\"compiler_version\":\"{from}\""),
                    format!("\"compiler_version\":\"{to}\""),
                    c.receipt.id.clone(),
                ],
            )
            .unwrap();
        assert_eq!(n, 1, "the receipt json carries its compiler version");
    };
    // a receipt written by the previous compiler: same text, no retrieval block, no provenance
    set("dacc-6", "dacc-5");
    let r = v
        .svc
        .replay_context(&v.owner, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(r.fidelity, "exact", "{:?}", r.reasons);
    assert_eq!(r.text, c.text);
    // current authorization still applies to it: a stranger cannot replay it
    let agent = v.agent.clone();
    assert!(
        v.svc
            .replay_context(&agent, &v.ws, &c.receipt.id)
            .map_or(true, |x| x.text.is_empty()
                || x.fidelity != "exact"
                || x.text != c.text)
    );
    // an unknown compiler version stays unavailable
    set("dacc-5", "dacc-4");
    let r = v
        .svc
        .replay_context(&v.owner, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(r.fidelity, "unavailable");
    assert!(r.text.is_empty());
    // a dacc-5 receipt as the BASELINE of a new compile: a full package, reason compiler_changed
    set("dacc-4", "dacc-5");
    v.svc
        .report_delivery(&v.owner, &v.ws, &c.receipt.id, DeliveryState::Dispatched)
        .unwrap();
    v.svc
        .report_delivery(&v.owner, &v.ws, &c.receipt.id, DeliveryState::Confirmed)
        .unwrap();
    let mut next = input_for(&v, &sess.id);
    next.base_context_id = Some(c.receipt.id.clone());
    let n = v.svc.compile_context(&v.owner, &v.ws, next).unwrap();
    assert_eq!(n.receipt.kind, PackKind::Full);
    assert_eq!(
        n.receipt.fallback_reason.as_deref(),
        Some("compiler_changed")
    );
}

// ------------------------------------------------- WP-01: roles, rejection and abstention

/// A test-only rule rejecting the optional candidates whose id is listed (or every one).
struct Reject(Option<Vec<String>>);
impl memory_core::abstention::Rule for Reject {
    fn id(&self) -> &str {
        "test-reject"
    }
    fn version(&self) -> u32 {
        1
    }
    fn calibration(&self) -> Option<&memory_core::abstention::Calibration> {
        None
    }
    fn reject(
        &self,
        optional: &[&memory_core::abstention::Candidate],
    ) -> std::collections::BTreeSet<String> {
        optional
            .iter()
            .filter(|c| self.0.as_ref().is_none_or(|l| l.contains(&c.id)))
            .map(|c| c.id.clone())
            .collect()
    }
}

fn pin(v: &Vault, title: &str, content: &str) -> String {
    v.svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                project_id: Some(v.project.clone()),
                title: title.into(),
                content: content.into(),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id
}

fn with_rule<'a>(
    e: &'a dyn QueryEmbedder,
    rule: &'a dyn memory_core::abstention::Rule,
) -> HybridCompile<'a> {
    HybridCompile {
        qualification: rule,
        ..hybrid(e, DenseOnly::Exclude)
    }
}

#[test]
fn a_rejecting_rule_never_removes_a_pinned_match_or_its_support_and_still_abstains() {
    let v = filled();
    // a pinned record and its support both MATCH the query, so both are fused candidates
    let pinned = pin(&v, "pinned lantern", "lantern harbour compass rule");
    let support = v.add("support", "lantern harbour compass base");
    v.relate(RelationKind::DependsOn, &pinned, &support);
    v.index();
    let all = Reject(None);
    let c = run(&v, &v.owner, QUERY, &with_rule(&v.query, &all));
    let b = c.receipt.retrieval.clone().unwrap();
    assert_eq!(b.qualification, "test-reject-1");
    // every optional candidate was rejected: the query abstains although a pinned record matched
    assert_eq!(b.abstained, Some(true), "{:?}", c.receipt.items);
    let got = ids(&c);
    assert!(got.contains(&pinned) && got.contains(&support), "{got:?}");
    assert_eq!(got.len(), 2, "no optional record is delivered: {got:?}");
    let m = c
        .receipt
        .items
        .iter()
        .find(|i| i.memory_id == pinned)
        .unwrap();
    assert!(m.mandatory && m.provenance.is_none());
    let s = c
        .receipt
        .items
        .iter()
        .find(|i| i.memory_id == support)
        .unwrap();
    assert!(s.reason.starts_with("dependency_of:") && s.provenance.is_none());
    // with KeepAll the same query delivers optional records and does not abstain
    let k = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    assert_eq!(k.receipt.retrieval.clone().unwrap().abstained, Some(false));
    assert!(ids(&k).len() > 2);
}

#[test]
fn a_query_whose_only_match_is_pinned_abstains() {
    let v = Vault::new();
    v.add("other", "kettle and tea");
    let pinned = pin(&v, "pinned qqmatch", "qqmatch is only here");
    let support = v.add("support", "qqmatch support of the pinned rule");
    v.relate(RelationKind::DependsOn, &pinned, &support);
    v.index();
    let c = run(
        &v,
        &v.owner,
        "qqmatch",
        &hybrid(&v.query, DenseOnly::Exclude),
    );
    let b = c.receipt.retrieval.clone().unwrap();
    assert_eq!(b.dense_complete, Some(true));
    assert_eq!(
        b.abstained,
        Some(true),
        "a mandatory match and its support are not optional delivery"
    );
    let mut got = ids(&c);
    got.sort();
    let mut want = vec![pinned, support];
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn a_rejected_support_of_a_kept_record_still_comes_as_its_dependency() {
    let v = filled();
    let top = v.add("topic", "lantern harbour compass depends on a base");
    let support = v.add("support base", "lantern harbour compass base fact");
    v.relate(RelationKind::DependsOn, &top, &support);
    v.index();
    let only_support = Reject(Some(vec![support.clone()]));
    let c = run(&v, &v.owner, QUERY, &with_rule(&v.query, &only_support));
    assert_eq!(c.receipt.retrieval.clone().unwrap().abstained, Some(false));
    let s = c
        .receipt
        .items
        .iter()
        .find(|i| i.memory_id == support)
        .expect("the support is delivered with the record that needs it");
    assert_eq!(s.reason, format!("dependency_of:{top}"));
    assert!(
        s.provenance.is_none(),
        "not delivered as an optional candidate"
    );
}

#[test]
fn partial_retrieval_judges_nothing_and_never_reports_abstention() {
    let v = filled();
    // a record written after indexing has no vector: the dense channel is partial
    v.add("late", "lantern harbour compass written late");
    let all = Reject(None);
    let h = HybridCompile {
        options: FusionOptions {
            identifier_protection: false,
            on_incomplete: OnIncompleteIndex::Fuse,
            ..Default::default()
        },
        ..with_rule(&v.query, &all)
    };
    let c = run(&v, &v.owner, QUERY, &h);
    let b = c.receipt.retrieval.unwrap();
    assert_eq!(b.dense, "used");
    assert_eq!(b.dense_complete, Some(false));
    assert_eq!(b.abstained, None, "not applicable under partial retrieval");
    // the rule did not run: optional candidates are delivered
    assert!(c.receipt.items.iter().any(|i| i.provenance.is_some()));
    // and a partial run where nothing qualifies is still not an abstention
    let none = run(&v, &v.owner, "zzzzzz", &h);
    assert_eq!(none.receipt.retrieval.unwrap().abstained, None);
}

#[test]
fn a_fallback_is_never_reported_as_an_abstention() {
    let v = filled();
    let failing = Failing(FakeQueryEmbedder(v.embedder.clone()));
    let c = run(&v, &v.owner, QUERY, &hybrid(&failing, DenseOnly::Exclude));
    let b = c.receipt.retrieval.unwrap();
    assert_eq!(b.dense, "unavailable");
    assert!(b.fallback_reason.is_some());
    assert_eq!(b.abstained, None);
    // an incomplete index refused under the default policy: also a fallback, not an abstention
    v.add("late", "lantern harbour compass written late");
    let r = run(&v, &v.owner, QUERY, &hybrid(&v.query, DenseOnly::Exclude));
    let b = r.receipt.retrieval.unwrap();
    if b.dense == "incomplete_refused" {
        assert_eq!(b.abstained, None);
    }
}

// ------------------------------------------------- WP-01: known gaps

/// A record made historical (needs review) by an edit of the record it depends on.
fn with_historical() -> (Vault, String) {
    let v = Vault::new();
    v.add("kettle", "kettle and tea");
    let decision = v.add("decision", "the codec is X");
    let dependent = v.add("dependent", "lantern harbour compass relies on the codec");
    v.relate(RelationKind::DependsOn, &dependent, &decision);
    v.index();
    v.revise(&decision, "the codec is Y");
    v.index();
    (v, dependent)
}

#[test]
fn detailed_historical_compilation_and_its_delta_behave_like_the_lexical_compiler() {
    let (v, dependent) = with_historical();
    let s = v
        .svc
        .create_session(&v.owner, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap();
    let mk = |profile: Profile, historical: bool, base: Option<String>| CompileInput {
        profile,
        include_historical: historical,
        base_context_id: base,
        ..input_for(&v, &s.id)
    };
    let fused = hybrid(&v.query, DenseOnly::Exclude);
    // Task: a historical record is never delivered by either compiler
    let task = v
        .svc
        .compile_context_hybrid(&v.owner, &v.ws, mk(Profile::Task, false, None), &fused)
        .unwrap();
    assert!(!ids(&task).contains(&dependent));
    // Detailed with history: both compilers deliver it, labelled, from the same eligibility
    let lexical = v
        .svc
        .compile_context(&v.owner, &v.ws, mk(Profile::Detailed, true, None))
        .unwrap();
    let hyb = v
        .svc
        .compile_context_hybrid(&v.owner, &v.ws, mk(Profile::Detailed, true, None), &fused)
        .unwrap();
    for c in [&lexical, &hyb] {
        assert!(ids(c).contains(&dependent), "{:?}", ids(c));
        let line = c
            .text
            .lines()
            .find(|l| l.contains(&format!("[{dependent}@")))
            .unwrap();
        assert!(line.contains("HISTORICAL"), "{line}");
    }
    let item = hyb
        .receipt
        .items
        .iter()
        .find(|i| i.memory_id == dependent)
        .unwrap();
    assert!(
        item.provenance.is_some(),
        "a historical match is an optional candidate"
    );
    // Detailed without history: neither delivers it
    let no_hist = v
        .svc
        .compile_context_hybrid(&v.owner, &v.ws, mk(Profile::Detailed, false, None), &fused)
        .unwrap();
    assert!(!ids(&no_hist).contains(&dependent));
    // a confirmed historical base gives a delta that does not report the historical record again
    for base in [&lexical, &hyb] {
        for state in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
            v.svc
                .report_delivery(&v.owner, &v.ws, &base.receipt.id, state)
                .unwrap();
        }
    }
    let lex_delta = v
        .svc
        .compile_context(
            &v.owner,
            &v.ws,
            mk(Profile::Detailed, true, Some(lexical.receipt.id.clone())),
        )
        .unwrap();
    let hyb_delta = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(Profile::Detailed, true, Some(hyb.receipt.id.clone())),
            &fused,
        )
        .unwrap();
    for d in [&lex_delta, &hyb_delta] {
        assert_eq!(
            d.receipt.kind,
            PackKind::Delta,
            "{:?}",
            d.receipt.fallback_reason
        );
        let delta = d.receipt.delta.as_ref().unwrap();
        assert!(!delta.changed(&dependent), "{delta:?}");
    }
    // a base without history compared with a request with history: a full package
    let other_shape = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(Profile::Task, true, Some(hyb.receipt.id.clone())),
            &fused,
        )
        .unwrap();
    assert_eq!(other_shape.receipt.kind, PackKind::Full);
}

#[test]
fn partial_and_full_dense_states_are_different_retrievals_for_a_delta() {
    let v = filled();
    let s = v
        .svc
        .create_session(&v.owner, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap();
    let mk = |base: Option<String>| CompileInput {
        base_context_id: base,
        ..input_for(&v, &s.id)
    };
    let fuse_partial = HybridCompile {
        options: FusionOptions {
            identifier_protection: false,
            on_incomplete: OnIncompleteIndex::Fuse,
            ..Default::default()
        },
        ..hybrid(&v.query, DenseOnly::Exclude)
    };
    let full = v
        .svc
        .compile_context_hybrid(&v.owner, &v.ws, mk(None), &fuse_partial)
        .unwrap();
    assert_eq!(
        full.receipt.retrieval.as_ref().unwrap().dense_complete,
        Some(true)
    );
    for state in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
        v.svc
            .report_delivery(&v.owner, &v.ws, &full.receipt.id, state)
            .unwrap();
    }
    // the index becomes partial: a full package, never a delta that reads as changed knowledge
    v.add("late", "kettle written late");
    let partial = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(Some(full.receipt.id.clone())),
            &fuse_partial,
        )
        .unwrap();
    assert_eq!(
        partial.receipt.retrieval.as_ref().unwrap().dense_complete,
        Some(false)
    );
    assert_eq!(partial.receipt.kind, PackKind::Full);
    assert_eq!(
        partial.receipt.fallback_reason.as_deref(),
        Some("retrieval_changed")
    );
    // back to full from a confirmed partial base: again a full package
    for state in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
        v.svc
            .report_delivery(&v.owner, &v.ws, &partial.receipt.id, state)
            .unwrap();
    }
    v.index();
    let again = v
        .svc
        .compile_context_hybrid(
            &v.owner,
            &v.ws,
            mk(Some(partial.receipt.id.clone())),
            &fuse_partial,
        )
        .unwrap();
    assert_eq!(
        again.receipt.retrieval.as_ref().unwrap().dense_complete,
        Some(true)
    );
    assert_eq!(
        again.receipt.fallback_reason.as_deref(),
        Some("retrieval_changed")
    );
}

// ------------------------------------------------- WP-01: the dense deadline

/// Takes `delay` per query, then answers like the fake embedder; counts its calls.
struct Slow {
    inner: FakeQueryEmbedder,
    delay: Duration,
    calls: std::sync::atomic::AtomicUsize,
}
impl QueryEmbedder for Slow {
    fn space(&self) -> &SpaceSpec {
        self.inner.space()
    }
    fn embed_query(&self, text: &str, deadline: Duration) -> Result<Vec<f32>, EmbedError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(self.delay);
        self.inner.embed_query(text, deadline)
    }
}

fn deadline<'a>(e: &'a dyn QueryEmbedder, d: Duration) -> HybridCompile<'a> {
    HybridCompile {
        options: FusionOptions {
            identifier_protection: false,
            query_deadline: d,
            ..Default::default()
        },
        ..hybrid(e, DenseOnly::Exclude)
    }
}

#[test]
fn a_query_vector_that_arrives_after_the_deadline_is_discarded_for_the_lexical_package() {
    let v = filled();
    let slow = Slow {
        inner: FakeQueryEmbedder(v.embedder.clone()),
        delay: Duration::from_millis(300),
        calls: Default::default(),
    };
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = reads.clone();
    v.store.read_hook().set(Some(Box::new(move || {
        seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    })));
    let c = run(
        &v,
        &v.owner,
        QUERY,
        &deadline(&slow, Duration::from_millis(50)),
    );
    let late_reads = reads.swap(0, std::sync::atomic::Ordering::SeqCst);
    let lexical = v
        .svc
        .compile_context(&v.owner, &v.ws, input(&v, &v.owner, QUERY))
        .unwrap();
    v.store.read_hook().set(None);
    // past the deadline no candidate read starts: exactly the reads of the lexical compiler
    assert_eq!(late_reads, reads.load(std::sync::atomic::Ordering::SeqCst));
    let b = c.receipt.retrieval.clone().unwrap();
    assert_eq!(
        b.fallback_reason.as_deref(),
        Some("query_deadline_exceeded")
    );
    assert_eq!(b.dense, "unavailable");
    assert_eq!(
        (b.used_space, b.dense_complete, b.abstained),
        (None, Some(false), None)
    );
    assert!(c.receipt.items.iter().all(|i| i.provenance.is_none()));
    // one inference ran (synchronously, finished before the call returned) and was not retried
    assert_eq!(slow.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        ids(&c),
        ids(&lexical),
        "the late answer is the lexical package"
    );
    // the same embedder within a generous deadline is used normally
    let ok = run(
        &v,
        &v.owner,
        QUERY,
        &deadline(&slow, Duration::from_secs(30)),
    );
    let b = ok.receipt.retrieval.unwrap();
    assert_eq!((b.dense.as_str(), b.fallback_reason), ("used", None));
}

#[test]
fn a_candidate_read_that_finishes_after_the_deadline_is_discarded_too() {
    let v = filled();
    // the hybrid read runs the hook twice; slow it beyond the deadline
    v.store.read_hook().set(Some(Box::new(|| {
        std::thread::sleep(Duration::from_millis(150));
    })));
    let c = run(
        &v,
        &v.owner,
        QUERY,
        &deadline(&v.query, Duration::from_millis(100)),
    );
    v.store.read_hook().set(None);
    let b = c.receipt.retrieval.unwrap();
    assert_eq!(
        b.fallback_reason.as_deref(),
        Some("query_deadline_exceeded")
    );
    assert_eq!((b.dense.as_str(), b.abstained), ("unavailable", None));
    assert!(c.receipt.items.iter().all(|i| i.provenance.is_none()));
    assert!(
        !c.receipt.items.is_empty(),
        "the lexical package is still delivered"
    );
}

/// A (shareable, matches) depends on H (local_only; pinned or not), which depends on C
/// (shareable, matches). The external agent may receive A and C but never H.
fn hidden_pin_chain(pinned: bool) -> (Vault, String, String) {
    let v = Vault::new();
    v.add("kettle", "kettle and tea");
    let h = v
        .svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                project_id: Some(v.project.clone()),
                title: "hidden".into(),
                content: "an owner-only rule".into(),
                pinned: pinned.then_some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    v.svc
        .set_sharing(&v.owner, &v.ws, &h, Privacy::LocalOnly)
        .unwrap();
    let a = v.add("a", "lantern harbour compass needs the hidden rule");
    let c = v.add("c", "lantern harbour compass base");
    v.relate(RelationKind::DependsOn, &a, &h);
    v.relate(RelationKind::DependsOn, &h, &c);
    v.index();
    (v, h, c)
}

#[test]
fn a_hidden_pinned_record_gives_no_visible_candidate_a_role() {
    let keep = KeepAll;
    let all = Reject(None);
    let mut seen = Vec::new();
    for pinned in [true, false] {
        let (v, h, c) = hidden_pin_chain(pinned);
        let k = run(&v, &v.agent, QUERY, &with_rule(&v.query, &keep));
        let r = run(&v, &v.agent, QUERY, &with_rule(&v.query, &all));
        for x in [&k, &r] {
            assert!(!x.text.contains(&h) && !ids(x).contains(&h));
        }
        // C is an ordinary optional candidate: delivered with ranks, and rejectable
        let item = k.receipt.items.iter().find(|i| i.memory_id == c).cloned();
        assert!(
            item.is_some_and(|i| i.provenance.is_some()),
            "pinned={pinned}"
        );
        assert!(
            !ids(&r).contains(&c),
            "pinned={pinned}: the hidden pin does not protect C"
        );
        seen.push((
            k.receipt.retrieval.clone().unwrap().abstained,
            r.receipt.retrieval.clone().unwrap().abstained,
            k.receipt
                .items
                .iter()
                .map(|i| (i.memory_id == c, i.provenance))
                .collect::<Vec<_>>(),
        ));
    }
    assert_eq!(seen[0].0, Some(false));
    assert_eq!(seen[0].1, Some(true));
    assert_eq!(
        seen[0], seen[1],
        "whether the hidden record is pinned changes nothing"
    );
}

#[test]
fn a_workspace_that_never_stops_changing_still_ends_the_compilation() {
    let v = std::sync::Arc::new(filled());
    // every read moves the head: candidates, snapshots and dependency reviews never agree
    let path = v.dir.path().join("vault.db");
    let ws = v.ws.clone();
    v.store.read_hook().set(Some(Box::new(move || {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute(
            "UPDATE workspaces SET commit_head = commit_head + 1 WHERE id = ?1",
            [&ws],
        )
        .unwrap();
    })));
    let (tx, rx) = std::sync::mpsc::channel();
    let w = v.clone();
    std::thread::spawn(move || {
        let r = w
            .svc
            .compile_context_hybrid(
                &w.owner,
                &w.ws,
                input(&w, &w.owner, QUERY),
                &hybrid(&w.query, DenseOnly::Exclude),
            )
            .map(|c| c.receipt.retrieval.and_then(|b| b.fallback_reason));
        tx.send(r).ok();
    });
    let got = rx
        .recv_timeout(Duration::from_secs(60))
        .expect("the retry loop is bounded");
    v.store.read_hook().set(None);
    // the answer is the lexical package, and it says why
    assert_eq!(got.unwrap().as_deref(), Some("workspace_changing"));
}
