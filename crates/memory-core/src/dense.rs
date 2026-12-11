//! Exact dense retrieval primitives (M5-D, ADR-0044): the cosine reference, the bounded top-K
//! selection and the port that embeds a query.
//!
//! Everything here is pure and deterministic. Authorization is not here: the store scores only
//! vectors of records the request's [`crate::search::Eligibility`] admits (see
//! [`crate::index::IndexStore::dense_search`]).

use crate::index::{EmbedError, SpaceSpec};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::time::Duration;

/// A query vector that may be compared: non-empty, finite, not the zero vector.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryVector {
    values: Vec<f32>,
    norm: f64,
}

impl QueryVector {
    /// `expected_dimension` is the dimension of the space that will be searched.
    pub fn new(values: Vec<f32>, expected_dimension: u32) -> Result<Self, DenseError> {
        if values.len() != expected_dimension as usize || values.is_empty() {
            return Err(DenseError::Dimension);
        }
        if values.iter().any(|x| !x.is_finite()) {
            return Err(DenseError::NotFinite);
        }
        let norm = norm_of(values.iter().copied());
        if !(norm.is_finite() && norm > 0.0) {
            return Err(DenseError::ZeroVector);
        }
        Ok(Self { values, norm })
    }

    pub fn dimension(&self) -> usize {
        self.values.len()
    }

    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// The Euclidean norm (finite and positive by construction).
    pub fn norm(&self) -> f64 {
        self.norm
    }

    /// Cosine similarity with one stored vector (`blob`: float32 little endian). `None` when the
    /// stored vector cannot be compared: wrong byte length for this dimension, a non-finite
    /// component or a zero vector. Such a vector never takes part in ranking.
    pub fn cosine_blob(&self, blob: &[u8]) -> Option<f64> {
        if blob.len() != self.values.len() * 4 {
            return None;
        }
        // Eight independent accumulators in a fixed order and a fixed reduction: the same result
        // on every machine (IEEE operations, no reassociation), and fast enough to vectorize. The
        // products of `f32` values are accumulated in `f64`.
        let (words, _) = blob.as_chunks::<4>();
        let mut dots = [0f64; 8];
        let mut sqs = [0f64; 8];
        let (qs, q_rest) = self.values.as_chunks::<8>();
        let (bs, b_rest) = words.as_chunks::<8>();
        for (qc, bc) in qs.iter().zip(bs) {
            for lane in 0..8 {
                let v = f64::from(f32::from_le_bytes(bc[lane]));
                dots[lane] += f64::from(qc[lane]) * v;
                sqs[lane] += v * v;
            }
        }
        for (lane, (q, b)) in q_rest.iter().zip(b_rest).enumerate() {
            let v = f64::from(f32::from_le_bytes(*b));
            dots[lane] += f64::from(*q) * v;
            sqs[lane] += v * v;
        }
        let fold = |x: [f64; 8]| ((x[0] + x[1]) + (x[2] + x[3])) + ((x[4] + x[5]) + (x[6] + x[7]));
        // a NaN or infinite component makes the norm non-finite: refused below
        let (dot, sq) = (fold(dots), fold(sqs));
        let norm = sq.sqrt();
        if !(norm.is_finite() && norm > 0.0) {
            return None;
        }
        let c = dot / (self.norm * norm);
        // rounding can leave a hair outside [-1, 1]
        c.is_finite().then(|| c.clamp(-1.0, 1.0))
    }

    /// The same measure on decoded vectors, for tests and references.
    pub fn cosine(&self, other: &[f32]) -> Option<f64> {
        self.cosine_blob(&crate::index::encode_vector(other))
    }
}

fn norm_of(values: impl Iterator<Item = f32>) -> f64 {
    values
        .map(|v| f64::from(v) * f64::from(v))
        .sum::<f64>()
        .sqrt()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenseError {
    Dimension,
    NotFinite,
    ZeroVector,
}

impl DenseError {
    pub fn code(self) -> &'static str {
        match self {
            DenseError::Dimension => "query_vector_dimension",
            DenseError::NotFinite => "query_vector_not_finite",
            DenseError::ZeroVector => "query_vector_zero",
        }
    }
}

/// One memory with its best chunk score.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub memory_id: String,
    /// commit that made the current revision: newer first among equal scores
    pub commit_seq: u64,
    pub score: f64,
}

/// "Better" is greater: higher score, then newer commit, then smaller identifier. Total, so equal
/// scores are ordered the same way on every run and every machine.
impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| self.commit_seq.cmp(&other.commit_seq))
            .then_with(|| other.memory_id.cmp(&self.memory_id))
    }
}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Eq for Candidate {}

/// The best `k` candidates seen so far; memory is O(k) however many are offered.
pub struct TopK {
    k: usize,
    heap: BinaryHeap<std::cmp::Reverse<Candidate>>,
}

impl TopK {
    pub fn new(k: usize) -> Self {
        Self {
            k,
            heap: BinaryHeap::with_capacity(k.saturating_add(1).min(4096)),
        }
    }

    pub fn offer(&mut self, c: Candidate) {
        if self.k == 0 {
            return;
        }
        if self.heap.len() < self.k {
            self.heap.push(std::cmp::Reverse(c));
        } else if self.heap.peek().is_some_and(|worst| c > worst.0) {
            self.heap.pop();
            self.heap.push(std::cmp::Reverse(c));
        }
    }

    /// Best first.
    pub fn into_sorted(self) -> Vec<Candidate> {
        let mut v: Vec<Candidate> = self.heap.into_iter().map(|r| r.0).collect();
        v.sort_by(|a, b| b.cmp(a));
        v
    }
}

/// Why the dense channel did not answer. Codes only: never a record identifier or text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// The workspace has no active embedding space.
    NoActiveSpace,
    /// The active space is not the one the query embedder produces.
    SpaceMismatch,
    /// The query embedder failed, was busy past its deadline, or returned an unusable vector.
    QueryEmbedding(&'static str),
}

impl Unavailable {
    pub fn code(self) -> &'static str {
        match self {
            Unavailable::NoActiveSpace => "no_active_space",
            Unavailable::SpaceMismatch => "space_mismatch",
            Unavailable::QueryEmbedding(c) => c,
        }
    }
}

/// What the store found for one dense query, read from ONE snapshot.
#[derive(Clone, Debug, PartialEq)]
pub enum DenseRead {
    Unavailable(Unavailable),
    Ready(DenseHits),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DenseHits {
    /// False while some record this request may receive has no usable vector in the space (not
    /// indexed yet, or only unusable vectors). Judged over eligible records only.
    pub complete: bool,
    /// Eligible vectors that were skipped as unusable (wrong size, non-finite, zero).
    pub unusable: u64,
    /// Best first, `offset` already skipped; `score` is the cosine of the best chunk.
    pub hits: Vec<crate::model::SearchHit>,
}

/// The lexical and the dense ranking of one request, read from ONE snapshot with one eligibility.
#[derive(Clone, Debug, PartialEq)]
pub struct HybridRead {
    /// BM25, best first.
    pub lexical: Vec<crate::model::SearchHit>,
    /// Per lexical hit: the share of the query's IDF it matches, over the eligible records only.
    pub shares: Vec<f64>,
    pub dense: DenseRead,
    /// The workspace commit head of the read transaction, so a caller that also takes another
    /// snapshot can tell whether the two describe the same state.
    pub head_seq: u64,
}

/// Embeds a search query into one embedding space. Implemented by the local inference engine.
pub trait QueryEmbedder: Send + Sync {
    fn space(&self) -> &SpaceSpec;
    /// Embed `text` with the space's QUERY template. `deadline` bounds only the time spent
    /// waiting for the model (lock acquisition); it is **not** an end-to-end limit. An
    /// implementation that already holds the model may run inference to completion past it, and
    /// synchronous inference is not cancelled. Fails with a retryable error when the model could
    /// not be obtained in time. End-to-end enforcement is required before adapter exposure.
    fn embed_query(&self, text: &str, deadline: Duration) -> Result<Vec<f32>, EmbedError>;
}

/// A query embedder over the deterministic stand-in (one template for queries and documents). For
/// tests of the retrieval path; it has no linguistic meaning.
pub struct FakeQueryEmbedder(pub std::sync::Arc<crate::index::FakeEmbedder>);

impl QueryEmbedder for FakeQueryEmbedder {
    fn space(&self) -> &SpaceSpec {
        use crate::index::Embedder;
        self.0.space()
    }

    fn embed_query(&self, text: &str, _deadline: Duration) -> Result<Vec<f32>, EmbedError> {
        use crate::index::Embedder;
        let mut v = self.0.embed(&[text.to_string()])?;
        v.pop().ok_or(EmbedError {
            code: "empty_output",
            retryable: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(v: &[f32]) -> QueryVector {
        QueryVector::new(v.to_vec(), v.len() as u32).unwrap()
    }

    #[test]
    fn cosine_of_known_vectors() {
        let a = q(&[1.0, 0.0]);
        assert_eq!(a.cosine(&[1.0, 0.0]), Some(1.0));
        assert_eq!(a.cosine(&[0.0, 1.0]), Some(0.0));
        assert_eq!(a.cosine(&[-3.0, 0.0]), Some(-1.0));
        let c = q(&[3.0, 4.0]).cosine(&[4.0, 3.0]).unwrap();
        assert!((c - 24.0 / 25.0).abs() < 1e-12);
        // scale does not matter
        assert_eq!(q(&[2.0, 0.0]).cosine(&[100.0, 0.0]), Some(1.0));
    }

    #[test]
    fn invalid_vectors_are_rejected_not_scored() {
        let a = q(&[1.0, 0.0]);
        assert_eq!(a.cosine(&[1.0]), None, "dimension");
        assert_eq!(a.cosine(&[f32::NAN, 0.0]), None);
        assert_eq!(a.cosine(&[f32::INFINITY, 0.0]), None);
        assert_eq!(a.cosine(&[0.0, 0.0]), None, "zero");
        assert_eq!(a.cosine_blob(&[0u8; 7]), None, "ragged bytes");
        assert_eq!(a.cosine_blob(&[]), None);
        // overflow in the squared norm is not a score either
        assert_eq!(
            a.cosine(&[f32::MAX, f32::MAX]).map(|c| c.is_finite()),
            Some(true)
        );
    }

    #[test]
    fn query_vectors_are_validated() {
        assert_eq!(QueryVector::new(vec![], 0), Err(DenseError::Dimension));
        assert_eq!(QueryVector::new(vec![1.0], 2), Err(DenseError::Dimension));
        assert_eq!(
            QueryVector::new(vec![1.0, f32::NAN], 2),
            Err(DenseError::NotFinite)
        );
        assert_eq!(
            QueryVector::new(vec![0.0, 0.0], 2),
            Err(DenseError::ZeroVector)
        );
    }

    fn cand(id: &str, seq: u64, score: f64) -> Candidate {
        Candidate {
            memory_id: id.into(),
            commit_seq: seq,
            score,
        }
    }

    #[test]
    fn top_k_is_bounded_and_deterministic_for_ties() {
        let all = [
            cand("c", 5, 0.5),
            cand("a", 5, 0.5),
            cand("b", 9, 0.5),
            cand("z", 1, 0.9),
            cand("y", 1, 0.1),
        ];
        let sorted = |order: &[usize], k| {
            let mut t = TopK::new(k);
            for i in order {
                t.offer(all[*i].clone());
            }
            t.into_sorted()
                .into_iter()
                .map(|c| c.memory_id)
                .collect::<Vec<_>>()
        };
        // newer commit first among equal scores, then identifier
        assert_eq!(sorted(&[0, 1, 2, 3, 4], 4), ["z", "b", "a", "c"]);
        // the order of arrival does not matter
        assert_eq!(sorted(&[4, 3, 2, 1, 0], 4), ["z", "b", "a", "c"]);
        assert_eq!(sorted(&[2, 0, 4, 1, 3], 2), ["z", "b"]);
        assert!(sorted(&[0, 1], 0).is_empty());
    }

    #[test]
    fn a_larger_pool_than_k_keeps_only_the_best() {
        let mut t = TopK::new(2);
        t.offer(cand("a", 1, 0.2));
        t.offer(cand("b", 1, 0.8));
        t.offer(cand("c", 1, 0.5));
        let ids: Vec<_> = t.into_sorted().into_iter().map(|c| c.memory_id).collect();
        assert_eq!(ids, ["b", "c"]);
    }
}
