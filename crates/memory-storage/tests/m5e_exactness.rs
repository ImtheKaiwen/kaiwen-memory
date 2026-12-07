//! M5-E review: exactness of the f32 pre-score engine against the oracle (the SQLite scan, which
//! uses the M5-D f64 arithmetic) for extreme finite vectors, overflow, underflow, near ties,
//! duplicates and the largest supported dimension. Scores and order must be bit-identical for
//! everything returned; where the f32 error bound does not hold, the f64 reference must be used.

mod dense_common;
use dense_common::*;

use memory_core::DenseFallback;
use memory_core::dense::QueryEmbedder;
use memory_core::index::SpaceSpec;
use memory_storage::{DenseEngine, DenseTuning};
use std::time::Duration;

struct Scaled {
    inner: memory_core::dense::FakeQueryEmbedder,
    scale: f32,
}
impl QueryEmbedder for Scaled {
    fn space(&self) -> &SpaceSpec {
        self.inner.space()
    }
    fn embed_query(
        &self,
        text: &str,
        d: Duration,
    ) -> Result<Vec<f32>, memory_core::index::EmbedError> {
        let mut v = self.inner.embed_query(text, d)?;
        for x in &mut v {
            *x *= self.scale;
        }
        Ok(v)
    }
}

/// xorshift: a fixed pseudo-random sequence, no dependency
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

fn blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn set_vector(v: &Vault, id: &str, values: &[f32]) {
    let c = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
    let n = c
        .execute(
            "UPDATE memory_vectors SET vector = ?1 WHERE memory_id = ?2 AND chunk = 0",
            rusqlite::params![blob(values), id],
        )
        .unwrap();
    assert!(n >= 1);
}

fn query_vector(v: &Vault) -> Vec<f32> {
    v.query.embed_query(QUERY, Duration::from_secs(5)).unwrap()
}

fn ask(v: &Vault, scale: f32, limit: usize) -> memory_core::DenseSearchResult {
    let e = Scaled {
        inner: memory_core::dense::FakeQueryEmbedder(v.embedder.clone()),
        scale,
    };
    v.dense_with(&v.owner, QUERY, None, limit, None, &e, DenseFallback::None)
}

fn oracle(v: &Vault, scale: f32, limit: usize) -> memory_core::DenseSearchResult {
    let t = v.store.set_dense_tuning_get();
    v.store.set_dense_tuning(DenseTuning {
        engine: DenseEngine::Sqlite,
        threads: 1,
    });
    let r = ask(v, scale, limit);
    v.store.set_dense_tuning(t);
    r
}

fn warm(v: &Vault, scale: f32) {
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    for _ in 0..8 {
        let before = v.store.segment_counters().segment_scans;
        let _ = ask(v, scale, 5);
        if v.store.segment_counters().segment_scans > before {
            return;
        }
        assert!(v.store.wait_segments_idle(Duration::from_secs(60)));
    }
    panic!("no segment: {:?}", v.store.last_segment_error());
}

/// Same records, same order, bit-identical scores, same completeness.
fn same(a: &memory_core::DenseSearchResult, b: &memory_core::DenseSearchResult, what: &str) {
    assert_eq!(titles(a), titles(b), "{what}: order");
    let (sa, sb) = (scores(a), scores(b));
    assert_eq!(
        sa.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        sb.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        "{what}: scores"
    );
    assert_eq!(a.complete, b.complete, "{what}: completeness");
}

type Make<'a> = &'a dyn Fn(usize, &[f32], &mut Rng) -> Vec<f32>;

/// Builds records, overwrites their vectors with `make(i, q)`, then compares every engine and
/// thread count with the oracle for the given query scales. Returns the f32 engine's last scan
/// times for the first scale.
fn check(
    dim: u32,
    n: usize,
    make: Make,
    scales: &[f32],
    limits: &[usize],
) -> Vec<memory_storage::ScanTimes> {
    let v = Vault::with_dimension(dim, |_| {});
    let ids: Vec<String> = (0..n)
        .map(|i| v.add(&format!("r{i:03}"), &format!("lantern harbour {i} compass")))
        .collect();
    v.index();
    let q = query_vector(&v);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for (i, id) in ids.iter().enumerate() {
        set_vector(&v, id, &make(i, &q, &mut rng));
    }
    let mut seen = Vec::new();
    for &scale in scales {
        warm(&v, scale);
        for &limit in limits {
            let want = oracle(&v, scale, limit);
            for (engine, threads) in [
                (DenseEngine::SegmentScalar, 1),
                (DenseEngine::SegmentF32, 1),
                (DenseEngine::SegmentF32, 4),
            ] {
                v.store.set_dense_tuning(DenseTuning { engine, threads });
                let before = v.store.segment_counters().segment_scans;
                let got = ask(&v, scale, limit);
                assert!(
                    v.store.segment_counters().segment_scans > before,
                    "the segment must answer"
                );
                same(
                    &got,
                    &want,
                    &format!("dim {dim} scale {scale} limit {limit} {engine:?} x{threads}"),
                );
                if engine == DenseEngine::SegmentF32
                    && threads == 1
                    && let Some(t) = v.store.last_scan_times()
                {
                    seen.push(t);
                }
            }
        }
    }
    seen
}

fn perturbed(q: &[f32], eps: f32, rng: &mut Rng) -> Vec<f32> {
    q.iter().map(|x| x + eps * rng.next()).collect()
}

#[test]
fn near_ties_and_exact_duplicates_keep_the_reference_order() {
    // scores that differ in the 7th to 12th digit, and groups of identical vectors
    check(
        16,
        60,
        &|i, q, rng| match i % 5 {
            0 => perturbed(q, 1e-4, rng),
            1 => perturbed(q, 1e-6, rng),
            2 => perturbed(q, 1e-9, rng),
            3 => q.to_vec(), // identical: ties broken by commit and identifier
            _ => perturbed(q, 3e-2, rng),
        },
        &[1.0],
        &[1, 3, 10, 40],
    );
}

#[test]
fn extreme_finite_stored_vectors_are_scored_by_the_reference() {
    let times = check(
        16,
        60,
        &|i, q, rng| match i % 10 {
            0 => q.iter().map(|x| x * 1e30).collect(),
            1 => q.iter().map(|x| x * 1e-30).collect(),
            2 => q.iter().map(|x| x * 1e-40).collect(), // subnormal elements
            3 => q.iter().map(|x| x * 1e-44).collect(), // nearly all underflow
            4 => {
                // overflow of f32 products and of the f32 sum of squares
                let mut v = perturbed(q, 1e-3, rng);
                v[0] = 3.0e38;
                v[1] = -3.0e38;
                v
            }
            5 => q.iter().map(|x| x * 3.0e38).collect(),
            6 => {
                // one huge element, the rest tiny
                let mut v: Vec<f32> = q.iter().map(|x| x * 1e-20).collect();
                v[3] = 1.0e30;
                v
            }
            7 => vec![1e-45; 16], // the smallest subnormal everywhere
            8 => perturbed(q, 1e-5, rng),
            _ => q.to_vec(),
        },
        &[1.0],
        &[1, 5, 30, 60],
    );
    assert!(
        times.iter().any(|t| t.exact_rows > 0),
        "rows outside the f32 range went through the f64 reference"
    );
}

#[test]
fn queries_outside_the_f32_range_use_the_scalar_kernel() {
    let times = check(
        16,
        40,
        &|i, q, rng| {
            if i % 3 == 0 {
                perturbed(q, 1e-6, rng)
            } else {
                q.to_vec()
            }
        },
        &[1.0, 1e-20, 1e20, 1e30, 1e-30, 3.0e38],
        &[5, 40],
    );
    assert!(times.iter().any(|t| t.scalar_fallback));
    assert!(times.iter().any(|t| !t.scalar_fallback));
}

#[test]
fn the_largest_supported_dimension_keeps_the_reference_result() {
    let dim = memory_core::index::MAX_DIMENSION;
    check(
        dim,
        40,
        &|i, q, rng| match i % 4 {
            0 => perturbed(q, 1e-5, rng),
            1 => perturbed(q, 1e-3, rng),
            2 => q.to_vec(),
            _ => perturbed(q, 1e-2, rng),
        },
        &[1.0],
        &[1, 8, 40],
    );
}
