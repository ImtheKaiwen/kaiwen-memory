//! Deterministic synthetic dataset generator. All content is synthetic word salad.

use crate::model::{Change, WriteRequest};
use crate::store::Store;
use std::time::Duration;

/// SplitMix64: tiny, fast, reproducible. Not cryptographic.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `0..n` (n > 0). Modulo bias is irrelevant here.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

const WORDS: &[&str] = &[
    "decision",
    "codec",
    "latency",
    "revision",
    "branch",
    "evidence",
    "scope",
    "hook",
    "session",
    "checkpoint",
    "graph",
    "token",
    "budget",
    "stale",
    "current",
    "archive",
    "pinned",
    "claim",
    "support",
    "context",
    "receipt",
    "policy",
    "agent",
    "memory",
    "project",
    "dependency",
    "fixture",
    "synthetic",
    "benchmark",
    "writer",
    "reader",
    "commit",
    "schema",
    "index",
    "journal",
    "durable",
    "atomic",
    "conflict",
    "retry",
    "queue",
];

pub const WORKSPACES: [&str; 4] = ["ws-a", "ws-b", "ws-c", "ws-d"];

pub fn memory_id(i: u64) -> String {
    format!("mem-{i:08}")
}

pub fn workspace_for(i: u64) -> &'static str {
    WORKSPACES[(i % 4) as usize]
}

/// Target length distribution, median about 1 KiB: 25% 256-512, 50% 768-1280,
/// 20% 1280-2048, 5% 2048-4096 bytes.
pub fn content_len(rng: &mut Rng) -> usize {
    let (lo, hi) = match rng.below(100) {
        0..=24 => (256usize, 512usize),
        25..=74 => (768usize, 1280usize),
        75..=94 => (1280usize, 2048usize),
        _ => (2048usize, 4096usize),
    };
    lo + rng.below((hi - lo) as u64) as usize
}

pub fn synth_content(rng: &mut Rng) -> String {
    let target = content_len(rng);
    let mut s = String::with_capacity(target + 16);
    while s.len() < target {
        s.push_str(WORDS[rng.below(WORDS.len() as u64) as usize]);
        s.push(' ');
    }
    s
}

/// Create `n` records in batched commits of `batch` records each. Returns the commit count.
pub fn populate(store: &Store, n: u64, seed: u64, batch: u64) -> Result<u64, String> {
    let mut rng = Rng::new(seed);
    let mut commits = 0;
    let mut start = 0;
    while start < n {
        let end = (start + batch).min(n);
        // Workspace is a function of the index, so group by workspace per commit.
        for ws in WORKSPACES {
            let changes: Vec<Change> = (start..end)
                .filter(|i| workspace_for(*i) == ws)
                .map(|i| Change {
                    memory_id: memory_id(i),
                    expected_rev: None,
                    content: synth_content(&mut rng),
                })
                .collect();
            if changes.is_empty() {
                continue;
            }
            let req = WriteRequest {
                principal: "populate".into(),
                idempotency_key: format!("populate-{seed}-{start}-{ws}"),
                workspace: ws.into(),
                author: "synthetic-loader".into(),
                message: format!("synthetic load {start}..{end}"),
                changes,
            };
            store
                .write(req, Duration::from_secs(120))
                .map_err(|e| e.to_string())?;
            commits += 1;
        }
        start = end;
    }
    Ok(commits)
}
