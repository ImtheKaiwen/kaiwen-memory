//! Reproducible synthetic benchmark for the M0-A storage spike.
//!
//!   bench matrix [--out DIR] [--quick] [--allow-debug]   full matrix, one child process per cell
//!   bench cell   ...                                      (internal) one queue-path cell
//!   bench dbonly ...                                      (internal) one queue-less DB-only cell
//!
//! Databases live under the OS temp dir (override with KAIWEN_BENCH_DIR), never in the
//! repository. Each cell runs in a fresh process so peak memory is per cell.

use kaiwen_storage_spike::model::sha256_hex;
use kaiwen_storage_spike::synth::{Rng, memory_id, populate, synth_content, workspace_for};
use kaiwen_storage_spike::{
    Change, DirectWriter, Reader, Store, StoreConfig, StoreError, WriteRequest, rss,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Independent-repetition index: mixed into the workload RNG seeds (dataset seed is fixed).
static REP: AtomicU64 = AtomicU64::new(0);
/// Record per-event traces (slow reads, per-commit phase timings) for diagnosis.
static TRACE: AtomicBool = AtomicBool::new(false);

const SEED: u64 = 0xC0FFEE;
const HOT_IDS: u64 = 100; // 5% of operations target this hot set to provoke real conflicts

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("matrix") => matrix(&args[1..]),
        Some("cell") => cell(&args[1..]),
        Some("dbonly") => dbonly(&args[1..]),
        Some("repeat") => repeat(&args[1..]),
        Some("coldread") => coldread(&args[1..]),
        Some("backup") => backup_cmd(&args[1..]),
        _ => {
            eprintln!("usage: bench matrix [--out DIR] [--quick] [--allow-debug]");
            std::process::exit(2);
        }
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}
fn num(args: &[String], name: &str) -> u64 {
    flag(args, name)
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("missing {name}"))
}

// ------------------------------------------------------------------ statistics

fn pct(sorted: &[u32], p: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[idx.clamp(1, sorted.len()) - 1]
}

fn lat_json(mut v: Vec<u32>, secs: f64) -> Value {
    v.sort_unstable();
    let n = v.len();
    let mean = if n == 0 {
        0.0
    } else {
        v.iter().map(|x| *x as f64).sum::<f64>() / n as f64
    };
    json!({
        "n": n, "per_sec": (n as f64 / secs * 10.0).round() / 10.0,
        "p50_us": pct(&v, 50.0), "p95_us": pct(&v, 95.0), "p99_us": pct(&v, 99.0),
        "max_us": v.last().copied().unwrap_or(0), "mean_us": mean.round(),
    })
}

fn db_files(db: &Path) -> (u64, u64) {
    let len = |p: PathBuf| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    (
        len(db.to_path_buf()),
        len(PathBuf::from(format!("{}-wal", db.display()))),
    )
}

fn mem_json() -> Value {
    match rss::current() {
        Some(m) => {
            json!({"working_set_bytes": m.working_set_bytes, "peak_working_set_bytes": m.peak_working_set_bytes})
        }
        None => Value::Null,
    }
}

// ------------------------------------------------------------------ workload

struct Params {
    records: u64,
    clients: u64,
    read_pct: u64,
    batch: u64,
}

#[derive(Default)]
struct Acked(Vec<(String, u64, u64, String)>); // id, rev, commit_seq, sha256(content)

#[derive(Default)]
struct PhaseOut {
    reads: Vec<u32>,
    writes: Vec<u32>,
    changes: u64,
    conflicts: u64,
    retries: u64,
    failed: u64,
    acked: Acked,
    // writer-side phase timings of acknowledged requests (microseconds)
    queue: Vec<u32>,
    begin: Vec<u32>,
    exec: Vec<u32>,
    commit: Vec<u32>,
    gsize: Vec<u32>,
    // trace (only with --trace): (ms since phase start, latency us) of reads > 10 ms, and
    // (ack ms since phase start, begin, exec, commit us) per acknowledged request
    slow_reads: Vec<(u32, u32)>,
    acks: Vec<(u32, u32, u32, u32)>,
}

fn pick_ids(rng: &mut Rng, p: &Params) -> Vec<u64> {
    let class = rng.below(4); // keeps every id of one request in one workspace
    let mut set = HashSet::new();
    let mut ids = Vec::new();
    while ids.len() < p.batch as usize {
        let slots = if rng.below(100) < 5 {
            HOT_IDS / 4
        } else {
            p.records / 4
        };
        let id = rng.below(slots) * 4 + class;
        if set.insert(id) {
            ids.push(id);
        }
    }
    ids
}

fn run_phase(store: &Store, p: &Params, secs: f64, salt: u64) -> (PhaseOut, f64) {
    let start = Instant::now();
    let deadline = start + Duration::from_secs_f64(secs);
    let outs: Vec<PhaseOut> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..p.clients)
            .map(|c| {
                sc.spawn(move || {
                    let reader = store.reader().unwrap();
                    let mut rng = Rng::new(
                        SEED ^ (c + 1).wrapping_mul(0x1000_0001)
                            ^ (salt << 40)
                            ^ (REP.load(Ordering::Relaxed) << 50),
                    );
                    let trace = TRACE.load(Ordering::Relaxed);
                    let mut out = PhaseOut::default();
                    let mut seq = 0u64;
                    while Instant::now() < deadline {
                        if rng.below(100) < p.read_pct {
                            let idx = pick_ids(&mut rng, &Params { batch: 1, ..*p })[0];
                            let id = memory_id(idx);
                            let t = Instant::now();
                            let r = reader.get(workspace_for(idx), &id).unwrap();
                            let us = t.elapsed().as_micros() as u32;
                            out.reads.push(us);
                            if trace && us > 10_000 {
                                out.slow_reads
                                    .push((start.elapsed().as_millis() as u32, us));
                            }
                            assert!(r.is_some());
                            continue;
                        }
                        let ids = pick_ids(&mut rng, p);
                        let mut done = false;
                        for _ in 0..6 {
                            let changes: Vec<Change> = ids
                                .iter()
                                .map(|i| {
                                    let cur = reader
                                        .get(workspace_for(*i), &memory_id(*i))
                                        .unwrap()
                                        .unwrap();
                                    Change {
                                        memory_id: memory_id(*i),
                                        expected_rev: Some(cur.rev),
                                        content: synth_content(&mut rng),
                                    }
                                })
                                .collect();
                            seq += 1;
                            let shas: Vec<String> =
                                changes.iter().map(|c| sha256_hex(&c.content)).collect();
                            let req = WriteRequest {
                                principal: format!("client{c}"),
                                idempotency_key: format!("p{salt}-c{c}-{seq}"),
                                workspace: workspace_for(ids[0]).into(),
                                author: format!("client{c}"),
                                message: "bench".into(),
                                changes,
                            };
                            let t = Instant::now();
                            match store.write(req, Duration::from_secs(60)) {
                                Ok(rc) => {
                                    out.writes.push(t.elapsed().as_micros() as u32);
                                    if let Some(tm) = rc.timing {
                                        out.queue.push(tm.queue_wait_us as u32);
                                        out.begin.push(tm.begin_us as u32);
                                        out.exec.push(tm.exec_us as u32);
                                        out.commit.push(tm.commit_us as u32);
                                        out.gsize.push(tm.group_size);
                                        if trace {
                                            out.acks.push((
                                                start.elapsed().as_millis() as u32,
                                                tm.begin_us as u32,
                                                tm.exec_us as u32,
                                                tm.commit_us as u32,
                                            ));
                                        }
                                    }
                                    out.changes += ids.len() as u64;
                                    for ((id, rev), sha) in rc.revisions.iter().zip(shas) {
                                        out.acked.0.push((id.clone(), *rev, rc.commit_seq, sha));
                                    }
                                    done = true;
                                    break;
                                }
                                Err(StoreError::Conflict { .. }) => {
                                    out.conflicts += 1;
                                    out.retries += 1;
                                }
                                Err(StoreError::QueueFull | StoreError::EnqueueTimeout) => {
                                    out.retries += 1;
                                    std::thread::sleep(Duration::from_millis(1));
                                }
                                Err(e) => {
                                    eprintln!("write failed: {e}");
                                    break;
                                }
                            }
                        }
                        if !done {
                            out.failed += 1;
                        }
                    }
                    out
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let elapsed = start.elapsed().as_secs_f64();
    let mut total = PhaseOut::default();
    for o in outs {
        total.reads.extend(o.reads);
        total.writes.extend(o.writes);
        total.changes += o.changes;
        total.conflicts += o.conflicts;
        total.retries += o.retries;
        total.failed += o.failed;
        total.acked.0.extend(o.acked.0);
        total.queue.extend(o.queue);
        total.begin.extend(o.begin);
        total.exec.extend(o.exec);
        total.commit.extend(o.commit);
        total.gsize.extend(o.gsize);
        total.slow_reads.extend(o.slow_reads);
        total.acks.extend(o.acks);
    }
    (total, elapsed)
}

fn phase_json(name: &str, out: &PhaseOut, secs: f64) -> Value {
    json!({
        "phase": name, "measured_secs": (secs * 100.0).round() / 100.0,
        "reads": lat_json(out.reads.clone(), secs),
        "writes": lat_json(out.writes.clone(), secs),
        "changes_committed": out.changes, "changes_per_sec": (out.changes as f64 / secs).round(),
        "conflicts": out.conflicts, "retries": out.retries, "failed_ops": out.failed,
        "write_phases": {
            "queue_wait": lat_json(out.queue.clone(), secs),
            "begin_immediate": lat_json(out.begin.clone(), secs),
            "exec": lat_json(out.exec.clone(), secs),
            "commit_fsync": lat_json(out.commit.clone(), secs),
            "mean_group_size": if out.gsize.is_empty() { 0.0 } else {
                out.gsize.iter().map(|g| *g as f64).sum::<f64>() / out.gsize.len() as f64 },
        },
        "mem_after": mem_json(),
        "trace": if TRACE.load(Ordering::Relaxed) { json!({
            "slow_reads_gt_10ms": out.slow_reads.iter().take(2000).collect::<Vec<_>>(),
            "slow_read_count": out.slow_reads.len(),
            "acks": out.acks.iter().step_by((out.acks.len() / 4000).max(1)).collect::<Vec<_>>(),
        }) } else { Value::Null },
    })
}

fn cell(args: &[String]) {
    let db = PathBuf::from(flag(args, "--db").unwrap());
    let p = Params {
        records: num(args, "--records"),
        clients: num(args, "--clients"),
        read_pct: num(args, "--read-pct"),
        batch: num(args, "--batch"),
    };
    let cfg = StoreConfig {
        group_max: num(args, "--group-max") as usize,
        ..StoreConfig::default()
    };
    let (cold_s, warm_s) = (
        num(args, "--cold-ms") as f64 / 1e3,
        num(args, "--warm-ms") as f64 / 1e3,
    );
    REP.store(
        flag(args, "--rep")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        Ordering::Relaxed,
    );
    TRACE.store(args.iter().any(|a| a == "--trace"), Ordering::Relaxed);
    if args.iter().any(|a| a == "--prime") {
        // read the whole file once so the OS file cache is warm before the cold phase
        use std::io::Read;
        let mut f = std::fs::File::open(&db).unwrap();
        let mut buf = vec![0u8; 1 << 20];
        while f.read(&mut buf).unwrap() > 0 {}
    }
    let idle = mem_json();
    let store = Store::open(&db, cfg.clone()).unwrap();
    let idle_open = mem_json();
    let head0 = store.reader().unwrap().head_seq().unwrap();

    let (cold, cold_t) = run_phase(&store, &p, cold_s, 1); // fresh process + fresh connections
    let (warmup, _) = run_phase(&store, &p, if warm_s > 0.0 { 1.0 } else { 0.0 }, 2); // verified, not reported
    let (warm, warm_t) = run_phase(&store, &p, warm_s, 3);
    let mut phases = Vec::new();
    if cold_s > 0.0 {
        phases.push(phase_json("cold", &cold, cold_t));
    }
    if warm_s > 0.0 {
        phases.push(phase_json("warm", &warm, warm_t));
    }
    let (db_bytes, wal_bytes) = db_files(&db);

    // ---- verification: lost updates, duplicates, partial transactions, stale overwrites
    let mut all = Acked::default();
    for o in [&cold, &warmup, &warm] {
        all.0.extend(o.acked.0.iter().cloned());
    }
    let mut reader: Reader = store.reader().unwrap();
    let mut lost = 0u64;
    {
        let mut st = reader
            .connection()
            .prepare(
                "SELECT content_sha256 FROM memory_revisions WHERE memory_id=?1 AND rev=?2 AND commit_seq=?3",
            )
            .unwrap();
        for (id, rev, seq, sha) in &all.0 {
            let got: Option<String> = st
                .query_row(rusqlite::params![id, *rev as i64, *seq as i64], |r| {
                    r.get(0)
                })
                .ok();
            if got.as_deref() != Some(sha.as_str()) {
                lost += 1;
            }
        }
    }
    let rep = reader.snapshot_check().unwrap();
    let acked_requests: std::collections::HashSet<u64> = all.0.iter().map(|a| a.2).collect();
    let commit_delta = rep.head_seq - head0;
    let stale_overwrites: i64 = reader
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM commit_changes WHERE op='update' AND before_rev != after_rev - 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let failed: u64 = cold.failed + warmup.failed + warm.failed;
    let result = json!({
        "kind": "queue", "rep": REP.load(Ordering::Relaxed), "records": p.records, "clients": p.clients, "read_pct": p.read_pct,
        "batch": p.batch, "group_max": cfg.group_max, "queue_capacity": cfg.queue_capacity,
        "mem_idle_before_open": idle, "mem_idle_after_open": idle_open,
        "phases": phases, "db_bytes": db_bytes, "wal_bytes": wal_bytes,
        "verify": {
            "acked_changes": all.0.len(), "acked_commits": acked_requests.len(),
            "commits_added": commit_delta,
            "lost_committed_updates": lost,
            "duplicate_or_unacked_commits": commit_delta as i64 - acked_requests.len() as i64,
            "partial_transaction_violations": rep.violations,
            "stale_revision_overwrites": stale_overwrites,
            "failed_ops": failed,
            "integrity_problems": reader.integrity_problems().unwrap(),
        },
    });
    println!("RESULT {result}");
}

fn dbonly(args: &[String]) {
    let db = PathBuf::from(flag(args, "--db").unwrap());
    let p = Params {
        records: num(args, "--records"),
        clients: 1,
        read_pct: 0,
        batch: num(args, "--batch"),
    };
    let secs = num(args, "--ms") as f64 / 1e3;
    let sync: &'static str = match flag(args, "--sync").as_deref() {
        Some("NORMAL") => "NORMAL",
        Some("OFF") => "OFF",
        _ => "FULL",
    };
    let mut w = DirectWriter::open(
        &db,
        &StoreConfig {
            synchronous: sync,
            ..StoreConfig::default()
        },
    )
    .unwrap();
    let reader = Reader::open(&db, &StoreConfig::default()).unwrap();
    REP.store(
        flag(args, "--rep")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        Ordering::Relaxed,
    );
    let mut rng = Rng::new(SEED ^ 0xDB ^ (REP.load(Ordering::Relaxed) << 50));
    let mut run = |measure: bool, secs: f64, w: &mut DirectWriter| {
        let deadline = Instant::now() + Duration::from_secs_f64(secs);
        let mut lat = Vec::new();
        let mut n = 0u64;
        while Instant::now() < deadline {
            let ids = pick_ids(&mut rng, &p);
            let changes: Vec<Change> = ids
                .iter()
                .map(|i| Change {
                    memory_id: memory_id(*i),
                    expected_rev: Some(
                        reader
                            .get(workspace_for(*i), &memory_id(*i))
                            .unwrap()
                            .unwrap()
                            .rev,
                    ),
                    content: synth_content(&mut rng),
                })
                .collect();
            n += 1;
            let req = WriteRequest {
                principal: "dbonly".into(),
                idempotency_key: format!("d{}-{n}", measure as u8),
                workspace: workspace_for(ids[0]).into(),
                author: "dbonly".into(),
                message: "bench".into(),
                changes,
            };
            let t = Instant::now();
            w.apply_one(&req).unwrap();
            lat.push(t.elapsed().as_micros() as u32);
        }
        lat
    };
    run(false, 1.0, &mut w);
    let lat = run(true, secs, &mut w);
    let writes = lat_json(lat, secs);
    // exact reads, single connection
    let mut rl = Vec::new();
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < secs {
        let idx = rng.below(p.records);
        let id = memory_id(idx);
        let t = Instant::now();
        reader.get(workspace_for(idx), &id).unwrap();
        rl.push(t.elapsed().as_micros() as u32);
    }
    let (db_bytes, wal_bytes) = db_files(&db);
    println!(
        "RESULT {}",
        json!({"kind":"db_only","synchronous":sync,"records":p.records,"batch":p.batch,"writes":writes,
               "reads":lat_json(rl, secs),"db_bytes":db_bytes,"wal_bytes":wal_bytes,"mem":mem_json()})
    );
}

// ------------------------------------------------------------------ orchestrator

fn spawn_cell(args: &[String]) -> Value {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe).args(args).output().unwrap();
    if !out.status.success() {
        panic!(
            "child failed: {}\n{}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        );
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("RESULT "))
        .expect("no RESULT line");
    serde_json::from_str(line).unwrap()
}

fn matrix(args: &[String]) {
    if cfg!(debug_assertions) && !args.iter().any(|a| a == "--allow-debug") {
        eprintln!(
            "refusing to benchmark a debug build; use `cargo run --release -p kaiwen-storage-spike --bin bench -- matrix`"
        );
        std::process::exit(2);
    }
    let quick = args.iter().any(|a| a == "--quick");
    let out_dir = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "docs/reports/data".into()));
    let scratch = std::env::var_os("KAIWEN_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("kaiwen-bench"));
    assert!(
        kaiwen_storage_spike::looks_synchronised(&scratch).is_none(),
        "benchmark scratch dir must not be inside a synchronised folder: {}",
        scratch.display()
    );
    if scratch.exists() && scratch.file_name().is_some_and(|n| n == "kaiwen-bench") {
        std::fs::remove_dir_all(&scratch).unwrap();
    }
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::create_dir_all(&out_dir).unwrap();

    let sizes: Vec<u64> = if quick {
        vec![10_000]
    } else {
        vec![10_000, 100_000]
    };
    let clients: Vec<u64> = if quick { vec![1, 8] } else { vec![1, 8, 32] };
    let (cold_ms, warm_ms, dbonly_ms) = if quick {
        (1000, 2000, 2000)
    } else {
        (3000, 5000, 5000)
    };
    let mut cells = Vec::new();
    let mut dbonly_cells = Vec::new();

    let started = Instant::now();
    for &n in &sizes {
        let base = scratch.join(format!("base-{n}.db"));
        let t = Instant::now();
        {
            let s = Store::open(&base, StoreConfig::default()).unwrap();
            populate(&s, n, SEED, 1000).unwrap();
            s.checkpoint("TRUNCATE").unwrap();
        }
        eprintln!("populated {n} records in {:.1}s", t.elapsed().as_secs_f64());
        let fresh = |name: &str| -> PathBuf {
            let p = scratch.join(name);
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
            }
            std::fs::copy(&base, &p).unwrap();
            p
        };
        // DB-only (no queue, no threads)
        // (the NORMAL/OFF rows are DIAGNOSTIC ONLY: they quantify the fsync share of latency)
        for (sync, batch) in [
            ("FULL", 1u64),
            ("FULL", 10),
            ("NORMAL", 1),
            ("NORMAL", 10),
            ("OFF", 1),
            ("OFF", 10),
        ] {
            let db = fresh("cell.db");
            eprintln!("db-only records={n} batch={batch} synchronous={sync}");
            let a: Vec<String> = [
                "dbonly",
                "--db",
                db.to_str().unwrap(),
                "--records",
                &n.to_string(),
                "--batch",
                &batch.to_string(),
                "--ms",
                &dbonly_ms.to_string(),
                "--sync",
                sync,
            ]
            .map(String::from)
            .to_vec();
            dbonly_cells.push(spawn_cell(&a));
        }
        // queue path
        let mut specs: Vec<(u64, u64, u64, u64)> = Vec::new(); // clients, read_pct, batch, group_max
        for &c in &clients {
            for rp in [90u64, 50] {
                for batch in [1u64, 10] {
                    specs.push((c, rp, batch, 32));
                }
            }
        }
        if n == *sizes.last().unwrap() {
            let c = *clients.last().unwrap();
            specs.push((c, 50, 1, 1)); // ablation: no group commit
        }
        for (c, rp, batch, gm) in specs {
            let db = fresh("cell.db");
            eprintln!("cell records={n} clients={c} read%={rp} batch={batch} group_max={gm}");
            let a: Vec<String> = [
                "cell",
                "--db",
                db.to_str().unwrap(),
                "--records",
                &n.to_string(),
                "--clients",
                &c.to_string(),
                "--read-pct",
                &rp.to_string(),
                "--batch",
                &batch.to_string(),
                "--group-max",
                &gm.to_string(),
                "--cold-ms",
                &cold_ms.to_string(),
                "--warm-ms",
                &warm_ms.to_string(),
            ]
            .map(String::from)
            .to_vec();
            cells.push(spawn_cell(&a));
        }
    }

    let meta = json!({
        "seed": SEED, "hot_ids": HOT_IDS, "quick": quick,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "cpu_id": std::env::var("PROCESSOR_IDENTIFIER").ok(),
        "sqlite_version": rusqlite::version(),
        "cold_ms": cold_ms, "warm_ms": warm_ms, "warmup_ms": 1000, "dbonly_ms": dbonly_ms,
        "git_sha": std::env::var("KAIWEN_GIT_SHA").ok(),
        "unix_time": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "total_secs": started.elapsed().as_secs(),
        "note": "cold = fresh process and fresh SQLite connections; the OS file cache is NOT dropped",
    });
    let file = out_dir.join(if quick {
        "m0-a-bench-quick.json"
    } else {
        "m0-a-bench.json"
    });
    std::fs::write(
        &file,
        serde_json::to_string_pretty(
            &json!({"meta": meta, "cells": cells, "db_only": dbonly_cells}),
        )
        .unwrap(),
    )
    .unwrap();
    eprintln!("wrote {}", file.display());
    let _ = std::fs::remove_dir_all(&scratch);
}

// ------------------------------------------------------------------ repeat / coldread / backup

fn scratch_dir() -> PathBuf {
    let scratch = std::env::var_os("KAIWEN_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("kaiwen-bench"));
    assert!(
        kaiwen_storage_spike::looks_synchronised(&scratch).is_none(),
        "benchmark scratch dir must not be inside a synchronised folder: {}",
        scratch.display()
    );
    if scratch.exists() && scratch.file_name().is_some_and(|n| n == "kaiwen-bench") {
        std::fs::remove_dir_all(&scratch).unwrap();
    }
    std::fs::create_dir_all(&scratch).unwrap();
    scratch
}

fn make_base(scratch: &Path, n: u64) -> PathBuf {
    let base = scratch.join(format!("base-{n}.db"));
    let t = Instant::now();
    {
        let s = Store::open(&base, StoreConfig::default()).unwrap();
        populate(&s, n, SEED, 1000).unwrap();
        s.checkpoint("TRUNCATE").unwrap();
    }
    eprintln!("populated {n} records in {:.1}s", t.elapsed().as_secs_f64());
    base
}

fn fresh_copy(base: &Path, to: &Path) -> PathBuf {
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", to.display()));
    }
    std::fs::copy(base, to).unwrap();
    to.to_path_buf()
}

fn s(v: impl ToString) -> String {
    v.to_string()
}

fn require_release(args: &[String]) {
    if cfg!(debug_assertions) && !args.iter().any(|a| a == "--allow-debug") {
        eprintln!("refusing to benchmark a debug build (use --release)");
        std::process::exit(2);
    }
}

fn meta(extra: Value) -> Value {
    json!({
        "seed": SEED, "hot_ids": HOT_IDS,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "cpu_id": std::env::var("PROCESSOR_IDENTIFIER").ok(),
        "sqlite_version": rusqlite::version(),
        "synchronous": "FULL",
        "git_sha": std::env::var("KAIWEN_GIT_SHA").ok(),
        "unix_time": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "extra": extra,
    })
}

/// N independent repetitions of the concurrency matrix (warm phase only, fresh process and
/// fresh database copy per run, repetitions interleaved to spread machine drift).
fn repeat(args: &[String]) {
    require_release(args);
    let reps = num(args, "--reps");
    let out_dir = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "docs/reports/data".into()));
    let scratch = scratch_dir();
    std::fs::create_dir_all(&out_dir).unwrap();
    // --narrow: only the 100k / 8 and 32 client cells (reduced scope agreed with the maintainer)
    let narrow = args.iter().any(|a| a == "--narrow");
    let sizes: Vec<u64> = if narrow {
        vec![100_000]
    } else {
        vec![10_000, 100_000]
    };
    let bases: Vec<(u64, PathBuf)> = sizes
        .iter()
        .map(|n| (*n, make_base(&scratch, *n)))
        .collect();
    let mut specs: Vec<(u64, u64, u64, u64, u64)> = Vec::new(); // records, clients, read_pct, batch, group_max
    for (n, _) in &bases {
        for c in if narrow {
            vec![8u64, 32]
        } else {
            vec![1u64, 8, 32]
        } {
            for rp in [90u64, 50] {
                for batch in [1u64, 10] {
                    specs.push((*n, c, rp, batch, 32));
                }
            }
        }
    }
    specs.push((100_000, 32, 50, 1, 1)); // ablation: no group commit
    let mut cells = Vec::new();
    let mut dbonly = Vec::new();
    let t0 = Instant::now();
    let file = out_dir.join("m0-a-bench-repeat.json");
    for rep in 0..reps {
        for (n, base) in &bases {
            for batch in [1u64, 10] {
                let db = fresh_copy(base, &scratch.join("cell.db"));
                eprintln!("[rep {rep}] db-only records={n} batch={batch}");
                let a = [
                    "dbonly",
                    "--db",
                    db.to_str().unwrap(),
                    "--records",
                    &s(n),
                    "--batch",
                    &s(batch),
                    "--ms",
                    "5000",
                    "--sync",
                    "FULL",
                    "--rep",
                    &s(rep),
                ]
                .map(String::from)
                .to_vec();
                let mut r = spawn_cell(&a);
                r["rep"] = json!(rep);
                dbonly.push(r);
            }
        }
        for (n, c, rp, batch, gm) in &specs {
            let base = &bases.iter().find(|b| b.0 == *n).unwrap().1;
            let db = fresh_copy(base, &scratch.join("cell.db"));
            eprintln!(
                "[rep {rep}] records={n} clients={c} read%={rp} batch={batch} group_max={gm}"
            );
            let a = [
                "cell",
                "--db",
                db.to_str().unwrap(),
                "--records",
                &s(n),
                "--clients",
                &s(c),
                "--read-pct",
                &s(rp),
                "--batch",
                &s(batch),
                "--group-max",
                &s(gm),
                "--cold-ms",
                "0",
                "--warm-ms",
                "5000",
                "--rep",
                &s(rep),
            ]
            .map(String::from)
            .to_vec();
            cells.push(spawn_cell(&a));
            // write after every cell so a stopped run never loses finished results
            let partial = json!({"meta": meta(json!({"reps": reps, "narrow": narrow, "complete": false, "cells_done": cells.len()})), "cells": cells, "db_only": dbonly});
            std::fs::write(
                out_dir.join("m0-a-bench-repeat.partial.json"),
                serde_json::to_string(&partial).unwrap(),
            )
            .unwrap();
        }
    }
    let doc = json!({"meta": meta(json!({"reps": reps, "narrow": narrow, "complete": true, "warm_ms": 5000, "warmup_ms": 1000, "total_secs": t0.elapsed().as_secs(),
        "note": "warm phase only; each run = fresh process + fresh DB copy; OS cache not dropped"})), "cells": cells, "db_only": dbonly});
    std::fs::write(&file, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    eprintln!("wrote {}", file.display());
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Reproduce the 448 ms cold-read outlier in isolation, with traces and controlled variants.
fn coldread(args: &[String]) {
    require_release(args);
    let reps = num(args, "--reps");
    let out_dir = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "docs/reports/data".into()));
    let scratch = scratch_dir();
    std::fs::create_dir_all(&out_dir).unwrap();
    let b100 = make_base(&scratch, 100_000);
    let b10 = make_base(&scratch, 10_000);
    // (label, base, records, clients, read_pct, batch, prime)
    let variants: Vec<(&str, &PathBuf, u64, u64, u64, u64, bool)> = vec![
        (
            "A original: 100k, 32 clients, 90/10, batch 10",
            &b100,
            100_000,
            32,
            90,
            10,
            false,
        ),
        (
            "B reads only: 100k, 32 clients, 100/0",
            &b100,
            100_000,
            32,
            100,
            10,
            false,
        ),
        (
            "C one client: 100k, 1 client, 90/10, batch 10",
            &b100,
            100_000,
            1,
            90,
            10,
            false,
        ),
        (
            "D = A with OS file cache primed by a full sequential read",
            &b100,
            100_000,
            32,
            90,
            10,
            true,
        ),
        ("E = A at 10k records", &b10, 10_000, 32, 90, 10, false),
    ];
    let mut runs = Vec::new();
    for rep in 0..reps {
        for (label, base, n, c, rp, batch, prime) in &variants {
            let db = fresh_copy(base, &scratch.join("cell.db"));
            eprintln!("[rep {rep}] {label}");
            let mut a: Vec<String> = [
                "cell",
                "--db",
                db.to_str().unwrap(),
                "--records",
                &s(n),
                "--clients",
                &s(c),
                "--read-pct",
                &s(rp),
                "--batch",
                &s(batch),
                "--group-max",
                "32",
                "--cold-ms",
                "3000",
                "--warm-ms",
                "0",
                "--rep",
                &s(rep),
                "--trace",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            if *prime {
                a.push("--prime".into());
            }
            let mut r = spawn_cell(&a);
            r["variant"] = json!(label);
            r["rep"] = json!(rep);
            runs.push(r);
        }
    }
    let doc = json!({"meta": meta(json!({"reps": reps})), "runs": runs});
    let file = out_dir.join("m0-a-coldread.json");
    std::fs::write(&file, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    eprintln!("wrote {}", file.display());
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Online backup of N records while clients keep writing; restore into an isolated copy and
/// verify it exactly equals the live database restricted to the snapshot boundary.
fn backup_cmd(args: &[String]) {
    use kaiwen_storage_spike::verify::{probe_idempotency, verify_backup};
    require_release(args);
    let n = num(args, "--records");
    let clients = flag(args, "--clients")
        .and_then(|v| v.parse().ok())
        .unwrap_or(8u64);
    let out_dir = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "docs/reports/data".into()));
    let scratch = scratch_dir();
    std::fs::create_dir_all(&out_dir).unwrap();
    let base = make_base(&scratch, n);
    let live = fresh_copy(&base, &scratch.join("live.db"));
    let store = Store::open(&live, StoreConfig::default()).unwrap();
    let phase = std::sync::atomic::AtomicU8::new(0); // 0 pre, 1 during backup, 2 post, 3 stop
    let p = Params {
        records: n,
        clients,
        read_pct: 0,
        batch: 1,
    };
    let backup_path = scratch.join("backup.db");
    let mut backup_secs = 0.0;
    let mut backup_bytes = 0u64;
    let per_phase: Vec<Vec<Vec<u32>>> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..clients)
            .map(|c| {
                let (store, phase, p) = (&store, &phase, &p);
                sc.spawn(move || {
                    let reader = store.reader().unwrap();
                    let mut rng = Rng::new(SEED ^ 0xBAC ^ (c + 1));
                    let mut lat: Vec<Vec<u32>> = vec![Vec::new(); 3];
                    let mut seq = 0u64;
                    loop {
                        let ph = phase.load(Ordering::Relaxed);
                        if ph >= 3 {
                            break;
                        }
                        let id = pick_ids(&mut rng, p)[0];
                        let cur = reader
                            .get(workspace_for(id), &memory_id(id))
                            .unwrap()
                            .unwrap();
                        seq += 1;
                        let req = WriteRequest {
                            principal: format!("bk{c}"),
                            idempotency_key: format!("bk-{c}-{seq}"),
                            workspace: workspace_for(id).into(),
                            author: "bk".into(),
                            message: "write during backup".into(),
                            changes: vec![Change {
                                memory_id: memory_id(id),
                                expected_rev: Some(cur.rev),
                                content: synth_content(&mut rng),
                            }],
                        };
                        let t = Instant::now();
                        if store.write(req, Duration::from_secs(120)).is_ok() {
                            lat[ph as usize].push(t.elapsed().as_micros() as u32);
                        }
                    }
                    lat
                })
            })
            .collect();
        std::thread::sleep(Duration::from_secs(3));
        phase.store(1, Ordering::Relaxed);
        let t = Instant::now();
        backup_bytes = store.backup_to(&backup_path).unwrap();
        backup_secs = t.elapsed().as_secs_f64();
        phase.store(2, Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(3));
        phase.store(3, Ordering::Relaxed);
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let wal_after = db_files(&live).1;
    let lat_of = |ph: usize, secs: f64| {
        let all: Vec<u32> = per_phase
            .iter()
            .flat_map(|c| c[ph].iter().copied())
            .collect();
        lat_json(all, secs)
    };
    // restore into an isolated copy, then verify
    let restored = fresh_copy(&backup_path, &scratch.join("restored.db"));
    let t = Instant::now();
    let mut v = verify_backup(&live, &restored).unwrap();
    let verify_secs = t.elapsed().as_secs_f64();
    probe_idempotency(&restored, 200, &mut v).unwrap();
    let c = |x: &kaiwen_storage_spike::verify::Counts| {
        json!({"memories": x.memories, "revisions": x.revisions, "commits": x.commits,
               "commit_changes": x.commit_changes, "operations": x.operations, "current_state": x.current_state})
    };
    let result = json!({
        "meta": meta(json!({"clients": clients})), "records": n,
        "backup_secs": backup_secs, "backup_bytes": backup_bytes, "live_wal_bytes_after": wal_after,
        "write_latency_pre_backup": lat_of(0, 3.0),
        "write_latency_during_backup": lat_of(1, backup_secs.max(1e-3)),
        "write_latency_post_backup": lat_of(2, 3.0),
        "verify": {
            "ok": v.ok(), "verify_secs": verify_secs,
            "snapshot_boundary_head_commit": v.boundary_head,
            "backup_counts": c(&v.backup), "live_counts_restricted_to_boundary": c(&v.live_prefix),
            "live_head_when_verified": v.live_head_at_verify,
            "commits_after_boundary_not_in_backup": v.commits_after_boundary,
            "revisions_after_boundary_not_in_backup": v.revisions_after_boundary,
            "records_whose_projection_moved_after_boundary": v.projections_changed_after_boundary,
            "problems": v.problems,
            "idempotency_keys_probed": v.idempotency_probed,
            "idempotency_keys_enforced_after_restore": v.idempotency_enforced,
        },
        "mem": mem_json(),
    });
    let file = out_dir.join(format!("m0-a-backup-{n}.json"));
    std::fs::write(&file, serde_json::to_string_pretty(&result).unwrap()).unwrap();
    eprintln!("wrote {}  ok={}", file.display(), v.ok());
    drop(store);
    let _ = std::fs::remove_dir_all(&scratch);
}
