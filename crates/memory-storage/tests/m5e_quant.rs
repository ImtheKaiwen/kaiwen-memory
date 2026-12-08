//! ADR-0047 B1 screening, harness only: the error bound and the exactness of shortlisting with
//! FP32, FP16 and INT8 scan representations. SYNTHETIC vectors.

mod quant_common;

use quant_common::*;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn vector(&mut self, dim: usize) -> Vec<f32> {
        (0..dim).map(|_| self.unit()).collect()
    }
}

const FAMILIES: [&str; 10] = [
    "random",
    "clustered",
    "near_ties",
    "exact_ties",
    "non_unit_norms",
    "extreme",
    "subnormal",
    "mixed_magnitudes",
    "single_nonzero",
    "unusable",
];

fn make(family: &str, rng: &mut Rng, dim: usize, centre: &[f32]) -> Vec<f32> {
    let around = |rng: &mut Rng, spread: f32| -> Vec<f32> {
        centre.iter().map(|c| c + spread * rng.unit()).collect()
    };
    match family {
        "random" => rng.vector(dim),
        "clustered" => around(rng, 0.2),
        "near_ties" => around(rng, 1e-6),
        "exact_ties" => centre.to_vec(),
        "non_unit_norms" => {
            let scale = 10f32.powi(rng.below(61) as i32 - 30);
            around(rng, 0.5).iter().map(|x| x * scale).collect()
        }
        "extreme" => (0..dim)
            .map(|_| match rng.below(4) {
                0 => f32::MAX,
                1 => -f32::MAX,
                2 => f32::MAX * rng.unit(),
                _ => rng.unit(),
            })
            .collect(),
        "subnormal" => (0..dim)
            .map(|_| f32::from_bits(rng.below(4000) as u32 | ((rng.below(2) as u32) << 31)))
            .collect(),
        "mixed_magnitudes" => (0..dim)
            .map(|_| rng.unit() * 10f32.powi(rng.below(77) as i32 - 38))
            .collect(),
        "single_nonzero" => {
            let mut v = vec![0.0; dim];
            v[rng.below(dim)] = [1.0, -1.0, f32::MIN_POSITIVE, 1e30][rng.below(4)];
            v
        }
        _ => match rng.below(3) {
            0 => vec![0.0; dim],
            1 => vec![f32::NAN; dim],
            _ => vec![f32::INFINITY; dim],
        },
    }
}

struct World {
    corpus: Corpus,
    fp32: Vec<f32>,
    data: [Vec<u8>; 3],
    dim: usize,
}

fn world(rng: &mut Rng, families: &[&str], dim: usize, memories: usize, centre: &[f32]) -> World {
    let mut corpus = Corpus::default();
    let mut fp32 = Vec::new();
    let mut data: [Vec<u8>; 3] = Default::default();
    for m in 0..memories {
        // mostly one chunk; some memories with many near-identical chunks
        let chunks = match rng.below(10) {
            0 => 40,
            1 | 2 => 2 + rng.below(4),
            _ => 1,
        };
        let family = families[rng.below(families.len())];
        let first = make(family, rng, dim, centre);
        for c in 0..chunks {
            let v = if c == 0 || chunks == 40 {
                first.clone()
            } else {
                make(family, rng, dim, centre)
            };
            for (i, r) in Repr::ALL.iter().enumerate() {
                encode(*r, &v, &mut data[i]);
            }
            fp32.extend(v);
        }
        // commits repeat so that equal scores are also ordered by identifier
        corpus.push(format!("m{m:05}"), (m % 7) as u64, chunks);
    }
    World {
        corpus,
        fp32,
        data,
        dim,
    }
}

#[test]
fn f16_round_trips_every_finite_code() {
    for h in 0..=u16::MAX {
        if h & 0x7c00 == 0x7c00 || h & 0x7fff >= 0x7bff {
            continue;
        }
        assert_eq!(f16_encode(f64::from(f16_decode(h))), h, "{h:#06x}");
    }
    assert_eq!(f16_decode(1), 2f32.powi(-24));
    assert_eq!(f16_decode(0x3c00), 1.0);
}

#[test]
fn bound_holds_and_every_representation_returns_the_reference_top_k() {
    let mut rng = Rng(0x4b41_4957);
    let mut sets: Vec<Vec<&str>> = FAMILIES.iter().map(|f| vec![*f]).collect();
    sets.push(FAMILIES.to_vec());
    let mut worst = [0f64; 3];
    for families in &sets {
        for dim in [3usize, 17, 384] {
            let centre = rng.vector(dim);
            let w = world(&mut rng, families, dim, 150, &centre);
            let mut exact = Segment {
                data: &w.data[0],
                dim,
            };
            for round in 0..8 {
                let family = ["random", "near_ties", "extreme", "subnormal"][round % 4];
                let Some(q) = Query::new(make(family, &mut rng, dim, &centre)) else {
                    continue;
                };
                // the bound itself, row by row, against the reference score
                for (row, v) in w.fp32.chunks(dim).enumerate() {
                    let want = q.exact.cosine(v);
                    for (i, repr) in Repr::ALL.iter().enumerate() {
                        let n = repr.row_bytes(w.dim);
                        let got = approximate(*repr, &q, &w.data[i][row * n..(row + 1) * n]);
                        assert_eq!(got.is_some(), want.is_some(), "{families:?} {repr:?}");
                        if let (Some((score, eps)), Some(want)) = (got, want) {
                            let error = (score - want).abs();
                            assert!(
                                error <= eps,
                                "{families:?} {repr:?} dim {dim}: {error} > {eps} ({v:?})"
                            );
                            if eps.is_finite() {
                                worst[i] = worst[i].max(error / eps);
                            }
                        }
                    }
                }
                let share = [1, 2, 5][round % 3];
                let eligible: Vec<bool> = (0..w.corpus.ids.len())
                    .map(|_| rng.below(share) == 0)
                    .collect();
                for k in [1, 5, 20, 200] {
                    let want = reference(&w.corpus, &q, &eligible, k, &mut exact);
                    for (i, repr) in Repr::ALL.iter().enumerate() {
                        for cap in [usize::MAX, 8] {
                            let got = search(
                                *repr, &w.data[i], &w.corpus, &q, &eligible, k, cap, &mut exact,
                            );
                            assert_eq!(got.top, want, "{families:?} {repr:?} k {k} cap {cap}");
                        }
                    }
                }
            }
        }
    }
    println!("largest observed error / bound (fp32, fp16, int8): {worst:?}");
}

#[test]
fn many_chunks_of_one_memory_do_not_displace_another_memory() {
    let dim = 8;
    let mut corpus = Corpus::default();
    let mut data = Vec::new();
    let near: Vec<f32> = (0..dim).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
    let second: Vec<f32> = (0..dim).map(|i| if i < 2 { 1.0 } else { 0.0 }).collect();
    let third: Vec<f32> = vec![1.0; dim];
    for _ in 0..40 {
        encode(Repr::Int8, &near, &mut data);
    }
    encode(Repr::Int8, &second, &mut data);
    encode(Repr::Int8, &third, &mut data);
    corpus.push("a".into(), 1, 40);
    corpus.push("b".into(), 1, 1);
    corpus.push("c".into(), 1, 1);
    let mut full = Vec::new();
    for v in std::iter::repeat_n(&near, 40).chain([&second, &third]) {
        encode(Repr::Fp32, v, &mut full);
    }
    let mut exact = Segment { data: &full, dim };
    let q = Query::new(near.clone()).unwrap();
    let got = search(
        Repr::Int8,
        &data,
        &corpus,
        &q,
        &[true; 3],
        2,
        usize::MAX,
        &mut exact,
    );
    let ids: Vec<&str> = got.top.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
}

/// The screening itself, on real vaults: `screen_build` (one vault per size and vector source,
/// representation files, and a check that this harness's FP32 reference equals the product's dense
/// search for owner and agent) and `screen_measure` (one representation and rescoring source per
/// process, so that memory figures are its own). See docs/reports/M5-E-QUANTIZATION-SCREENING.md.
mod screen {
    use super::Rng;
    use super::quant_common::*;
    use memory_core::dense::{QueryEmbedder, QueryVector};
    use memory_core::event::Privacy;
    use memory_core::index::{
        CHUNKING_VERSION, EmbedError, Embedder, IndexWorker, SpaceSpec, WorkerConfig,
    };
    use memory_core::model::{Grant, Principal, PrincipalKind};
    use memory_core::{DenseFallback, DenseOptions, Limits, MemoryService, NewMemory};
    use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
    use rusqlite::{Connection, OpenFlags, params};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const DIM: usize = 384;
    const K: usize = 20;
    /// more shortlisted memories than this fall back to the FP32 reference
    const CAP: usize = 512;
    const QUERIES: usize = 200;
    const E5_DOCS: usize = 8192;

    /// A read-only map of a file this process (or the build step) wrote and nobody modifies:
    /// the same reasoning as the product's `segment_map.rs`, for a disposable benchmark directory.
    #[allow(unsafe_code)]
    fn map(path: &Path) -> memmap2::Mmap {
        let file = std::fs::File::open(path).unwrap();
        // SAFETY: see above.
        unsafe { memmap2::Mmap::map(&file).unwrap() }
    }

    /// Vectors for chunk texts: handed out in order of first appearance.
    struct Pool {
        spec: SpaceSpec,
        kind: String,
        e5: Vec<f32>,
        seen: Mutex<HashMap<String, usize>>,
    }

    impl Pool {
        fn new(kind: &str) -> Pool {
            let e5 = if kind == "e5" {
                let path = std::env::var("KAIWEN_E5_VECTORS").expect("KAIWEN_E5_VECTORS");
                let bytes = std::fs::read(path).unwrap();
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect()
            } else {
                Vec::new()
            };
            Pool {
                spec: SpaceSpec {
                    model: format!("screen-{kind}"),
                    model_sha256: memory_core::ids::sha256_hex(kind.as_bytes()),
                    precision: "f32".into(),
                    dimension: DIM as u32,
                    pooling: "none".into(),
                    prompt_template: "{text}".into(),
                    chunking_version: CHUNKING_VERSION.into(),
                    normalization: "l2".into(),
                },
                kind: kind.into(),
                e5,
                seen: Mutex::new(HashMap::new()),
            }
        }

        fn synthetic(&self, seed: u64) -> Vec<f32> {
            let mut rng = Rng(seed);
            let mut v = rng.vector(DIM);
            if self.kind == "clustered" {
                let mut centre = Rng(seed % 64 + 1).vector(DIM);
                centre.iter_mut().zip(&v).for_each(|(c, n)| *c += 0.15 * n);
                v = centre;
            }
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.iter_mut().for_each(|x| *x /= norm);
            v
        }

        fn document(&self, text: &str) -> Vec<f32> {
            let mut seen = self.seen.lock().unwrap();
            let next = seen.len();
            let i = *seen.entry(text.to_string()).or_insert(next);
            if self.kind == "e5" {
                let at = (i % E5_DOCS) * DIM;
                self.e5[at..at + DIM].to_vec()
            } else {
                self.synthetic(1000 + i as u64)
            }
        }

        fn query(&self, i: usize) -> Vec<f32> {
            if self.kind == "e5" {
                let at = (E5_DOCS + i) * DIM;
                self.e5[at..at + DIM].to_vec()
            } else {
                self.synthetic(5_000_000 + i as u64)
            }
        }
    }

    impl Embedder for Pool {
        fn space(&self) -> &SpaceSpec {
            &self.spec
        }
        fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
            Ok(texts.iter().map(|t| self.document(t)).collect())
        }
    }

    impl QueryEmbedder for Pool {
        fn space(&self) -> &SpaceSpec {
            &self.spec
        }
        fn embed_query(&self, text: &str, _: Duration) -> Result<Vec<f32>, EmbedError> {
            Ok(self.query(text[1..].parse().unwrap()))
        }
    }

    fn env(name: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| panic!("{name}"))
    }

    fn open(dir: &Path) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
        let cfg = VaultConfig::default();
        let store = Arc::new(SqliteStore::open(StoreOptions::new(dir, &cfg).unwrap()).unwrap());
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config().unwrap(),
        );
        (store, svc)
    }

    fn percentiles(mut v: Vec<f64>) -> [f64; 3] {
        v.sort_by(f64::total_cmp);
        [50, 95, 99].map(|p| (v[(v.len() - 1) * p / 100] * 1000.0).round() / 1000.0)
    }

    /// (working set, peak working set) in bytes.
    fn memory() -> (u64, u64) {
        let script = format!(
            "$p = Get-Process -Id {}; \"$($p.WorkingSet64) $($p.PeakWorkingSet64)\"",
            std::process::id()
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut n = out.split_whitespace().map(|x| x.parse().unwrap_or(0));
        (n.next().unwrap_or(0), n.next().unwrap_or(0))
    }

    /// Exact scores read from the canonical table, row by row.
    struct Canonical<'a> {
        db: &'a Connection,
        ws: String,
        space: String,
        ids: &'a [String],
        /// (revision, chunk) of every row
        keys: &'a [(i64, i64)],
    }

    impl Exact for Canonical<'_> {
        fn score(&mut self, q: &QueryVector, memory: usize, row: usize) -> Option<f64> {
            let mut st = self
                .db
                .prepare_cached(
                    "SELECT vector FROM memory_vectors WHERE workspace_id = ?1 AND memory_id = ?2 \
                     AND revision = ?3 AND space_id = ?4 AND chunk = ?5",
                )
                .unwrap();
            let (revision, chunk) = self.keys[row];
            st.query_row(
                params![self.ws, self.ids[memory], revision, self.space, chunk],
                |r| Ok(q.cosine_blob(r.get_ref(0)?.as_blob()?)),
            )
            .unwrap()
        }
    }

    #[test]
    #[ignore = "builds a vault; needs KAIWEN_Q_DIR, KAIWEN_Q_SIZE, KAIWEN_Q_VECTORS"]
    fn screen_build() {
        let dir = PathBuf::from(env("KAIWEN_Q_DIR"));
        let size: usize = env("KAIWEN_Q_SIZE").parse().unwrap();
        let kind = env("KAIWEN_Q_VECTORS");
        std::fs::create_dir_all(&dir).unwrap();
        let init = init_vault(&dir, &InitOptions::default()).unwrap();
        let (store, svc) = open(&dir);
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "screen").unwrap().id;
        let made = svc
            .create_principal(&owner, "agent", PrincipalKind::Agent, false)
            .unwrap();
        let grant = Grant {
            read: true,
            write: false,
            verify: false,
            admin: false,
        };
        svc.set_grant(&owner, &ws, &made.principal.id, grant)
            .unwrap();
        svc.set_provider(&owner, &ws, "cloud", "external").unwrap();
        svc.set_binding(&owner, &ws, &made.principal.id, "cloud")
            .unwrap();
        let mut shared = std::collections::HashSet::new();
        for i in 0..size {
            // every fifth record is long enough for four chunks, all with different text
            let words = if i % 5 == 0 { 420 } else { 6 };
            let content: String = (0..words).map(|j| format!("w{i}x{j} ")).collect();
            let new = NewMemory {
                title: format!("screen {i}"),
                content,
                ..Default::default()
            };
            let id = svc.create_memory(&owner, &ws, new, None).unwrap().value.id;
            if i % 2 == 0 {
                svc.set_sharing(&owner, &ws, &id, Privacy::Shareable)
                    .unwrap();
                shared.insert(id);
            }
        }
        let pool = Arc::new(Pool::new(&kind));
        let space = Embedder::space(&*pool).id();
        svc.index_create_space(&owner, &ws, Embedder::space(&*pool))
            .unwrap();
        IndexWorker::new(
            store.clone(),
            pool.clone(),
            "screen",
            WorkerConfig::default(),
        )
        .run_until_idle()
        .unwrap();
        svc.index_activate(&owner, &ws, &space).unwrap();

        // export the canonical vectors
        let db =
            Connection::open_with_flags(dir.join("vault.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut st = db
            .prepare(
                "SELECT v.memory_id, v.revision, v.chunk, v.vector, c.commit_seq \
                 FROM memory_vectors v JOIN current_state c ON c.workspace_id = v.workspace_id \
                 AND c.memory_id = v.memory_id AND c.rev = v.revision \
                 WHERE v.workspace_id = ?1 AND v.space_id = ?2 ORDER BY v.memory_id, v.chunk",
            )
            .unwrap();
        let mut rows = st.query(params![ws, space]).unwrap();
        let mut memories: Vec<(String, u64, usize)> = Vec::new();
        let mut keys: Vec<(i64, i64)> = Vec::new();
        let mut vectors: Vec<Vec<f32>> = Vec::new();
        while let Some(r) = rows.next().unwrap() {
            let id: String = r.get(0).unwrap();
            let commit: i64 = r.get(4).unwrap();
            match memories.last_mut() {
                Some(last) if last.0 == id => last.2 += 1,
                _ => memories.push((id, commit as u64, 1)),
            }
            keys.push((r.get(1).unwrap(), r.get(2).unwrap()));
            let blob: Vec<u8> = r.get(3).unwrap();
            vectors.push(
                blob.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect(),
            );
        }
        let mut build = serde_json::Map::new();
        for repr in Repr::ALL {
            let started = Instant::now();
            let mut data = Vec::new();
            for v in &vectors {
                encode(repr, v, &mut data);
            }
            let encode_ms = started.elapsed().as_secs_f64() * 1000.0;
            std::fs::write(dir.join(format!("{}.bin", repr.name())), &data).unwrap();
            build.insert(
                repr.name().into(),
                json!({"bytes": data.len(), "encode_ms": encode_ms}),
            );
        }
        // the product's own dense search for both principals, then this harness's reference
        let agent = svc.authenticate(&made.token).unwrap();
        let options = DenseOptions {
            fallback: DenseFallback::None,
            query_deadline: Duration::from_secs(60),
        };
        let ask = |p: &Principal, i: usize| -> Vec<(String, u64)> {
            svc.search_dense(
                p,
                &ws,
                &format!("q{i}"),
                None,
                Some(K),
                None,
                &*pool,
                options,
            )
            .unwrap()
            .page
            .items
            .iter()
            .map(|h| (h.record.id.clone(), h.score.to_bits()))
            .collect()
        };
        ask(&owner, 0);
        assert!(store.wait_segments_idle(Duration::from_secs(600)));
        ask(&agent, 0);
        assert!(store.wait_eligibility_idle(Duration::from_secs(600)));
        let mut corpus = Corpus::default();
        for (id, commit, chunks) in &memories {
            corpus.push(id.clone(), *commit, *chunks);
        }
        let mapped = map(&dir.join("fp32.bin"));
        let mut exact = Segment {
            data: &mapped,
            dim: DIM,
        };
        let mut expected = serde_json::Map::new();
        let mut product = serde_json::Map::new();
        for (name, p) in [("owner", &owner), ("agent", &agent)] {
            let eligible: Vec<bool> = corpus
                .ids
                .iter()
                .map(|id| name == "owner" || shared.contains(id))
                .collect();
            let mut want = Vec::new();
            let (mut ms, mut eligibility) = (Vec::new(), Vec::new());
            for i in 0..QUERIES {
                let started = Instant::now();
                let got = ask(p, i);
                ms.push(started.elapsed().as_secs_f64() * 1000.0);
                let t = store.last_scan_times().unwrap_or_default();
                eligibility.push((t.eligible_us + t.mask_us) as f64 / 1000.0);
                let q = Query::new(pool.query(i)).unwrap();
                let mine = reference(&corpus, &q, &eligible, K, &mut exact);
                assert_eq!(mine, got, "{name} query {i}: harness reference differs");
                want.push(mine);
            }
            product.insert(
                name.into(),
                json!({"search_ms_p50_p95_p99": percentiles(ms), "eligibility_ms_p50_p95_p99": percentiles(eligibility)}),
            );
            expected.insert(name.into(), json!(want));
        }
        let canonical: i64 = db
            .query_row("SELECT sum(length(vector)) FROM memory_vectors", [], |r| {
                r.get(0)
            })
            .unwrap();
        let info = json!({
            "records": size, "vectors": kind, "rows": vectors.len(),
            "canonical_vector_bytes": canonical,
            "database_bytes": std::fs::metadata(dir.join("vault.db")).unwrap().len(),
            "representations": build,
            "product_dense": product,
            "harness_reference_equals_product_dense": true,
        });
        std::fs::write(dir.join("build.json"), info.to_string()).unwrap();
        std::fs::write(
            dir.join("corpus.json"),
            json!({"ws": ws, "space": space, "token": init.owner_token, "memories": memories,
                   "keys": keys, "shared": shared, "expected": expected,
                   "queries": (0..QUERIES).map(|i| pool.query(i)).collect::<Vec<_>>()})
            .to_string(),
        )
        .unwrap();
        println!("BUILD {info}");
    }

    #[test]
    #[ignore = "needs a vault of screen_build: KAIWEN_Q_DIR, KAIWEN_Q_REPR, KAIWEN_Q_SOURCE"]
    fn screen_measure() {
        let dir = PathBuf::from(env("KAIWEN_Q_DIR"));
        let repr = *Repr::ALL
            .iter()
            .find(|r| r.name() == env("KAIWEN_Q_REPR"))
            .expect("fp32, fp16 or int8");
        let source = env("KAIWEN_Q_SOURCE");
        let v: Value =
            serde_json::from_slice(&std::fs::read(dir.join("corpus.json")).unwrap()).unwrap();
        let text = |k: &str| v[k].as_str().unwrap().to_string();
        let memories: Vec<(String, u64, usize)> =
            serde_json::from_value(v["memories"].clone()).unwrap();
        let keys: Vec<(i64, i64)> = serde_json::from_value(v["keys"].clone()).unwrap();
        let shared: std::collections::HashSet<String> =
            serde_json::from_value(v["shared"].clone()).unwrap();
        let queries: Vec<Vec<f32>> = serde_json::from_value(v["queries"].clone()).unwrap();
        let expected: HashMap<String, Vec<Vec<(String, u64)>>> =
            serde_json::from_value(v["expected"].clone()).unwrap();
        let mut corpus = Corpus::default();
        for (id, commit, chunks) in &memories {
            corpus.push(id.clone(), *commit, *chunks);
        }
        let queries: Vec<Query> = queries
            .into_iter()
            .map(|q| Query::new(q).unwrap())
            .collect();
        let (_svc_store, svc) = open(&dir);
        let owner = svc.authenticate(&text("token")).unwrap();
        let db =
            Connection::open_with_flags(dir.join("vault.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let before = memory().0;
        let data = map(&dir.join(format!("{}.bin", repr.name())));
        let full = (source == "segment").then(|| map(&dir.join("fp32.bin")));
        let mut report = serde_json::Map::new();
        for name in ["owner", "agent"] {
            let eligible: Vec<bool> = corpus
                .ids
                .iter()
                .map(|id| name == "owner" || shared.contains(id))
                .collect();
            let (mut scan, mut select, mut rescore, mut retrieval, mut total) =
                (vec![], vec![], vec![], vec![], vec![]);
            let (mut shortlist, mut rows) = (Vec::new(), Vec::new());
            let (mut agree, mut fallback) = (0usize, 0usize);
            for round in 0..4 {
                for (i, q) in queries.iter().enumerate() {
                    let mut segment;
                    let mut canonical;
                    let exact: &mut dyn Exact = match &full {
                        Some(m) => {
                            segment = Segment { data: m, dim: DIM };
                            &mut segment
                        }
                        None => {
                            canonical = Canonical {
                                db: &db,
                                ws: text("ws"),
                                space: text("space"),
                                ids: &corpus.ids,
                                keys: &keys,
                            };
                            &mut canonical
                        }
                    };
                    let started = Instant::now();
                    db.execute_batch("BEGIN").unwrap();
                    let out = search(repr, &data, &corpus, q, &eligible, K, CAP, exact);
                    db.execute_batch("COMMIT").unwrap();
                    let found = started.elapsed().as_secs_f64() * 1000.0;
                    for (id, _) in &out.top {
                        svc.get_memory(&owner, &text("ws"), id).unwrap();
                    }
                    let all = started.elapsed().as_secs_f64() * 1000.0;
                    if round == 0 {
                        continue; // warm-up
                    }
                    agree += usize::from(out.top == expected[name][i]);
                    fallback += usize::from(out.fallback);
                    scan.push(out.scan_us / 1000.0);
                    select.push(out.select_us / 1000.0);
                    rescore.push(out.rescore_us / 1000.0);
                    retrieval.push(found);
                    total.push(all);
                    shortlist.push(out.shortlist as f64);
                    rows.push(out.rescored_rows as f64);
                }
            }
            let max = shortlist.iter().copied().fold(0.0, f64::max);
            report.insert(
                name.into(),
                json!({
                    "requests": retrieval.len(), "exact_top_k_agreement": agree,
                    "fp32_fallbacks": fallback,
                    "shortlist_memories_p50_p95_p99": percentiles(shortlist), "shortlist_max": max,
                    "rescored_rows_p50_p95_p99": percentiles(rows),
                    "scan_ms": percentiles(scan), "select_ms": percentiles(select),
                    "rescore_ms": percentiles(rescore), "retrieval_ms": percentiles(retrieval),
                    "with_record_loading_ms": percentiles(total),
                }),
            );
        }
        let (retained, peak) = memory();
        report.insert(
            "memory_bytes".into(),
            json!({"before": before, "retained": retained, "peak": peak}),
        );
        // the bound, over every row for every query, outside the measured part
        let full = map(&dir.join("fp32.bin"));
        let mut exact = Segment {
            data: &full,
            dim: DIM,
        };
        let stride = repr.row_bytes(DIM);
        let (mut violations, mut worst) = (0u64, 0f64);
        for q in &queries {
            for row in 0..keys.len() {
                if let (Some((s, eps)), Some(want)) = (
                    approximate(repr, q, &data[row * stride..(row + 1) * stride]),
                    exact.score(&q.exact, 0, row),
                ) {
                    violations += u64::from((s - want).abs() > eps);
                    worst = worst.max((s - want).abs() / eps);
                }
            }
        }
        report.insert(
            "bound".into(),
            json!({"violations": violations, "largest_error_over_bound": worst}),
        );
        println!(
            "MEASURE {}",
            json!({"repr": repr.name(), "source": source, "result": report})
        );
    }
}
