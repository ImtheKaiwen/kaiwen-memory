//! M0-B experimental retrieval and index validation. SPIKE CODE, NOT PRODUCTION.
//!
//! Validates: indexed exact lookup, metadata/workspace filtering, FTS5 + BM25, Turkish tokenizer
//! configurations, bounded graph traversal, explicit dependency validity, Reciprocal Rank
//! Fusion and exact vector search over deterministic SYNTHETIC vectors. Nothing here is a stable
//! API and the synthetic vectors say nothing about semantic language understanding.

pub mod db;
pub mod search;
pub mod text;
pub mod vector;

pub use db::{Db, Edge, Invalidation, Mem, VARIANTS, Variant, WalkOpts};
pub use search::{Corpus, Engine, Hit, Metrics, Mode, Query, Strategy, evaluate, rrf};

/// The hand-labelled Turkish/English corpus (synthetic).
pub const CORPUS_JSON: &str = include_str!("../corpus/corpus.json");
