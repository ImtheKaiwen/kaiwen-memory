//! M5-E5: the ModernBERT backend on a tiny SYNTHETIC checkpoint (no model needed). It proves
//! strict loading, refusal of unsupported configurations and special-token handling, not
//! numerical correctness against the reference (that is `m5e_granite.rs`).
#![cfg(feature = "candle")]

mod common;

use candle_core::{DType, Device, Tensor};
use common::*;
use memory_core::index::Embedder;
use memory_inference::InferenceError;
use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
use memory_inference::engine::LocalEmbedder;
use memory_inference::modernbert::{Config, MAX_INPUT_TOKENS, ModernBert};
use memory_inference::tokenizer::Tokenizer;
use serde_json::{Value, json};
use std::collections::HashMap;
use tempfile::TempDir;

const H: usize = 8;
const I: usize = 12;
const VOCAB_SIZE: usize = 16;

/// Matches the synthetic vocabulary of `common`: `[PAD]` 0, `[CLS]` 2, `[SEP]` 3.
fn config() -> Value {
    json!({
        "model_type": "modernbert", "vocab_size": VOCAB_SIZE, "hidden_size": H,
        "num_hidden_layers": 3, "num_attention_heads": 2, "intermediate_size": I,
        "max_position_embeddings": 64, "layer_norm_eps": 1e-5, "hidden_activation": "silu",
        "attention_bias": false, "mlp_bias": false, "norm_bias": false,
        "global_attn_every_n_layers": 3, "global_rope_theta": 10000.0,
        "local_attention": 4, "local_rope_theta": 10000.0,
        "pad_token_id": 0, "cls_token_id": 2, "sep_token_id": 3
    })
}

fn tensors(dtype: DType) -> HashMap<String, Tensor> {
    let mut seed = 7u64;
    let mut t = |shape: &[usize]| {
        let n: usize = shape.iter().product();
        let v: Vec<f32> = (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                (seed >> 33) as f32 / (1u64 << 31) as f32 - 0.5
            })
            .collect();
        Tensor::from_vec(v, shape.to_vec(), &Device::Cpu)
            .unwrap()
            .to_dtype(dtype)
            .unwrap()
    };
    let mut m = HashMap::new();
    m.insert(
        "embeddings.tok_embeddings.weight".into(),
        t(&[VOCAB_SIZE, H]),
    );
    m.insert("embeddings.norm.weight".into(), t(&[H]));
    m.insert("final_norm.weight".into(), t(&[H]));
    for n in 0..3 {
        let p = format!("layers.{n}");
        if n > 0 {
            m.insert(format!("{p}.attn_norm.weight"), t(&[H]));
        }
        m.insert(format!("{p}.attn.Wqkv.weight"), t(&[3 * H, H]));
        m.insert(format!("{p}.attn.Wo.weight"), t(&[H, H]));
        m.insert(format!("{p}.mlp_norm.weight"), t(&[H]));
        m.insert(format!("{p}.mlp.Wi.weight"), t(&[2 * I, H]));
        m.insert(format!("{p}.mlp.Wo.weight"), t(&[H, I]));
    }
    m
}

fn bytes(m: &HashMap<String, Tensor>) -> Vec<u8> {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("w.safetensors");
    candle_core::safetensors::save(m, &p).unwrap();
    std::fs::read(p).unwrap()
}

fn parse(v: &Value) -> Result<Config, InferenceError> {
    Config::parse(v.to_string().as_bytes())
}

fn load(m: &HashMap<String, Tensor>) -> Result<ModernBert, InferenceError> {
    ModernBert::load(parse(&config()).unwrap(), &bytes(m))
}

fn why<T>(r: Result<T, InferenceError>) -> String {
    r.err().expect("must be refused").to_string()
}

#[test]
fn bf16_weights_load_and_compute_and_padding_does_not_change_results() {
    let m = load(&tensors(DType::BF16)).unwrap();
    let short = vec![2u32, 4, 3];
    let long: Vec<u32> = vec![2, 4, 5, 6, 7, 8, 9, 4, 5, 6, 7, 3];
    let alone = m.forward(std::slice::from_ref(&short)).unwrap();
    let batched = m.forward(&[short, long]).unwrap();
    assert_eq!(alone[0].len(), 3 * H);
    for (a, b) in alone[0].iter().zip(&batched[0]) {
        assert!((a - b).abs() < 1e-5, "{a} {b}");
    }
    assert!(batched.iter().flatten().all(|x| x.is_finite()));
}

#[test]
fn the_activation_comes_from_the_configuration() {
    let w = bytes(&tensors(DType::F32));
    let run = |activation: &str| {
        let mut c = config();
        c["hidden_activation"] = json!(activation);
        let m = ModernBert::load(parse(&c).unwrap(), &w).unwrap();
        m.forward(&[vec![2, 4, 5, 3]]).unwrap()
    };
    assert_ne!(run("silu"), run("gelu"));
    let mut c = config();
    c["hidden_activation"] = json!("relu");
    assert!(why(parse(&c)).contains("activation"));
}

#[test]
fn missing_extra_misshapen_and_mistyped_tensors_are_errors() {
    let base = tensors(DType::F32);
    for name in [
        "layers.1.attn_norm.weight",
        "layers.2.mlp.Wo.weight",
        "final_norm.weight",
    ] {
        let mut m = base.clone();
        m.remove(name);
        assert!(why(load(&m)).contains(name), "{name}");
    }
    // layer 0 has no attention norm; one in the file means a different architecture
    let mut m = base.clone();
    m.insert(
        "layers.0.attn_norm.weight".into(),
        base["final_norm.weight"].clone(),
    );
    assert!(why(load(&m)).contains("unexpected tensors"));
    let mut m = base.clone();
    m.insert(
        "final_norm.weight".into(),
        Tensor::zeros(H + 1, DType::F32, &Device::Cpu).unwrap(),
    );
    assert!(why(load(&m)).contains("shape"));
    let mut m = base.clone();
    m.insert(
        "final_norm.weight".into(),
        Tensor::zeros(H, DType::U32, &Device::Cpu).unwrap(),
    );
    assert!(why(load(&m)).contains("type"));
}

#[test]
fn unsupported_or_incomplete_configurations_are_refused() {
    let changes: [(&str, Value); 9] = [
        ("model_type", json!("bert")),
        ("mlp_bias", json!(true)),
        ("attention_bias", json!(true)),
        ("num_attention_heads", json!(3)),
        ("global_attn_every_n_layers", json!(0)),
        ("local_attention", json!(5)),
        ("pad_token_id", json!(VOCAB_SIZE)),
        ("layer_types", json!(["full_attention"])),
        ("rope_parameters", json!({})),
    ];
    for (key, value) in changes {
        let mut c = config();
        c[key] = value;
        assert!(parse(&c).is_err(), "{key}");
    }
    for key in [
        "pad_token_id",
        "hidden_activation",
        "local_rope_theta",
        "cls_token_id",
    ] {
        let mut c = config();
        c.as_object_mut().unwrap().remove(key);
        assert!(parse(&c).is_err(), "missing {key}");
    }
}

#[test]
fn bad_inputs_are_errors() {
    let m = load(&tensors(DType::F32)).unwrap();
    assert!(m.forward(&[]).is_err());
    assert!(m.forward(&[vec![]]).is_err());
    assert!(m.forward(&[vec![VOCAB_SIZE as u32]]).is_err());
    assert!(m.forward(&[vec![2; 65]]).is_err());
}

/// The checkpoint may advertise far more positions than the runtime supports.
fn long_context() -> Value {
    let mut c = config();
    c["max_position_embeddings"] = json!(32_768);
    c
}

#[test]
fn inputs_above_the_runtime_limit_are_refused_in_forward_and_trace() {
    assert_eq!(MAX_INPUT_TOKENS, 512);
    let w = bytes(&tensors(DType::F32));
    let m = ModernBert::load(parse(&long_context()).unwrap(), &w).unwrap();
    assert_eq!(m.config().max_position_embeddings, 32_768);
    assert_eq!(m.max_input_tokens(), 512);
    assert!(m.forward(&[vec![2; 512]]).is_ok());
    // one long member refuses the whole batch; a huge input is refused without allocating
    for ids in [
        vec![vec![2; 513]],
        vec![vec![2, 3], vec![2; 513]],
        vec![vec![2; 32_768]],
    ] {
        assert!(why(m.forward(&ids)).contains("runtime supports"));
        assert!(why(m.trace(&ids)).contains("runtime supports"));
    }
    // a checkpoint with fewer positions keeps its own smaller limit
    let small = ModernBert::load(parse(&config()).unwrap(), &w).unwrap();
    assert_eq!(small.max_input_tokens(), 64);
}

#[test]
fn a_manifest_above_the_runtime_limit_is_refused() {
    assert!(open_with(long_context(), 512).1.is_ok());
    for max_tokens in [513, 32_768] {
        let r = open_with(long_context(), max_tokens).1;
        assert!(why(r).contains("runtime supports"), "{max_tokens}");
    }
}

fn open(config: Value) -> (TempDir, Result<LocalEmbedder, InferenceError>) {
    open_with(config, 32)
}

fn open_with(config: Value, max_tokens: u32) -> (TempDir, Result<LocalEmbedder, InferenceError>) {
    let d = TempDir::new().unwrap();
    write_package(
        d.path(),
        &Spec {
            kind: "candle-modernbert",
            dimension: H as u32,
            hidden: H,
            pooling: "cls",
            max_tokens,
            weights: bytes(&tensors(DType::BF16)),
            config: Some(config.to_string()),
            ..Spec::default()
        },
    );
    let e = LocalEmbedder::open(
        d.path(),
        vec![Box::new(CandleCpuFactory)],
        DevicePolicy::default(),
    );
    (d, e)
}

#[test]
fn a_modernbert_package_embeds_and_its_special_tokens_are_checked() {
    let (_d, e) = open(config());
    let e = e.unwrap();
    let v = e
        .embed(&["the cat sat".to_string(), "dog".to_string()])
        .unwrap();
    assert_eq!(v.len(), 2);
    for x in &v {
        let n: f32 = x.iter().map(|a| a * a).sum();
        assert!((n - 1.0).abs() < 1e-5);
    }
    for (key, wrong) in [("cls_token_id", 4), ("sep_token_id", 4)] {
        let mut c = config();
        c[key] = json!(wrong);
        assert!(why(open(c).1).contains("opening and closing"), "{key}");
    }
}

const NO_PAD: &str = r#"{"version":"1.0","truncation":null,"padding":null,"added_tokens":[],
"normalizer":null,"pre_tokenizer":{"type":"Whitespace"},"post_processor":null,"decoder":null,
"model":{"type":"WordLevel","vocab":{"[UNK]":0,"cat":1},"unk_token":"[UNK]"}}"#;

#[test]
fn a_padding_id_is_never_guessed() {
    let t = Tokenizer::load("tokenizer.json", NO_PAD.as_bytes()).unwrap();
    assert_eq!(t.pad_id(), None);
    let d = TempDir::new().unwrap();
    write_package(
        d.path(),
        &Spec {
            vocab: NO_PAD.to_string(),
            tokenizer_name: "tokenizer.json",
            ..Spec::default()
        },
    );
    let r = LocalEmbedder::open(
        d.path(),
        vec![Box::new(memory_inference::backend::ReferenceFactory)],
        DevicePolicy::default(),
    );
    assert!(why(r).contains("padding"));
}
