//! DIAGNOSTIC ONLY (Windows commit-stall investigation, `docs/reports/M5-WRITER-RELIABILITY.md`).
//! `#[ignore]`d: never part of the normal test run. It measures how long commits take in five
//! controlled variants on the machine it runs on, and changes no production behaviour. The
//! `autocheckpoint = 0` variant is an OBSERVATION configuration of this probe's own scratch
//! database only; it is not a proposal for the product.
//!
//!   cargo test -p memory-storage --test diag_commit_latency -- --ignored --nocapture --test-threads=1

use rusqlite::Connection;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

const N: usize = 1500;

fn open(dir: &Path, autocheckpoint: Option<i64>) -> Connection {
    let c = Connection::open(dir.join("probe.db")).unwrap();
    c.pragma_update(None, "journal_mode", "WAL").unwrap();
    c.pragma_update(None, "synchronous", "FULL").unwrap();
    c.pragma_update(None, "secure_delete", "ON").unwrap();
    if let Some(n) = autocheckpoint {
        c.pragma_update(None, "wal_autocheckpoint", n).unwrap();
    }
    c.execute_batch("CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, b BLOB)")
        .unwrap();
    c
}

struct Run {
    lat: Vec<Duration>,
    boundary: Vec<usize>, // iterations after which the database file grew (a checkpoint wrote pages)
}

fn sqlite_loop(dir: &Path, autocheckpoint: Option<i64>) -> Run {
    let c = open(dir, autocheckpoint);
    let db = dir.join("probe.db");
    let blob = vec![7u8; 1024];
    let (mut lat, mut boundary) = (Vec::new(), Vec::new());
    let mut last = std::fs::metadata(&db).map_or(0, |m| m.len());
    for i in 0..N {
        let t = Instant::now();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        for _ in 0..5 {
            c.execute("INSERT INTO t(b) VALUES (?1)", [&blob]).unwrap();
        }
        c.execute_batch("COMMIT").unwrap();
        lat.push(t.elapsed());
        // in WAL mode the database file is only written by a checkpoint
        let size = std::fs::metadata(&db).map_or(0, |m| m.len());
        if size > last {
            boundary.push(i);
        }
        last = size;
    }
    Run { lat, boundary }
}

fn raw_loop(dir: &Path) -> Run {
    let mut f = std::fs::File::create(dir.join("raw.bin")).unwrap();
    let buf = vec![1u8; 4096];
    let mut lat = Vec::new();
    for _ in 0..N {
        let t = Instant::now();
        f.write_all(&buf).unwrap();
        f.sync_all().unwrap();
        lat.push(t.elapsed());
    }
    Run {
        lat,
        boundary: vec![],
    }
}

fn report(name: &str, r: &Run) {
    let mut v: Vec<f64> = r.lat.iter().map(Duration::as_secs_f64).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    let over = |s: f64| v.iter().filter(|x| **x > s).count();
    let on_boundary: Vec<f64> = r.boundary.iter().map(|i| r.lat[*i].as_secs_f64()).collect();
    let b_max = on_boundary.iter().cloned().fold(0.0, f64::max);
    println!(
        "RESULT {name}: n={} p50={:.4} p90={:.4} p99={:.4} max={:.4} over1s={} over5s={} checkpoints_seen={} max_on_checkpoint_commit={:.4}",
        v.len(),
        q(0.5),
        q(0.9),
        q(0.99),
        v[v.len() - 1],
        over(1.0),
        over(5.0),
        r.boundary.len(),
        b_max
    );
}

#[test]
#[ignore = "diagnostic; run explicitly"]
fn commit_latency_variants() {
    let tmp = tempfile::TempDir::new().unwrap();
    println!("TEMP {}", tmp.path().display());
    let sub = |n: &str| {
        let d = tmp.path().join(n);
        std::fs::create_dir_all(&d).unwrap();
        d
    };
    // V0: the disk alone (write + flush), no SQLite
    report("v0_raw_flush", &raw_loop(&sub("v0")));
    // V1: the product's pragmas, one writer
    report("v1_sqlite_serial", &sqlite_loop(&sub("v1"), None));
    // V2: four writers in four directories at once (what parallel test threads do)
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let d = sub(&format!("v2_{i}"));
            std::thread::spawn(move || sqlite_loop(&d, None))
        })
        .collect();
    for (i, h) in handles.into_iter().enumerate() {
        report(&format!("v2_sqlite_parallel_{i}"), &h.join().unwrap());
    }
    // V3: observation only: no automatic checkpoint on the probe's own scratch database
    report(
        "v3_sqlite_no_autocheckpoint",
        &sqlite_loop(&sub("v3"), Some(0)),
    );
    // V4: one writer while another thread creates and deletes many small files (the cleanup of
    // other tests' temporary directories)
    let churn_dir = sub("v4_churn");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let churn = std::thread::spawn(move || {
        let mut n = 0u64;
        while !s2.load(std::sync::atomic::Ordering::Relaxed) {
            let d = churn_dir.join(format!("c{n}"));
            std::fs::create_dir_all(&d).unwrap();
            for k in 0..20 {
                std::fs::write(d.join(format!("f{k}")), [0u8; 512]).unwrap();
            }
            std::fs::remove_dir_all(&d).unwrap();
            n += 1;
        }
        n
    });
    let r = sqlite_loop(&sub("v4"), None);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    println!("CHURN directories_cycled={}", churn.join().unwrap());
    report("v4_sqlite_with_file_churn", &r);
}
