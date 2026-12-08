//! ADR-0047 B1 screening: a pool of REAL E5 Small vectors of SYNTHETIC sentences, so that the
//! quantization screening sees the geometry of a real model and not only random vectors. Ignored:
//! needs the already approved, verified package (`KAIWEN_E5_PACKAGE`). Writes raw little-endian
//! f32 (documents, then queries) to `KAIWEN_E5_VECTORS`; says nothing about retrieval quality.
#![cfg(feature = "candle")]

use memory_inference::backend::DevicePolicy;
use memory_inference::engine::{LocalEmbedder, Purpose};

#[test]
#[ignore = "needs KAIWEN_E5_PACKAGE and KAIWEN_E5_VECTORS"]
fn write_e5_vector_pool() {
    let root = std::env::var("KAIWEN_E5_PACKAGE").expect("KAIWEN_E5_PACKAGE");
    let out = std::env::var("KAIWEN_E5_VECTORS").expect("KAIWEN_E5_VECTORS");
    let engine = LocalEmbedder::open(
        std::path::Path::new(&root),
        vec![Box::new(memory_inference::backend::CandleCpuFactory)],
        DevicePolicy::default(),
    )
    .unwrap();
    let topics = [
        "warehouse dock",
        "patient appointment",
        "solar panel",
        "library member",
        "invoice payment",
        "depo rampası",
        "hasta randevusu",
        "üretim hattı",
        "kitap iadesi",
        "sevkiyat planı",
        "release checklist",
        "database backup",
    ];
    let actions = [
        "was moved to",
        "needs review before",
        "is blocked by",
        "was approved for",
        "ertelendi:",
        "tamamlandı:",
        "should be checked after",
        "failed during",
    ];
    let times = [
        "Monday morning",
        "the quarterly audit",
        "gece vardiyası",
        "the next sprint",
        "cuma günü",
        "maintenance",
        "the holiday",
        "month end",
    ];
    let sentence = |i: usize| {
        format!(
            "{} {} {} (case {i})",
            topics[i % topics.len()],
            actions[(i / topics.len()) % actions.len()],
            times[(i / (topics.len() * actions.len())) % times.len()],
        )
    };
    const DOCS: usize = 8192;
    const QUERIES: usize = 200;
    let mut bytes = Vec::new();
    let mut push = |vectors: Vec<Vec<f32>>| {
        for v in vectors {
            assert_eq!(v.len(), 384);
            bytes.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        }
    };
    for start in (0..DOCS).step_by(16) {
        let batch: Vec<String> = (start..start + 16).map(sentence).collect();
        push(engine.embed_with(Purpose::Document, &batch).unwrap());
    }
    for start in (0..QUERIES).step_by(8) {
        let batch: Vec<String> = (start..start + 8)
            .map(|i| format!("{} {}", topics[i % topics.len()], times[i % times.len()]))
            .collect();
        push(engine.embed_with(Purpose::Query, &batch).unwrap());
    }
    std::fs::write(out, bytes).unwrap();
}
