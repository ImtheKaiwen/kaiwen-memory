//! M0-B evaluation and bounded preliminary benchmark.
//!
//!   rbench eval   [--out DIR]            labelled-corpus quality metrics (fast, deterministic)
//!   rbench detail VARIANT_INDEX STRATEGY  per-query results (debugging aid)
//!   rbench perf   [--out DIR]            bounded performance experiment (~10 min hard cap)
//!
//! Databases for perf live under the OS temp dir. One run per configuration, small query samples.

use kaiwen_retrieval_spike::db::{Mem, WalkOpts};
use kaiwen_retrieval_spike::vector::{ExactIndex, hash_vector};
use kaiwen_retrieval_spike::{
    CORPUS_JSON, Corpus, Db, Edge, Engine, Mode, Strategy, VARIANTS, evaluate,
};
use kaiwen_storage_spike::rss;
use kaiwen_storage_spike::synth::Rng;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const STRATS: [(Strategy, &str); 5] = [
    (Strategy::A, "A bm25"),
    (Strategy::B, "B bm25+filters"),
    (Strategy::C, "C bm25+filters+graph"),
    (Strategy::D, "D hybrid rrf+dependency constraints"),
    (
        Strategy::BV,
        "B+V ablation: bm25+filters+dependency validity only",
    ),
];
const LANG_CATS: [&str; 8] = [
    "diacritics",
    "case",
    "inflection",
    "technical",
    "mixed",
    "phrase",
    "identifier",
    "duplicate",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docs/reports/data"));
    match args.first().map(String::as_str) {
        Some("eval") => eval(&out),
        Some("detail") => detail(args[1].parse().unwrap(), &args[2]),
        Some("perf") => perf(&out),
        _ => eprintln!("usage: rbench eval|detail|perf [--out DIR]"),
    }
}

fn m_json(m: &kaiwen_retrieval_spike::Metrics) -> Value {
    let r = |x: f64| (x * 1000.0).round() / 1000.0;
    json!({"queries": m.queries, "recall@5": r(m.recall5), "recall@10": r(m.recall10), "precision@5": r(m.precision5), "mrr": r(m.mrr),
           "stale_rate": r(m.stale_rate), "dependency_coverage": r(m.dep_coverage),
           "isolation_violations": m.isolation_violations, "no_answer_queries_returning_results": m.empty_queries_returning_results})
}

fn loaded(variant: usize) -> (Db, Corpus) {
    let c = Corpus::from_json(CORPUS_JSON);
    let db = Db::open_memory(VARIANTS[variant]).unwrap();
    c.load_into(&db).unwrap();
    (db, c)
}

fn eval(out: &PathBuf) {
    let mut variants = Vec::new();
    for (vi, v) in VARIANTS.iter().enumerate() {
        let (db, corpus) = loaded(vi);
        let mut eng = Engine::new(&db);
        for ws in corpus.workspaces() {
            eng.build_vectors(&ws).unwrap();
        }
        let mut per_cat = serde_json::Map::new();
        for cat in LANG_CATS {
            let m = evaluate(&eng, &corpus, Strategy::B, |q| q.cat == cat).unwrap();
            per_cat.insert(cat.into(), m_json(&m));
        }
        let lang = evaluate(&eng, &corpus, Strategy::B, |q| {
            LANG_CATS.contains(&q.cat.as_str())
        })
        .unwrap();
        let mut strat = serde_json::Map::new();
        for (s, name) in STRATS {
            let all = evaluate(&eng, &corpus, s, |_| true).unwrap();
            let dep = evaluate(&eng, &corpus, s, |q| {
                ["dependency", "historical", "cycle", "negative"].contains(&q.cat.as_str())
            })
            .unwrap();
            strat.insert(name.into(), json!({"all_queries": m_json(&all), "dependency_historical_cycle_negative": m_json(&dep)}));
        }
        variants.push(json!({"variant": v.name, "language_B": m_json(&lang), "language_B_by_category": per_cat, "strategies": strat}));
    }
    let c = Corpus::from_json(CORPUS_JSON);
    let doc = json!({"corpus": {"memories": c.mems.len(), "queries": c.queries.len()}, "variants": variants});
    std::fs::create_dir_all(out).unwrap();
    let f = out.join("m0-b-eval.json");
    std::fs::write(&f, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    println!("wrote {}", f.display());
    for v in doc["variants"].as_array().unwrap() {
        let l = &v["language_B"];
        println!(
            "{:42} lang(B) R@5 {} MRR {}",
            v["variant"].as_str().unwrap(),
            l["recall@5"],
            l["mrr"]
        );
    }
}

fn detail(vi: usize, strat: &str) {
    let (db, corpus) = loaded(vi);
    let mut eng = Engine::new(&db);
    for ws in corpus.workspaces() {
        eng.build_vectors(&ws).unwrap();
    }
    let s = match strat {
        "A" => Strategy::A,
        "B" => Strategy::B,
        "C" => Strategy::C,
        "BV" => Strategy::BV,
        _ => Strategy::D,
    };
    for q in &corpus.queries {
        let hits = eng.search(&q.ws, &q.text, q.mode, 5, s).unwrap();
        let ids: Vec<String> = hits
            .iter()
            .map(|h| format!("{}{}", h.id, if h.support { "+" } else { "" }))
            .collect();
        let ok = q
            .relevant
            .iter()
            .all(|r| ids.iter().any(|i| i.trim_end_matches('+') == r));
        println!(
            "{} {:4} {:12} {:42} want {:?} got {:?}",
            if ok { "ok  " } else { "MISS" },
            q.id,
            q.cat,
            q.text,
            q.relevant,
            ids
        );
    }
}

// ------------------------------------------------------------------------------ perf

const WORDS: &[&str] = &[
    "karar",
    "kayıt",
    "veritabanı",
    "yazıcı",
    "okuyucu",
    "kuyruk",
    "bağımlılık",
    "geri",
    "yükleme",
    "yedekleme",
    "çalışma",
    "alanı",
    "decision",
    "memory",
    "writer",
    "reader",
    "queue",
    "backup",
    "restore",
    "latency",
    "index",
    "token",
    "context",
    "revision",
    "ışık",
    "İstanbul",
    "ISPARTA",
    "şirket",
    "öğrenci",
    "güvenlik",
    "izolasyon",
    "benchmark",
    "checkpoint",
    "commit",
    "schema",
    "tokenizer",
];

fn synth_mem(rng: &mut Rng, i: u64, ws: &str) -> Mem {
    let n = 20 + rng.below(80) as usize;
    let mut body = String::new();
    for _ in 0..n {
        body.push_str(WORDS[rng.below(WORDS.len() as u64) as usize]);
        // ~10% numeric identifiers make some terms rare (realistic BM25 discrimination)
        if rng.below(10) == 0 {
            body.push_str(&format!("-{}", rng.below(5000)));
        }
        body.push(' ');
    }
    Mem {
        ws: ws.into(),
        id: format!("s{i:07}"),
        kind: "note".into(),
        status: "current".into(),
        rev: 1,
        title: format!(
            "record {} {}",
            WORDS[(i % WORDS.len() as u64) as usize],
            i % 997
        ),
        body,
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((p / 100.0 * v.len() as f64).ceil() as usize).clamp(1, v.len()) - 1]
}

fn lat(mut v: Vec<f64>) -> Value {
    let r = |x: f64| (x * 10.0).round() / 10.0;
    json!({"n": v.len(), "p50_us": r(pct(&mut v, 50.0)), "p95_us": r(pct(&mut v, 95.0)), "p99_us": r(pct(&mut v, 99.0))})
}

fn time_us<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = Instant::now();
    let r = f();
    (r, t.elapsed().as_secs_f64() * 1e6)
}

fn mem_now() -> Value {
    rss::current().map_or(Value::Null, |m| json!({"working_set_mb": m.working_set_bytes / 1_000_000, "peak_working_set_mb": m.peak_working_set_bytes / 1_000_000}))
}

/// One configuration: build, then bounded query samples. Returns JSON; honours the deadline.
fn run_scale(
    n: u64,
    variant_idx: usize,
    dir: &std::path::Path,
    deadline: Instant,
    samples: usize,
) -> Value {
    let v = VARIANTS[variant_idx];
    let path = dir.join(format!("r-{n}-v{variant_idx}.db"));
    let db = Db::open_file(&path, v).unwrap();
    let mut rng = Rng::new(0xB0B);
    let wss = ["wsaa", "wsbb", "wscc", "wsdd"];
    let t = Instant::now();
    db.conn.execute_batch("BEGIN").unwrap();
    for i in 0..n {
        let ws = wss[(i % 4) as usize];
        db.upsert(&synth_mem(&mut rng, i, ws)).unwrap();
        if i >= 2 {
            // two edges per record to earlier records of the same workspace (deterministic)
            for k in 0..2u64 {
                let j = rng.below(i / 4 + 1) * 4 + (i % 4);
                if j < i {
                    let kind = if (i + k) % 3 == 0 {
                        "depends_on"
                    } else {
                        "related_to"
                    };
                    db.add_edge(&Edge {
                        ws: ws.into(),
                        src: format!("s{i:07}"),
                        dst: format!("s{j:07}"),
                        kind: kind.into(),
                        weight: 0.7,
                        bound_rev: 1,
                    })
                    .unwrap();
                }
            }
        }
        if i % 5000 == 4999 {
            db.conn.execute_batch("COMMIT; BEGIN").unwrap();
        }
    }
    db.conn.execute_batch("COMMIT").unwrap();
    let build_s = t.elapsed().as_secs_f64();
    db.conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let size_mb = std::fs::metadata(&path)
        .map(|m| m.len() as f64 / 1e6)
        .unwrap_or(0.0);
    let dbstat = |filter: &str| -> i64 {
        db.conn
            .query_row(
                &format!("SELECT COALESCE(SUM(pgsize),0) FROM dbstat WHERE {filter}"),
                [],
                |r| r.get(0),
            )
            .unwrap_or(-1)
    };
    let (fts_bytes, other_bytes) = (dbstat("name LIKE 'fts_%'"), dbstat("name NOT LIKE 'fts_%'"));
    let mut eng = Engine::new(&db);
    let (_, vec_load_us) = time_us(|| {
        for ws in wss {
            eng.build_vectors(ws).unwrap();
        }
    });
    let mut out = json!({"records": n, "variant": v.name, "build_secs": (build_s * 100.0).round() / 100.0, "db_file_mb": (size_mb * 10.0).round() / 10.0,
        "fts_index_bytes": fts_bytes, "records_edges_vectors_and_their_indexes_bytes": other_bytes,
        "vector_load_ms": (vec_load_us / 1000.0).round(), "vector_matrix_mb": eng.vector_bytes() / 1_000_000, "mem": mem_now()});

    // query samples drawn from existing records (so they have answers)
    let mut queries: Vec<(String, String)> = Vec::new();
    let mut ids: Vec<(String, String)> = Vec::new();
    for _ in 0..samples {
        let i = rng.below(n);
        let ws = wss[(i % 4) as usize].to_string();
        let r = db.get(&ws, &format!("s{i:07}")).unwrap().unwrap();
        let words: Vec<&str> = r.body.split_whitespace().collect();
        let q = format!(
            "{} {}",
            words[rng.below(words.len() as u64) as usize],
            words[rng.below(words.len() as u64) as usize]
        );
        queries.push((ws.clone(), q));
        let j = rng.below(n);
        ids.push((wss[(j % 4) as usize].to_string(), format!("s{j:07}")));
    }
    let mut q = serde_json::Map::new();
    if Instant::now() < deadline {
        q.insert(
            "exact_id_lookup".into(),
            lat(ids
                .iter()
                .map(|(w, i)| time_us(|| db.get(w, i).unwrap()).1)
                .collect()),
        );
        q.insert(
            "metadata_list_current_top20".into(),
            lat((0..samples)
                .map(|k| time_us(|| db.list(wss[k % 4], "current", 20).unwrap()).1)
                .collect()),
        );
        q.insert(
            "fts_bm25_top10_scoped".into(),
            lat(queries
                .iter()
                .map(|(w, t)| time_us(|| db.bm25(w, t, 10, false).unwrap()).1)
                .collect()),
        );
        q.insert(
            "fts_bm25_top10_scoped_status_filter".into(),
            lat(queries
                .iter()
                .map(|(w, t)| time_us(|| db.bm25(w, t, 10, true).unwrap()).1)
                .collect()),
        );
        q.insert(
            "graph_bfs_depth2_max50".into(),
            lat(ids
                .iter()
                .map(|(w, i)| {
                    time_us(|| {
                        db.bfs(
                            w,
                            std::slice::from_ref(i),
                            &WalkOpts {
                                kinds: &["related_to", "depends_on"],
                                outgoing: true,
                                incoming: true,
                                max_depth: 2,
                                max_nodes: 50,
                            },
                        )
                        .unwrap()
                    })
                    .1
                })
                .collect()),
        );
        q.insert(
            "graph_recursive_cte_depth2".into(),
            lat(ids
                .iter()
                .map(|(w, i)| time_us(|| db.cte_walk(w, i, "depends_on", 2, 50).unwrap()).1)
                .collect()),
        );
        let vs: Vec<Vec<f32>> = queries.iter().map(|(_, t)| hash_vector(t)).collect();
        let mut ix = ExactIndex::new();
        for (id, vv) in db.vectors_of("wsaa").unwrap() {
            ix.push(id, &vv);
        }
        q.insert(
            "exact_vector_scan_top10_one_workspace".into(),
            lat(vs.iter().map(|x| time_us(|| ix.search(x, 10)).1).collect()),
        );
        q.insert("exact_vector_scan_vectors".into(), json!(ix.len()));
        q.insert(
            "hybrid_D_end_to_end_top10".into(),
            lat(queries
                .iter()
                .take(samples.min(100))
                .map(|(w, t)| {
                    time_us(|| eng.search(w, t, Mode::Current, 10, Strategy::D).unwrap()).1
                })
                .collect()),
        );
    }
    out["query_latency_us"] = Value::Object(q);

    let mut plans = serde_json::Map::new();
    plans.insert(
        "exact_id".into(),
        json!(
            db.explain(
                "SELECT * FROM mem WHERE workspace = 'wsaa' AND id = 's0000001'",
                []
            )
            .unwrap()
        ),
    );
    plans.insert("metadata_list".into(), json!(db.explain("SELECT id FROM mem WHERE workspace = 'wsaa' AND status = 'current' ORDER BY updated_seq DESC LIMIT 20", []).unwrap()));
    plans.insert("fts_scoped_bm25".into(), json!(db.explain("SELECT m.id, bm25(fts, 0.0, 4.0, 1.0) s FROM fts JOIN mem m ON m.rid = fts.rowid WHERE fts MATCH 'scope:\"wsaa\" AND (\"karar\")' AND m.workspace = 'wsaa' AND m.status = 'current' ORDER BY s LIMIT 10", []).unwrap()));
    plans.insert(
        "adjacency_out".into(),
        json!(
            db.explain(
                "SELECT dst, kind, weight FROM edges WHERE workspace = 'wsaa' AND src = 's0000010'",
                []
            )
            .unwrap()
        ),
    );
    plans.insert(
        "adjacency_in".into(),
        json!(
            db.explain(
                "SELECT src, kind, weight FROM edges WHERE workspace = 'wsaa' AND dst = 's0000010'",
                []
            )
            .unwrap()
        ),
    );
    plans.insert("recursive_cte".into(), json!(db.explain("WITH RECURSIVE walk(id, depth) AS (SELECT 's0000010', 0 UNION SELECT e.dst, w.depth + 1 FROM walk w JOIN edges e ON e.workspace = 'wsaa' AND e.src = w.id AND e.kind = 'depends_on' WHERE w.depth < 2) SELECT id, MIN(depth) FROM walk GROUP BY id", []).unwrap()));
    out["explain_query_plan"] = Value::Object(plans);

    // incremental update latency (FTS delete+insert, vector, revision) and inserts
    if Instant::now() < deadline {
        let upd: Vec<f64> = (0..samples.min(200))
            .map(|_| {
                let i = rng.below(n);
                let mut m = db
                    .get(wss[(i % 4) as usize], &format!("s{i:07}"))
                    .unwrap()
                    .unwrap();
                m.rev += 1;
                m.body.push_str(" updated");
                time_us(|| db.upsert(&m).unwrap()).1
            })
            .collect();
        let ins: Vec<f64> = (0..samples.min(200) as u64)
            .map(|k| time_us(|| db.upsert(&synth_mem(&mut rng, n + k, "wsaa")).unwrap()).1)
            .collect();
        let inv: Vec<f64> = (0..samples.min(100))
            .map(|_| {
                let i = rng.below(n);
                time_us(|| {
                    db.invalidate_dependents(wss[(i % 4) as usize], &format!("s{i:07}"), 1000)
                        .unwrap()
                })
                .1
            })
            .collect();
        out["incremental_us"] = json!({"update_record_with_fts_and_vector": lat(upd), "insert_record": lat(ins), "invalidate_dependents_bfs": lat(inv)});
    }
    out["mem_end"] = mem_now();
    drop(eng);
    drop(db);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
    }
    out
}

fn perf(out: &PathBuf) {
    let started = Instant::now();
    let budget = Duration::from_secs(600);
    let dir = std::env::temp_dir().join("kaiwen-retrieval-bench");
    assert!(kaiwen_storage_spike::looks_synchronised(&dir).is_none());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut runs: Vec<Value> = Vec::new();
    let mut note = String::from("complete");
    // 10k primary dataset: default, Turkic, ASCII-fold, trigram, trigram+fold index families
    for vi in [0usize, 4, 5, 3, 7] {
        if started.elapsed() > budget {
            note = format!("STOPPED by the 10-minute budget before variant {vi} at 10k");
            break;
        }
        eprintln!(
            "10k variant {vi} ({:.0}s elapsed)",
            started.elapsed().as_secs_f64()
        );
        runs.push(run_scale(10_000, vi, &dir, started + budget, 200));
    }
    // one representative 100k scenario, only if time remains
    if started.elapsed() < Duration::from_secs(330) {
        eprintln!(
            "100k variant 5 ({:.0}s elapsed)",
            started.elapsed().as_secs_f64()
        );
        runs.push(run_scale(100_000, 5, &dir, started + budget, 100));
    } else {
        note.push_str("; 100k scenario SKIPPED (budget)");
    }
    let (probe, _) = loaded(0);
    let sqlite: String = probe
        .conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap();
    let doc = json!({"meta": {"build": if cfg!(debug_assertions) {"debug"} else {"release"}, "sqlite_version": sqlite, "one_run_per_configuration": true,
        "contention_note": "preliminary: an unrelated compute-heavy workload may have been running", "total_secs": started.elapsed().as_secs(), "status": note,
        "git_sha": std::env::var("KAIWEN_GIT_SHA").ok(), "synchronous": "FULL (file DBs, WAL)"}, "runs": runs});
    std::fs::create_dir_all(out).unwrap();
    let f = out.join("m0-b-perf.json");
    std::fs::write(&f, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    println!(
        "wrote {} in {:.0}s ({})",
        f.display(),
        started.elapsed().as_secs_f64(),
        doc["meta"]["status"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
