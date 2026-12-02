//! Deterministic SYNTHETIC vectors and exact (brute-force) similarity search.
//!
//! The vectors are feature-hashed bags of tokens. They exist to validate the indexing, storage
//! and top-k algorithms ONLY. They carry no semantic language understanding and must not be
//! read as evidence about embedding quality.

use crate::text::subtokens;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub const DIM: usize = 384;

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Signed feature hashing of lowercase tokens, L2-normalised.
pub fn hash_vector(text: &str) -> Vec<f32> {
    let mut v = vec![0f32; DIM];
    for t in subtokens(&text.to_lowercase()) {
        let h = fnv1a(&t);
        let bucket = (h % DIM as u64) as usize;
        let sign = if (h >> 40) & 1 == 0 { 1.0 } else { -1.0 };
        v[bucket] += sign;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

pub fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn from_blob(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[derive(PartialEq)]
struct Cand(f32, String);
impl Eq for Cand {}
impl PartialOrd for Cand {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cand {
    // "worse" = lower score, then larger id: the heap root is the worst kept candidate.
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.partial_cmp(&self.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| self.1.cmp(&o.1))
    }
}

/// In-memory exact index for one workspace.
pub struct ExactIndex {
    ids: Vec<String>,
    data: Vec<f32>,
}

impl ExactIndex {
    pub fn new() -> Self {
        Self {
            ids: Vec::new(),
            data: Vec::new(),
        }
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    pub fn push(&mut self, id: String, v: &[f32]) {
        assert_eq!(v.len(), DIM);
        self.ids.push(id);
        self.data.extend_from_slice(v);
    }
    pub fn bytes(&self) -> usize {
        self.data.len() * 4
    }
    /// Top-k by cosine (vectors are unit length so dot = cosine). Bounded heap; ties by id.
    pub fn search(&self, q: &[f32], k: usize) -> Vec<(String, f32)> {
        let mut heap: BinaryHeap<Cand> = BinaryHeap::with_capacity(k + 1);
        for (i, id) in self.ids.iter().enumerate() {
            let s = dot(q, &self.data[i * DIM..(i + 1) * DIM]);
            heap.push(Cand(s, id.clone()));
            if heap.len() > k {
                heap.pop();
            }
        }
        let mut out: Vec<(String, f32)> = heap.into_iter().map(|c| (c.1, c.0)).collect();
        out.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        out
    }
    /// Reference implementation: full sort.
    pub fn search_naive(&self, q: &[f32], k: usize) -> Vec<(String, f32)> {
        let mut all: Vec<(String, f32)> = self
            .ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), dot(q, &self.data[i * DIM..(i + 1) * DIM])))
            .collect();
        all.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        all.truncate(k);
        all
    }
}

impl Default for ExactIndex {
    fn default() -> Self {
        Self::new()
    }
}
