//! Seeded synthetic workloads: latency, process memory and index size. The texts are random word
//! sequences, so these runs say NOTHING about retrieval quality.
//!
//! `KAIWEN_EVAL_SIZES=1000,10000,100000` (default 1000). 1000000 is prepared but not part of the
//! default or of any list here: see eval/README.md for its cost.

use memory_core::context::Profile;
use memory_core::model::Principal;
use memory_core::{CompileInput, Limits, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use tempfile::TempDir;

const SEED: u64 = 0x4b41_4957_454e_0005;
const QUERIES: usize = 100;
const REPETITIONS: usize = 5;

const WORDS: &str = "queue cache index service worker buffer ledger invoice report sensor \
    gateway token schema migration release deploy monitor alert retry timeout \
    batch stream export import backup restore client server session policy \
    kuyruk önbellek dizin hizmet işçi tampon defter fatura rapor algılayıcı \
    geçit anahtar şema taşıma sürüm dağıtım izleme uyarı deneme süre \
    toplu akış dışa içe yedek geri istemci sunucu oturum kural \
    depo rampa sevkiyat randevu hasta üretim panel kitap üye ödeme";

/// SplitMix64: the same seed gives the same workload on every machine.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// A skewed vocabulary: common words, a longer tail of numbered terms.
fn word(rng: &mut Rng, base: &[&str]) -> String {
    let w = base[rng.below(base.len()).min(rng.below(base.len()))];
    if rng.below(4) == 0 {
        format!("{w}{}", rng.below(2000))
    } else {
        w.to_string()
    }
}

fn record(i: usize, rng: &mut Rng, base: &[&str]) -> (String, String) {
    let mut title: Vec<String> = (0..3 + rng.below(4)).map(|_| word(rng, base)).collect();
    title.push(format!("REC-{i:07}"));
    let body: Vec<String> = (0..20 + rng.below(60)).map(|_| word(rng, base)).collect();
    (title.join(" "), body.join(" "))
}

fn queries(size: usize, base: &[&str]) -> Vec<String> {
    let mut rng = Rng(SEED ^ 1);
    (0..QUERIES)
        .map(|i| match i % 4 {
            0 => format!("REC-{:07}", rng.below(size)),
            1 => word(&mut rng, base),
            2 => (0..3)
                .map(|_| word(&mut rng, base))
                .collect::<Vec<_>>()
                .join(" "),
            _ => (0..12)
                .map(|_| word(&mut rng, base))
                .collect::<Vec<_>>()
                .join(" "),
        })
        .collect()
}

fn open(dir: &Path, expansion: &str) -> MemoryService<SqliteStore> {
    let mut cfg = VaultConfig::default();
    cfg.search.expansion = expansion.into();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir, &cfg).unwrap()).unwrap());
    MemoryService::new(store, Limits::default(), cfg.search_config().unwrap())
}

/// Peak working set of this process in bytes, from the operating system.
fn peak_memory() -> Option<u64> {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
        return Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024);
    }
    let script = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    crate::command_output("powershell", &["-NoProfile", "-Command", &script])
        .parse()
        .ok()
}

fn sizes_on_disk(dir: &Path) -> (u64, u64) {
    let mut total = 0;
    let mut database = None;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(d) = pending.pop() {
        for entry in std::fs::read_dir(d).unwrap().flatten() {
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                pending.push(entry.path());
                continue;
            }
            total += meta.len();
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|e| e == "db" || e == "sqlite" || e == "sqlite3")
            {
                database = Some(path);
            }
        }
    }
    // read-only inspection of the derived index
    let index = database.map_or(0, |path| {
        let c =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        ["memory_fts_data", "memory_fts_idx", "memory_fts_docsize"]
            .iter()
            .map(|table| {
                let column = match *table {
                    "memory_fts_data" => "length(block)",
                    "memory_fts_idx" => "length(term)",
                    _ => "length(sz)",
                };
                c.query_row(
                    &format!("SELECT coalesce(sum({column}), 0) FROM {table}"),
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap() as u64
            })
            .sum()
    });
    (total, index)
}

fn time_ms(f: impl FnOnce()) -> f64 {
    let started = Instant::now();
    f();
    started.elapsed().as_secs_f64() * 1000.0
}

fn spread(values: &[f64]) -> Value {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt();
    let round = |x: f64| (x * 1000.0).round() / 1000.0;
    json!({
        "mean": round(mean),
        "sd": round(sd),
        "min": round(values.iter().copied().fold(f64::INFINITY, f64::min)),
        "max": round(values.iter().copied().fold(0.0, f64::max)),
    })
}

fn percentiles(mut ms: Vec<f64>) -> [f64; 3] {
    ms.sort_by(f64::total_cmp);
    [50, 95, 99].map(|p| ms[(ms.len() * p).div_ceil(100) - 1])
}

fn search_once(
    svc: &MemoryService<SqliteStore>,
    p: &Principal,
    ws: &str,
    _session: &str,
    q: &str,
) -> f64 {
    time_ms(|| {
        svc.search(p, ws, q, None, Some(20), None).unwrap();
    })
}

fn compile_once(
    svc: &MemoryService<SqliteStore>,
    p: &Principal,
    ws: &str,
    session: &str,
    q: &str,
) -> f64 {
    let input = CompileInput {
        session_id: session.into(),
        query: Some(q.into()),
        project_id: None,
        profile: Profile::Task,
        budget_tokens: Some(800),
        max_bytes: None,
        destination: None,
        include_historical: false,
        base_context_id: None,
    };
    time_ms(|| {
        svc.compile_context(p, ws, input).unwrap();
    })
}

type Once = fn(&MemoryService<SqliteStore>, &Principal, &str, &str, &str) -> f64;

fn run(size: usize) -> Value {
    let base: Vec<&str> = WORDS.split_whitespace().collect();
    let dir = TempDir::new().unwrap();
    let init = init_vault(dir.path(), &InitOptions::default()).unwrap();
    let mut rng = Rng(SEED);
    let (ws, build_seconds, commit_ms) = {
        let svc = open(dir.path(), "off");
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "scale").unwrap().id;
        let mut commits = Vec::with_capacity(size);
        let started = Instant::now();
        for i in 0..size {
            let (title, content) = record(i, &mut rng, &base);
            let new = NewMemory {
                title,
                content,
                ..Default::default()
            };
            commits.push(time_ms(|| {
                svc.create_memory(&owner, &ws, new, None).unwrap();
            }));
        }
        (ws, started.elapsed().as_secs_f64(), percentiles(commits))
    };
    let (disk_bytes, index_bytes) = sizes_on_disk(dir.path());
    let queries = queries(size, &base);

    let surfaces: [(&str, &str, Once); 5] = [
        ("search", "off", search_once),
        ("compile", "off", compile_once),
        ("compile", "prefix5", compile_once),
        ("compile", "hybrid", compile_once),
        ("compile", "fallback", compile_once),
    ];
    let mut latency = Vec::new();
    for (surface, expansion, once) in surfaces {
        // cold: a newly opened store, first query. The operating system cache is NOT dropped.
        let cold: Vec<f64> = (0..REPETITIONS)
            .map(|i| {
                let svc = open(dir.path(), expansion);
                let owner = svc.authenticate(&init.owner_token).unwrap();
                let session = svc.create_session(&owner, &ws, None, "eval").unwrap().id;
                once(&svc, &owner, &ws, &session, &queries[i * 4 + 2])
            })
            .collect();
        let svc = open(dir.path(), expansion);
        let owner = svc.authenticate(&init.owner_token).unwrap();
        // one session per surface: the service limits active sessions
        let session = svc.create_session(&owner, &ws, None, "eval").unwrap().id;
        for q in &queries {
            once(&svc, &owner, &ws, &session, q);
        }
        let reps: Vec<[f64; 3]> = (0..REPETITIONS)
            .map(|_| {
                percentiles(
                    queries
                        .iter()
                        .map(|q| once(&svc, &owner, &ws, &session, q))
                        .collect(),
                )
            })
            .collect();
        let at = |i: usize| spread(&reps.iter().map(|r| r[i]).collect::<Vec<_>>());
        let entry = json!({
            "surface": surface,
            "strategy": if expansion == "off" { "exact" } else { expansion },
            "cold_first_query_ms": spread(&cold),
            "warm_p50_ms": at(0),
            "warm_p95_ms": at(1),
            "warm_p99_ms": at(2),
        });
        println!("{size}: {entry}");
        latency.push(entry);
    }
    json!({
        "records": size,
        "build_seconds": build_seconds,
        "commit_ms": {"p50": commit_ms[0], "p95": commit_ms[1], "p99": commit_ms[2]},
        "vault_bytes": disk_bytes,
        "fts_index_bytes": index_bytes,
        "peak_process_memory_bytes": peak_memory(),
        "latency": latency,
    })
}

#[test]
fn the_workload_generator_is_deterministic() {
    let base: Vec<&str> = WORDS.split_whitespace().collect();
    let make = || {
        let mut rng = Rng(SEED);
        (0..50)
            .map(|i| record(i, &mut rng, &base))
            .collect::<Vec<_>>()
    };
    assert_eq!(make(), make());
    assert_eq!(queries(1000, &base), queries(1000, &base));
}

#[test]
#[ignore = "builds large vaults; see eval/README.md"]
fn scale_report() {
    let sizes = std::env::var("KAIWEN_EVAL_SIZES").unwrap_or_else(|_| "1000".into());
    for size in sizes.split(',').map(|s| s.trim().parse::<usize>().unwrap()) {
        // one file per size, so a long run that stops keeps what it measured. Peak memory covers
        // the whole process: run one size per invocation to attribute it.
        let report = json!({
            "schema": "kaiwen-eval-scale/1",
            "environment": crate::environment(&format!(
                "KAIWEN_EVAL_SIZES={size} cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture scale_report"
            )),
            "seed": SEED,
            "queries": QUERIES,
            "repetitions": REPETITIONS,
            "result": run(size),
        });
        crate::write_report(&format!("m5a-scale-{size}.json"), &report);
    }
}

// ------------------------------------------------------------------------------------ M5-D
// Exact dense search at scale with DETERMINISTIC SYNTHETIC VECTORS (no model, no embedding of
// 100 000 records). Says nothing about quality: it measures the scan, the eligibility step, the
// memory held and the index size.

mod dense {
    use super::*;
    use memory_core::dense::{QueryEmbedder, QueryVector};
    use memory_core::index::{
        CHUNKING_VERSION, EmbedError, Embedder, IndexWorker, SpaceSpec, WorkerConfig,
    };
    use std::time::Duration;

    pub const DIM: u32 = 384;

    /// Unit vectors drawn from a SplitMix64 stream seeded by a hash of the text.
    pub struct Synthetic(SpaceSpec);

    impl Synthetic {
        pub fn new() -> Self {
            Synthetic(SpaceSpec {
                model: "synthetic-splitmix-384".into(),
                model_sha256: memory_core::ids::sha256_hex(b"synthetic-splitmix-384-v1"),
                precision: "f32".into(),
                dimension: DIM,
                pooling: "none".into(),
                prompt_template: "{text}".into(),
                chunking_version: CHUNKING_VERSION.into(),
                normalization: "l2".into(),
            })
        }

        pub fn vector(text: &str) -> Vec<f32> {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in text.bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
            }
            let mut rng = Rng(h);
            let mut v: Vec<f32> = (0..DIM)
                .map(|_| (rng.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0)
                .collect();
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.iter_mut().for_each(|x| *x /= norm);
            v
        }
    }

    impl Embedder for Synthetic {
        fn space(&self) -> &SpaceSpec {
            &self.0
        }
        fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
            Ok(texts.iter().map(|t| Self::vector(t)).collect())
        }
    }

    pub struct SyntheticQuery(pub Arc<Synthetic>);

    impl QueryEmbedder for SyntheticQuery {
        fn space(&self) -> &SpaceSpec {
            Embedder::space(&*self.0)
        }
        fn embed_query(&self, text: &str, _: Duration) -> Result<Vec<f32>, EmbedError> {
            Ok(Synthetic::vector(text))
        }
    }

    /// Time to stream and score every stored vector with nothing else (no eligibility, no join,
    /// no records): the floor of an exact scan on this machine.
    fn scan_floor_ms(dir: &Path, query: &[f32]) -> f64 {
        let c = rusqlite::Connection::open_with_flags(
            dir.join("vault.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let q = QueryVector::new(query.to_vec(), DIM).unwrap();
        time_ms(|| {
            let mut st = c.prepare("SELECT vector FROM memory_vectors").unwrap();
            let mut rows = st.query([]).unwrap();
            let mut best = f64::MIN;
            while let Some(r) = rows.next().unwrap() {
                let blob = r.get_ref(0).unwrap().as_blob().unwrap();
                if let Some(s) = q.cosine_blob(blob) {
                    best = best.max(s);
                }
            }
            std::hint::black_box(best);
        })
    }

    pub struct Built {
        pub owner_token: String,
        pub ws: String,
        pub build_seconds: f64,
        pub index_seconds: f64,
    }

    /// A vault of `size` synthetic records, each with synthetic vectors, indexed and activated.
    pub fn build(dir: &Path, size: usize) -> Built {
        let base: Vec<&str> = WORDS.split_whitespace().collect();
        let init = init_vault(dir, &InitOptions::default()).unwrap();
        let mut rng = Rng(SEED);
        let store = Arc::new(
            SqliteStore::open(StoreOptions::new(dir, &VaultConfig::default()).unwrap()).unwrap(),
        );
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            VaultConfig::default().search_config().unwrap(),
        );
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "scale").unwrap().id;
        let started = Instant::now();
        for i in 0..size {
            let (title, content) = record(i, &mut rng, &base);
            let new = NewMemory {
                title,
                content,
                ..Default::default()
            };
            svc.create_memory(&owner, &ws, new, None).unwrap();
        }
        let build_seconds = started.elapsed().as_secs_f64();
        let model = Arc::new(Synthetic::new());
        svc.index_create_space(&owner, &ws, Embedder::space(&*model))
            .unwrap();
        let indexing = Instant::now();
        IndexWorker::new(
            store.clone(),
            model.clone(),
            "scale",
            WorkerConfig::default(),
        )
        .run_until_idle()
        .unwrap();
        let index_seconds = indexing.elapsed().as_secs_f64();
        svc.index_activate(&owner, &ws, &Embedder::space(&*model).id())
            .unwrap();
        drop(svc);
        drop(store);
        Built {
            owner_token: init.owner_token,
            ws,
            build_seconds,
            index_seconds,
        }
    }

    pub fn run(size: usize) -> Value {
        let base: Vec<&str> = WORDS.split_whitespace().collect();
        let dir = TempDir::new().unwrap();
        let built = build(dir.path(), size);
        let (ws, build_seconds, index_seconds) =
            (built.ws.clone(), built.build_seconds, built.index_seconds);
        let model = Arc::new(Synthetic::new());
        let query_embedder = SyntheticQuery(model.clone());
        let queries = queries(size, &base);
        let options = memory_core::DenseOptions {
            fallback: memory_core::DenseFallback::None,
            query_deadline: Duration::from_secs(60),
        };
        let dense_once = |svc: &MemoryService<SqliteStore>, p: &Principal, q: &str| -> f64 {
            time_ms(|| {
                let r = svc
                    .search_dense(p, &ws, q, None, Some(20), None, &query_embedder, options)
                    .unwrap();
                assert_eq!(r.channel, memory_core::DenseChannel::Dense);
                assert!(r.complete);
            })
        };
        // cold: a newly opened store, first query (the operating system cache is NOT dropped)
        let cold: Vec<f64> = (0..REPETITIONS)
            .map(|i| {
                let svc = open(dir.path(), "off");
                let owner = svc.authenticate(&built.owner_token).unwrap();
                dense_once(&svc, &owner, &queries[i * 4 + 2])
            })
            .collect();
        let svc = open(dir.path(), "off");
        let owner = svc.authenticate(&built.owner_token).unwrap();
        for q in &queries {
            dense_once(&svc, &owner, q);
        }
        let reps: Vec<[f64; 3]> = (0..REPETITIONS)
            .map(|_| {
                percentiles(
                    queries
                        .iter()
                        .map(|q| dense_once(&svc, &owner, q))
                        .collect(),
                )
            })
            .collect();
        let at = |i: usize| spread(&reps.iter().map(|r| r[i]).collect::<Vec<_>>());
        let lexical: Vec<[f64; 3]> = (0..REPETITIONS)
            .map(|_| {
                percentiles(
                    queries
                        .iter()
                        .map(|q| search_once(&svc, &owner, &ws, "", q))
                        .collect(),
                )
            })
            .collect();
        let floor: Vec<f64> = (0..REPETITIONS)
            .map(|i| scan_floor_ms(dir.path(), &Synthetic::vector(&queries[i])))
            .collect();
        let (disk_bytes, _) = sizes_on_disk(dir.path());
        let vector_bytes: i64 = {
            let c = rusqlite::Connection::open_with_flags(
                dir.path().join("vault.db"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            c.query_row(
                "SELECT COALESCE(SUM(LENGTH(vector)), 0) FROM memory_vectors",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        json!({
            "records": size,
            "dimension": DIM,
            "build_seconds_canonical_records": build_seconds,
            "index_seconds_synthetic_vectors": index_seconds,
            "vault_bytes": disk_bytes,
            "vector_bytes": vector_bytes,
            "peak_process_memory_bytes": peak_memory(),
            "dense_search": {
                "cold_first_query_ms": spread(&cold),
                "warm_p50_ms": at(0), "warm_p95_ms": at(1), "warm_p99_ms": at(2),
            },
            "lexical_search_same_run": {
                "warm_p50_ms": spread(&lexical.iter().map(|r| r[0]).collect::<Vec<_>>()),
                "warm_p95_ms": spread(&lexical.iter().map(|r| r[1]).collect::<Vec<_>>()),
            },
            "raw_scan_floor_ms": spread(&floor),
            "query_embedding": "not included: synthetic query vectors are computed in microseconds",
        })
    }
}

#[test]
fn synthetic_vectors_are_deterministic_unit_vectors() {
    let a = dense::Synthetic::vector("alpha");
    assert_eq!(a, dense::Synthetic::vector("alpha"));
    assert_ne!(a, dense::Synthetic::vector("beta"));
    assert_eq!(a.len(), dense::DIM as usize);
    let norm: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    assert!((norm - 1.0).abs() < 1e-5);
}

#[test]
#[ignore = "builds large vaults with synthetic vectors; see eval/README.md"]
fn dense_scale_report() {
    let sizes = std::env::var("KAIWEN_EVAL_SIZES").unwrap_or_else(|_| "1000".into());
    for size in sizes.split(',').map(|s| s.trim().parse::<usize>().unwrap()) {
        let report = json!({
            "schema": "kaiwen-eval-scale-dense/1",
            "environment": crate::environment(&format!(
                "KAIWEN_EVAL_SIZES={size} cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture dense_scale_report"
            )),
            "seed": SEED,
            "queries": QUERIES,
            "repetitions": REPETITIONS,
            "result": dense::run(size),
        });
        crate::write_report(&format!("m5d-scale-{size}.json"), &report);
    }
}

/// M5-E (ADR-0045): exact engines compared on one vault of deterministic synthetic vectors. The
/// SQLite scan of M5-D is the oracle: every other engine must return the same records with the
/// same scores in the same order. Synthetic vectors say nothing about retrieval quality.
mod engines {
    use super::dense::{Synthetic, SyntheticQuery, build};
    use super::*;
    use memory_storage::{DenseEngine, DenseTuning};
    use std::path::PathBuf;
    use std::time::Duration;

    fn open_store(dir: &Path) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
        let store = Arc::new(
            SqliteStore::open(StoreOptions::new(dir, &VaultConfig::default()).unwrap()).unwrap(),
        );
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            VaultConfig::default().search_config().unwrap(),
        );
        (store, svc)
    }

    fn median(mut v: Vec<u128>) -> f64 {
        v.sort();
        v.get(v.len() / 2).copied().unwrap_or(0) as f64 / 1000.0
    }

    pub fn run(size: usize) -> Value {
        let base: Vec<&str> = WORDS.split_whitespace().collect();
        let keep: Option<PathBuf> = std::env::var("KAIWEN_EVAL_VAULT")
            .ok()
            .map(|p| PathBuf::from(p).join(format!("v{size}")));
        let tmp = TempDir::new().unwrap();
        let dir = keep.clone().unwrap_or_else(|| tmp.path().to_path_buf());
        let marker = dir.join("eval-built.json");
        let (token, ws, build_s, index_s) = if marker.exists() {
            let m: Value = serde_json::from_slice(&std::fs::read(&marker).unwrap()).unwrap();
            (
                m["token"].as_str().unwrap().to_string(),
                m["ws"].as_str().unwrap().to_string(),
                m["build_seconds"].as_f64().unwrap(),
                m["index_seconds"].as_f64().unwrap(),
            )
        } else {
            std::fs::create_dir_all(&dir).unwrap();
            let b = build(&dir, size);
            std::fs::write(
                &marker,
                json!({"token": b.owner_token, "ws": b.ws, "build_seconds": b.build_seconds, "index_seconds": b.index_seconds}).to_string(),
            )
            .unwrap();
            (b.owner_token, b.ws, b.build_seconds, b.index_seconds)
        };
        let (store, svc) = open_store(&dir);
        let owner = svc.authenticate(&token).unwrap();
        let model = Arc::new(Synthetic::new());
        let q = SyntheticQuery(model);
        let queries = queries(size, &base);
        let options = memory_core::DenseOptions {
            fallback: memory_core::DenseFallback::None,
            query_deadline: Duration::from_secs(60),
        };
        let ask = |text: &str| {
            svc.search_dense(&owner, &ws, text, None, Some(20), None, &q, options)
                .unwrap()
        };
        let ids = |r: &memory_core::DenseSearchResult| -> Vec<(String, u64)> {
            r.page
                .items
                .iter()
                .map(|h| (h.record.id.clone(), h.score.to_bits()))
                .collect()
        };
        // oracle answers for the equality check (and the M5-D reference timing, few queries)
        store.set_dense_tuning(DenseTuning {
            engine: DenseEngine::Sqlite,
            threads: 1,
        });
        let check: Vec<&String> = queries.iter().take(25).collect();
        let _ = ask(check[0]); // warm the file cache
        let mut oracle = Vec::new();
        let mut sqlite_ms = Vec::new();
        for text in &check {
            let t = Instant::now();
            let r = ask(text);
            sqlite_ms.push(t.elapsed().as_secs_f64() * 1000.0);
            assert!(r.complete);
            oracle.push(ids(&r));
        }
        // build the segment (a priming request starts it)
        store.set_dense_tuning(DenseTuning {
            engine: DenseEngine::SegmentF32,
            threads: 1,
        });
        let before_mem = peak_memory();
        let started = Instant::now();
        let _ = ask(&queries[0]);
        assert!(
            store.wait_segments_idle(Duration::from_secs(3600)),
            "build did not finish"
        );
        let build_segment_s = started.elapsed().as_secs_f64();
        let counters = store.segment_counters();
        assert_eq!(
            counters.segments_ready,
            1,
            "{:?}",
            store.last_segment_error()
        );
        let seg_bytes = {
            let mut total = 0u64;
            let mut stack = vec![store.derived_dir()];
            while let Some(p) = stack.pop() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for e in rd.flatten() {
                        let path = e.path();
                        if path.is_dir() {
                            stack.push(path)
                        } else {
                            total += e.metadata().map_or(0, |m| m.len())
                        }
                    }
                }
            }
            total
        };
        let mut configs = Vec::new();
        for (engine, threads) in [
            (DenseEngine::SegmentScalar, 1usize),
            (DenseEngine::SegmentScalar, 4),
            (DenseEngine::SegmentF32, 1),
            (DenseEngine::SegmentF32, 2),
            (DenseEngine::SegmentF32, 4),
            (DenseEngine::SegmentF32, 8),
        ] {
            store.set_dense_tuning(DenseTuning { engine, threads });
            // equality with the oracle: ids and the bit patterns of the scores
            let mut identical = true;
            for (text, want) in check.iter().zip(&oracle) {
                identical &= ids(&ask(text)) == *want;
            }
            let scans_before = store.segment_counters().segment_scans;
            for text in &queries {
                ask(text); // warm
            }
            let mut reps = Vec::new();
            let mut phases: Vec<segment_times::T> = Vec::new();
            for _ in 0..REPETITIONS {
                let mut ms = Vec::new();
                for text in &queries {
                    let t = Instant::now();
                    ask(text);
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                    phases.push(segment_times::T::from(store.last_scan_times()));
                }
                reps.push(percentiles(ms));
            }
            let used = store.segment_counters().segment_scans - scans_before;
            let at = |i: usize| spread(&reps.iter().map(|r| r[i]).collect::<Vec<_>>());
            configs.push(json!({
                "engine": format!("{engine:?}"),
                "threads": threads,
                "identical_to_sqlite_oracle_on_25_queries": identical,
                "requests_answered_by_segment": used,
                "warm_p50_ms": at(0), "warm_p95_ms": at(1), "warm_p99_ms": at(2),
                "median_phase_ms": segment_times::medians(&phases),
            }));
        }
        let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
        let (disk, _) = sizes_on_disk(&dir);
        json!({
            "records": size,
            "dimension": super::dense::DIM,
            "logical_cpus": cores,
            "build_seconds_canonical_records": build_s,
            "index_seconds_synthetic_vectors": index_s,
            "segment": {"build_seconds": build_segment_s, "bytes": seg_bytes, "peak_process_memory_before_bytes": before_mem, "peak_process_memory_after_bytes": peak_memory()},
            "vault_bytes_without_segment": disk.saturating_sub(seg_bytes),
            "sqlite_oracle_ms_warm_25_queries": {"p50": percentiles(sqlite_ms.clone())[0], "p95": percentiles(sqlite_ms)[1]},
            "engines": configs,
            "note": "synthetic vectors: speed and exactness only, nothing about retrieval quality",
        })
    }

    mod segment_times {
        use memory_storage::ScanTimes;
        use serde_json::{Value, json};
        pub type T = Tt;
        #[derive(Default, Clone)]
        pub struct Tt(pub ScanTimes);
        impl From<Option<ScanTimes>> for Tt {
            fn from(o: Option<ScanTimes>) -> Self {
                Tt(o.unwrap_or_default())
            }
        }
        pub fn medians(v: &[Tt]) -> Value {
            let m = |f: fn(&ScanTimes) -> u128| {
                let mut x: Vec<u128> = v.iter().map(|t| f(&t.0)).collect();
                x.sort();
                x.get(x.len() / 2).copied().unwrap_or(0) as f64 / 1000.0
            };
            json!({
                "eligibility": m(|t| t.eligible_us),
                "compact_metadata": m(|t| t.mask_us),
                "scan": m(|t| t.scan_us),
                "select": m(|t| t.select_us),
                "exact_rescoring": m(|t| t.rescore_us),
                "result_loading": m(|t| t.load_us),
            })
        }
    }
    #[allow(dead_code)]
    fn unused() -> f64 {
        median(vec![])
    }
}

#[test]
#[ignore = "builds a large vault with synthetic vectors; see eval/README.md"]
fn dense_engine_report() {
    let sizes = std::env::var("KAIWEN_EVAL_SIZES").unwrap_or_else(|_| "1000".into());
    for size in sizes.split(',').map(|s| s.trim().parse::<usize>().unwrap()) {
        let report = json!({
            "schema": "kaiwen-eval-engines/1",
            "environment": crate::environment(&format!(
                "KAIWEN_EVAL_SIZES={size} cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture dense_engine_report"
            )),
            "seed": SEED,
            "queries": QUERIES,
            "repetitions": REPETITIONS,
            "result": engines::run(size),
        });
        crate::write_report(&format!("m5e-engines-{size}.json"), &report);
    }
}

/// ADR-0046: warm dense and lexical search with the materialized eligibility metadata off and on,
/// on the same vault; results must be bit-identical. Dense and lexical are reported separately.
mod eligibility_run {
    use super::dense::{Synthetic, SyntheticQuery};
    use super::*;
    use memory_storage::{DenseEngine, DenseTuning};
    use std::path::PathBuf;
    use std::time::Duration;

    pub fn run(size: usize) -> Value {
        let base: Vec<&str> = WORDS.split_whitespace().collect();
        let root = PathBuf::from(
            std::env::var("KAIWEN_EVAL_VAULT").expect("KAIWEN_EVAL_VAULT: a built dense vault"),
        );
        let dir = root.join(format!("v{size}"));
        let m: Value = serde_json::from_slice(&std::fs::read(dir.join("eval-built.json")).unwrap())
            .expect("build the vault first with dense_engine_report");
        let token = m["token"].as_str().unwrap().to_string();
        let ws = m["ws"].as_str().unwrap().to_string();
        let queries = queries(size, &base);
        let mut sides = Vec::new();
        let mut dense_ids: Vec<Vec<Vec<(String, u64)>>> = Vec::new();
        let mut lexical_ids: Vec<Vec<Vec<(String, u64)>>> = Vec::new();
        for on in [false, true] {
            let mut options = StoreOptions::new(&dir, &VaultConfig::default()).unwrap();
            options.eligibility = on;
            let store = Arc::new(SqliteStore::open(options).unwrap());
            let svc = MemoryService::new(
                store.clone(),
                Limits::default(),
                VaultConfig::default().search_config().unwrap(),
            );
            let owner = svc.authenticate(&token).unwrap();
            let q = SyntheticQuery(Arc::new(Synthetic::new()));
            let opts = memory_core::DenseOptions {
                fallback: memory_core::DenseFallback::None,
                query_deadline: Duration::from_secs(60),
            };
            store.set_dense_tuning(DenseTuning {
                engine: DenseEngine::SegmentF32,
                threads: 1,
            });
            let dense = |text: &str| {
                svc.search_dense(&owner, &ws, text, None, Some(20), None, &q, opts)
                    .unwrap()
            };
            let lexical = |text: &str| svc.search(&owner, &ws, text, None, Some(20), None).unwrap();
            // start the segment build (and the snapshot build, if enabled), then wait for both
            let t = Instant::now();
            let _ = dense(&queries[0]);
            assert!(store.wait_segments_idle(Duration::from_secs(3600)));
            let segment_s = t.elapsed().as_secs_f64();
            let t = Instant::now();
            for _ in 0..200 {
                let _ = lexical(&queries[0]);
                if !on || store.eligibility_counters().snapshots >= 1 {
                    break;
                }
                store.wait_eligibility_idle(Duration::from_secs(600));
            }
            store.wait_eligibility_idle(Duration::from_secs(3600));
            let snapshot_s = t.elapsed().as_secs_f64();
            for text in &queries {
                dense(text);
                lexical(text);
            }
            let c0 = store.eligibility_counters();
            let (mut d_reps, mut l_reps) = (Vec::new(), Vec::new());
            for _ in 0..REPETITIONS {
                let (mut dm, mut lm) = (Vec::new(), Vec::new());
                for text in &queries {
                    let t = Instant::now();
                    dense(text);
                    dm.push(t.elapsed().as_secs_f64() * 1000.0);
                    let t = Instant::now();
                    lexical(text);
                    lm.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                d_reps.push(percentiles(dm));
                l_reps.push(percentiles(lm));
            }
            let c1 = store.eligibility_counters();
            let mut di = Vec::new();
            let mut li = Vec::new();
            for text in queries.iter().take(25) {
                di.push(
                    dense(text)
                        .page
                        .items
                        .iter()
                        .map(|h| (h.record.id.clone(), h.score.to_bits()))
                        .collect::<Vec<_>>(),
                );
                li.push(
                    lexical(text)
                        .items
                        .iter()
                        .map(|h| (h.record.id.clone(), h.score.to_bits()))
                        .collect::<Vec<_>>(),
                );
            }
            dense_ids.push(di);
            lexical_ids.push(li);
            let at = |reps: &Vec<[f64; 3]>, i: usize| {
                spread(&reps.iter().map(|r| r[i]).collect::<Vec<_>>())
            };
            sides.push(json!({
                "eligibility_snapshot": on,
                "segment_build_seconds": segment_s,
                "snapshot_build_seconds": snapshot_s,
                "snapshot_hits_during_measurement": c1.hits - c0.hits,
                "snapshot_misses_during_measurement": c1.misses - c0.misses,
                "snapshot_bytes": c1.bytes,
                "dense_warm_p50_ms": at(&d_reps, 0), "dense_warm_p95_ms": at(&d_reps, 1), "dense_warm_p99_ms": at(&d_reps, 2),
                "lexical_warm_p50_ms": at(&l_reps, 0), "lexical_warm_p95_ms": at(&l_reps, 1), "lexical_warm_p99_ms": at(&l_reps, 2),
                "peak_process_memory_bytes": peak_memory(),
            }));
        }
        json!({
            "records": size,
            "dimension": super::dense::DIM,
            "logical_cpus": std::thread::available_parallelism().map_or(0, |n| n.get()),
            "dense_identical_on_25_queries": dense_ids[0] == dense_ids[1],
            "lexical_identical_on_25_queries": lexical_ids[0] == lexical_ids[1],
            "off": sides[0],
            "on": sides[1],
            "note": "synthetic vectors: speed and exactness only; dense and lexical are separate verdicts against Q5 (p95 below 50 ms at 100 000)",
        })
    }
}

#[test]
#[ignore = "needs a vault built by dense_engine_report (KAIWEN_EVAL_VAULT); see eval/README.md"]
fn eligibility_report() {
    let sizes = std::env::var("KAIWEN_EVAL_SIZES").unwrap_or_else(|_| "1000".into());
    for size in sizes.split(',').map(|s| s.trim().parse::<usize>().unwrap()) {
        let report = json!({
            "schema": "kaiwen-eval-eligibility/1",
            "environment": crate::environment(&format!(
                "KAIWEN_EVAL_SIZES={size} KAIWEN_EVAL_VAULT=<dir> cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture eligibility_report"
            )),
            "seed": SEED,
            "queries": QUERIES,
            "repetitions": REPETITIONS,
            "result": eligibility_run::run(size),
        });
        crate::write_report(&format!("m5e-eligibility-{size}.json"), &report);
    }
}
