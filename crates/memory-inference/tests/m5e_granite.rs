//! M5-E5 numerical acceptance: our ModernBERT path against `transformers` for
//! `ibm-granite/granite-embedding-97m-multilingual-r2` at revision d0638e6c.
//!
//! Needs `KAIWEN_GRANITE_PACKAGE` (the installed package); without it every test returns
//! immediately, so CI never needs a model. `KAIWEN_GRANITE_STATES` (the hidden states written by
//! `tools/reference/granite_reference.py`) enables the intermediate comparison. SYNTHETIC text.
//!
//! Tolerances, fixed BEFORE the first comparison was run:
//! * token ids: exactly equal;
//! * every final vector: cosine with the reference at least `MIN_COS` (component error reported);
//! * every token vector of every traced hidden state: cosine at least `MIN_COS`;
//! * batched against single inference: cosine at least `MIN_COS` (component error reported);
//! * negative control (GELU instead of SiLU): at least one case below `MIN_COS`;
//! * reload after unload: bit-identical.
#![cfg(feature = "candle")]

use memory_core::index::Embedder;
use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
use memory_inference::engine::{LocalEmbedder, code};
use memory_inference::modernbert::{Config, ModernBert};
use memory_inference::package::load_verified;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const MIN_COS: f64 = 0.9999;

#[derive(Deserialize)]
struct Golden {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    text: String,
    ids: Vec<u32>,
    untruncated_len: usize,
    vector: Vec<f32>,
}

// one model in memory at a time
static SERIAL: Mutex<()> = Mutex::new(());

fn package() -> Option<(MutexGuard<'static, ()>, PathBuf)> {
    let dir = PathBuf::from(std::env::var_os("KAIWEN_GRANITE_PACKAGE")?);
    Some((SERIAL.lock().unwrap_or_else(|p| p.into_inner()), dir))
}

fn golden() -> Golden {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/reports/data/m5e-granite-golden.json");
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
        .unwrap()
}

fn open(dir: &Path) -> LocalEmbedder {
    LocalEmbedder::open(
        dir,
        vec![Box::new(CandleCpuFactory)],
        DevicePolicy::default(),
    )
    .unwrap()
}

fn embed_one(e: &LocalEmbedder, text: &str) -> Vec<f32> {
    e.embed(std::slice::from_ref(&text.to_string()))
        .unwrap()
        .remove(0)
}

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| *x as f64 * *y as f64).sum();
    let na: f64 = a.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    dot / (na * nb)
}

fn max_abs(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

#[test]
fn token_ids_and_final_vectors_match_the_reference() {
    let Some((_g, dir)) = package() else { return };
    let e = open(&dir);
    assert_eq!(e.effective_max_tokens(), Some(512));
    // identity of the evaluated embedding space: a change here would orphan stored vectors
    assert_eq!(e.space().id(), "spc_e359730378c3bcd1e35d98f9b8d49929");
    let (mut worst_cos, mut worst_abs, mut truncated) = (1f64, 0f32, 0);
    let g = golden();
    for c in &g.cases {
        let ids = e
            .token_ids(memory_inference::engine::Purpose::Document, &c.text)
            .unwrap();
        assert_eq!(ids, c.ids, "{}", c.name);
        if c.untruncated_len > 512 {
            truncated += 1;
            assert_eq!(ids.len(), 512, "{}", c.name);
        }
        let v = embed_one(&e, &c.text);
        assert_eq!(v.len(), 384);
        let (cos, d) = (cosine(&v, &c.vector), max_abs(&v, &c.vector));
        println!(
            "{:<18} tokens {:>3} cos {cos:.9} max_abs {d:.2e}",
            c.name,
            ids.len()
        );
        worst_cos = worst_cos.min(cos);
        worst_abs = worst_abs.max(d);
        assert!(cos >= MIN_COS, "{}: cosine {cos}", c.name);
    }
    println!(
        "cases {} worst cos {worst_cos:.9} worst max_abs {worst_abs:.2e}",
        g.cases.len()
    );
    assert!(truncated >= 2, "the golden set must exercise truncation");
}

#[test]
fn padded_batches_equal_single_inference() {
    let Some((_g, dir)) = package() else { return };
    let e = open(&dir);
    let g = golden();
    let texts: Vec<String> = g.cases.iter().map(|c| c.text.clone()).collect();
    let single: Vec<Vec<f32>> = texts.iter().map(|t| embed_one(&e, t)).collect();
    // the engine's own grouping, then the model with every case padded into one batch
    let grouped = e.embed(&texts).unwrap();
    let pkg = load_verified(&dir).unwrap();
    let model = ModernBert::load(Config::parse(&pkg.config).unwrap(), &pkg.weights).unwrap();
    let ids: Vec<Vec<u32>> = g.cases.iter().map(|c| c.ids.clone()).collect();
    let (mut worst_cos, mut worst_abs) = (1f64, 0f32);
    for start in (0..ids.len()).step_by(6) {
        let end = (start + 6).min(ids.len());
        // one long member so that short ones are heavily padded
        let mut batch = ids[start..end].to_vec();
        batch.push(ids.iter().find(|s| s.len() == 512).unwrap().clone());
        for (n, h) in model
            .forward(&batch)
            .unwrap()
            .iter()
            .take(end - start)
            .enumerate()
        {
            let mut v = h[..384].to_vec();
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.iter_mut().for_each(|x| *x /= norm);
            worst_cos = worst_cos.min(cosine(&v, &single[start + n]));
            worst_abs = worst_abs.max(max_abs(&v, &single[start + n]));
        }
    }
    for (a, b) in grouped.iter().zip(&single) {
        worst_cos = worst_cos.min(cosine(a, b));
        worst_abs = worst_abs.max(max_abs(a, b));
    }
    println!("batch against single: worst cos {worst_cos:.9} worst max_abs {worst_abs:.2e}");
    assert!(worst_cos >= MIN_COS);
}

#[test]
fn hidden_states_match_layer_by_layer() {
    let Some((_g, dir)) = package() else { return };
    let Some(states) = std::env::var_os("KAIWEN_GRANITE_STATES") else {
        return;
    };
    let reference = candle_core::safetensors::load(&states, &candle_core::Device::Cpu).unwrap();
    assert!(reference.len() >= 8);
    let pkg = load_verified(&dir).unwrap();
    let model = ModernBert::load(Config::parse(&pkg.config).unwrap(), &pkg.weights).unwrap();
    let g = golden();
    let mut worst = vec![(1f64, 0f32); 14];
    for (name, tensor) in &reference {
        let c = g.cases.iter().find(|c| &c.name == name).unwrap();
        let mine = model.trace(std::slice::from_ref(&c.ids)).unwrap();
        assert_eq!(tensor.dims(), &[14, c.ids.len(), 384], "{name}");
        assert_eq!(mine.len(), 14);
        for (layer, state) in mine.iter().enumerate() {
            let want = tensor
                .get(layer)
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<f32>()
                .unwrap();
            for (a, b) in state[0].chunks(384).zip(want.chunks(384)) {
                worst[layer].0 = worst[layer].0.min(cosine(a, b));
                worst[layer].1 = worst[layer].1.max(max_abs(a, b));
            }
        }
    }
    for (layer, (cos, abs)) in worst.iter().enumerate() {
        println!("state {layer:>2}: worst token cos {cos:.9} worst max_abs {abs:.2e}");
    }
    assert!(worst.iter().all(|(cos, _)| *cos >= MIN_COS));
}

#[test]
fn the_gelu_negative_control_is_detected() {
    let Some((_g, dir)) = package() else { return };
    let pkg = load_verified(&dir).unwrap();
    let mut config = Config::parse(&pkg.config).unwrap();
    config.hidden_activation = "gelu".into();
    let model = ModernBert::load(config, &pkg.weights).unwrap();
    let g = golden();
    let (mut worst, mut best, mut below) = (1f64, -1f64, 0);
    for c in g.cases.iter().filter(|c| c.ids.len() <= 70) {
        let h = model.forward(std::slice::from_ref(&c.ids)).unwrap();
        let cos = cosine(&h[0][..384], &c.vector);
        worst = worst.min(cos);
        best = best.max(cos);
        below += usize::from(cos < MIN_COS);
    }
    println!("GELU control: cosine from {worst:.6} to {best:.6}, {below} cases below {MIN_COS}");
    assert!(
        below > 0,
        "the acceptance check cannot see a wrong activation"
    );
}

#[test]
fn tampering_is_refused_and_a_reload_is_bit_identical() {
    let Some((_g, dir)) = package() else { return };
    let copy = tempfile::TempDir::new().unwrap();
    let pkg = load_verified(&dir).unwrap();
    for f in &pkg.manifest.files {
        let to = copy.path().join(&f.path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(dir.join(&f.path), to).unwrap();
    }
    let manifest = memory_inference::manifest::MANIFEST_FILE;
    std::fs::copy(dir.join(manifest), copy.path().join(manifest)).unwrap();
    drop(pkg);

    let e = open(copy.path());
    let text = "Fatura servisi faturaları PostgreSQL içinde saklıyor.";
    let before = embed_one(&e, text);
    e.unload();
    assert!(!e.is_loaded());
    assert_eq!(embed_one(&e, text), before);

    for name in ["model.safetensors", "tokenizer.json", "config.json"] {
        let p = copy.path().join(name);
        let original = std::fs::read(&p).unwrap();
        let mut bad = original.clone();
        let at = bad.len() / 2;
        bad[at] ^= 1;
        std::fs::write(&p, &bad).unwrap();
        e.unload();
        let err = e.embed(&[text.to_string()]).unwrap_err();
        assert_eq!(err.code, code::INTEGRITY, "{name}");
        assert!(
            LocalEmbedder::open(
                copy.path(),
                vec![Box::new(CandleCpuFactory)],
                DevicePolicy::default()
            )
            .is_err(),
            "{name}"
        );
        std::fs::write(&p, &original).unwrap();
    }
    assert_eq!(embed_one(&e, text), before);
}
