//! M5-B cost harness (ignored by default): commit latency without a space, with a space whose
//! jobs queue, and while a worker runs; worker throughput; storage per vector. SYNTHETIC text and
//! the fake embedder. Writes JSON to `KAIWEN_EVAL_OUT` (default: the Cargo temporary directory).
//!
//! `cargo test --release -p memory-storage --test m5b_cost -- --ignored --nocapture cost_report`

use memory_core::index::*;
use memory_core::{Limits, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tempfile::TempDir;

const BASE: usize = 2000;
const COMMITS: usize = 400;

fn text(i: usize) -> (String, String) {
    let words = [
        "lantern", "harbour", "cupboard", "wick", "glass", "oil", "boat", "rope", "tide", "chart",
    ];
    let body: Vec<&str> = (0..40)
        .map(|k| words[(i * 7 + k * 3) % words.len()])
        .collect();
    (format!("note {i} {}", words[i % 10]), body.join(" "))
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
}

fn file_bytes(dir: &std::path::Path) -> u64 {
    let c = rusqlite::Connection::open(dir.join("vault.db")).unwrap();
    let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    let pages: i64 = c.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
    let size: i64 = c.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
    (pages * size) as u64
}

#[test]
#[ignore]
fn cost_report() {
    let cfg = VaultConfig::default();
    let dir = TempDir::new().unwrap();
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
    let mut n = 0usize;
    let mut add = |svc: &MemoryService<SqliteStore>| {
        let (title, content) = text(n);
        n += 1;
        let t = Instant::now();
        svc.create_memory(
            &owner,
            &ws,
            NewMemory {
                title,
                content,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        t.elapsed().as_secs_f64() * 1000.0
    };
    for _ in 0..BASE {
        add(&svc);
    }
    let phase = |label: &str, v: &mut Vec<f64>| {
        let r = serde_json::json!({
            "phase": label, "commits": v.len(),
            "p50_ms": pct(v, 0.50), "p95_ms": pct(v, 0.95), "p99_ms": pct(v, 0.99),
        });
        println!("{r}");
        r
    };

    let mut none: Vec<f64> = (0..COMMITS).map(|_| add(&svc)).collect();
    let r_none = phase("no space", &mut none);

    let e = Arc::new(FakeEmbedder::new(64));
    let before = file_bytes(dir.path());
    svc.index_create_space(&owner, &ws, e.space()).unwrap();
    let mut queued: Vec<f64> = (0..COMMITS).map(|_| add(&svc)).collect();
    let r_queued = phase("space, jobs queue, no worker", &mut queued);

    let run_with = |pause_us: u64, label: &str, add: &mut dyn FnMut() -> f64| {
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (store, e, stop) = (store.clone(), e.clone(), stop.clone());
            std::thread::spawn(move || {
                let config = WorkerConfig {
                    pause_us,
                    ..WorkerConfig::default()
                };
                let w = IndexWorker::new(store, e, "bench", config);
                let t = Instant::now();
                let mut stored = 0;
                while !stop.load(Ordering::SeqCst) {
                    let p = w.run_once().unwrap();
                    stored += p.stored;
                    std::thread::sleep(std::time::Duration::from_micros(pause_us.max(5000)));
                }
                (stored, t.elapsed().as_secs_f64())
            })
        };
        let mut v: Vec<f64> = (0..COMMITS).map(|_| add()).collect();
        let r = phase(label, &mut v);
        stop.store(true, Ordering::SeqCst);
        let (stored, secs) = worker.join().unwrap();
        (r, stored, secs)
    };
    let (r_running, stored_during, secs) = run_with(
        0,
        "space, worker running (5 ms between batches)",
        &mut || add(&svc),
    );
    let (r_throttled, stored_throttled, secs_throttled) = run_with(
        100_000,
        "space, worker running (100 ms between batches)",
        &mut || add(&svc),
    );

    // finish the rest alone to get throughput and size
    let t = Instant::now();
    let rest = IndexWorker::new(store.clone(), e.clone(), "rest", WorkerConfig::default())
        .run_until_idle()
        .unwrap();
    let rest_secs = t.elapsed().as_secs_f64();
    let after = file_bytes(dir.path());
    let st = svc.index_status(&owner, &ws).unwrap().remove(0);
    assert!(st.complete);
    let vectors = st.indexed;
    let report = serde_json::json!({
        "base_records": BASE, "commits_per_phase": COMMITS, "dimension": 64,
        "phases": [r_none, r_queued, r_running, r_throttled],
        "worker_throttled": {"stored": stored_throttled, "seconds": secs_throttled, "per_second": stored_throttled as f64 / secs_throttled},
        "worker_concurrent": {"stored": stored_during, "seconds": secs, "per_second": stored_during as f64 / secs},
        "worker_alone": {"stored": rest.stored, "seconds": rest_secs, "per_second": rest.stored as f64 / rest_secs},
        "indexed_records": vectors,
        "vault_bytes_before_space": before, "vault_bytes_after": after,
        "bytes_per_indexed_record": (after.saturating_sub(before)) as f64 / vectors as f64,
        "note": "records written after the first phase also grow the vault; the per-record figure includes them",
    });
    println!("{report}");
    // a relative directory is relative to the repository root, like the M5-A harness
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::env::var("KAIWEN_EVAL_OUT")
        .map(|d| root.join(d))
        .unwrap_or_else(|_| std::env::temp_dir());
    let run = std::env::var("KAIWEN_EVAL_RUN").unwrap_or_default();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join(format!("m5b-cost{run}.json")),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
}
