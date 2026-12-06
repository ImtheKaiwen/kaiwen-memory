//! M5-C: the Candle CPU backend on a tiny SYNTHETIC BERT (8 hidden units, random fixed weights,
//! generated here). It proves the loading, masking and pooling path, not model quality.
#![cfg(feature = "candle")]

mod common;

use candle_core::{Device, Tensor};
use common::*;
use memory_core::index::Embedder;
use memory_inference::InferenceError;
use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
use memory_inference::engine::LocalEmbedder;
use std::collections::HashMap;
use tempfile::TempDir;

const HIDDEN: usize = 8;
const VOCAB_SIZE: usize = 16;

fn rng(seed: &mut u64) -> f32 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*seed >> 33) as f32 / (1u64 << 31) as f32) - 0.5
}

fn t(shape: &[usize], seed: &mut u64, scale: f32) -> Tensor {
    let n: usize = shape.iter().product();
    let v: Vec<f32> = (0..n).map(|_| rng(seed) * scale).collect();
    Tensor::from_vec(v, shape.to_vec(), &Device::Cpu).unwrap()
}

fn ones(n: usize) -> Tensor {
    Tensor::ones(n, candle_core::DType::F32, &Device::Cpu).unwrap()
}

fn zeros(n: usize) -> Tensor {
    Tensor::zeros(n, candle_core::DType::F32, &Device::Cpu).unwrap()
}

/// safetensors bytes of a one-layer BERT with deterministic weights.
fn tiny_bert(prefix: &str) -> Vec<u8> {
    let mut s = 42u64;
    let inter = 16;
    let mut m: HashMap<String, Tensor> = HashMap::new();
    let mut put = |name: &str, x: Tensor| {
        m.insert(format!("{prefix}{name}"), x);
    };
    put(
        "embeddings.word_embeddings.weight",
        t(&[VOCAB_SIZE, HIDDEN], &mut s, 1.0),
    );
    put(
        "embeddings.position_embeddings.weight",
        t(&[32, HIDDEN], &mut s, 0.5),
    );
    put(
        "embeddings.token_type_embeddings.weight",
        t(&[2, HIDDEN], &mut s, 0.5),
    );
    put("embeddings.LayerNorm.weight", ones(HIDDEN));
    put("embeddings.LayerNorm.bias", zeros(HIDDEN));
    for part in ["query", "key", "value"] {
        put(
            &format!("encoder.layer.0.attention.self.{part}.weight"),
            t(&[HIDDEN, HIDDEN], &mut s, 0.6),
        );
        put(
            &format!("encoder.layer.0.attention.self.{part}.bias"),
            t(&[HIDDEN], &mut s, 0.1),
        );
    }
    put(
        "encoder.layer.0.attention.output.dense.weight",
        t(&[HIDDEN, HIDDEN], &mut s, 0.6),
    );
    put(
        "encoder.layer.0.attention.output.dense.bias",
        t(&[HIDDEN], &mut s, 0.1),
    );
    put(
        "encoder.layer.0.attention.output.LayerNorm.weight",
        ones(HIDDEN),
    );
    put(
        "encoder.layer.0.attention.output.LayerNorm.bias",
        zeros(HIDDEN),
    );
    put(
        "encoder.layer.0.intermediate.dense.weight",
        t(&[inter, HIDDEN], &mut s, 0.6),
    );
    put(
        "encoder.layer.0.intermediate.dense.bias",
        t(&[inter], &mut s, 0.1),
    );
    put(
        "encoder.layer.0.output.dense.weight",
        t(&[HIDDEN, inter], &mut s, 0.6),
    );
    put(
        "encoder.layer.0.output.dense.bias",
        t(&[HIDDEN], &mut s, 0.1),
    );
    put("encoder.layer.0.output.LayerNorm.weight", ones(HIDDEN));
    put("encoder.layer.0.output.LayerNorm.bias", zeros(HIDDEN));
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("w.safetensors");
    candle_core::safetensors::save(&m, &path).unwrap();
    std::fs::read(path).unwrap()
}

const CONFIG: &str = r#"{"vocab_size":16,"hidden_size":8,"num_hidden_layers":1,"num_attention_heads":2,"intermediate_size":16,"hidden_act":"gelu","hidden_dropout_prob":0.0,"max_position_embeddings":32,"type_vocab_size":2,"initializer_range":0.02,"layer_norm_eps":1e-12,"pad_token_id":0,"position_embedding_type":"absolute","use_cache":true,"classifier_dropout":null,"model_type":"bert"}"#;

fn spec(weights: Vec<u8>) -> Spec {
    Spec {
        kind: "candle-bert",
        dimension: HIDDEN as u32,
        hidden: HIDDEN,
        max_tokens: 32,
        weights,
        config: Some(CONFIG.to_string()),
        ..Spec::default()
    }
}

fn open(spec: &Spec) -> (TempDir, Result<LocalEmbedder, InferenceError>) {
    let d = TempDir::new().unwrap();
    write_package(d.path(), spec);
    let e = LocalEmbedder::open(
        d.path(),
        vec![Box::new(CandleCpuFactory)],
        DevicePolicy::default(),
    );
    (d, e)
}

fn texts(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

#[test]
fn a_synthetic_bert_loads_and_embeds_deterministic_unit_vectors() {
    let (_d, e) = open(&spec(tiny_bert("")));
    let e = e.unwrap();
    let a = e
        .embed(&texts(&["the cat sat on the mat", "the dog"]))
        .unwrap();
    let b = e
        .embed(&texts(&["the cat sat on the mat", "the dog"]))
        .unwrap();
    assert_eq!(a, b, "same input, same vectors");
    assert_eq!(a[0].len(), HIDDEN);
    for v in &a {
        assert!((norm(v) - 1.0).abs() < 1e-4, "{}", norm(v));
        assert!(v.iter().all(|x| x.is_finite()));
    }
    assert_ne!(a[0], a[1]);
}

#[test]
fn padding_does_not_change_a_vector() {
    let (_d, e) = open(&spec(tiny_bert("")));
    let e = e.unwrap();
    let alone = e.embed(&texts(&["the dog"])).unwrap();
    // batched with a much longer text, "the dog" is padded; the attention mask must hide it
    let batched = e
        .embed(&texts(&[
            "the dog",
            "the cat sat on the mat the cat sat on the mat",
        ]))
        .unwrap();
    for (x, y) in alone[0].iter().zip(&batched[0]) {
        assert!((x - y).abs() < 1e-4, "{x} vs {y}");
    }
}

#[test]
fn checkpoints_with_a_bert_prefix_load_too() {
    let (_d, e) = open(&spec(tiny_bert("bert.")));
    assert!(e.unwrap().embed(&texts(&["the cat"])).is_ok());
}

#[test]
fn the_cpu_device_is_reported_and_unload_releases_the_model() {
    let (_d, e) = open(&spec(tiny_bert("")));
    let e = e.unwrap();
    assert_eq!(e.device(), Some(memory_inference::backend::DeviceKind::Cpu));
    let before = e.embed(&texts(&["the cat"])).unwrap();
    e.unload();
    assert!(!e.is_loaded());
    assert_eq!(e.embed(&texts(&["the cat"])).unwrap(), before);
}

#[test]
fn a_malformed_or_inconsistent_model_is_an_error_not_a_panic() {
    // right digest, wrong content: pinned bytes that are not safetensors
    let (_d, e) = open(&spec(b"not a safetensors file at all".to_vec()));
    let msg = e.err().expect("garbage weights are refused").to_string();
    assert!(msg.contains("weights"), "{msg}");

    // a valid file that lacks tensors
    let mut s = 1u64;
    let mut m = HashMap::new();
    m.insert(
        "embeddings.word_embeddings.weight".to_string(),
        t(&[VOCAB_SIZE, HIDDEN], &mut s, 1.0),
    );
    let dir = TempDir::new().unwrap();
    candle_core::safetensors::save(&m, dir.path().join("w")).unwrap();
    let (_d2, e) = open(&spec(std::fs::read(dir.path().join("w")).unwrap()));
    let msg = e.err().expect("missing tensors are refused").to_string();
    assert!(msg.contains("model"), "{msg}");

    // a config that is not JSON
    let (_d3, e) = open(&Spec {
        config: Some("{".into()),
        ..spec(tiny_bert(""))
    });
    let msg = e.err().expect("a broken config is refused").to_string();
    assert!(msg.contains("config.json"), "{msg}");

    // manifest dimension that the model does not produce
    let (_d4, e) = open(&Spec {
        dimension: 16,
        ..spec(tiny_bert(""))
    });
    assert!(
        matches!(e, Err(InferenceError::Manifest(_))),
        "{:?}",
        e.err()
    );

    // the reference backend's package kind is not run by Candle
    let (_d5, e) = open(&Spec {
        kind: "reference-hash",
        ..spec(tiny_bert(""))
    });
    assert!(e.is_err());
}

/// A Hugging Face `tokenizer.json` with the same WordPiece vocabulary as `common::VOCAB`.
fn tokenizer_json() -> String {
    let vocab: Vec<String> = VOCAB
        .lines()
        .enumerate()
        .map(|(i, t)| format!("{}:{i}", serde_json::to_string(t).unwrap()))
        .collect();
    let single = r#"[{"SpecialToken":{"id":"[CLS]","type_id":0}},{"Sequence":{"id":"A","type_id":0}},{"SpecialToken":{"id":"[SEP]","type_id":0}}]"#;
    let pair = r#"[{"SpecialToken":{"id":"[CLS]","type_id":0}},{"Sequence":{"id":"A","type_id":0}},{"SpecialToken":{"id":"[SEP]","type_id":0}},{"Sequence":{"id":"B","type_id":1}},{"SpecialToken":{"id":"[SEP]","type_id":1}}]"#;
    let special = r#"{"[CLS]":{"id":"[CLS]","ids":[2],"tokens":["[CLS]"]},"[SEP]":{"id":"[SEP]","ids":[3],"tokens":["[SEP]"]}}"#;
    let template = r#"{"version":"1.0","truncation":null,"padding":null,"added_tokens":[],
"normalizer":{"type":"BertNormalizer","clean_text":true,"handle_chinese_chars":true,"strip_accents":null,"lowercase":true},
"pre_tokenizer":{"type":"BertPreTokenizer"},
"post_processor":{"type":"TemplateProcessing","single":SINGLE,"pair":PAIR,"special_tokens":SPECIAL},
"decoder":null,
"model":{"type":"WordPiece","unk_token":"[UNK]","continuing_subword_prefix":"HASHES","max_input_chars_per_word":100,"vocab":{VOCABULARY}}}"#;
    template
        .replace("SINGLE", single)
        .replace("PAIR", pair)
        .replace("SPECIAL", special)
        .replace("HASHES", "##")
        .replace("VOCABULARY", &vocab.join(","))
}

#[test]
fn a_tokenizer_json_gives_the_same_vectors_as_the_built_in_wordpiece() {
    let weights = tiny_bert("");
    let (_d1, builtin) = open(&spec(weights.clone()));
    let (_d2, json) = open(&Spec {
        tokenizer_name: "tokenizer.json",
        vocab: tokenizer_json(),
        ..spec(weights)
    });
    let (builtin, json) = (builtin.unwrap(), json.unwrap());
    // the space identities differ (the pinned tokenizer file differs), the vectors must not
    assert_ne!(builtin.space().id(), json.space().id());
    let inputs = texts(&["The cats, runing.", "the dog sat", "zzz unknown", "猫", ""]);
    let a = builtin.embed(&inputs).unwrap();
    let b = json.embed(&inputs).unwrap();
    for (x, y) in a.iter().zip(&b) {
        for (p, q) in x.iter().zip(y) {
            assert!((p - q).abs() < 1e-5, "{p} vs {q}");
        }
    }
    // truncation keeps the closing token and never exceeds the limit
    let long = "the cat ".repeat(200);
    assert_eq!(
        json.embed(std::slice::from_ref(&long)).unwrap(),
        builtin.embed(&[long]).unwrap()
    );
    assert_eq!(json.stats().truncated, 1);
}

#[test]
fn a_corrupt_tokenizer_json_is_an_error_not_a_panic() {
    let (_d, e) = open(&Spec {
        tokenizer_name: "tokenizer.json",
        vocab: "{ not json".into(),
        ..spec(tiny_bert(""))
    });
    let msg = e.err().expect("refused").to_string();
    assert!(msg.contains("tokenizer.json"), "{msg}");
}
