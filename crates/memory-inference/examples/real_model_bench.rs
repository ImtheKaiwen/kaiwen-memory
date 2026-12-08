//! Small, bounded CPU measurements of a real package (M5-C validation). Synthetic text only.
//!
//!     real_model_bench <installed-package-dir>
//!
//! Prints one JSON object. Memory and open sockets are observed from outside by
//! `tools/measure/run_real_model_bench.ps1` (the workspace forbids `unsafe`, so the process does
//! not query its own working set). Reads only the directory it is given; no network code.

use memory_core::index::Embedder;
use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
use memory_inference::engine::{LocalEmbedder, Purpose};
use memory_inference::package::load_verified;
use std::io::Write;
use std::time::{Duration, Instant};

const UNIT: &str = "Kedi ve köpek bahçede oynuyor. The cat and the dog play in the garden. ";

fn pct(sorted: &[f64], p: f64) -> f64 {
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[i]
}

fn stats(mut ms: Vec<f64>) -> serde_json::Value {
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    serde_json::json!({
        "n": ms.len(), "p50_ms": pct(&ms, 0.50), "p95_ms": pct(&ms, 0.95),
        "p99_ms": pct(&ms, 0.99), "max_ms": ms[ms.len() - 1],
    })
}

static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static PHASES: std::sync::Mutex<Vec<(String, f64)>> = std::sync::Mutex::new(Vec::new());

/// Record a phase end (milliseconds since the start of `main`) and pause briefly so that the
/// external memory sampler has a few samples inside the phase.
fn mark(phase: &str) {
    let ms = T0.get_or_init(Instant::now).elapsed().as_secs_f64() * 1e3;
    PHASES.lock().unwrap().push((phase.to_string(), ms));
    let _ = std::io::stderr().flush();
    std::thread::sleep(Duration::from_millis(500));
}

/// A text whose prompt is about `target` tokens (calibrated with the model's own tokenizer).
fn text_of(e: &LocalEmbedder, target: usize) -> (String, usize) {
    let mut n = 1;
    loop {
        let t = UNIT.repeat(n);
        let len = e.token_ids(Purpose::Document, &t).unwrap().len();
        if len >= target || n > 200 {
            return (t, len);
        }
        n += 1;
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("package dir");
    let dir = std::path::Path::new(&dir);
    T0.get_or_init(Instant::now);
    mark("start");

    // 1. verification and read alone (hash of every file, buffers kept), then the full open
    let t = Instant::now();
    let pkg = load_verified(dir).expect("verify");
    let verify_ms = t.elapsed().as_secs_f64() * 1e3;
    drop(pkg);
    mark("verified");
    let t = Instant::now();
    let e = LocalEmbedder::open(
        dir,
        vec![Box::new(CandleCpuFactory)],
        DevicePolicy::default(),
    )
    .expect("open");
    let open_ms = t.elapsed().as_secs_f64() * 1e3;
    mark("loaded");

    // 2. headline latency: one 32-token document, warm, 200 calls
    let (short, short_len) = text_of(&e, 32);
    for _ in 0..5 {
        e.embed(std::slice::from_ref(&short)).unwrap();
    }
    mark("warm");
    let mut lat = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        e.embed(std::slice::from_ref(&short)).unwrap();
        lat.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let headline = stats(lat);
    mark("headline");

    // 3. grid: input length x batch size, time-bounded per cell
    let mut grid = Vec::new();
    for target in [8usize, 32, 128, 512] {
        let (text, len) = text_of(&e, target);
        let len = len.min(512);
        for batch in [1usize, 2, 4, 8] {
            let texts: Vec<String> = vec![text.clone(); batch];
            e.embed(&texts).unwrap(); // warm-up for this shape
            let mut lat = Vec::new();
            let start = Instant::now();
            while lat.len() < 5 || (start.elapsed() < Duration::from_millis(2500) && lat.len() < 60)
            {
                let t = Instant::now();
                e.embed(&texts).unwrap();
                lat.push(t.elapsed().as_secs_f64() * 1e3);
            }
            let mut sorted = lat.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med = pct(&sorted, 0.5);
            let mut cell = stats(lat);
            cell["tokens"] = len.into();
            cell["batch"] = batch.into();
            cell["texts_per_s"] = (batch as f64 / (med / 1e3)).into();
            cell["tokens_per_s"] = ((batch * len) as f64 / (med / 1e3)).into();
            grid.push(cell);
        }
    }
    mark("grid");

    // 3b. the same texts for every model (token-calibrated cells above are not the same text):
    // 48 distinct chunks of 1000 characters, as the index stores them, and one short query
    let chunks: Vec<String> = (0..48)
        .map(|i| {
            format!("{i}. {UNIT}")
                .repeat(14)
                .chars()
                .take(1000)
                .collect()
        })
        .collect();
    let chunk_tokens = e.token_ids(Purpose::Document, &chunks[0]).unwrap().len();
    let mut passes = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        e.embed(&chunks).unwrap();
        passes.push(chunks.len() as f64 / t.elapsed().as_secs_f64());
    }
    passes.sort_by(f64::total_cmp);
    let query = "Fatura servisi hangi veritabanını kullanıyor?";
    let query_tokens = e.token_ids(Purpose::Query, query).unwrap().len();
    let mut lat = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        e.embed_query(query).unwrap();
        lat.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let same_text = serde_json::json!({
        "chunk_chars": 1000, "chunk_tokens": chunk_tokens, "chunks": chunks.len(),
        "chunks_per_s_median_of_3": passes[1], "chunks_per_s_min_max": [passes[0], passes[2]],
        "query_tokens": query_tokens, "query": stats(lat),
    });
    mark("same-text");

    // 4. unload and reload (files are in the OS cache by now: not a cold-disk figure)
    e.unload();
    mark("unloaded");
    std::thread::sleep(Duration::from_millis(1500));
    let t = Instant::now();
    e.embed(std::slice::from_ref(&short)).unwrap();
    let reload_ms = t.elapsed().as_secs_f64() * 1e3;
    mark("reloaded");

    println!(
        "{}",
        serde_json::json!({
            "package_verify_read_ms": verify_ms,
            "open_total_ms": open_ms,
            "reload_first_embed_ms": reload_ms,
            "headline_tokens": short_len,
            "headline_batch1": headline,
            "grid": grid,
            "same_text": same_text,
            "stats": format!("{:?}", e.stats()),
            "phase_end_ms": PHASES.lock().unwrap().iter().map(|(n, t)| serde_json::json!({"phase": n, "ms": t})).collect::<Vec<_>>(),
            "threads": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        })
    );
    // hold the process briefly so an external observer can read the resident size
    std::thread::sleep(Duration::from_millis(2500));
}
