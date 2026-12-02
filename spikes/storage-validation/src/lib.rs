//! M0-A experimental storage validation. SPIKE CODE, NOT PRODUCTION.
//!
//! Validates the proposed SQLite storage architecture (single writer, many readers,
//! optimistic revision checks, idempotency, atomic commit + projection, online backup).
//! The production memory core is an M1 deliverable and will be written fresh against the
//! accepted ADRs; nothing here is a stable API.

pub mod model;
#[allow(unsafe_code)]
pub mod rss;
pub mod schema;
pub mod store;
pub mod synth;
pub mod verify;

pub use model::{Change, FaultPoint, Receipt, StoreError, Timing, WriteRequest};
pub use store::{
    DirectWriter, MemoryView, Reader, SnapshotReport, Store, StoreConfig, Ticket,
    looks_synchronised,
};
