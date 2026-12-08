//! ADR-0047 B1 screening, HARNESS ONLY: FP32, FP16 and INT8 scan representations with exact FP32
//! rescoring and a shortlist bound over distinct eligible memories. Nothing here is used by the
//! product. The reference score is `QueryVector::cosine_blob` over the stored FP32 bytes.

use memory_core::dense::{Candidate, QueryVector, TopK};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repr {
    Fp32,
    Fp16,
    Int8,
}

impl Repr {
    pub const ALL: [Repr; 3] = [Repr::Fp32, Repr::Fp16, Repr::Int8];

    pub fn name(self) -> &'static str {
        match self {
            Repr::Fp32 => "fp32",
            Repr::Fp16 => "fp16",
            Repr::Int8 => "int8",
        }
    }

    /// Bytes of one row: decoded norm and error bound (f32 each), then the components.
    pub fn row_bytes(self, dim: usize) -> usize {
        8 + dim
            * match self {
                Repr::Fp32 => 4,
                Repr::Fp16 => 2,
                Repr::Int8 => 1,
            }
    }
}

/// Norm range in which the f32 scan of unscaled FP32 rows is bounded (as in the product).
const FP32_LO: f64 = 1.0 / (1u64 << 48) as f64;
const FP32_HI: f64 = (1u64 << 48) as f64;

/// Error of the f32 arithmetic of one approximate score: `gamma(2 D + 4)` with `u = 2^-24`, plus a
/// constant for the f32-stored norm, underflowing products and the reference's own f64 rounding.
pub fn arithmetic(dim: usize) -> f64 {
    let nu = (2 * dim + 4) as f64 / (1u64 << 24) as f64;
    nu / (1.0 - nu) + 1e-6
}

pub fn f16_encode(v: f64) -> u16 {
    let sign = if v.is_sign_negative() { 0x8000 } else { 0 };
    let a = v.abs();
    assert!(a < 65504.0, "prescaling keeps values in range");
    if a < 2f64.powi(-14) {
        // subnormal; 1024 is the smallest normal and has the right encoding
        return sign | (a * 2f64.powi(24)).round_ties_even() as u16;
    }
    let mut e = ((a.to_bits() >> 52) as i32) - 1023;
    let mut m = (a * 2f64.powi(10 - e)).round_ties_even() as u32;
    if m == 2048 {
        e += 1;
        m = 1024;
    }
    sign | (((e + 15) as u16) << 10) | (m - 1024) as u16
}

/// Exact for every finite f16 (subnormals included), without a conversion crate.
#[inline]
pub fn f16_decode(h: u16) -> f32 {
    let magnitude = f32::from_bits(u32::from(h & 0x7fff) << 13) * f32::from_bits(0x7780_0000);
    f32::from_bits(magnitude.to_bits() | (u32::from(h & 0x8000) << 16))
}

/// The largest power of two not above `max` (which is positive and finite).
fn exponent(max: f64) -> i32 {
    ((max.to_bits() >> 52) as i32) - 1023
}

fn up(x: f64) -> f32 {
    let f = x as f32;
    if f64::from(f) < x { f.next_up() } else { f }
}

/// `|a - b| / |a|`
fn residual(a: &[f64], b: &[f64]) -> f64 {
    let d: f64 = a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum();
    let n: f64 = a.iter().map(|x| x * x).sum();
    (d / n).sqrt()
}

/// Append one row. A vector the reference cannot score gets a NaN norm and never takes part; one
/// whose approximation cannot be bounded gets an infinite bound and is always rescored.
pub fn encode(repr: Repr, v: &[f32], out: &mut Vec<u8>) {
    let max = v.iter().fold(0f64, |m, x| m.max(f64::from(x.abs())));
    let usable = v.iter().all(|x| x.is_finite()) && max > 0.0;
    let norm_of = |x: &[f64]| x.iter().map(|a| a * a).sum::<f64>().sqrt();
    let mut payload = Vec::new();
    let (mut norm, mut bound) = (f64::NAN, f64::INFINITY);
    let wide: Vec<f64> = v.iter().map(|x| f64::from(*x)).collect();
    match repr {
        Repr::Fp32 => {
            payload.extend(v.iter().flat_map(|x| x.to_le_bytes()));
            if usable {
                norm = norm_of(&wide);
                if (FP32_LO..=FP32_HI).contains(&norm) {
                    bound = 0.0;
                }
            }
        }
        Repr::Fp16 | Repr::Int8 => {
            let scale = if !usable {
                1.0
            } else if repr == Repr::Fp16 {
                2f64.powi(14 - exponent(max))
            } else {
                127.0 / max
            };
            let scaled: Vec<f64> = wide
                .iter()
                .map(|x| if usable { x * scale } else { 0.0 })
                .collect();
            let decoded: Vec<f64> = scaled
                .iter()
                .map(|x| {
                    if repr == Repr::Fp16 {
                        let h = f16_encode(*x);
                        payload.extend(h.to_le_bytes());
                        f64::from(f16_decode(h))
                    } else {
                        let c = x.round().clamp(-127.0, 127.0) as i8;
                        payload.push(c as u8);
                        f64::from(c)
                    }
                })
                .collect();
            if usable {
                norm = norm_of(&decoded);
                if norm > 0.0 {
                    // cosine moves by at most twice the relative error of the vector
                    bound = 2.0 * residual(&scaled, &decoded) * (1.0 + 1e-9) + 1e-12;
                }
            }
        }
    }
    out.extend((norm as f32).to_le_bytes());
    out.extend(up(bound).to_le_bytes());
    out.extend(payload);
}

/// The query as the scan uses it: scaled by a power of two so no magnitude can overflow.
pub struct Query {
    pub exact: QueryVector,
    work: Vec<f32>,
    norm: f64,
    /// bound contributed by the query's own rounding (zero unless a component underflowed)
    bound: f64,
}

impl Query {
    pub fn new(v: Vec<f32>) -> Option<Query> {
        let dim = v.len() as u32;
        let exact = QueryVector::new(v, dim).ok()?;
        let max = exact
            .values()
            .iter()
            .fold(0f64, |m, x| m.max(f64::from(x.abs())));
        let scale = 2f64.powi(-exponent(max));
        let scaled: Vec<f64> = exact
            .values()
            .iter()
            .map(|x| f64::from(*x) * scale)
            .collect();
        let work: Vec<f32> = scaled.iter().map(|x| *x as f32).collect();
        let back: Vec<f64> = work.iter().map(|x| f64::from(*x)).collect();
        let norm = back.iter().map(|a| a * a).sum::<f64>().sqrt();
        let bound = 2.0 * residual(&scaled, &back);
        Some(Query {
            exact,
            work,
            norm,
            bound,
        })
    }
}

#[inline]
fn dot<const W: usize>(q: &[f32], row: &[u8], decode: impl Fn([u8; W]) -> f32) -> f32 {
    let (values, _) = row.as_chunks::<W>();
    let mut lanes = [0f32; 8];
    let (qs, q_rest) = q.as_chunks::<8>();
    let (vs, v_rest) = values.as_chunks::<8>();
    for (a, b) in qs.iter().zip(vs) {
        for i in 0..8 {
            lanes[i] += a[i] * decode(b[i]);
        }
    }
    for (i, (a, b)) in q_rest.iter().zip(v_rest).enumerate() {
        lanes[i] += a * decode(*b);
    }
    lanes.iter().sum()
}

/// Approximate score of one row and its total error bound; `None` for an unusable row.
#[inline]
pub fn approximate(repr: Repr, q: &Query, row: &[u8]) -> Option<(f64, f64)> {
    let f = |a: usize| f32::from_le_bytes(row[a..a + 4].try_into().unwrap());
    let (norm, bound) = (f(0), f(4));
    if norm.is_nan() {
        return None;
    }
    if !bound.is_finite() {
        return Some((0.0, f64::INFINITY));
    }
    let data = &row[8..];
    let d = match repr {
        Repr::Fp32 => dot::<4>(&q.work, data, f32::from_le_bytes),
        Repr::Fp16 => dot::<2>(&q.work, data, |b| f16_decode(u16::from_le_bytes(b))),
        Repr::Int8 => dot::<1>(&q.work, data, |b| f32::from(b[0] as i8)),
    };
    let score = (f64::from(d) / (q.norm * f64::from(norm))).clamp(-1.0, 1.0);
    let eps = f64::from(bound) + q.bound + arithmetic(q.work.len());
    Some((score, eps))
}

/// Memories and their chunk rows; rows of one memory are adjacent.
#[derive(Default)]
pub struct Corpus {
    pub ids: Vec<String>,
    pub commit: Vec<u64>,
    /// `start[m]..start[m + 1]` are the rows of memory `m`
    pub start: Vec<u32>,
}

impl Corpus {
    pub fn rows(&self, m: usize) -> std::ops::Range<usize> {
        self.start[m] as usize..self.start[m + 1] as usize
    }

    pub fn push(&mut self, id: String, commit: u64, chunks: usize) {
        if self.start.is_empty() {
            self.start.push(0);
        }
        self.ids.push(id);
        self.commit.push(commit);
        let end = self.start.last().unwrap() + chunks as u32;
        self.start.push(end);
    }
}

/// Where the exact FP32 bytes of the shortlisted rows come from.
pub trait Exact {
    fn score(&mut self, q: &QueryVector, memory: usize, row: usize) -> Option<f64>;
}

pub struct Outcome {
    pub top: Vec<(String, u64)>,
    /// distinct memories shortlisted (before any fallback)
    pub shortlist: usize,
    pub rescored_rows: usize,
    pub fallback: bool,
    pub scan_us: f64,
    pub select_us: f64,
    pub rescore_us: f64,
}

fn finish(top: TopK) -> Vec<(String, u64)> {
    top.into_sorted()
        .into_iter()
        .map(|c| (c.memory_id, c.score.to_bits()))
        .collect()
}

fn offer(top: &mut TopK, c: &Corpus, m: usize, best: Option<f64>) {
    if let Some(score) = best {
        top.offer(Candidate {
            memory_id: c.ids[m].clone(),
            commit_seq: c.commit[m],
            score,
        });
    }
}

/// The reference: every eligible row scored exactly.
pub fn reference(
    c: &Corpus,
    q: &Query,
    eligible: &[bool],
    k: usize,
    exact: &mut dyn Exact,
) -> Vec<(String, u64)> {
    let mut top = TopK::new(k);
    for (m, _) in eligible.iter().enumerate().filter(|(_, e)| **e) {
        let best = c
            .rows(m)
            .filter_map(|r| exact.score(&q.exact, m, r))
            .reduce(f64::max);
        offer(&mut top, c, m, best);
    }
    finish(top)
}

/// Scan `data`, shortlist over distinct eligible memories, rescore exactly. More than `cap`
/// shortlisted memories fall back to the reference scan.
#[allow(clippy::too_many_arguments)]
pub fn search(
    repr: Repr,
    data: &[u8],
    c: &Corpus,
    q: &Query,
    eligible: &[bool],
    k: usize,
    cap: usize,
    exact: &mut dyn Exact,
) -> Outcome {
    let stride = repr.row_bytes(q.work.len());
    let started = Instant::now();
    // per eligible memory with a usable row: (memory, best lower bound, best upper bound)
    let mut seen: Vec<(usize, f64, f64)> = Vec::new();
    let mut upper = vec![f64::NEG_INFINITY; *c.start.last().unwrap_or(&0) as usize];
    for (m, _) in eligible.iter().enumerate().filter(|(_, e)| **e) {
        let (mut low, mut high, mut any) = (f64::NEG_INFINITY, f64::NEG_INFINITY, false);
        for r in c.rows(m) {
            if let Some((s, eps)) = approximate(repr, q, &data[r * stride..(r + 1) * stride]) {
                any = true;
                low = low.max(s - eps);
                upper[r] = s + eps;
                high = high.max(s + eps);
            }
        }
        if any {
            seen.push((m, low, high));
        }
    }
    let scan_us = started.elapsed().as_secs_f64() * 1e6;
    let started = Instant::now();
    // the K-th largest lower bound over MEMORIES: K chunks of one memory count once
    let threshold = if k == 0 || seen.len() <= k {
        f64::NEG_INFINITY
    } else {
        let mut lows: Vec<f64> = seen.iter().map(|x| x.1).collect();
        *lows.select_nth_unstable_by(k - 1, |a, b| b.total_cmp(a)).1
    };
    seen.retain(|x| x.2 >= threshold);
    let shortlist = seen.len();
    let select_us = started.elapsed().as_secs_f64() * 1e6;
    let started = Instant::now();
    let fallback = shortlist > cap;
    let mut rescored_rows = 0;
    let top = if fallback {
        reference(c, q, eligible, k, exact)
    } else {
        let mut top = TopK::new(k);
        for &(m, _, _) in &seen {
            let mut best: Option<f64> = None;
            for r in c.rows(m) {
                if upper[r] >= threshold {
                    rescored_rows += 1;
                    if let Some(s) = exact.score(&q.exact, m, r) {
                        best = Some(best.map_or(s, |b| b.max(s)));
                    }
                }
            }
            offer(&mut top, c, m, best);
        }
        finish(top)
    };
    Outcome {
        top,
        shortlist,
        rescored_rows,
        fallback,
        scan_us,
        select_us,
        rescore_us: started.elapsed().as_secs_f64() * 1e6,
    }
}

/// Exact scores from FP32 rows laid out as [`Repr::Fp32`].
pub struct Segment<'a> {
    pub data: &'a [u8],
    pub dim: usize,
}

impl Exact for Segment<'_> {
    fn score(&mut self, q: &QueryVector, _: usize, row: usize) -> Option<f64> {
        let stride = Repr::Fp32.row_bytes(self.dim);
        q.cosine_blob(&self.data[row * stride + 8..(row + 1) * stride])
    }
}
