//! M5-F (ADR-0050): experimental fusion through the application service. Synthetic text and the
//! deterministic fake embedder (no linguistic meaning): these tests are about the fusion rule,
//! one coherent snapshot, eligibility, isolation and fallbacks, not about retrieval quality.

mod dense_common;
use dense_common::*;

use memory_core::dense::{FakeQueryEmbedder, QueryEmbedder};
use memory_core::index::{EmbedError, FakeEmbedder, SpaceSpec};
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{
    DenseFallback, FusedSearchResult, FusionChannel, FusionOptions, FusionRule, OnIncompleteIndex,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

fn ask(v: &Vault, p: &Principal, query: &str, limit: usize) -> FusedSearchResult {
    ask_with(v, p, query, None, limit, &v.query, FusionOptions::default())
}

fn ask_with(
    v: &Vault,
    p: &Principal,
    query: &str,
    project: Option<&str>,
    limit: usize,
    e: &dyn QueryEmbedder,
    options: FusionOptions,
) -> FusedSearchResult {
    v.svc
        .search_fused(p, &v.ws, query, project, Some(limit), e, options)
        .unwrap()
}

fn plain() -> FusionOptions {
    FusionOptions {
        identifier_protection: false,
        ..Default::default()
    }
}

fn titles_of(r: &FusedSearchResult) -> Vec<String> {
    r.hits.iter().map(|h| h.record.body.title.clone()).collect()
}

const RECORDS: &[(&str, &str)] = &[
    ("r0", "lantern harbour compass"),
    ("r1", "lantern harbour"),
    ("r2", "the compass was repaired last spring"),
    ("r3", "kettle and tea"),
    ("r4", "harbour wall"),
    ("r5", "an unrelated note about ledgers"),
    ("r6", "lantern lantern lantern"),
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
fn fusion_equals_an_independent_rrf_of_the_two_public_rankings() {
    let v = filled();
    let lexical = v
        .svc
        .search(&v.owner, &v.ws, QUERY, None, Some(50), None)
        .unwrap();
    let dense = v.dense_with(
        &v.owner,
        QUERY,
        None,
        50,
        None,
        &v.query,
        DenseFallback::None,
    );
    // plain loops, no product code
    let mut want: BTreeMap<String, (f64, usize, usize)> = BTreeMap::new();
    for (i, h) in lexical.items.iter().enumerate() {
        let w = want
            .entry(h.record.body.title.clone())
            .or_insert((0.0, usize::MAX, usize::MAX));
        w.0 += 1.0 / (61 + i) as f64;
        w.1 = i;
    }
    for (i, h) in dense.page.items.iter().enumerate() {
        let w = want
            .entry(h.record.body.title.clone())
            .or_insert((0.0, usize::MAX, usize::MAX));
        w.0 += 1.0 / (61 + i) as f64;
        w.2 = i;
    }
    let mut want: Vec<_> = want.into_iter().collect();
    want.sort_by(|a, b| {
        b.1.0
            .total_cmp(&a.1.0)
            .then_with(|| a.1.1.cmp(&b.1.1))
            .then_with(|| a.1.2.cmp(&b.1.2))
    });
    let got = ask_with(&v, &v.owner, QUERY, None, 50, &v.query, plain());
    assert_eq!(got.channel, FusionChannel::Fused);
    assert!(got.complete && got.unavailable.is_none());
    assert_eq!(got.space_id, v.space_id());
    assert_eq!(
        titles_of(&got),
        want.iter().map(|w| w.0.clone()).collect::<Vec<_>>()
    );
    for (g, w) in got.hits.iter().zip(&want) {
        assert!((g.score - w.1.0).abs() < 1e-15);
    }
    // a smaller page is a prefix, and repeating gives the same answer
    let three = ask_with(&v, &v.owner, QUERY, None, 3, &v.query, plain());
    assert_eq!(three.hits[..], got.hits[..3]);
    assert_eq!(
        ask_with(&v, &v.owner, QUERY, None, 50, &v.query, plain()),
        got
    );
    // the SQLite scan and the built segment give the same answer
    assert!(v.store.wait_segments_idle(Duration::from_secs(60)));
    assert_eq!(
        ask_with(&v, &v.owner, QUERY, None, 50, &v.query, plain()),
        got
    );
    assert!(
        v.svc
            .search_fused(&v.owner, &v.ws, QUERY, None, Some(51), &v.query, plain())
            .is_err()
    );
}

#[test]
fn an_exact_identifier_match_is_placed_first_and_the_rule_can_be_switched_off() {
    let v = Vault::new();
    for i in 0..8 {
        v.add(&format!("noise{i}"), "retry error in the connection pool");
    }
    v.add("near", "retry error ERR_CONN_RESETTING in the pool");
    v.add("exact", "ERR_CONN_RESET");
    v.index();
    let q = "retry error ERR_CONN_RESET connection pool";
    let on = ask(&v, &v.owner, q, 5);
    assert_eq!(titles_of(&on)[0], "exact");
    assert!(on.hits[0].protected);
    assert!(on.hits.iter().skip(1).all(|h| !h.protected));
    let off = ask_with(&v, &v.owner, q, None, 50, &v.query, plain());
    assert!(off.hits.iter().all(|h| !h.protected));
}

type Seen = (String, u64, Option<usize>, Option<usize>, bool);

/// Results as (title, score, ranks): everything a recipient can observe except identifiers.
fn observed(r: &FusedSearchResult) -> Vec<Seen> {
    r.hits
        .iter()
        .map(|h| {
            (
                h.record.body.title.clone(),
                h.score.to_bits(),
                h.lexical_rank,
                h.dense_rank,
                h.protected,
            )
        })
        .collect()
}

#[test]
fn records_the_recipient_may_not_receive_change_nothing() {
    let build = |hidden: bool| {
        let v = Vault::new();
        for (t, b) in RECORDS {
            v.add(t, b);
        }
        if hidden {
            let project = v.project.clone();
            // far more than the candidate depth, each a perfect match
            for i in 0..60 {
                v.add_to(&v.ws, Some(&project), &format!("private{i}"), QUERY, false);
            }
            let elsewhere = v.elsewhere.clone();
            v.add_to(&v.ws, Some(&elsewhere), "elsewhere", QUERY, true);
            v.add_to(&v.other_ws.clone(), None, "foreign", QUERY, true);
            let archived = v.add("archived", QUERY);
            v.archive(&archived);
            let old = v.add("old", QUERY);
            let new = v.add_to(&v.ws, Some(&project), "new", "kettle", false);
            v.relate(RelationKind::Supersedes, &new, &old);
        }
        v.index();
        v
    };
    let (with, without) = (build(true), build(false));
    let project = |v: &Vault| v.project.clone();
    for (q, rule) in [QUERY, "lantern", "ledgers ERR_1", "the lantern was"]
        .into_iter()
        .flat_map(|q| [(q, FusionRule::Plain), (q, FusionRule::LexicalEvidence)])
    {
        let a = ask_with(
            &with,
            &with.agent,
            q,
            Some(&project(&with)),
            50,
            &with.query,
            FusionOptions {
                rule,
                ..Default::default()
            },
        );
        let b = ask_with(
            &without,
            &without.agent,
            q,
            Some(&project(&without)),
            50,
            &without.query,
            FusionOptions {
                rule,
                ..Default::default()
            },
        );
        assert_eq!(a.channel, FusionChannel::Fused, "{q}");
        assert!(a.complete, "{q}");
        assert_eq!(observed(&a), observed(&b), "{q}");
        let raw = serde_json::to_string(&a).unwrap();
        assert_eq!(decisions(&a), decisions(&b), "{q} {rule:?}");
        for hidden in ["private", "elsewhere", "foreign", "archived", "\"old\""] {
            assert!(!raw.contains(hidden), "{q}: {hidden}");
        }
    }
}

struct Other(FakeQueryEmbedder);
impl QueryEmbedder for Other {
    fn space(&self) -> &SpaceSpec {
        self.0.space()
    }
    fn embed_query(&self, t: &str, d: Duration) -> Result<Vec<f32>, EmbedError> {
        self.0.embed_query(t, d)
    }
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
fn an_unavailable_or_foreign_dense_channel_falls_back_to_the_lexical_order() {
    let v = filled();
    let lexical: Vec<String> = v
        .svc
        .search(&v.owner, &v.ws, QUERY, None, Some(50), None)
        .unwrap()
        .items
        .iter()
        .map(|h| h.record.body.title.clone())
        .collect();
    // another space is never read
    let other = Other(FakeQueryEmbedder(Arc::new(FakeEmbedder::new(DIM * 2))));
    let failing = Failing(FakeQueryEmbedder(v.embedder.clone()));
    for (e, code) in [
        (&other as &dyn QueryEmbedder, "space_mismatch"),
        (&failing, "inference_busy"),
    ] {
        let got = ask_with(&v, &v.owner, QUERY, None, 50, e, FusionOptions::default());
        assert_eq!(got.channel, FusionChannel::LexicalFallback);
        assert_eq!(got.unavailable, Some(code));
        assert_eq!(titles_of(&got), lexical, "{code}");
        assert!(got.hits.iter().all(|h| h.dense_rank.is_none()));
    }
    let fresh = Vault::new();
    fresh.add("a", QUERY);
    let got = ask(&fresh, &fresh.owner, QUERY, 5);
    assert_eq!(got.unavailable, Some("no_active_space"));
    assert_eq!(titles_of(&got), ["a"]);
}

#[test]
fn an_incomplete_index_is_not_fused_unless_asked() {
    let v = filled();
    v.add("unindexed", QUERY);
    let got = ask(&v, &v.owner, QUERY, 50);
    assert_eq!(got.channel, FusionChannel::LexicalFallback);
    assert_eq!(got.unavailable, Some("dense_index_incomplete"));
    assert!(titles_of(&got).contains(&"unindexed".to_string()));
    let options = FusionOptions {
        on_incomplete: OnIncompleteIndex::Fuse,
        ..Default::default()
    };
    let got = ask_with(&v, &v.owner, QUERY, None, 50, &v.query, options);
    assert_eq!(got.channel, FusionChannel::Fused);
    assert!(!got.complete);
    let new = got
        .hits
        .iter()
        .find(|h| h.record.body.title == "unindexed")
        .unwrap();
    assert!(new.dense_rank.is_none() && new.lexical_rank.is_some());
}

#[test]
fn a_commit_between_the_two_channels_is_seen_by_neither() {
    let v = filled();
    let before = ask(&v, &v.owner, QUERY, 50);
    let id = before.hits[0].record.id.clone();
    // the hook runs twice per request: before the snapshot, then between the channels
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let path = v.dir.path().join("vault.db");
    let seen = calls.clone();
    let target = id.clone();
    v.store.read_hook().set(Some(Box::new(move || {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            let c = rusqlite::Connection::open(&path).unwrap();
            let n = c
                .execute("DELETE FROM memory_vectors WHERE memory_id = ?1", [&target])
                .unwrap();
            assert!(n > 0);
        }
    })));
    let during = ask(&v, &v.owner, QUERY, 50);
    v.store.read_hook().set(None);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(during.channel, FusionChannel::Fused);
    assert!(during.complete, "the snapshot predates the deletion");
    assert_eq!(observed(&during), observed(&before));
    // afterwards the deletion is visible
    assert_eq!(
        ask(&v, &v.owner, QUERY, 50).unavailable,
        Some("dense_index_incomplete")
    );
}

fn evidence() -> FusionOptions {
    FusionOptions {
        rule: FusionRule::LexicalEvidence,
        ..Default::default()
    }
}

/// `(title, lexical share in 1e-12 units, counted, protected, score)` of every hit.
fn decisions(r: &FusedSearchResult) -> Vec<(String, Option<i64>, bool, bool, f64)> {
    r.hits
        .iter()
        .map(|h| {
            (
                h.record.body.title.clone(),
                h.lexical_share.map(|s| (s * 1e12).round() as i64),
                h.lexical_counted,
                h.protected,
                h.score,
            )
        })
        .collect()
}

/// Corpus for the rule: `the`/`of` are in most records, `quartz` in one.
fn worded() -> Vault {
    let v = Vault::new();
    for (t, b) in [
        ("answer", "quartz heater of the north shed"),
        ("c1", "the colour of the door"),
        ("c2", "the price of the rope"),
        ("c3", "the name of the dog"),
        ("c4", "the end of the road"),
        ("other", "a ledger"),
    ] {
        v.add(t, b);
    }
    v.index();
    v
}

const WORDED: &str = "the quartz of";

#[test]
fn common_word_matches_count_only_when_they_carry_enough_of_the_query() {
    let v = worded();
    let plain = ask(&v, &v.owner, WORDED, 50);
    let got = ask_with(&v, &v.owner, WORDED, None, 50, &v.query, evidence());
    for h in &got.hits {
        let t = &h.record.body.title;
        let in_plain = plain
            .hits
            .iter()
            .find(|p| p.record.id == h.record.id)
            .unwrap();
        assert_eq!(h.lexical_rank, in_plain.lexical_rank, "{t}: ranks are kept");
        assert_eq!(h.dense_rank, in_plain.dense_rank, "{t}");
        match t.as_str() {
            "answer" => assert!(h.lexical_counted && h.lexical_share.unwrap() > 0.99),
            "other" => assert!(h.lexical_share.is_none()),
            _ => {
                assert!(!h.lexical_counted, "{t}: {:?}", h.lexical_share);
                assert_eq!(h.score, 1.0 / (60.0 + h.dense_rank.unwrap() as f64), "{t}");
            }
        }
    }
    assert!(plain.hits.iter().all(|h| h.lexical_share.is_none()));
}

#[test]
fn hidden_records_change_no_evidence_decision() {
    let v = worded();
    let agent = v.agent.clone();
    let before_owner = decisions(&ask_with(
        &v,
        &v.owner,
        WORDED,
        None,
        50,
        &v.query,
        evidence(),
    ));
    let before_agent = decisions(&ask_with(
        &v,
        &agent,
        WORDED,
        None,
        50,
        &v.query,
        evidence(),
    ));
    // enough private records with the rare word to make it common, if they were counted
    let hidden: Vec<String> = (0..60)
        .map(|i| {
            let project = v.project.clone();
            v.add_to(
                &v.ws,
                Some(&project),
                &format!("h{i}"),
                "quartz quartz spare",
                false,
            )
        })
        .collect();
    v.index();
    let after_agent = decisions(&ask_with(
        &v,
        &agent,
        WORDED,
        None,
        50,
        &v.query,
        evidence(),
    ));
    assert_eq!(after_agent, before_agent);
    // positive control: for the owner, who may see them, they do change the decisions
    let after_owner = decisions(&ask_with(
        &v,
        &v.owner,
        WORDED,
        None,
        50,
        &v.query,
        evidence(),
    ));
    assert_ne!(after_owner, before_owner);
    // archived records are eligible for nobody
    for id in &hidden {
        v.archive(id);
    }
    v.index();
    let archived = decisions(&ask_with(
        &v,
        &v.owner,
        WORDED,
        None,
        50,
        &v.query,
        evidence(),
    ));
    assert_eq!(archived, before_owner);
}

#[test]
fn a_hidden_full_identifier_match_changes_no_protection() {
    let v = Vault::new();
    v.add("code", "the failure ERR_42 was seen");
    v.add("file", "see retry.rs for the loop");
    v.add("noise", "an unrelated ledger");
    v.index();
    let agent = v.agent.clone();
    let query = "ERR_42 in retry.rs";
    let protected = |p: &Principal| {
        ask_with(&v, p, query, None, 50, &v.query, evidence())
            .hits
            .iter()
            .filter(|h| h.protected)
            .map(|h| h.record.body.title.clone())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = decisions(&ask_with(&v, &agent, query, None, 50, &v.query, evidence()));
    assert_eq!(protected(&agent), ["code".into(), "file".into()].into());
    let project = v.project.clone();
    v.add_to(
        &v.ws,
        Some(&project),
        "both",
        "ERR_42 is raised in retry.rs",
        false,
    );
    v.index();
    let after = decisions(&ask_with(&v, &agent, query, None, 50, &v.query, evidence()));
    assert_eq!(after, before);
    // positive control: who may see the full match gets it alone
    assert_eq!(protected(&v.owner), ["both".into()].into());
}
