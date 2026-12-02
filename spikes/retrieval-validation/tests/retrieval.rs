//! M0-B correctness tests. Facts asserted about tokenizers were first MEASURED on the labelled
//! corpus (see the M0-B report); the tests pin them so regressions are visible.

use kaiwen_retrieval_spike::db::WalkOpts;
use kaiwen_retrieval_spike::text::{Norm, QMode, Tok, build_fts_query};
use kaiwen_retrieval_spike::vector::{DIM, ExactIndex, from_blob, hash_vector, to_blob};
use kaiwen_retrieval_spike::{
    CORPUS_JSON, Corpus, Db, Edge, Engine, Mem, Mode, Strategy, VARIANTS, evaluate, rrf,
};
use std::collections::HashSet;

const ALL: [Strategy; 5] = [
    Strategy::A,
    Strategy::B,
    Strategy::C,
    Strategy::D,
    Strategy::BV,
];

fn loaded(variant: usize) -> (Db, Corpus) {
    let c = Corpus::from_json(CORPUS_JSON);
    let db = Db::open_memory(VARIANTS[variant]).unwrap();
    c.load_into(&db).unwrap();
    (db, c)
}

fn engine<'a>(db: &'a Db, c: &Corpus) -> Engine<'a> {
    let mut e = Engine::new(db);
    for ws in c.workspaces() {
        e.build_vectors(&ws).unwrap();
    }
    e
}

fn ids(e: &Engine, ws: &str, text: &str, mode: Mode, s: Strategy) -> Vec<String> {
    e.search(ws, text, mode, 10, s)
        .unwrap()
        .into_iter()
        .filter(|h| !h.support)
        .map(|h| h.id)
        .collect()
}

fn recall(variant: usize, cat: &str) -> f64 {
    let (db, c) = loaded(variant);
    let e = engine(&db, &c);
    evaluate(&e, &c, Strategy::B, |q| q.cat == cat)
        .unwrap()
        .recall5
}

#[test]
fn corpus_is_well_formed() {
    let c = Corpus::from_json(CORPUS_JSON);
    assert!(c.mems.len() >= 40 && c.queries.len() >= 40);
    let mut seen = HashSet::new();
    for m in &c.mems {
        assert!(seen.insert(m.id.clone()), "duplicate id {}", m.id);
    }
    for q in &c.queries {
        for r in q.relevant.iter().chain(&q.support) {
            assert_eq!(
                c.workspace_of(r),
                Some(q.ws.as_str()),
                "{} references {} outside its workspace",
                q.id,
                r
            );
        }
    }
    for e in &c.edges {
        assert_eq!(c.workspace_of(&e.src), Some(e.ws.as_str()));
        assert_eq!(
            c.workspace_of(&e.dst),
            Some(e.ws.as_str()),
            "edges must not cross workspaces"
        );
    }
}

#[test]
fn exact_id_lookup_is_workspace_qualified_and_indexed() {
    let (db, _) = loaded(5);
    assert_eq!(
        db.get("wsaa", "m01").unwrap().unwrap().title,
        "İstanbul toplantısı"
    );
    assert!(
        db.get("wsbb", "m01").unwrap().is_none(),
        "same id in another workspace must not resolve"
    );
    assert!(
        db.get("wsaa", "x1").unwrap().is_none(),
        "foreign record must look missing"
    );
    let p = db
        .explain(
            "SELECT * FROM mem WHERE workspace = 'wsaa' AND id = 'm01'",
            [],
        )
        .unwrap();
    assert!(
        p.contains("SEARCH") && p.contains("USING INDEX") && !p.contains("SCAN"),
        "{p}"
    );
}

#[test]
fn metadata_filtering_uses_the_composite_index() {
    let (db, _) = loaded(5);
    let current = db.list("wsaa", "current", 100).unwrap();
    assert!(
        current.contains(&"d2".to_string()) && !current.contains(&"d1".to_string()),
        "superseded excluded"
    );
    assert!(
        !current.iter().any(|i| i.starts_with('x')),
        "foreign workspace excluded"
    );
    assert_eq!(db.list("wsaa", "superseded", 10).unwrap().len(), 2); // d1, m50
    let p = db.explain("SELECT id FROM mem WHERE workspace = 'wsaa' AND status = 'current' ORDER BY updated_seq DESC LIMIT 20", []).unwrap();
    assert!(
        p.contains("idx_mem_scope") && !p.contains("TEMP B-TREE"),
        "{p}"
    );
}

#[test]
fn adjacency_lookups_use_indexes_in_both_directions() {
    let (db, _) = loaded(5);
    let out = db
        .explain(
            "SELECT dst, kind, weight FROM edges WHERE workspace = 'wsaa' AND src = 't1'",
            [],
        )
        .unwrap();
    let inn = db
        .explain(
            "SELECT src, kind, weight FROM edges WHERE workspace = 'wsaa' AND dst = 'd1'",
            [],
        )
        .unwrap();
    assert!(
        out.contains("PRIMARY KEY") && !out.contains("SCAN"),
        "{out}"
    );
    assert!(
        inn.contains("idx_edges_in") && !inn.contains("SCAN"),
        "{inn}"
    );
}

#[test]
fn fts_operators_in_user_text_are_literal_and_never_error() {
    let nasty = [
        "AND",
        "OR NOT",
        "\"unbalanced",
        "foo:bar",
        "*",
        "(((",
        "NEAR(a b)",
        "a-b",
        "scope:wsbb",
        "'; DROP TABLE mem; --",
        "\"\"",
        "   ",
        "çğış*",
        "x\0y",
    ];
    for vi in 0..VARIANTS.len() {
        let (db, c) = loaded(vi);
        for t in nasty {
            // must not return an error, and must never leak the other workspace
            for (id, _) in db
                .bm25("wsaa", t, 10, false)
                .unwrap_or_else(|e| panic!("variant {vi} query {t:?}: {e}"))
            {
                assert_eq!(c.workspace_of(&id), Some("wsaa"));
            }
        }
        assert!(db.get("wsaa", "m01").unwrap().is_some(), "table survived");
    }
    let q = build_fts_query("a AND b", Norm::None, QMode::Exact, Tok::Word, "wsaa").unwrap();
    assert_eq!(q, "scope:\"wsaa\" AND (\"a\" OR \"AND\" OR \"b\")");
    assert_eq!(
        build_fts_query("*** ---", Norm::None, QMode::Exact, Tok::Word, "wsaa"),
        None
    );
    let phrase = build_fts_query(
        "\"tek yazıcı\" kaiwen-memory",
        Norm::Turkic,
        QMode::Exact,
        Tok::Word,
        "wsaa",
    )
    .unwrap();
    assert!(
        phrase.contains("\"tek yazıcı\"") && phrase.contains("\"kaiwen memory\""),
        "{phrase}"
    );
}

#[test]
fn workspace_isolation_holds_for_every_variant_strategy_and_query() {
    let mut checked = 0;
    for vi in 0..VARIANTS.len() {
        let (db, c) = loaded(vi);
        let e = engine(&db, &c);
        for q in &c.queries {
            for s in ALL {
                for h in e.search(&q.ws, &q.text, q.mode, 10, s).unwrap() {
                    assert_eq!(
                        c.workspace_of(&h.id),
                        Some(q.ws.as_str()),
                        "variant {vi} strategy {s:?} query {} leaked {}",
                        q.id,
                        h.id
                    );
                    assert!(db.get(&q.ws, &h.id).unwrap().is_some());
                    checked += 1;
                }
            }
        }
        // terms that exist only in the other workspace return nothing
        for s in [Strategy::A, Strategy::B, Strategy::BV] {
            assert!(
                ids(&e, "wsaa", "secret-bravo-token", Mode::Current, s).is_empty(),
                "{s:?}"
            );
            assert!(
                ids(&e, "wsbb", "single writer", Mode::Current, s).is_empty(),
                "{s:?}"
            );
        }
    }
    assert!(checked > 1000);
}

#[test]
fn turkish_dotted_dotless_and_case_behaviour_per_tokenizer() {
    // V1 (SQLite default): folds İ/I to ASCII i, so "istanbul" works, but dotless ı is never
    // folded: ASCII "ISIK" does not find "ışık", "IĞDIR" does not find "Iğdır".
    let (db, c) = loaded(0);
    let e = engine(&db, &c);
    for t in ["istanbul", "ISTANBUL", "İSTANBUL"] {
        assert_eq!(
            ids(&e, "wsaa", t, Mode::Current, Strategy::B),
            ["m01"],
            "V1 {t}"
        );
    }
    assert!(ids(&e, "wsaa", "ISIK", Mode::Current, Strategy::B).is_empty());
    assert!(ids(&e, "wsaa", "IĞDIR", Mode::Current, Strategy::B).is_empty());
    // V5 (strict Turkic case mapping) is correct Turkish but case-sensitive to typing habit:
    // ASCII "ISTANBUL" becomes "ıstanbul" and misses "İstanbul"; lowercase dotted "iğdır" misses "Iğdır".
    let (db, c) = loaded(4);
    let e = engine(&db, &c);
    assert!(ids(&e, "wsaa", "ISTANBUL", Mode::Current, Strategy::B).is_empty());
    assert!(ids(&e, "wsaa", "iğdır", Mode::Current, Strategy::B).is_empty());
    assert_eq!(
        ids(&e, "wsaa", "IĞDIR", Mode::Current, Strategy::B),
        ["m04"]
    );
    // V6 (Turkic + ASCII fold) matches every diacritic/case query of the corpus.
    assert_eq!(recall(5, "diacritics"), 1.0);
    assert_eq!(recall(5, "case"), 1.0);
    assert_eq!(recall(7, "case"), 1.0);
    // The folded variants also find ASCII-typed queries for dotless words.
    let (db, c) = loaded(5);
    let e = engine(&db, &c);
    assert_eq!(ids(&e, "wsaa", "ISIK", Mode::Current, Strategy::B), ["m02"]);
}

#[test]
fn turkish_suffixes_need_more_than_a_tokenizer() {
    // Whole-token matching (V1/V6) and the ENGLISH Porter stemmer (V3) do not relate Turkish
    // inflections; prefix queries (V7) do for this corpus.
    for vi in [0usize, 2, 5] {
        assert!(
            recall(vi, "inflection") < 1.0,
            "variant {vi} unexpectedly solved Turkish inflection"
        );
    }
    let (db, c) = loaded(2);
    let e = engine(&db, &c);
    assert!(
        ids(&e, "wsaa", "bağımlılık", Mode::Current, Strategy::B).is_empty(),
        "Porter must not conflate Turkish forms"
    );
    assert_eq!(recall(6, "inflection"), 1.0);
    // trigram (V8) matches a query that is a substring of the indexed form, but not the other
    // way round ("veritabanı" is not a substring of "veritabanlarının"): only partial.
    let tri = recall(7, "inflection");
    assert!(
        tri > recall(5, "inflection") && tri < 1.0,
        "trigram inflection recall {tri}"
    );
    // ...and the price: prefix queries are less precise than exact ones
    let (db, c) = loaded(6);
    let e = engine(&db, &c);
    let got = ids(&e, "wsaa", "karar", Mode::Current, Strategy::B);
    assert!(
        ["m10", "m13", "m14"]
            .iter()
            .all(|i| got.contains(&i.to_string()))
    );
}

#[test]
fn phrases_and_identifiers() {
    for vi in [0usize, 5, 6] {
        let (db, c) = loaded(vi);
        let e = engine(&db, &c);
        let got = ids(
            &e,
            "wsaa",
            "\"tek yazıcı çoklu okuyucu\"",
            Mode::Current,
            Strategy::B,
        );
        assert!(
            got.contains(&"m30".to_string()) && got.contains(&"m42".to_string()),
            "variant {vi}: {got:?}"
        );
        assert!(
            !got.contains(&"m31".to_string()),
            "word order must matter in a phrase (variant {vi})"
        );
        for (q, want) in [
            ("kaiwen-memory", "m40"),
            ("memory-core", "m41"),
            ("ADR-0003", "m42"),
            ("R-15", "m43"),
            ("mem-codec-v2", "m44"),
        ] {
            assert!(
                ids(&e, "wsaa", q, Mode::Current, Strategy::B).contains(&want.to_string()),
                "variant {vi} identifier {q}"
            );
        }
    }
}

#[test]
fn historical_versus_current_and_duplicates() {
    let (db, c) = loaded(6);
    let e = engine(&db, &c);
    let cur = ids(
        &e,
        "wsaa",
        "yedekler kaç gün saklanır",
        Mode::Current,
        Strategy::B,
    );
    assert!(
        cur.contains(&"m51".to_string()) && cur.contains(&"m52".to_string()),
        "duplicates both returned"
    );
    assert!(
        !cur.contains(&"m50".to_string()),
        "superseded policy must not be current"
    );
    let hist = ids(
        &e,
        "wsaa",
        "başlangıçta yedekler kaç gün saklanıyordu",
        Mode::Historical,
        Strategy::B,
    );
    assert!(
        hist.contains(&"m50".to_string()),
        "history stays accessible"
    );
    let hist = ids(
        &e,
        "wsaa",
        "why did we choose the custom codec",
        Mode::Historical,
        Strategy::D,
    );
    assert!(
        hist.contains(&"d1".to_string()),
        "strategy D keeps superseded records in historical mode"
    );
}

#[test]
fn dependency_validity_is_transitive_cycle_safe_and_independent_evidence_survives() {
    let (db, _) = loaded(6);
    let v = |id: &str| db.is_valid("wsaa", id).unwrap();
    assert_eq!(v("d1"), Some(false), "superseded");
    assert_eq!(v("t1"), Some(false), "depends on a superseded record");
    assert_eq!(v("t2"), Some(false));
    assert_eq!(v("b1"), Some(false), "transitive dependent");
    assert_eq!(v("t3"), Some(true));
    assert_eq!(v("b2"), Some(true));
    assert_eq!(v("e1"), Some(true), "independent fact");
    assert_eq!(
        v("e2"),
        Some(true),
        "evidence is valid even though its subject changed history"
    );
    assert_eq!(v("u1"), Some(true), "unrelated record unaffected");
    assert_eq!(v("c1"), Some(true), "cycle must terminate and be valid");
    assert_eq!(v("nope"), None);
}

#[test]
fn strategies_a_to_d_measured_on_the_labelled_corpus() {
    let (db, c) = loaded(6);
    let e = engine(&db, &c);
    let m = |s| evaluate(&e, &c, s, |_| true).unwrap();
    let (a, b, bv, cc, d) = (
        m(Strategy::A),
        m(Strategy::B),
        m(Strategy::BV),
        m(Strategy::C),
        m(Strategy::D),
    );
    assert!(
        a.stale_rate > b.stale_rate && b.stale_rate > 0.0,
        "baseline returns stale results; status filter only partly helps"
    );
    assert_eq!(
        bv.stale_rate, 0.0,
        "explicit dependency validity removes stale results"
    );
    assert_eq!(d.stale_rate, 0.0);
    assert!(
        cc.stale_rate > 0.0,
        "graph expansion alone does not know about validity"
    );
    assert_eq!(
        d.dep_coverage, 1.0,
        "dependency closure supplies required supports"
    );
    assert!(b.dep_coverage < 1.0 && bv.dep_coverage < 1.0);
    assert_eq!(cc.dep_coverage, 1.0);
    for x in [&a, &b, &bv, &cc, &d] {
        assert_eq!(x.isolation_violations, 0);
        assert!(x.recall5 >= 0.95, "recall must not collapse: {x:?}");
    }
    // honest cost of the extra signals: precision@5 drops with graph/vector candidates
    assert!(d.precision5 < bv.precision5);
    // specific stale cases
    let tf = ids(&e, "wsaa", "token format", Mode::Current, Strategy::B);
    assert!(
        tf.contains(&"t1".to_string()),
        "baseline-with-filters still returns the stale dependent"
    );
    for s in [Strategy::BV, Strategy::D] {
        let g = ids(&e, "wsaa", "token format", Mode::Current, s);
        assert!(
            g.contains(&"t3".to_string()) && !g.contains(&"t1".to_string()),
            "{s:?}"
        );
        let none = ids(&e, "wsaa", "training configuration", Mode::Current, s);
        assert!(
            !none.contains(&"t2".to_string()),
            "{s:?} presented a stale dependent as current"
        );
        let cur = ids(&e, "wsaa", "custom codec", Mode::Current, s);
        assert!(
            !cur.contains(&"d1".to_string()) && cur.contains(&"d2".to_string()),
            "{s:?}"
        );
    }
    let hits = e
        .search("wsaa", "token format", Mode::Current, 10, Strategy::D)
        .unwrap();
    assert!(hits.iter().any(|h| h.id == "d2"), "support d2 included");
    let cyc = ids(&e, "wsaa", "alpha cycle", Mode::Current, Strategy::D);
    assert!(cyc.contains(&"c1".to_string()) && cyc.contains(&"c2".to_string()));
}

#[test]
fn bounded_graph_traversal_cycles_depth_and_node_limits() {
    let (db, _) = loaded(6);
    // cycle: terminates, returns the other node once
    let w = db
        .bfs(
            "wsaa",
            &["c1".into()],
            &WalkOpts {
                kinds: &["depends_on"],
                outgoing: true,
                incoming: false,
                max_depth: 50,
                max_nodes: 50,
            },
        )
        .unwrap();
    assert_eq!(w.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["c2"]);
    // depth bound
    let d1 = db
        .bfs(
            "wsaa",
            &["b1".into()],
            &WalkOpts {
                kinds: &["depends_on"],
                outgoing: true,
                incoming: false,
                max_depth: 1,
                max_nodes: 50,
            },
        )
        .unwrap();
    assert_eq!(d1.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["t1"]);
    let d2 = db
        .bfs(
            "wsaa",
            &["b1".into()],
            &WalkOpts {
                kinds: &["depends_on"],
                outgoing: true,
                incoming: false,
                max_depth: 2,
                max_nodes: 50,
            },
        )
        .unwrap();
    assert_eq!(
        d2.iter().map(|x| x.0.as_str()).collect::<HashSet<_>>(),
        HashSet::from(["t1", "d1"])
    );
    // node bound
    let n1 = db
        .bfs(
            "wsaa",
            &["b1".into()],
            &WalkOpts {
                kinds: &["depends_on"],
                outgoing: true,
                incoming: false,
                max_depth: 5,
                max_nodes: 1,
            },
        )
        .unwrap();
    assert_eq!(n1.len(), 1);
    // recursive CTE agrees with BFS and also terminates on the cycle
    let cte = db.cte_walk("wsaa", "b1", "depends_on", 5, 50).unwrap();
    assert_eq!(
        cte.iter().map(|x| x.0.as_str()).collect::<HashSet<_>>(),
        d2.iter().map(|x| x.0.as_str()).collect::<HashSet<_>>()
    );
    assert_eq!(
        db.cte_walk("wsaa", "c1", "depends_on", 50, 50).unwrap(),
        [("c2".to_string(), 1)]
    );
    // never crosses workspaces
    assert!(
        db.bfs(
            "wsbb",
            &["d2".into()],
            &WalkOpts {
                kinds: &["related_to", "depends_on", "supports"],
                outgoing: true,
                incoming: true,
                max_depth: 3,
                max_nodes: 50
            }
        )
        .unwrap()
        .is_empty()
    );
}

fn small_db() -> Db {
    let db = Db::open_memory(VARIANTS[6]).unwrap();
    let mem = |id: &str| Mem {
        ws: "wsaa".into(),
        id: id.into(),
        kind: "fact".into(),
        status: "current".into(),
        rev: 1,
        title: format!("title {id}"),
        body: format!("body of {id}"),
    };
    for id in ["d1", "t1", "b1", "e1", "u1", "c1", "c2"] {
        db.upsert(&mem(id)).unwrap();
    }
    let dep = |s: &str, d: &str| Edge {
        ws: "wsaa".into(),
        src: s.into(),
        dst: d.into(),
        kind: "depends_on".into(),
        weight: 1.0,
        bound_rev: 1,
    };
    for (s, d) in [("t1", "d1"), ("b1", "t1"), ("c1", "c2"), ("c2", "c1")] {
        db.add_edge(&dep(s, d)).unwrap();
    }
    db
}

#[test]
fn write_time_invalidation_marks_only_affected_records() {
    let db = small_db();
    let inv = db.revise("wsaa", "d1", "d1 changed", 100).unwrap();
    assert_eq!(inv.marked, ["b1", "t1"]);
    assert!(!inv.dirty);
    let status = |id: &str| db.get("wsaa", id).unwrap().unwrap().status;
    assert_eq!(status("t1"), "needs_review");
    assert_eq!(status("b1"), "needs_review", "transitive");
    for id in ["e1", "u1", "c1", "c2", "d1"] {
        assert_eq!(status(id), "current", "{id} must be unaffected");
    }
    // history stays accessible: the changed record is a new revision of the same id
    assert_eq!(db.get("wsaa", "d1").unwrap().unwrap().rev, 2);
    // revalidation is explicit, re-binds to current revisions and refuses a non-current support
    assert!(db.revalidate("wsaa", "t1").unwrap());
    assert_eq!(db.is_valid("wsaa", "t1").unwrap(), Some(true));
    assert_eq!(
        db.is_valid("wsaa", "b1").unwrap(),
        Some(false),
        "b1 still needs review"
    );
    assert!(db.revalidate("wsaa", "b1").unwrap());
    db.supersede("wsaa", "d1", "d1", 100).ok();
    db.conn
        .execute("UPDATE mem SET status = 'superseded' WHERE id = 'd1'", [])
        .unwrap();
    assert!(
        !db.revalidate("wsaa", "t1").unwrap(),
        "cannot revalidate against a superseded support"
    );
}

#[test]
fn invalidation_terminates_on_cycles_and_reports_budget_exhaustion() {
    let db = small_db();
    let inv = db.revise("wsaa", "c1", "c1 changed", 100).unwrap();
    assert_eq!(
        inv.marked,
        ["c2"],
        "cycle marked once, changed record not marked by itself"
    );
    let db = small_db();
    let inv = db.revise("wsaa", "d1", "d1 changed", 1).unwrap();
    assert!(
        inv.dirty && inv.marked.len() == 1,
        "budget exhaustion must be reported (dirty barrier)"
    );
}

#[test]
fn incremental_update_keeps_fts_and_vectors_consistent() {
    let db = small_db();
    assert_eq!(db.bm25("wsaa", "d1", 5, false).unwrap().len(), 1);
    let mut m = db.get("wsaa", "e1").unwrap().unwrap();
    m.rev = 2;
    m.title = "zebrafish".into();
    m.body = "completely different words".into();
    db.upsert(&m).unwrap();
    assert!(
        db.bm25("wsaa", "e1", 5, false).unwrap().is_empty(),
        "old terms must be removed from the index"
    );
    assert_eq!(db.bm25("wsaa", "zebrafish", 5, false).unwrap()[0].0, "e1");
    assert_eq!(db.get("wsaa", "e1").unwrap().unwrap().rev, 2);
    let vs = db.vectors_of("wsaa").unwrap();
    let e1 = &vs.iter().find(|v| v.0 == "e1").unwrap().1;
    assert!(
        kaiwen_retrieval_spike::vector::dot(
            e1,
            &hash_vector("zebrafish completely different words")
        ) > 0.99
    );
}

#[test]
fn bm25_prefers_title_matches() {
    let db = Db::open_memory(VARIANTS[0]).unwrap();
    let mk = |id: &str, title: &str, body: &str| Mem {
        ws: "wsaa".into(),
        id: id.into(),
        kind: "note".into(),
        status: "current".into(),
        rev: 1,
        title: title.into(),
        body: body.into(),
    };
    db.upsert(&mk(
        "body-only",
        "unrelated heading",
        "the codec appears here in the body",
    ))
    .unwrap();
    db.upsert(&mk("title-hit", "codec", "short body text"))
        .unwrap();
    assert_eq!(
        db.bm25("wsaa", "codec", 5, false).unwrap()[0].0,
        "title-hit"
    );
}

#[test]
fn rrf_is_deterministic_and_matches_the_formula() {
    let l1 = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    let l2 = vec!["b".to_string(), "a".to_string(), "d".to_string()];
    let f = rrf(&[l1.clone(), l2.clone()], 60.0, 10);
    // a and b both score 1/61 + 1/62: tie broken by id
    assert_eq!(
        f.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c", "d"]
    );
    let expect = 1.0 / 61.0 + 1.0 / 62.0;
    assert!((f[0].1 - expect).abs() < 1e-12 && (f[1].1 - expect).abs() < 1e-12);
    assert!((f[2].1 - 1.0 / 63.0).abs() < 1e-12);
    for _ in 0..20 {
        assert_eq!(rrf(&[l1.clone(), l2.clone()], 60.0, 10), f);
    }
    assert_eq!(rrf(&[l1, l2], 60.0, 2).len(), 2);
}

#[test]
fn exact_vector_search_matches_brute_force_and_is_deterministic() {
    let words = [
        "alpha", "beta", "gamma", "karar", "yazıcı", "okuyucu", "token", "index", "queue", "memory",
    ];
    let mut ix = ExactIndex::new();
    for i in 0..500usize {
        let text = format!(
            "{} {} {} {}",
            words[i % 10],
            words[(i * 7 + 3) % 10],
            words[(i * 3 + 1) % 10],
            i
        );
        ix.push(format!("v{i:04}"), &hash_vector(&text));
    }
    for q in ["alpha token", "karar yazıcı memory", "index 42", "zzz"] {
        let qv = hash_vector(q);
        assert_eq!(ix.search(&qv, 10), ix.search_naive(&qv, 10), "query {q}");
    }
    assert_eq!(hash_vector("karar yazıcı"), hash_vector("karar yazıcı"));
    assert_eq!(
        hash_vector("A b"),
        hash_vector("a B"),
        "case-insensitive tokens"
    );
    let v = hash_vector("something");
    assert_eq!(v.len(), DIM);
    assert_eq!(from_blob(&to_blob(&v)), v);
    let n: f32 = v.iter().map(|x| x * x).sum();
    assert!((n - 1.0).abs() < 1e-4);
    // no token overlap => near-zero cosine, which is why fusion needs a similarity threshold
    assert!(
        kaiwen_retrieval_spike::vector::dot(&hash_vector("aaaa bbbb"), &hash_vector("cccc dddd"))
            .abs()
            < 0.2
    );
}
