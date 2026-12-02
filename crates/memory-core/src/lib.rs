//! Kaiwen Memory core: domain model, validation and authorization rules, the application service
//! and the storage port. This crate has no SQLite, HTTP or CLI dependency.

pub mod error;
pub mod ids;
pub mod model;
pub mod search;
pub mod service;
pub mod store;
pub mod time;

pub use error::ServiceError;
pub use model::*;
pub use search::{Normalization, SearchConfig};
pub use service::{Limits, MemoryPatch, MemoryService, Need, NewMemory, PrincipalCreated, Written};
pub use store::{
    BackupInfo, ListQuery, MemoryChange, MemoryCommit, MemoryOutcome, Store, StoreError,
    WriteCommand, WriteOutcome,
};
