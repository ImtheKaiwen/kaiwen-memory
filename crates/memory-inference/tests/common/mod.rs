//! Synthetic model packages for tests. Nothing here is a real model.
#![allow(dead_code)]

use memory_core::ids::sha256_hex;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

pub const VOCAB: &str =
    "[PAD]\n[UNK]\n[CLS]\n[SEP]\nthe\ncat\nsat\non\nmat\ndog\n##s\n##ing\nrun\n,\n.\n猫\n";

pub struct Spec {
    pub kind: &'static str,
    pub dimension: u32,
    pub pooling: &'static str,
    pub normalization: &'static str,
    pub max_tokens: u32,
    pub hidden: usize,
    pub weights: Vec<u8>,
    pub vocab: String,
    pub tokenizer_name: &'static str,
    pub document_template: &'static str,
    pub query_template: &'static str,
    pub config: Option<String>,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            kind: "reference-hash",
            dimension: 16,
            pooling: "mean",
            normalization: "l2",
            max_tokens: 64,
            hidden: 16,
            weights: b"synthetic-weights-v1".to_vec(),
            vocab: VOCAB.to_string(),
            tokenizer_name: "vocab.txt",
            document_template: "passage: {text}",
            query_template: "query: {text}",
            config: None,
        }
    }
}

pub fn manifest_json(spec: &Spec) -> Value {
    let config = spec
        .config
        .clone()
        .unwrap_or_else(|| format!("{{\"hidden_size\": {}}}", spec.hidden));
    let notice = "Synthetic licence text for tests.";
    let file = |path: &str, bytes: &[u8], role: &str| json!({"path": path, "size": bytes.len(), "sha256": sha256_hex(bytes), "role": role});
    json!({
        "schema_version": 2,
        "name": "synthetic-test-model",
        "upstream": {"source": "synthetic://tests", "revision": "0123456789abcdef0123456789abcdef01234567"},
        "licence": {"spdx": "Apache-2.0"},
        "runtime": {"kind": spec.kind, "format": "safetensors"},
        "space": {
            "dimension": spec.dimension, "precision": "f32", "pooling": spec.pooling,
            "document_template": spec.document_template, "query_template": spec.query_template, "normalization": spec.normalization,
            "max_tokens": spec.max_tokens
        },
        "files": [
            file("model.safetensors", &spec.weights, "weights"),
            file("config.json", config.as_bytes(), "config"),
            file(spec.tokenizer_name, spec.vocab.as_bytes(), "tokenizer"),
            file("LICENSE.txt", notice.as_bytes(), "notice"),
        ]
    })
}

pub fn write_package(dir: &Path, spec: &Spec) {
    fs::create_dir_all(dir).unwrap();
    let config = spec
        .config
        .clone()
        .unwrap_or_else(|| format!("{{\"hidden_size\": {}}}", spec.hidden));
    fs::write(dir.join("model.safetensors"), &spec.weights).unwrap();
    fs::write(dir.join("config.json"), config).unwrap();
    fs::write(dir.join(spec.tokenizer_name), &spec.vocab).unwrap();
    fs::write(dir.join("LICENSE.txt"), "Synthetic licence text for tests.").unwrap();
    fs::write(
        dir.join("kaiwen-model.json"),
        serde_json::to_vec_pretty(&manifest_json(spec)).unwrap(),
    )
    .unwrap();
}

pub fn write_manifest(dir: &Path, v: &Value) {
    fs::write(
        dir.join("kaiwen-model.json"),
        serde_json::to_vec(v).unwrap(),
    )
    .unwrap();
}
