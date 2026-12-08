//! Controlled write-only experiment: the cost of the listing indexes of migration 13.
//!
//! `prepare` opens a copy of a lexical-profile fixture (which migrates it with the running code)
//! and, for a variant, drops indexes. Dropping is for DISPOSABLE copies only: production queries
//! name these indexes (`INDEXED BY`), so such a copy must never compile context. `run` writes to
//! a fresh copy of a prepared fixture. Nothing about durability or timeouts is changed.
//!
//! Decision rule, fixed before the measurement: an index is disproportionately expensive only if
//! removing it lowers the median over rounds of p50 or p95 of an operation by more than 10 % AND
//! the difference has the same sign in every round. Otherwise the result is inconclusive.

use crate::scale::{WORDS, percentiles, time_ms};
use memory_core::event::Privacy;
use memory_core::model::{MemoryKind, Principal};
use memory_core::{Limits, MemoryPatch, MemoryService, NewMemory};
use memory_storage::{SqliteStore, StoreOptions, VaultConfig, prof};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

const OPS: usize = 300;
const WARMUP: usize = 50;
const WAL_OPS: usize = 20;
const NAMES: [&str; 5] = ["create", "update", "sharing", "pin", "kind"];

struct Vault {
    dir: PathBuf,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
}

fn open() -> Vault {
    let dir = PathBuf::from(std::env::var("KAIWEN_WC_DIR").expect("KAIWEN_WC_DIR"));
    let marker: Value =
        serde_json::from_slice(&std::fs::read(dir.join("lexprof-built.json")).unwrap()).unwrap();
    let store = Arc::new(
        SqliteStore::open(StoreOptions::new(&dir, &VaultConfig::default()).unwrap()).unwrap(),
    );
    let svc = MemoryService::new(
        store,
        Limits::default(),
        VaultConfig::default().search_config().unwrap(),
    );
    let owner = svc
        .authenticate(marker["owner_token"].as_str().unwrap())
        .unwrap();
    let ws = marker["ws"].as_str().unwrap().to_string();
    Vault {
        dir,
        svc,
        owner,
        ws,
    }
}

impl Vault {
    fn db(&self) -> Connection {
        Connection::open(self.dir.join("vault.db")).unwrap()
    }

    fn create(&self, i: usize) -> String {
        let words: Vec<&str> = WORDS.split_whitespace().collect();
        let new = NewMemory {
            title: format!("write {i}"),
            content: format!("{} {i}", words[i % words.len()]),
            ..Default::default()
        };
        self.svc
            .create_memory(&self.owner, &self.ws, new, None)
            .unwrap()
            .value
            .id
    }

    fn revision(&self, id: &str) -> u64 {
        self.svc.get_memory(&self.owner, &self.ws, id).unwrap().rev
    }

    /// One operation of kind `op` on record `id`; only the write itself is timed.
    fn change(&self, op: usize, id: &str) -> f64 {
        if op == 2 {
            return time_ms(|| {
                self.svc
                    .set_sharing(&self.owner, &self.ws, id, Privacy::Shareable)
                    .unwrap();
            });
        }
        let mut patch = MemoryPatch {
            expected_revision: self.revision(id),
            ..MemoryPatch::default()
        };
        match op {
            1 => patch.content = Some("revised synthetic text".into()),
            3 => patch.pinned = Some(true),
            _ => patch.kind = Some(MemoryKind::Decision),
        }
        time_ms(|| {
            self.svc
                .update_memory(&self.owner, &self.ws, id, patch, None)
                .unwrap();
        })
    }
}

#[test]
#[ignore = "needs KAIWEN_WC_DIR: a disposable copy of a lexical-profile fixture"]
fn prepare() {
    let drop = std::env::var("KAIWEN_WC_DROP").unwrap_or_default();
    drop_indexes(&open().dir, &drop);
}

fn drop_indexes(dir: &std::path::Path, drop: &str) {
    let db = Connection::open(dir.join("vault.db")).unwrap();
    let number = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    let page = number("PRAGMA page_size");
    for index in drop.split(',').filter(|s| !s.is_empty()) {
        let free = number("PRAGMA freelist_count");
        db.execute_batch(&format!("DROP INDEX {index}")).unwrap();
        let bytes = (number("PRAGMA freelist_count") - free) * page;
        println!("INDEX {index} bytes {bytes}");
    }
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}

#[test]
#[ignore = "needs KAIWEN_WC_DIR: a fresh disposable copy of a prepared fixture"]
fn run() {
    let variant = std::env::var("KAIWEN_WC_VARIANT").expect("KAIWEN_WC_VARIANT");
    let v = open();
    for i in 0..WARMUP {
        v.create(i);
    }
    prof::take_write_jobs();
    let mut ids = Vec::new();
    let mut report = serde_json::Map::new();
    for (op, name) in NAMES.iter().enumerate() {
        let total: Vec<f64> = (0..OPS)
            .map(|i| {
                if op == 0 {
                    time_ms(|| ids.push(v.create(WARMUP + i)))
                } else {
                    v.change(op, &ids[i])
                }
            })
            .collect();
        let jobs = prof::take_write_jobs();
        let ms = |f: fn(&(u64, u64)) -> u64| -> Vec<f64> {
            jobs.iter().map(|j| f(j) as f64 / 1e6).collect()
        };
        report.insert(
            (*name).into(),
            json!({
                "ms": percentiles(total),
                "queue_ms": percentiles(ms(|j| j.0)),
                "transaction_ms": percentiles(ms(|j| j.1)),
                "writer_jobs": jobs.len(),
            }),
        );
    }
    // write amplification, apart from the timings: WAL frames of a few operations each
    let fresh: Vec<String> = (0..WAL_OPS).map(|i| v.create(10_000 + i)).collect();
    for (op, name) in NAMES.iter().enumerate() {
        let db = v.db();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        let page: u64 = db
            .query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0))
            .unwrap() as u64;
        for (i, id) in fresh.iter().enumerate() {
            if op == 0 {
                v.create(20_000 + i);
            } else {
                v.change(op, id);
            }
        }
        let wal = std::fs::metadata(v.dir.join("vault.db-wal")).unwrap().len();
        let frames = wal.saturating_sub(32) / (page + 24);
        report[*name]["wal_pages_per_op"] = json!(frames as f64 / WAL_OPS as f64);
    }
    println!("WC {}", json!({"variant": variant, "ops": report}));
}
