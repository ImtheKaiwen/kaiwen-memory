//! M0-C experimental agent-integration contract validation. SPIKE CODE, NOT PRODUCTION.
//!
//! One canonical event model, thin per-client adapters, incremental transcript capture with
//! durable acceptance, a deterministic mock context provider with delivery ledger and delta
//! suppression, a canonical cross-agent handoff, canonical skill packaging and a dry-run
//! configuration patcher. Everything runs on synthetic fixtures; nothing touches real client
//! configuration or conversation history.

pub mod adapters;
pub mod context;
pub mod event;
pub mod handoff;
pub mod installer;
pub mod matrix;
pub mod redact;
pub mod shellquote;
pub mod skills;
pub mod time;
pub mod transcript;
