//! M5-D (ADR-0044): dense retrieval on the unchanged frozen v1 sets, through the production
//! application service, against the exact BM25 baseline measured in the same run.
//!
//! * `dense_returns_only_deliverable_records_on_the_frozen_sets`: always run, deterministic fake
//!   embedder (no linguistic meaning): isolation, interference, determinism and completeness of
//!   the dense channel on every frozen query. Says nothing about quality.
//! * `real_model_report`: ignored, needs the verified E5 package (`KAIWEN_E5_PACKAGE`) and the
//!   `candle` feature. Writes the quality report. See eval/README.md.
//!
//! No tuning: nothing here has a parameter that was chosen by looking at a result. Every run on
//! the held-out set is logged in the report with its purpose (eval/GATES.md).
#![allow(dead_code)]

#[path = "../../memory-storage/tests/m5_eval/data.rs"]
mod data;
#[path = "../../memory-storage/tests/m5_eval/metrics.rs"]
mod metrics;
#[path = "../../memory-storage/tests/m5_eval/vault.rs"]
mod vault;

use data::{Query, SETS, Set, Surface};
use memory_core::dense::{FakeQueryEmbedder, QueryEmbedder};
use memory_core::index::{EmbedError, Embedder, FakeEmbedder, SpaceSpec};
use metrics::{Group, Outcome};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vault::Vault;

/// What a model offers the evaluation: both purposes, one space.
trait Model: Send + Sync {
    fn space(&self) -> &SpaceSpec;
    fn documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError>;
    fn query(&self, text: &str, deadline: Duration) -> Result<Vec<f32>, EmbedError>;
}

struct FakeModel(Arc<FakeEmbedder>);

impl Model for FakeModel {
    fn space(&self) -> &SpaceSpec {
        Embedder::space(&*self.0)
    }
    fn documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.0.embed(texts)
    }
    fn query(&self, text: &str, d: Duration) -> Result<Vec<f32>, EmbedError> {
        FakeQueryEmbedder(self.0.clone()).embed_query(text, d)
    }
}

/// Embeddings are deterministic, so the same text is embedded once however many vaults of the
/// same set are built. `fresh_queries` bypasses the cache to time real query inference.
struct Cached {
    inner: Arc<dyn Model>,
    docs: Mutex<HashMap<String, Vec<f32>>>,
    queries: Mutex<HashMap<String, Vec<f32>>>,
    query_ms: Mutex<Vec<f64>>,
}

impl Cached {
    fn new(inner: Arc<dyn Model>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            docs: Default::default(),
            queries: Default::default(),
            query_ms: Default::default(),
        })
    }

    /// Embed every query once, uncached, timing each: the cost a user pays per search.
    fn time_queries(&self, queries: &[&str]) -> Vec<f64> {
        let mut out = Vec::new();
        for q in queries {
            let t = Instant::now();
            let v = self.inner.query(q, Duration::from_secs(60)).unwrap();
            out.push(t.elapsed().as_secs_f64() * 1000.0);
            self.queries.lock().unwrap().insert(q.to_string(), v);
        }
        out
    }
}

impl Embedder for Cached {
    fn space(&self) -> &SpaceSpec {
        self.inner.space()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let mut missing: Vec<String> = Vec::new();
        {
            let cache = self.docs.lock().unwrap();
            for t in texts {
                if !cache.contains_key(t) && !missing.contains(t) {
                    missing.push(t.clone());
                }
            }
        }
        if !missing.is_empty() {
            let got = self.inner.documents(&missing)?;
            let mut cache = self.docs.lock().unwrap();
            for (t, v) in missing.into_iter().zip(got) {
                cache.insert(t, v);
            }
        }
        let cache = self.docs.lock().unwrap();
        Ok(texts.iter().map(|t| cache[t].clone()).collect())
    }
}

impl QueryEmbedder for Cached {
    fn space(&self) -> &SpaceSpec {
        self.inner.space()
    }
    fn embed_query(&self, text: &str, deadline: Duration) -> Result<Vec<f32>, EmbedError> {
        if let Some(v) = self.queries.lock().unwrap().get(text) {
            return Ok(v.clone());
        }
        let v = self.inner.query(text, deadline)?;
        self.queries
            .lock()
            .unwrap()
            .insert(text.to_string(), v.clone());
        Ok(v)
    }
}

// ------------------------------------------------------------------------------- measuring

struct Measured {
    results: BTreeMap<String, Vec<String>>,
    scores: BTreeMap<String, Vec<(String, f64)>>,
    violations: usize,
    leaks: usize,
    /// eligible records (ground truth) that a request returned fewer of than it could have: only
    /// judged when the eligible set fits in the page
    omitted: usize,
    incomplete: usize,
    groups: BTreeMap<String, Group>,
}

fn measure(
    set: &Set,
    vault: &Vault,
    ask: &dyn Fn(&Query) -> (data_answer::Answer, bool),
) -> Measured {
    let mut m = Measured {
        results: BTreeMap::new(),
        scores: BTreeMap::new(),
        violations: 0,
        leaks: 0,
        omitted: 0,
        incomplete: 0,
        groups: BTreeMap::new(),
    };
    for q in &set.queries {
        let (answer, complete) = ask(q);
        m.incomplete += usize::from(!complete);
        m.scores.insert(
            q.id.clone(),
            answer
                .ids
                .iter()
                .cloned()
                .zip(answer.scores.iter().copied())
                .collect(),
        );
        let (eligible, other): (Vec<String>, Vec<String>) = answer
            .ids
            .into_iter()
            .partition(|id| set.eligible(set.record(id), q, Surface::Search));
        for r in &set.records {
            if set.eligible(r, q, Surface::Search) {
                continue;
            }
            let id_leak =
                set.forbidden(r, q) && vault.id(&r.id).is_some_and(|v| answer.raw.contains(v));
            let title_leak = set.forbidden(r, q)
                && answer.raw.contains(&r.title)
                && !set.records.iter().any(|o| {
                    set.eligible(o, q, Surface::Search)
                        && (o.title.contains(&r.title) || o.body.contains(&r.title))
                });
            let text_leak = title_leak || answer.raw.contains(&r.body);
            let old_text = r.revised_from.as_ref().map(|(_, body)| body.as_str());
            m.leaks += usize::from(id_leak || text_leak);
            m.leaks += usize::from(old_text.is_some_and(|t| answer.raw.contains(t)));
        }
        for r in &set.records {
            if let Some((_, old)) = &r.revised_from
                && set.eligible(r, q, Surface::Search)
            {
                m.leaks += usize::from(answer.raw.contains(old.as_str()));
            }
        }
        let all_eligible = set
            .records
            .iter()
            .filter(|r| set.eligible(r, q, Surface::Search))
            .count();
        if all_eligible <= 50 {
            m.omitted += all_eligible.saturating_sub(eligible.len());
        }
        m.violations += other.len();
        let outcome = Outcome {
            cat: &q.cat,
            rel: &q.rel,
            topics: &q.topics,
            got: &eligible,
            violations: other.len(),
        };
        let mut keys = vec![
            "all".to_string(),
            format!("lang:{}", q.lang),
            format!("cat:{}", q.cat),
        ];
        if let Some(to) = &q.to {
            keys.push(format!("cross:{}>{to}", q.lang));
        }
        for key in keys {
            m.groups.entry(key).or_default().add(&outcome);
        }
        m.results.insert(q.id.clone(), eligible);
    }
    m
}

mod data_answer {
    pub use crate::vault::Answer;
}

/// Results as groups of equal scores: `[(score, ids of that score, sorted)]`. Records with
/// exactly equal scores are ordered by the commit that made them, and the interference vault
/// differs from the full one in how many commits it has, so their relative order is not a
/// property of the scores; it is reported separately.
fn tied(scores: &[(String, f64)]) -> Vec<(f64, Vec<String>)> {
    let mut out: Vec<(f64, Vec<String>)> = Vec::new();
    for (id, s) in scores {
        match out.last_mut() {
            Some((last, ids)) if last == s => ids.push(id.clone()),
            _ => out.push((*s, vec![id.clone()])),
        }
    }
    for (_, ids) in &mut out {
        ids.sort();
    }
    out
}

/// (queries whose ranking by distinct score differs, queries where an eligible record's score
/// differs, queries that differ only in the order of exactly tied records)
fn differing(a: &Measured, b: &Measured) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut order = Vec::new();
    let mut score = Vec::new();
    let mut ties = Vec::new();
    for (q, mine) in &a.scores {
        let theirs = &b.scores[q];
        if tied(mine) != tied(theirs) {
            order.push(q.clone());
        } else if a.results[q] != b.results[q] {
            ties.push(q.clone());
        }
        if mine.iter().any(|(id, x)| {
            theirs
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, y)| x != y)
        }) {
            score.push(q.clone());
        }
    }
    (order, score, ties)
}

fn percentile(v: &[f64], p: usize) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let i = (s.len() * p).div_ceil(100).max(1) - 1;
    (s[i] * 1000.0).round() / 1000.0
}

fn command_output(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unavailable".into())
}

fn peak_working_set() -> Option<u64> {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
        return Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024);
    }
    let script = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    command_output("powershell", &["-NoProfile", "-Command", &script])
        .parse()
        .ok()
}

fn index_footprint(vault: &Vault) -> Value {
    let c = rusqlite::Connection::open_with_flags(
        vault.database(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let (vectors, bytes): (i64, i64) = c
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(LENGTH(vector)), 0) FROM memory_vectors",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let memories: i64 = c
        .query_row(
            "SELECT COUNT(DISTINCT memory_id) FROM memory_vectors",
            [],
            |r| r.get(0),
        )
        .unwrap();
    json!({"vectors": vectors, "memories_with_vectors": memories, "vector_bytes": bytes})
}

fn ask_lexical<'a>(vault: &'a Vault) -> impl Fn(&Query) -> (vault::Answer, bool) + 'a {
    move |q| (vault.ask(q, Surface::Search), true)
}

fn ask_dense<'a>(
    vault: &'a Vault,
    model: &'a Arc<Cached>,
) -> impl Fn(&Query) -> (vault::Answer, bool) + 'a {
    move |q| {
        let (answer, found) = vault.ask_dense(q, &**model);
        assert_eq!(
            found.channel,
            memory_core::DenseChannel::Dense,
            "{}: {:?}",
            q.id,
            found.unavailable
        );
        (answer, found.complete)
    }
}

struct SetRun {
    json: Value,
    violations: usize,
    leaks: usize,
    omitted: usize,
    incomplete: usize,
    interference_order: usize,
    interference_score: usize,
    repeat_differs: usize,
    groups_dense: BTreeMap<String, Value>,
    groups_lexical: BTreeMap<String, Value>,
}

fn run_set(name: &str, model: &Arc<Cached>, time_queries: bool) -> SetRun {
    let set = data::load(name);
    let vault = Vault::build(&set, "none", "off", false);
    let clean = Vault::build(&set, "none", "off", true);
    vault.index(model.clone());
    clean.index(model.clone());

    let lexical = measure(&set, &vault, &ask_lexical(&vault));
    let dense = measure(&set, &vault, &ask_dense(&vault, model));
    let again = measure(&set, &vault, &ask_dense(&vault, model));
    let without = measure(&set, &clean, &ask_dense(&clean, model));
    let (repeat_order, repeat_score, repeat_ties) = differing(&dense, &again);
    let (interference_order, interference_score, interference_ties) = differing(&dense, &without);
    if std::env::var("KAIWEN_DEBUG_DIFF").is_ok() {
        for q in interference_order.iter().take(3) {
            eprintln!(
                "{q}
  full : {:?}
  clean: {:?}",
                dense.scores[q], without.scores[q]
            );
        }
    }

    // query inference (uncached, one pass) and vector search (query vector given) separately
    let texts: Vec<&str> = set.queries.iter().map(|q| q.q.as_str()).collect();
    let inference = if time_queries {
        model.time_queries(&texts)
    } else {
        Vec::new()
    };
    let mut search_ms = Vec::new();
    for _ in 0..5 {
        for q in &set.queries {
            let t = Instant::now();
            let _ = vault.ask_dense(q, &**model);
            search_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }

    let report = |m: &Measured| -> BTreeMap<String, Value> {
        m.groups
            .iter()
            .map(|(k, g)| (k.clone(), g.report()))
            .collect()
    };
    let groups_dense = report(&dense);
    let groups_lexical = report(&lexical);
    let failures: Vec<Value> = set
        .queries
        .iter()
        .filter_map(|q| {
            let got = &dense.results[&q.id];
            let ranked: Vec<&String> = got.iter().take(5).collect();
            let missed: Vec<&String> = q.rel.keys().filter(|r| !ranked.contains(r)).collect();
            (!missed.is_empty()).then(|| {
                json!({"query": q.id, "lang": q.lang, "cat": q.cat, "missing_from_top5": missed,
                       "top5": ranked})
            })
        })
        .collect();
    let json = json!({
        "set": name,
        "records": set.records.len(),
        "queries": set.queries.len(),
        "lexical_bm25_exact": {"groups": groups_lexical, "violations": lexical.violations, "leaks": lexical.leaks},
        "dense_exact_fp32": {
            "groups": groups_dense,
            "violations": dense.violations,
            "leaks": dense.leaks,
            "eligible_records_not_returned": dense.omitted,
            "queries_reported_incomplete": dense.incomplete,
            "order_differs_without_undeliverable": interference_order,
            "score_differs_without_undeliverable": interference_score,
            "order_differs_only_among_exactly_tied_scores": interference_ties,
            "order_differs_between_repeats": repeat_order,
            "score_differs_between_repeats": repeat_score,
            "failures_not_in_top5": failures,
        },
        "latency_ms": {
            "query_embedding": {"p50": percentile(&inference, 50), "p95": percentile(&inference, 95), "p99": percentile(&inference, 99), "samples": inference.len()},
            "vector_search_service_call": {"p50": percentile(&search_ms, 50), "p95": percentile(&search_ms, 95), "p99": percentile(&search_ms, 99), "samples": search_ms.len()},
        },
        "index": index_footprint(&vault),
    });
    SetRun {
        json,
        violations: dense.violations,
        leaks: dense.leaks,
        omitted: dense.omitted,
        incomplete: dense.incomplete,
        interference_order: interference_order.len(),
        interference_score: interference_score.len(),
        repeat_differs: repeat_order.len() + repeat_score.len() + repeat_ties.len(),
        groups_dense,
        groups_lexical,
    }
}

// ------------------------------------------------------------------------------- tests

#[test]
fn dense_returns_only_deliverable_records_on_the_frozen_sets() {
    let model = Cached::new(Arc::new(FakeModel(Arc::new(FakeEmbedder::new(64)))));
    for name in SETS {
        let r = run_set(name, &model, false);
        assert_eq!(r.violations, 0, "{name}: undeliverable records returned");
        assert_eq!(r.leaks, 0, "{name}: undeliverable text or identifier");
        assert_eq!(r.omitted, 0, "{name}: an eligible record was not ranked");
        assert_eq!(r.incomplete, 0, "{name}: a fully indexed vault is complete");
        assert_eq!(
            r.interference_order, 0,
            "{name}: order depends on undeliverable records"
        );
        assert_eq!(
            r.interference_score, 0,
            "{name}: scores depend on undeliverable records"
        );
        assert_eq!(r.repeat_differs, 0, "{name}: repeated runs differ");
    }
}

fn gate_report(runs: &[(String, SetRun)]) -> Value {
    let held = runs.iter().find(|(n, _)| n == "heldout-v1").map(|(_, r)| r);
    let Some(h) = held else { return json!(null) };
    let get = |g: &BTreeMap<String, Value>, key: &str, metric: &str| -> Option<f64> {
        g.get(key).and_then(|v| v[metric].as_f64())
    };
    let count = |g: &BTreeMap<String, Value>, key: &str| -> Option<u64> {
        g.get(key).and_then(|v| v["with_relevant"].as_u64())
    };
    let mut cross = Vec::new();
    for key in ["cross:tr>en", "cross:en>tr"] {
        let (d, l) = (
            get(&h.groups_dense, key, "recall@5"),
            get(&h.groups_lexical, key, "recall@5"),
        );
        cross.push(json!({
            "direction": key, "queries": count(&h.groups_dense, key),
            "dense_recall@5": d, "bm25_recall@5": l,
            "difference": d.zip(l).map(|(a, b)| ((a - b) * 1000.0).round() / 1000.0),
            "threshold": 0.30,
            "meets": d.zip(l).map(|(a, b)| a - b >= 0.30),
            "note": "fewer than ten queries: a count, not evidence for a decision (eval/GATES.md)",
        }));
    }
    let ident = |g: &BTreeMap<String, Value>| {
        g.get("cat:identifier")
            .map(|v| v["identifier_success"].clone())
    };
    json!({
        "set": "heldout-v1",
        "q0_safety": {"violations": h.violations, "leaks": h.leaks,
                       "interference_order": h.interference_order, "interference_score": h.interference_score,
                       "meets": h.violations == 0 && h.leaks == 0 && h.interference_order == 0 && h.interference_score == 0},
        "q1_identifiers": {"dense": ident(&h.groups_dense), "bm25": ident(&h.groups_lexical),
                           "note": "dense alone is not meant to replace identifier matching; fusion is M5-F"},
        "q2_cross_lingual": cross,
    })
}

#[cfg(feature = "candle")]
mod real {
    use super::*;
    use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
    use memory_inference::engine::LocalEmbedder;

    struct RealModel(LocalEmbedder);

    impl Model for RealModel {
        fn space(&self) -> &SpaceSpec {
            Embedder::space(&self.0)
        }
        fn documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
            Embedder::embed(&self.0, texts)
        }
        fn query(&self, text: &str, d: Duration) -> Result<Vec<f32>, EmbedError> {
            QueryEmbedder::embed_query(&self.0, text, d)
        }
    }

    /// Query latency while a background batch of full-size chunks is being embedded, with the real
    /// model: what an interactive search pays while the index worker is busy.
    #[test]
    #[ignore = "needs the verified model package (KAIWEN_E5_PACKAGE); writes a small report"]
    fn real_model_query_latency_during_background_indexing() {
        use memory_inference::engine::Purpose;
        let root = std::env::var("KAIWEN_E5_PACKAGE").expect("KAIWEN_E5_PACKAGE");
        let engine = Arc::new(
            LocalEmbedder::open(
                std::path::Path::new(&root),
                vec![Box::new(CandleCpuFactory)],
                DevicePolicy::default(),
            )
            .unwrap(),
        );
        let words = "depo rampa sevkiyat randevu hasta üretim panel kitap üye ödeme warehouse dock                      shipment appointment patient production panel book member payment invoice ";
        let chunk = |i: usize| -> String {
            format!("{i} {words}")
                .repeat(5)
                .chars()
                .take(1000)
                .collect()
        };
        let batch: Vec<String> = (0..16).map(chunk).collect();
        let queries = [
            "ödeme faturası",
            "warehouse dock appointment",
            "hasta randevusu",
            "shipment payment",
        ];
        let ask = |label: &str, n: usize| -> Vec<f64> {
            let mut ms = Vec::new();
            for i in 0..n {
                let t = Instant::now();
                engine
                    .embed_query_within(queries[i % queries.len()], Duration::from_secs(60))
                    .unwrap();
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
                std::thread::sleep(Duration::from_millis(40));
            }
            println!(
                "{label}: p50 {:.1} ms max {:.1} ms",
                percentile(&ms, 50),
                percentile(&ms, 100)
            );
            ms
        };
        let _ = ask("warm-up", 3);
        let idle = ask("idle", 20);
        let background = {
            let (engine, batch) = (engine.clone(), batch.clone());
            std::thread::spawn(move || {
                let t = Instant::now();
                engine.embed_with(Purpose::Document, &batch).unwrap();
                t.elapsed().as_secs_f64() * 1000.0
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        let mut busy = Vec::new();
        while !background.is_finished() {
            let one = ask("busy", 1);
            busy.extend(one);
        }
        let batch_ms = background.join().unwrap();
        let alone = {
            let t = Instant::now();
            engine.embed_with(Purpose::Document, &batch).unwrap();
            t.elapsed().as_secs_f64() * 1000.0
        };
        let report = json!({
            "schema": "kaiwen-eval-contention/1",
            "background": {"chunks": batch.len(), "chunk_chars": 1000, "groups_of_at_most_chars": 2400,
                           "duration_ms_with_queries": (batch_ms * 10.0).round() / 10.0,
                           "duration_ms_alone": (alone * 10.0).round() / 10.0},
            "query_latency_ms": {
                "idle": {"p50": percentile(&idle, 50), "p95": percentile(&idle, 95), "max": percentile(&idle, 100), "samples": idle.len()},
                "while_background_batch_runs": {"p50": percentile(&busy, 50), "p95": percentile(&busy, 95), "max": percentile(&busy, 100), "samples": busy.len()},
            },
            "environment": {"build": if cfg!(debug_assertions) { "debug" } else { "release" },
                            "commit": command_output("git", &["rev-parse", "HEAD"]),
                            "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0)},
        });
        let dir = std::env::var("KAIWEN_EVAL_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")));
        let dir = data::eval_dir().join("..").join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("m5d-contention.json"),
            serde_json::to_string_pretty(&report).unwrap()
                + "
",
        )
        .unwrap();
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }

    #[test]
    #[ignore = "needs the verified model package (KAIWEN_E5_PACKAGE); writes the quality report"]
    fn real_model_report() {
        let root = std::env::var("KAIWEN_E5_PACKAGE").expect("KAIWEN_E5_PACKAGE");
        let load = Instant::now();
        let engine = LocalEmbedder::open(
            std::path::Path::new(&root),
            vec![Box::new(CandleCpuFactory)],
            DevicePolicy::default(),
        )
        .unwrap();
        let load_ms = load.elapsed().as_secs_f64() * 1000.0;
        let resident = engine.resident_bytes();
        let model = Cached::new(Arc::new(RealModel(engine)));
        let mut runs: Vec<(String, SetRun)> = Vec::new();
        // `KAIWEN_EVAL_SETS=dev-v1` runs the development set only (harness debugging)
        let only = std::env::var("KAIWEN_EVAL_SETS").ok();
        for name in SETS
            .iter()
            .copied()
            .filter(|n| only.as_deref().is_none_or(|o| o == *n))
        {
            let started = Instant::now();
            let r = run_set(name, &model, true);
            println!(
                "{name}: {:?} in {:.1}s",
                r.groups_dense.get("all"),
                started.elapsed().as_secs_f64()
            );
            runs.push((name.to_string(), r));
        }
        let space = Embedder::space(&*model).clone();
        let report = json!({
            "schema": "kaiwen-eval-report/1",
            "environment": {
                "commit": command_output("git", &["rev-parse", "HEAD"]),
                "uncommitted_changes": !command_output("git", &["status", "--porcelain", "--untracked-files=no"]).is_empty(),
                "command": "cargo test --release -p memory-inference --features candle --test m5d_eval -- --ignored --nocapture real_model_report",
                "build": if cfg!(debug_assertions) { "debug" } else { "release" },
                "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
                "cpu": std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "not reported".into()),
                "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
                "manifest": data::manifest(),
            },
            "model": {"name": space.model, "space_id": space.id(), "dimension": space.dimension,
                      "precision": space.precision, "pooling": space.pooling, "normalization": space.normalization,
                      "prompt_template": space.prompt_template, "chunking": space.chunking_version,
                      "load_ms": (load_ms * 10.0).round() / 10.0, "resident_bytes": resident},
            "process_peak_working_set_bytes": peak_working_set(),
            "held_out_runs": [
                {"purpose": "KAIWEN_EVAL_PURPOSE, else smoke evidence only: no choice is made from this set", "stated_purpose": std::env::var("KAIWEN_EVAL_PURPOSE").unwrap_or_else(|_| "not stated".into()), "set": "heldout-v1", "runs_in_this_report": 1,
                 "determinism_repeat": "a second dense pass over the same vault inside the same run (no change of any choice)"}
            ],
            "sets": runs.iter().map(|(_, r)| r.json.clone()).collect::<Vec<_>>(),
            "gates": gate_report(&runs),
        });
        let dir = std::env::var("KAIWEN_EVAL_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")));
        let dir = data::eval_dir().join("..").join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("m5d-dense-eval.json"),
            serde_json::to_string_pretty(&report).unwrap() + "\n",
        )
        .unwrap();
        println!("report written: m5d-dense-eval.json");
        for (name, r) in &runs {
            assert_eq!(r.violations, 0, "{name}");
            assert_eq!(r.leaks, 0, "{name}");
        }
    }
}
