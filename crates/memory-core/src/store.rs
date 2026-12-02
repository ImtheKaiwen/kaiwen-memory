//! The storage port: everything the application service needs from persistence, expressed without
//! SQLite or HTTP. Atomicity, expected-revision enforcement and idempotency are guaranteed by the
//! implementation inside ONE transaction per write command.

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Conflict {
        memory_id: String,
        expected: u64,
        actual: u64,
    },
    AlreadyExists(String),
    IdempotencyMismatch,
    NotFound,
    QueueFull,
    Timeout,
    Invalid(String),
    Internal(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Conflict {
                expected, actual, ..
            } => write!(
                f,
                "revision conflict: expected {expected}, current {actual}"
            ),
            StoreError::AlreadyExists(m) | StoreError::Invalid(m) | StoreError::Internal(m) => {
                write!(f, "{m}")
            }
            StoreError::IdempotencyMismatch => {
                write!(f, "idempotency key reused with a different request")
            }
            StoreError::NotFound => write!(f, "not found"),
            StoreError::QueueFull => write!(f, "write queue full"),
            StoreError::Timeout => write!(f, "timed out"),
        }
    }
}
impl std::error::Error for StoreError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryChange {
    /// New memory; `body` is revision 1.
    Create {
        memory_id: String,
        body: RevisionBody,
    },
    /// New revision of an existing memory; fails with `Conflict` unless the stored revision is
    /// exactly `expected_rev` at commit time.
    Update {
        memory_id: String,
        expected_rev: u64,
        op: ChangeOp,
        body: RevisionBody,
    },
}

/// One memory mutation = one commit. All index maintenance data is derived by the storage layer
/// from `body` (and the configured search normalisation); callers never touch indexes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCommit {
    pub workspace_id: String,
    pub principal_id: String,
    /// Scoped by (workspace, principal). `None` = no deduplication requested.
    pub idempotency_key: Option<String>,
    /// SHA-256 of the canonical request; a key reused with another digest is rejected.
    pub request_digest: String,
    pub message: String,
    pub now_us: i64,
    pub change: MemoryChange,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOutcome {
    pub record: MemoryRecord,
    pub commit: CommitInfo,
}

#[derive(Clone, Debug)]
// Each value crosses the writer queue exactly once; boxing variants would only add noise.
#[allow(clippy::large_enum_variant)]
pub enum WriteCommand {
    CreateWorkspace {
        id: String,
        name: String,
        created_by: String,
        now_us: i64,
    },
    CreateProject {
        workspace_id: String,
        id: String,
        name: String,
        created_by: String,
        now_us: i64,
    },
    CreatePrincipal {
        id: String,
        name: String,
        kind: PrincipalKind,
        is_admin: bool,
        token_sha256: String,
        now_us: i64,
    },
    SetGrant {
        workspace_id: String,
        principal_id: String,
        grant: Grant,
    },
    Memory(MemoryCommit),
}

#[derive(Clone, Debug)]
// Each value crosses the writer queue exactly once; boxing variants would only add noise.
#[allow(clippy::large_enum_variant)]
pub enum WriteOutcome {
    Workspace(Workspace),
    Project(Project),
    Principal(Principal),
    GrantSet,
    Memory {
        outcome: MemoryOutcome,
        replayed: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListQuery {
    pub project_id: Option<String>,
    pub status: Option<Status>,
    pub limit: usize,
    /// Keyset cursor: continue after this `(updated_at_us, memory_id)` (descending order).
    pub after: Option<(i64, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    pub bytes: u64,
    pub sha256: String,
    pub schema_version: u32,
}

pub trait Store: Send + Sync + 'static {
    fn authenticate(&self, token_sha256: &str) -> Result<Option<Principal>, StoreError>;
    fn workspace(&self, id: &str) -> Result<Option<Workspace>, StoreError>;
    fn grant(&self, principal_id: &str, workspace_id: &str) -> Result<Option<Grant>, StoreError>;
    /// Workspaces visible to the principal (all of them for a global administrator).
    fn list_workspaces(&self, principal: &Principal) -> Result<Vec<Workspace>, StoreError>;
    fn principal_exists(&self, principal_id: &str) -> Result<bool, StoreError>;
    fn project(&self, workspace_id: &str, project_id: &str) -> Result<Option<Project>, StoreError>;
    fn list_projects(&self, workspace_id: &str) -> Result<Vec<Project>, StoreError>;
    fn get_memory(
        &self,
        workspace_id: &str,
        memory_id: &str,
    ) -> Result<Option<MemoryRecord>, StoreError>;
    fn list_memories(
        &self,
        workspace_id: &str,
        q: &ListQuery,
    ) -> Result<Vec<MemoryRecord>, StoreError>;
    fn history(
        &self,
        workspace_id: &str,
        memory_id: &str,
    ) -> Result<Vec<RevisionEntry>, StoreError>;
    /// `fts_query` comes from `search::build_fts_query` (already scoped to the workspace).
    fn search(
        &self,
        workspace_id: &str,
        fts_query: &str,
        project_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<SearchHit>, StoreError>;
    /// Bounded, durable write: returns only after COMMIT.
    fn submit(&self, cmd: WriteCommand) -> Result<WriteOutcome, StoreError>;
    fn health(&self) -> Result<Health, StoreError>;
    fn status(&self) -> Result<StorageStatus, StoreError>;
    fn backup_to(&self, dest: &Path) -> Result<BackupInfo, StoreError>;
}
