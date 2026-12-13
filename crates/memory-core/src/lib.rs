//! Kaiwen Memory core: domain model, validation and authorization rules, the application service
//! and the storage port. This crate has no SQLite, HTTP or CLI dependency.

pub mod abstention;
pub mod branch;
pub mod capture;
pub mod consolidate;
pub mod context;
pub mod dense;
pub mod deps;
pub mod diff;
pub mod error;
pub mod event;
pub mod extract;
pub mod fusion;
pub mod graph;
pub mod history;
pub mod ids;
pub mod inbox;
pub mod index;
pub mod index_scheduler;
pub mod merge;
pub mod model;
pub mod operation;
pub mod redact;
pub mod resources;
pub mod review;
pub mod search;
pub mod service;
pub mod store;
pub mod time;
pub mod validity;

pub use error::ServiceError;
pub use model::*;
pub use search::{Normalization, SearchConfig};
pub use service::{
    BisectOutcome, BisectRequest, BisectResult, BisectSnapshot, Order, SnapshotPredicate, Verdict,
};
pub use service::{
    BranchItem, BranchMemory, BranchView, BranchWritten, MergeApplied, MergePreview,
};
pub use service::{
    CapturePolicy, CaptureReport, CheckpointInput, CheckpointStatus, CompileInput, Compiled,
    EventAck, EventInput, Handoff, ProcessReport, ReceiptView, Replay,
};
pub use service::{
    CommitDiff, CommitResult, EvidenceInput, ImpactNode, ImpactReport, Limits, MemoryDiff,
    MemoryPatch, MemoryService, Need, NewMemory, PrincipalCreated, Proposal, RelationInput,
    RevisionDiff, RotatedToken, Track, UnaffectedSupport, Written,
};
pub use service::{DenseChannel, DenseFallback, DenseOptions, DenseSearchResult};
pub use service::{
    DenseOnly, FusedHit, FusedSearchResult, FusionChannel, FusionOptions, FusionRule,
    HybridCompile, OnIncompleteIndex,
};
pub use service::{HistoricalExpansion, HistoricalHit, HistoricalQuery, HistoricalSearch};
pub use store::{
    BackupInfo, CommitOp, CommitOutcome, CommitRequest, ImpactResult, ListQuery, MemoryChange,
    NewEvidence, NewRelation, Store, StoreError, WriteCommand, WriteOutcome,
};
pub use validity::*;
