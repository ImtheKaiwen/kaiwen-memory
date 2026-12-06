//! M5-B cost harness (ignored by default): commit latency with indexing inactive, with each part
//! of the index worker alone (CPU only, writer only) and with the whole worker, in interleaved
//! rounds; worker throughput. SYNTHETIC text and the fake embedder. Writes JSON to
//! `KAIWEN_EVAL_OUT` (relative to the repository root; default: the temporary directory).
//!
//! `cargo test --release -p memory-storage --test m5b_cost -- --ignored --nocapture cost_report`
//! Environment: `KAIWEN_COST_ROUNDS` (default 3), `KAIWEN_EVAL_RUN` (file name suffix).

use memory_core::index::*;
use memory_core::{Limits, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const BASE: usize = 2000;
const COMMITS: usize = 400;
const DIM: u32 = 64;

fn text(i: usize) -> (String, String) {
    let words = [
        "lantern", "harbour", "cupboard", "wick", "glass", "oil", "boat", "rope", "tide", "chart",
    ];
    let body: Vec<&str> = (0..40)
        .map(|k| words[(i * 7 + k * 3) % words.len()])
        .collect();
    (format!("note {i} {}", words[i % 10]), body.join(" "))
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[((s.len() as f64 * p) as usize).min(s.len() - 1)]
}

fn median(v: &[f64]) -> f64 {
    pct(v, 0.5)
}

/// Embeds instantly: isolates the writer cost of claiming and storing from inference CPU.
struct Instant0(SpaceSpec);

impl Embedder for Instant0 {
    fn space(&self) -> &SpaceSpec {
        &self.0
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let mut v = vec![0f32; self.0.dimension as usize];
        v[0] = 1.0;
        Ok(texts.iter().map(|_| v.clone()).collect())
    }
}

struct Dyn(Arc<dyn Embedder>);

impl Embedder for Dyn {
    fn space(&self) -> &SpaceSpec {
        self.0.space()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.0.embed(texts)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    NoSpace,
    SpaceIdle,
    CpuOnly,
    WriterOnly,
    Full,
    FullPaused,
    /// foreground at about 50 commits per second instead of back to back
    SparseIdle,
    SparseFull,
    /// M5-E: space exists, no worker, the covering index idx_current_compact dropped
    NoCoverIdle,
    /// M5-E: space active and indexed, segments disabled, no worker
    SegOffIdle,
    /// M5-E: space active and indexed, a built segment exists and stays valid, no worker
    SegIdle,
    /// M5-E: worker plus a continuous dense querier, segments disabled (control for SegBusy)
    SegOffBusy,
    /// M5-E: worker plus a continuous dense querier, segments enabled: rebuilds run concurrently
    SegBusy,
}

impl Variant {
    const ALL: [Variant; 13] = [
        Variant::NoSpace,
        Variant::SpaceIdle,
        Variant::CpuOnly,
        Variant::WriterOnly,
        Variant::Full,
        Variant::FullPaused,
        Variant::SparseIdle,
        Variant::SparseFull,
        Variant::NoCoverIdle,
        Variant::SegOffIdle,
        Variant::SegIdle,
        Variant::SegOffBusy,
        Variant::SegBusy,
    ];
    fn name(self) -> &'static str {
        match self {
            Variant::NoSpace => "indexing inactive: no space",
            Variant::SpaceIdle => "indexing inactive: space exists, jobs queue, no worker",
            Variant::CpuOnly => "CPU only: embedding thread, no store writes",
            Variant::WriterOnly => "writer only: worker with an instant embedder",
            Variant::Full => "full worker",
            Variant::FullPaused => "full worker, 50 ms pause between batches",
            Variant::SparseIdle => "sparse foreground (50/s): space exists, no worker",
            Variant::SparseFull => "sparse foreground (50/s): full worker",
            Variant::NoCoverIdle => "M5-E: space exists, no worker, covering index dropped",
            Variant::SegOffIdle => "M5-E: space active+indexed, segments off, idle",
            Variant::SegIdle => "M5-E: space active+indexed, segment built, idle",
            Variant::SegOffBusy => "M5-E: worker + dense querier, segments off (control)",
            Variant::SegBusy => "M5-E: worker + dense querier, segments on (rebuilding)",
        }
    }
}

struct Run {
    p50: f64,
    p95: f64,
    p99: f64,
    indexed_per_s: f64,
    builds_published: u64,
    segment_scans: u64,
    sqlite_scans: u64,
    queries: u64,
    segment_bytes: u64,
}

fn one(variant: Variant) -> Run {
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
    let mut so = StoreOptions::new(dir.path(), &cfg).unwrap();
    if matches!(variant, Variant::SegOffIdle | Variant::SegOffBusy) {
        so.segments = false;
    }
    let store = Arc::new(SqliteStore::open(so).unwrap());
    let svc = Arc::new(MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    ));
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let mut n = 0usize;
    let mut add = || {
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
        add();
    }
    let fake = Arc::new(FakeEmbedder::new(DIM));
    if variant != Variant::NoSpace {
        svc.index_create_space(&owner, &ws, fake.space()).unwrap();
    }
    let dense_opts = || memory_core::DenseOptions {
        fallback: memory_core::DenseFallback::None,
        query_deadline: Duration::from_secs(5),
    };
    if variant == Variant::NoCoverIdle {
        let c = rusqlite::Connection::open(dir.path().join("vault.db")).unwrap();
        c.execute("DROP INDEX idx_current_compact", []).unwrap();
    }
    let seg_variant = matches!(
        variant,
        Variant::SegOffIdle | Variant::SegIdle | Variant::SegOffBusy | Variant::SegBusy
    );
    let qe = memory_core::dense::FakeQueryEmbedder(fake.clone());
    if seg_variant {
        // the base records are indexed and the space is active before anything is measured
        IndexWorker::new(store.clone(), fake.clone(), "prep", WorkerConfig::default())
            .run_until_idle()
            .unwrap();
        svc.index_activate(&owner, &ws, &fake.space().id()).unwrap();
        if variant == Variant::SegIdle {
            for _ in 0..8 {
                let before = store.segment_counters().segment_scans;
                let _ = svc.search_dense(
                    &owner,
                    &ws,
                    "lantern harbour",
                    None,
                    Some(5),
                    None,
                    &qe,
                    dense_opts(),
                );
                if store.segment_counters().segment_scans > before {
                    break;
                }
                store.wait_segments_idle(Duration::from_secs(60));
            }
            assert!(
                store.segment_counters().segment_scans > 0,
                "a segment must exist"
            );
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stored = Arc::new(AtomicUsize::new(0));
    let queries = Arc::new(AtomicUsize::new(0));
    let querier = matches!(variant, Variant::SegOffBusy | Variant::SegBusy).then(|| {
        let (svc, owner, ws, stop, queries) = (
            svc.clone(),
            owner.clone(),
            ws.clone(),
            stop.clone(),
            queries.clone(),
        );
        let qe = memory_core::dense::FakeQueryEmbedder(fake.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let _ = svc.search_dense(
                    &owner,
                    &ws,
                    "lantern harbour",
                    None,
                    Some(10),
                    None,
                    &qe,
                    memory_core::DenseOptions {
                        fallback: memory_core::DenseFallback::None,
                        query_deadline: Duration::from_secs(5),
                    },
                );
                queries.fetch_add(1, Ordering::SeqCst);
            }
        })
    });
    let started = Instant::now();
    let worker = match variant {
        Variant::NoSpace
        | Variant::SpaceIdle
        | Variant::SparseIdle
        | Variant::NoCoverIdle
        | Variant::SegOffIdle
        | Variant::SegIdle => None,
        Variant::CpuOnly => {
            let (fake, stop) = (fake.clone(), stop.clone());
            Some(std::thread::spawn(move || {
                let chunks: Vec<String> = (0..16).map(|i| text(i).1).collect();
                while !stop.load(Ordering::SeqCst) {
                    let _ = fake.embed(&chunks);
                }
            }))
        }
        v => {
            let (store, stop, stored) = (store.clone(), stop.clone(), stored.clone());
            let embedder: Arc<dyn Embedder> = if v == Variant::WriterOnly {
                Arc::new(Instant0(fake.space().clone()))
            } else {
                fake.clone()
            };
            let pause_us = if v == Variant::FullPaused { 50_000 } else { 0 };
            Some(std::thread::spawn(move || {
                let w = IndexWorker::new(
                    store,
                    Arc::new(Dyn(embedder)),
                    "bench",
                    WorkerConfig {
                        pause_us,
                        batch: std::env::var("KAIWEN_COST_BATCH")
                            .ok()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(WorkerConfig::default().batch),
                        ..WorkerConfig::default()
                    },
                );
                while !stop.load(Ordering::SeqCst) {
                    let p = w.run_once().unwrap();
                    stored.fetch_add(p.stored, Ordering::SeqCst);
                    if p.claimed == 0 {
                        std::thread::sleep(Duration::from_millis(5)); // idle: no busy polling
                    } else if pause_us > 0 {
                        std::thread::sleep(Duration::from_micros(pause_us));
                    }
                }
            }))
        }
    };
    let sparse = matches!(variant, Variant::SparseIdle | Variant::SparseFull);
    let commits = if sparse { COMMITS / 2 } else { COMMITS };
    let mut lat: Vec<f64> = (0..commits)
        .map(|_| {
            let l = add();
            if sparse {
                std::thread::sleep(Duration::from_millis(20));
            }
            l
        })
        .collect();
    let secs = started.elapsed().as_secs_f64();
    stop.store(true, Ordering::SeqCst);
    if let Some(w) = worker {
        w.join().unwrap();
    }
    if let Some(q) = querier {
        q.join().unwrap();
    }
    store.wait_segments_idle(Duration::from_secs(60));
    let counters = store.segment_counters();
    let segment_bytes = {
        fn walk(p: &std::path::Path) -> u64 {
            std::fs::read_dir(p)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| {
                            let path = e.path();
                            if path.is_dir() {
                                walk(&path)
                            } else {
                                e.metadata().map(|m| m.len()).unwrap_or(0)
                            }
                        })
                        .sum()
                })
                .unwrap_or(0)
        }
        walk(&store.derived_dir())
    };
    Run {
        p50: pct(&lat, 0.50),
        p95: pct(&lat, 0.95),
        p99: pct(&lat, 0.99),
        indexed_per_s: stored.load(Ordering::SeqCst) as f64 / secs,
        builds_published: counters.builds_published,
        segment_scans: counters.segment_scans,
        sqlite_scans: counters.sqlite_scans,
        queries: queries.load(Ordering::SeqCst) as u64,
        segment_bytes,
    }
    .tap(|_| lat.clear())
}

trait Tap: Sized {
    fn tap(self, f: impl FnOnce(&Self)) -> Self {
        f(&self);
        self
    }
}
impl Tap for Run {}

/// Throughput and storage of a worker running alone over a prepared backlog.
fn alone() -> serde_json::Value {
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
    for i in 0..BASE {
        let (title, content) = text(i);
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
    }
    let size = || {
        let c = rusqlite::Connection::open(dir.path().join("vault.db")).unwrap();
        let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        let pages: i64 = c.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        let ps: i64 = c.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
        (pages * ps) as u64
    };
    let before = size();
    let e = Arc::new(FakeEmbedder::new(DIM));
    svc.index_create_space(&owner, &ws, e.space()).unwrap();
    let t = Instant::now();
    let p = IndexWorker::new(store.clone(), e, "alone", WorkerConfig::default())
        .run_until_idle()
        .unwrap();
    let secs = t.elapsed().as_secs_f64();
    let after = size();
    serde_json::json!({
        "records": BASE, "stored": p.stored, "seconds": secs, "per_second": p.stored as f64 / secs,
        "vault_bytes_before": before, "vault_bytes_after": after,
        "bytes_per_indexed_record": (after - before) as f64 / p.stored as f64,
    })
}

#[test]
#[ignore]
fn cost_report() {
    let rounds: usize = std::env::var("KAIWEN_COST_ROUNDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    // KAIWEN_COST_ONLY=0,1,6,7 runs only those variants (the others are reported as zero)
    let only: Option<Vec<usize>> = std::env::var("KAIWEN_COST_ONLY")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect());
    let mut results: Vec<Vec<Run>> = Variant::ALL.iter().map(|_| Vec::new()).collect();
    for r in 0..rounds {
        // interleaved, so that a change in machine load hits every variant alike
        for (i, v) in Variant::ALL.iter().enumerate() {
            if only.as_ref().is_some_and(|o| !o.contains(&i)) {
                results[i].push(Run {
                    p50: 0.001,
                    p95: 0.001,
                    p99: 0.001,
                    indexed_per_s: 0.0,
                    builds_published: 0,
                    segment_scans: 0,
                    sqlite_scans: 0,
                    queries: 0,
                    segment_bytes: 0,
                });
                continue;
            }
            let run = one(*v);
            println!(
                "round {r} {:<62} p50 {:6.2}  p95 {:6.2}  p99 {:6.2}  indexed/s {:6.1}",
                v.name(),
                run.p50,
                run.p95,
                run.p99,
                run.indexed_per_s
            );
            results[i].push(run);
        }
    }
    let col = |i: usize, f: fn(&Run) -> f64| -> Vec<f64> { results[i].iter().map(f).collect() };
    let base95 = median(&col(0, |r| r.p95));
    let idle95 = median(&col(1, |r| r.p95));
    let base50 = median(&col(0, |r| r.p50));
    let sparse95 = median(&col(6, |r| r.p95));
    let mut rows = Vec::new();
    for (i, v) in Variant::ALL.iter().enumerate() {
        let (p50, p95) = (median(&col(i, |r| r.p50)), median(&col(i, |r| r.p95)));
        rows.push(serde_json::json!({
            "variant": v.name(),
            "p50_ms": col(i, |r| r.p50), "p95_ms": col(i, |r| r.p95), "p99_ms": col(i, |r| r.p99),
            "median_p50_ms": p50, "median_p95_ms": p95,
            "p95_overhead_vs_no_space_pct": (p95 / base95 - 1.0) * 100.0,
            "p95_overhead_vs_space_idle_pct": (p95 / idle95 - 1.0) * 100.0,
            "p95_overhead_vs_sparse_idle_pct": (p95 / sparse95 - 1.0) * 100.0,
            "p50_overhead_vs_no_space_pct": (p50 / base50 - 1.0) * 100.0,
            "indexed_per_s": col(i, |r| r.indexed_per_s),
            "builds_published": results[i].iter().map(|r| r.builds_published).collect::<Vec<_>>(),
            "segment_scans": results[i].iter().map(|r| r.segment_scans).collect::<Vec<_>>(),
            "sqlite_scans": results[i].iter().map(|r| r.sqlite_scans).collect::<Vec<_>>(),
            "queries": results[i].iter().map(|r| r.queries).collect::<Vec<_>>(),
            "segment_bytes": results[i].iter().map(|r| r.segment_bytes).collect::<Vec<_>>(),
        }));
    }
    let report = serde_json::json!({
        "base_records": BASE, "commits_per_run": COMMITS, "dimension": DIM, "rounds": rounds,
        "variants": rows, "worker_alone": alone(),
        "note": "a fresh vault per run; the worker has a backlog of the base records for the whole run, so it works as hard as it can",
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
