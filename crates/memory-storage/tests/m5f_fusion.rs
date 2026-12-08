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
    DenseFallback, FusedSearchResult, FusionChannel, FusionOptions, OnIncompleteIndex,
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
    for q in [QUERY, "lantern", "ledgers ERR_1"] {
        let a = ask_with(
            &with,
            &with.agent,
            q,
            Some(&project(&with)),
            50,
            &with.query,
            FusionOptions::default(),
        );
        let b = ask_with(
            &without,
            &without.agent,
            q,
            Some(&project(&without)),
            50,
            &without.query,
            FusionOptions::default(),
        );
        assert_eq!(a.channel, FusionChannel::Fused, "{q}");
        assert!(a.complete, "{q}");
        assert_eq!(observed(&a), observed(&b), "{q}");
        let raw = serde_json::to_string(&a).unwrap();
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
