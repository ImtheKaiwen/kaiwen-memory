//! M5-C real-model validation: the Rust pipeline against the upstream reference implementation
//! for `intfloat/multilingual-e5-small` (revision 614241f622f53c4eeff9890bdc4f31cfecc418b3).
//!
//! The test needs the installed package: set `KAIWEN_E5_PACKAGE` to its directory (made with
//! `kaiwen_model pack` and `install`). Without it every test returns immediately, so ordinary
//! CI never needs a model. All text is SYNTHETIC. The golden file comes from
//! `tools/reference/e5_reference.py` (development only).
//!
//! Numerical tolerances, fixed BEFORE the first comparison was run (see the M5-C report):
//! * token ids: exactly equal;
//! * every component of a unit vector: absolute difference at most `MAX_ABS`;
//! * cosine between the Rust and the reference vector: at least `MIN_COS`;
//! * cosine similarity of every pair of cases: differs by at most `PAIR_TOL`;
//! * batched against single inference inside this crate: at most `BATCH_TOL` per component;
//! * reload after unload: bit-identical.
#![cfg(feature = "candle")]

use memory_core::index::{Embedder, IndexStore, IndexWorker, WorkerConfig};
use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
use memory_inference::engine::{LocalEmbedder, Purpose, code};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const MAX_ABS: f32 = 1e-4;
const MIN_COS: f64 = 1.0 - 1e-5;
const PAIR_TOL: f64 = 1e-4;
const BATCH_TOL: f32 = 5e-5;

#[derive(Deserialize)]
struct Golden {
    cases: Vec<Case>,
}

#[derive(Deserialize, Clone)]
struct Case {
    name: String,
    purpose: String,
    text: String,
    ids: Vec<u32>,
    untruncated_len: usize,
    vector: Vec<f32>,
}

fn package_dir() -> Option<PathBuf> {
    std::env::var_os("KAIWEN_E5_PACKAGE").map(PathBuf::from)
}

fn golden() -> Golden {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/reports/data/m5c-e5-small-golden.json");
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
        .unwrap()
}

fn open_at(dir: &std::path::Path) -> LocalEmbedder {
    LocalEmbedder::open(
        dir,
        vec![Box::new(CandleCpuFactory)],
        DevicePolicy::default(),
    )
    .unwrap()
}

// One model for all tests (a load costs seconds and about a gigabyte), and tests run one at a
// time so that peak memory stays bounded.
static MODEL: OnceLock<LocalEmbedder> = OnceLock::new();
static SERIAL: Mutex<()> = Mutex::new(());

fn model() -> Option<(MutexGuard<'static, ()>, &'static LocalEmbedder)> {
    let dir = package_dir()?;
    let guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    Some((guard, MODEL.get_or_init(|| open_at(&dir))))
}

fn purpose(c: &Case) -> Purpose {
    if c.purpose == "query" {
        Purpose::Query
    } else {
        Purpose::Document
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| *x as f64 * *y as f64).sum();
    let na: f64 = a.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    dot / (na * nb)
}

fn max_abs(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn token_ids_equal_the_reference_for_turkish_english_unicode_and_the_limit() {
    let Some((_g, e)) = model() else { return };
    let g = golden();
    assert_eq!(e.effective_max_tokens(), Some(512));
    assert_eq!(
        Embedder::space(e).id(),
        "spc_9a6298da5a0f2ce4c515253e7d267a2a"
    );
    let mut truncated = 0;
    for c in &g.cases {
        let ids = e.token_ids(purpose(c), &c.text).unwrap();
        assert_eq!(ids, c.ids, "{} ({})", c.name, c.purpose);
        assert!(ids.len() <= 512);
        if c.untruncated_len > 512 {
            truncated += 1;
            assert_eq!(ids.len(), 512, "{}", c.name);
        }
    }
    assert!(truncated >= 4, "the golden set must exercise truncation");
}

#[test]
fn vectors_match_the_reference_within_the_stated_tolerances() {
    let Some((_g, e)) = model() else { return };
    let g = golden();
    let (mut worst_abs, mut worst_cos) = (0f32, 1f64);
    let mut mine = Vec::new();
    for c in &g.cases {
        let v = e
            .embed_with(purpose(c), std::slice::from_ref(&c.text))
            .unwrap()
            .remove(0);
        assert_eq!(v.len(), 384);
        let (d, cos) = (max_abs(&v, &c.vector), cosine(&v, &c.vector));
        worst_abs = worst_abs.max(d);
        worst_cos = worst_cos.min(cos);
        assert!(d <= MAX_ABS, "{} ({}): max abs {d}", c.name, c.purpose);
        assert!(cos >= MIN_COS, "{} ({}): cosine {cos}", c.name, c.purpose);
        mine.push(v);
    }
    // similarity structure: every pair of cases
    let mut worst_pair = 0f64;
    for i in 0..g.cases.len() {
        for j in (i + 1)..g.cases.len() {
            let r = cosine(&g.cases[i].vector, &g.cases[j].vector);
            let m = cosine(&mine[i], &mine[j]);
            worst_pair = worst_pair.max((r - m).abs());
            assert!((r - m).abs() <= PAIR_TOL, "pair {i},{j}: {r} vs {m}");
        }
    }
    eprintln!(
        "OBSERVED worst_abs={worst_abs:e} worst_cosine={worst_cos:.9} worst_pair={worst_pair:e}"
    );
}

#[test]
fn the_question_finds_its_answer_like_the_reference() {
    let Some((_g, e)) = model() else { return };
    let g = golden();
    let by = |n: &str, p: &str| {
        g.cases
            .iter()
            .find(|c| c.name == n && c.purpose == p)
            .unwrap()
            .clone()
    };
    for (q, facts) in [
        ("en-question", ["en-fact", "tr-fact", "numbers"]),
        ("tr-question", ["tr-fact", "en-fact", "numbers"]),
    ] {
        let qv = e.embed_query(&by(q, "query").text).unwrap();
        let mine: Vec<f64> = facts
            .iter()
            .map(|f| cosine(&qv, &e.embed(&[by(f, "document").text]).unwrap()[0]))
            .collect();
        let reference: Vec<f64> = facts
            .iter()
            .map(|f| cosine(&by(q, "query").vector, &by(f, "document").vector))
            .collect();
        let order = |v: &[f64]| {
            let mut i: Vec<usize> = (0..v.len()).collect();
            i.sort_by(|a, b| v[*b].partial_cmp(&v[*a]).unwrap());
            i
        };
        assert_eq!(
            order(&mine),
            order(&reference),
            "{q}: {mine:?} vs {reference:?}"
        );
        assert!(
            mine[0] > mine[2],
            "{q}: the relevant fact must beat the unrelated one"
        );
    }
}

#[test]
fn batched_inference_equals_single_inference() {
    let Some((_g, e)) = model() else { return };
    let g = golden();
    let docs: Vec<&Case> = g.cases.iter().filter(|c| c.purpose == "document").collect();
    let texts: Vec<String> = docs.iter().map(|c| c.text.clone()).collect();
    // 17 texts: more than one micro batch, mixed lengths, padding in every group
    let batched = e.embed(&texts).unwrap();
    assert_eq!(batched.len(), texts.len());
    let mut worst = 0f32;
    for (c, b) in docs.iter().zip(&batched) {
        let single = e.embed(std::slice::from_ref(&c.text)).unwrap().remove(0);
        worst = worst.max(max_abs(&single, b));
        assert!(max_abs(&single, b) <= BATCH_TOL, "{}", c.name);
    }
    eprintln!("OBSERVED batch_vs_single={worst:e}");
}

#[test]
fn reload_is_bit_identical_and_queries_differ_from_documents() {
    let Some((_g, e)) = model() else { return };
    let before = e
        .embed(&["Kedi paspasın üzerinde oturuyordu.".to_string()])
        .unwrap();
    let q = e.embed_query("Kedi paspasın üzerinde oturuyordu.").unwrap();
    e.unload();
    assert!(!e.is_loaded());
    let after = e
        .embed(&["Kedi paspasın üzerinde oturuyordu.".to_string()])
        .unwrap();
    assert_eq!(before, after, "bit-identical after unload and reload");
    assert_eq!(
        q,
        e.embed_query("Kedi paspasın üzerinde oturuyordu.").unwrap()
    );
    assert_ne!(before[0], q, "query and document purposes differ");
    let c = cosine(&before[0], &q);
    assert!(
        c < 1.0 - 1e-6 && c > 0.8,
        "same text, the two prefixes: cosine {c}"
    );
    // both templates are part of the one space
    let t = &e.space().prompt_template;
    assert!(
        t.contains("passage: {text}") && t.contains("query: {text}"),
        "{t}"
    );
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

#[test]
fn a_tampered_real_package_is_rejected_at_open_and_at_reload() {
    let Some((_g, _e)) = model() else { return };
    let src = package_dir().unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let copy = tmp.path().join("pkg");
    copy_dir(&src, &copy);

    let flip = |name: &str, at: usize| {
        let p = copy.join(name);
        let mut b = std::fs::read(&p).unwrap();
        b[at] ^= 1;
        std::fs::write(p, b).unwrap();
    };
    // the untouched copy opens and agrees with the shared model
    let e = open_at(&copy);
    let doc = vec!["The cat sat on the mat.".to_string()];
    assert_eq!(e.embed(&doc).unwrap(), _e.embed(&doc).unwrap());

    // a flipped weight byte (inside the tensor data) and a flipped tokenizer byte
    e.unload();
    flip("tokenizer.json", 1000);
    assert_eq!(e.embed(&doc).unwrap_err().code, code::INTEGRITY);
    flip("tokenizer.json", 1000); // restore
    assert!(e.embed(&doc).is_ok());
    e.unload();
    flip("model.safetensors", 400_000_000);
    assert_eq!(e.embed(&doc).unwrap_err().code, code::INTEGRITY);
    assert!(
        LocalEmbedder::open(
            &copy,
            vec![Box::new(CandleCpuFactory)],
            DevicePolicy::default()
        )
        .is_err()
    );
}

// ---------------------------------------------------------------- index worker, real model

use memory_core::event::Privacy;
use memory_core::search::{Eligibility, ProjectScope};
use memory_core::{Limits, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};

#[test]
fn the_index_worker_stores_real_vectors_and_search_finds_the_answer() {
    let Some((_g, e)) = model() else { return };
    let cfg = VaultConfig::default();
    let dir = tempfile::TempDir::new().unwrap();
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
    let records = [
        (
            "billing-db",
            "Fatura servisi faturaları PostgreSQL içinde saklıyor.",
        ),
        ("cat", "The cat sat on the mat and slept all afternoon."),
        (
            "meeting",
            "Toplantı salı günü saat 14:30'da Ankara ofisinde yapılacak.",
        ),
        (
            "deploy",
            "Production deployments run from the main branch every Thursday.",
        ),
        ("kedi", "Kedi paspasın üzerinde oturuyordu."),
        ("tax", "KDV oranı yüzde yirmi olarak uygulanır."),
    ];
    for (title, content) in records {
        let id = svc
            .create_memory(
                &owner,
                &ws,
                NewMemory {
                    title: title.into(),
                    content: content.into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id;
        svc.set_sharing(&owner, &ws, &id, Privacy::Shareable)
            .unwrap();
    }
    // a model that is fine: use the shared one through a second handle on the same package
    let space = e.space().clone();
    svc.index_create_space(&owner, &ws, &space).unwrap();
    struct Shared(&'static LocalEmbedder);
    impl Embedder for Shared {
        fn space(&self) -> &memory_core::index::SpaceSpec {
            self.0.space()
        }
        fn embed(&self, t: &[String]) -> Result<Vec<Vec<f32>>, memory_core::index::EmbedError> {
            self.0.embed(t)
        }
    }
    let worker = IndexWorker::new(
        store.clone(),
        Arc::new(Shared(e)),
        "real",
        WorkerConfig::default(),
    );
    let p = worker.run_until_idle().unwrap();
    assert_eq!((p.stored, p.failed), (records.len(), 0), "{p:?}");
    svc.index_activate(&owner, &ws, &space.id()).unwrap();

    let all = Eligibility {
        project: ProjectScope::All,
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    };
    let got = store.eligible_vectors(&ws, None, &all).unwrap();
    assert!(got.complete);
    assert_eq!(got.vectors.len(), records.len());
    assert!(got.vectors.iter().all(|v| v.vector.len() == 384));

    // search with the query purpose: the billing question finds the billing record
    let q = e
        .embed_query("Fatura servisi hangi veritabanını kullanıyor?")
        .unwrap();
    let mut scored: Vec<(f64, String)> = got
        .vectors
        .iter()
        .map(|v| (cosine(&q, &v.vector), v.memory_id.clone()))
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let top = svc.get_memory(&owner, &ws, &scored[0].1).unwrap();
    assert_eq!(top.body.title, "billing-db", "scores: {scored:?}");
}
