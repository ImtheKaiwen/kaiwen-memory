//! Kaiwen Memory core: domain model, validation and authorization rules, the application service
//! and the storage port. This crate has no SQLite, HTTP or CLI dependency.

pub mod deps;
pub mod diff;
pub mod error;
pub mod ids;
pub mod model;
pub mod search;
pub mod service;
pub mod store;
pub mod time;
pub mod validity;

pub use error::ServiceError;
pub use model::*;
pub use search::{Normalization, SearchConfig};
pub use service::{
    CommitDiff, CommitResult, EvidenceInput, ImpactNode, ImpactReport, Limits, MemoryDiff,
    MemoryPatch, MemoryService, Need, NewMemory, PrincipalCreated, Proposal, RelationInput,
    RevisionDiff, RotatedToken, Track, UnaffectedSupport, Written,
};
pub use store::{
    BackupInfo, CommitOp, CommitOutcome, CommitRequest, ImpactResult, ListQuery, MemoryChange,
    NewEvidence, NewRelation, Store, StoreError, WriteCommand, WriteOutcome,
};
pub use validity::*;
