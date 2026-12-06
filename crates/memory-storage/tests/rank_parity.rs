//! ADR-0041 step 1: with every row eligible, `rank::score` equals FTS5's `bm25()`; with a subset
//! eligible, it equals `bm25()` over a table that holds only that subset. SYNTHETIC text only.

use memory_core::search::{
    Clause, Expansion, Normalization, SearchConfig, fts_expression, normalize, prefix_clauses,
    query_clauses, scope_token,
};
use memory_storage::rank::{Tokenizer, docsize_total, score};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

const WS: &str = "ws_parity0001";

fn table(tokenize: &str, docs: &[(i64, String, String)], n: Normalization) -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(&format!(
        "CREATE VIRTUAL TABLE memory_fts USING fts5(scope, title, body, tokenize = '{tokenize}');
         CREATE VIRTUAL TABLE memory_terms USING fts5vocab('memory_fts', 'instance');"
    ))
    .unwrap();
    for (rid, title, body) in docs {
        c.execute(
            "INSERT INTO memory_fts(rowid, scope, title, body) VALUES (?1,?2,?3,?4)",
            params![
                rid,
                scope_token(WS),
                normalize(title, n),
                normalize(body, n)
            ],
        )
        .unwrap();
    }
    c
}

fn lengths(c: &Connection) -> HashMap<i64, i64> {
    c.prepare("SELECT id, sz FROM memory_fts_docsize")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, docsize_total(&r.get::<_, Vec<u8>>(1)?)))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn fts5(c: &Connection, clauses: &[Clause]) -> HashMap<i64, f64> {
    let Some(expression) = fts_expression(clauses, WS) else {
        return HashMap::new();
    };
    c.prepare(
        "SELECT rowid, -bm25(memory_fts, 0.0, 4.0, 1.0) FROM memory_fts WHERE memory_fts MATCH ?1",
    )
    .unwrap()
    .query_map([expression], |r| Ok((r.get(0)?, r.get(1)?)))
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn compare(label: &str, want: &HashMap<i64, f64>, got: &HashMap<i64, f64>) {
    let rows: BTreeSet<_> = want.keys().chain(got.keys()).collect();
    for row in rows {
        let (a, b) = (want.get(row), got.get(row));
        assert!(
            matches!((a, b), (Some(a), Some(b)) if (a - b).abs() <= 1e-9),
            "{label}: row {row}: fts5 {a:?}, own {b:?}"
        );
    }
}

/// Texts that stress tokenisation: Turkish casing and diacritics, identifiers, repeats,
/// overlapping phrases, combining marks, symbols, long records and words longer than a page.
fn hard_documents() -> Vec<(String, String)> {
    [
        (
            "İSTANBUL IŞIK ÇAĞRI",
            "istanbul ışık çağrı İstanbul'da ışığın çağrısı",
        ),
        ("istanbul isik cagri", "ISTANBUL ISIK CAGRI Işık IŞIK ışık"),
        (
            "ADR-0003 kaiwen-memory",
            "see ADR-0003 and adr 0003; kaiwen_memory kaiwen.memory/src",
        ),
        ("repeats", "ha ha ha ha ha"),
        ("overlap", "ab ab ab cd ab ab"),
        ("combining", "caf\u{65}\u{301} café CAFÉ cafe"),
        (
            "symbols",
            "C++ C# F* a.b.c ::path::to::thing --flag=value @user 100%",
        ),
        ("emoji", "kuyruk 🚀 kuyruğu 🚀🚀 kuyrukta"),
        (
            "long",
            "kuyruk uzun metin kuyruk uzun metin kuyruk uzun metin kuyruk uzun metin",
        ),
        ("empty body", "x"),
        (
            "title phrase tek yazıcı",
            "tek bir yazıcı; yazıcı tek; tek yazıcı",
        ),
        (
            "prefixes",
            "veri veritabanı veritabanları veritabanlarının vergi",
        ),
    ]
    .iter()
    .map(|(t, b)| (t.to_string(), b.to_string()))
    .chain([("big".to_string(), "dolgu ".repeat(400))])
    .collect()
}

const HARD_QUERIES: [&str; 22] = [
    "istanbul",
    "İSTANBUL IŞIK",
    "ışık çağrı",
    "isik cagri",
    "ADR-0003",
    "kaiwen-memory",
    "\"tek yazıcı\"",
    "\"ha ha\"",
    "\"ha ha ha\"",
    "\"ab ab\"",
    "ha ha ha",
    "cafe café",
    "C++ ::path::to::thing",
    "--flag=value",
    "kuyruk",
    "kuyruğu 🚀",
    "veritabanlarının",
    "veri vergi",
    "dolgu",
    "yok-boyle-bir-sey",
    "uzun metin kuyruk dolgu tek",
    "100% a.b.c",
];

fn corpus() -> (Vec<(i64, String, String)>, Vec<String>) {
    let mut docs = hard_documents();
    let mut queries: Vec<String> = HARD_QUERIES.iter().map(|q| q.to_string()).collect();
    for name in ["dev-v1", "heldout-v1"] {
        let path = format!("{}/../../eval/data/{name}.json", env!("CARGO_MANIFEST_DIR"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let text = |x: &Value| x.as_str().unwrap().to_string();
        for r in v["records"].as_array().unwrap() {
            docs.push((text(&r["title"]), text(&r["body"])));
        }
        for q in v["queries"].as_array().unwrap() {
            queries.push(text(&q["q"]));
        }
    }
    // every record title and a two-word phrase from every body, as queries
    for (title, body) in &docs {
        queries.push(title.clone());
        let words: Vec<&str> = body.split_whitespace().take(3).collect();
        queries.push(format!("\"{}\"", words.join(" ")));
    }
    let docs = docs
        .into_iter()
        .enumerate()
        .map(|(i, (t, b))| (i as i64 + 1, t, b))
        .collect();
    (docs, queries)
}

#[test]
fn scores_equal_fts5_for_every_tokenizer_normalisation_and_clause_kind() {
    let (docs, queries) = corpus();
    let mut compared = 0;
    for normalization in [
        Normalization::None,
        Normalization::Turkic,
        Normalization::TurkicAscii,
    ] {
        let tokenize = normalization.fts_tokenizer();
        let all = table(tokenize, &docs, normalization);
        let subset: Vec<_> = docs.iter().filter(|d| d.0 % 3 != 0).cloned().collect();
        let only = table(tokenize, &subset, normalization);
        let tokenizer = Tokenizer::new(tokenize).unwrap();
        let everything = lengths(&all);
        let mut eligible = everything.clone();
        eligible.retain(|row, _| row % 3 != 0);
        for prefix_len in [0u8, 5] {
            let cfg = SearchConfig {
                normalization,
                prefix_len,
                expansion: Expansion::Off,
            };
            for q in &queries {
                for clauses in [query_clauses(q, cfg), prefix_clauses(q, cfg)] {
                    let label = format!("{normalization:?} prefix {prefix_len} {q:?}");
                    let own = |eligible| {
                        score(&all, "memory_terms", &tokenizer, &clauses, eligible).unwrap()
                    };
                    let want = fts5(&all, &clauses);
                    compare(&label, &want, &own(&everything));
                    // ineligible rows influence nothing
                    compare(
                        &format!("subset {label}"),
                        &fts5(&only, &clauses),
                        &own(&eligible),
                    );
                    compared += usize::from(!want.is_empty());
                }
            }
        }
    }
    assert!(compared > 1000, "only {compared} queries had matches");
}

#[test]
fn field_weights_and_document_length_are_those_of_fts5() {
    let docs = vec![
        (1, "needle".to_string(), "hay".to_string()),
        (2, "hay".to_string(), "needle".to_string()),
        (3, "hay".to_string(), "hay ".repeat(300) + "needle"),
        (4, "hay".to_string(), "nothing".to_string()),
    ];
    let c = table("unicode61", &docs, Normalization::None);
    // scope + title + body tokens, including a length that needs a two-byte varint
    assert_eq!(lengths(&c)[&3], 1 + 1 + 301);
    let tokenizer = Tokenizer::new("unicode61").unwrap();
    let clauses = query_clauses("needle", SearchConfig::default());
    let got = score(&c, "memory_terms", &tokenizer, &clauses, &lengths(&c)).unwrap();
    assert!(got[&1] > got[&2] && got[&2] > got[&3]);
    compare("weights", &fts5(&c, &clauses), &got);
}
