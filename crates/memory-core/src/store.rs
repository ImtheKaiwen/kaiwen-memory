//! The storage port: everything the application service needs from persistence, expressed without
//! SQLite or HTTP. Atomicity, expected-revision enforcement and idempotency are guaranteed by the
//! implementation inside ONE transaction per write command.

use crate::deps::{DependencyLimits, Plan, Seed};
use crate::model::*;
use crate::validity::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Conflict {
        memory_id: String,
        expected: u64,
        actual: u64,
    },
    /// Structured refusal (see `ServiceError::Blocked`).
    Blocked {
        code: &'static str,
        message: String,
        items: Vec<String>,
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
            StoreError::Blocked { message, .. } => write!(f, "{message}"),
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewEvidence {
    pub id: String,
    pub memory_id: String,
    pub memory_rev: u64,
    pub kind: EvidenceKind,
    pub reference: String,
    pub digest_sha256: Option<String>,
    pub note: Option<String>,
    pub source_kind: SourceKind,
    /// Initial state decided by the service (asserted, integrity_checked or user_approved).
    pub state: EvidenceState,
    pub state_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRelation {
    pub id: String,
    pub kind: RelationKind,
    pub src: String,
    pub dst: String,
    /// The current revisions the service based its checks on; a mismatch inside the transaction
    /// is a conflict (the endpoints moved on).
    pub src_rev: u64,
    pub dst_rev: u64,
    /// Bind a dependency to `dst_rev` (revision-bound) instead of the identity of `dst`.
    pub bind_revision: bool,
}

/// One step of a commit. A commit applies its operations in order, then lets the dependency
/// engine add validity marks, all inside ONE transaction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommitOp {
    Memory(MemoryChange),
    AddEvidence(NewEvidence),
    SetEvidenceState {
        evidence_id: String,
        state: EvidenceState,
        note: Option<String>,
    },
    AddRelation(NewRelation),
    RemoveRelation {
        relation_id: String,
    },
}

/// One structured mutation = one commit. All index maintenance data is derived by the storage
/// layer from the revision bodies (and the configured search normalisation); callers never touch
/// indexes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitRequest {
    pub workspace_id: String,
    pub principal_id: String,
    /// Scoped by (workspace, principal). `None` = no deduplication requested.
    pub idempotency_key: Option<String>,
    /// SHA-256 of the canonical request; a key reused with another digest is rejected.
    pub request_digest: String,
    pub message: String,
    pub now_us: i64,
    pub ops: Vec<CommitOp>,
    /// Impact-preview token to re-validate inside the transaction (`STALE_PREVIEW` on mismatch).
    pub expect_impact: Option<String>,
    pub limits: DependencyLimits,
    /// Set for records an agent creates (ADR-0052). `None`: no label row is written.
    #[serde(default)]
    pub initial_label: Option<InitialLabel>,
    /// The logical operation this commit completes (ADR-0052 B): its consent and identity are
    /// checked, and its record written, in the commit's own transaction.
    #[serde(default)]
    pub operation: Option<crate::operation::OperationContext>,
}

/// The initial sharing label of the records a commit creates, decided by the writer INSIDE the
/// commit (ADR-0052, finding A). The label never exceeds `cap` (the restriction of the originating
/// operation) nor the creator's default at commit time; the ordering is
/// `local_only < trusted_agents < shareable`.
///
/// Checked inside the commit for an initial label: the principal is not revoked
/// (`PRINCIPAL_REVOKED`), still holds the write grant (and the read grant when `needs_read`)
/// (`AUTHORIZATION_CHANGED`), the destination still resolves when `needs_read`
/// (`SHARING_POLICY_UNKNOWN`), and `gate` is current (`POLICY_CHANGED`). Token expiry, token
/// rotation and adapter-side consent are NOT checked here: they are properties of the credential
/// or of the adapter, decided before dispatch.
///
/// `gate` is the revision of the policy rows the service's decision rested on (providers,
/// bindings and the creator's default, [`crate::inbox::InboxReads::policy_gate`]). If any of them
/// changed since, or the creator no longer holds the write grant, the commit is refused and
/// nothing is written (`POLICY_CHANGED`, `AUTHORIZATION_CHANGED`): stale input fails closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitialLabel {
    pub cap: crate::event::Privacy,
    pub gate: u64,
    /// The operation returns the record to its creator (`create_memory`): the read grant and a
    /// resolvable destination are then also checked at the write boundary. Durable events return
    /// nothing and are admitted under the authority their submitter has now (grant and not
    /// revoked), never under the expiry of the transport credential that carried them.
    #[serde(default)]
    pub needs_read: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitOutcome {
    pub commit: CommitInfo,
    /// The first memory changed by the commit (kept for results stored by M1).
    #[serde(default)]
    pub record: Option<MemoryRecord>,
    #[serde(default)]
    pub records: Vec<MemoryRecord>,
    #[serde(default)]
    pub evidence: Vec<EvidenceRecord>,
    #[serde(default)]
    pub relations: Vec<Relation>,
    #[serde(default)]
    pub validity: Vec<ValidityChange>,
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
    /// Replace a principal's token hash: the old token stops working immediately.
    RotateToken {
        principal_id: String,
        new_token_sha256: String,
        now_us: i64,
    },
    /// After this instant the token no longer authenticates. `None` removes the limit.
    SetTokenExpiry {
        principal_id: String,
        expires_at_us: Option<i64>,
    },
    /// The principal can no longer authenticate (its history stays).
    DisablePrincipal {
        principal_id: String,
        now_us: i64,
    },
    CreateTag {
        workspace_id: String,
        name: String,
        commit_seq: u64,
        created_by: String,
        message: String,
        now_us: i64,
    },
    Commit(CommitRequest),
    /// Events, sessions, checkpoints, policy and receipts (M3).
    M3(Box<crate::inbox::M3Command>),
    Index(Box<crate::index::IndexCommand>),
    Branch(crate::branch::BranchCommand),
    Consent(crate::operation::ConsentCommand),
}

impl WriteCommand {
    /// The workspace a command is about, when it names one. The store uses it to refuse an
    /// acknowledgement while that workspace's derived-data cleanup is unfinished; `None` means
    /// the command names no workspace.
    pub fn workspace_hint(&self) -> Option<&str> {
        match self {
            WriteCommand::CreateProject { workspace_id, .. }
            | WriteCommand::SetGrant { workspace_id, .. }
            | WriteCommand::CreateTag { workspace_id, .. } => Some(workspace_id),
            WriteCommand::Commit(c) => Some(&c.workspace_id),
            WriteCommand::M3(m) => m.workspace_hint(),
            WriteCommand::Index(i) => i.workspace_hint(),
            WriteCommand::Branch(b) => Some(b.workspace_id()),
            WriteCommand::Consent(c) => Some(c.workspace_id()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
// Each value crosses the writer queue exactly once; boxing variants would only add noise.
#[allow(clippy::large_enum_variant)]
pub enum WriteOutcome {
    M3(crate::inbox::M3Outcome),
    Index(crate::index::IndexOutcome),
    Branch(crate::branch::BranchOutcome),
    Consent(crate::operation::ConsentOutcome),
    Workspace(Workspace),
    Project(Project),
    Principal(Principal),
    GrantSet,
    Done,
    Tag(Tag),
    Commit {
        outcome: CommitOutcome,
        replayed: bool,
    },
}

/// Result of a read-only dependency evaluation.
#[derive(Clone, Debug)]
pub struct ImpactResult {
    pub plan: Plan,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListQuery {
    pub project_id: Option<String>,
    pub status: Option<Status>,
    pub validity: ValidityFilter,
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

pub trait Store:
    crate::inbox::InboxReads
    + crate::index::IndexStore
    + crate::operation::OperationReads
    + Send
    + Sync
    + 'static
{
    /// Fold the write-ahead log into the database and empty it. `false`: a reader kept it busy.
    fn truncate_wal(&self) -> Result<bool, StoreError>;
    /// Write the identifiers of every redaction beside the vault, so that a restore of an older
    /// backup can apply them again.
    fn write_purge_ledger(&self) -> Result<(), StoreError>;
    fn authenticate(&self, token_sha256: &str) -> Result<Option<Principal>, StoreError>;
    fn workspace(&self, id: &str) -> Result<Option<Workspace>, StoreError>;
    fn grant(&self, principal_id: &str, workspace_id: &str) -> Result<Option<Grant>, StoreError>;
    /// Workspaces visible to the principal (all of them for a global administrator).
    fn list_workspaces(&self, principal: &Principal) -> Result<Vec<Workspace>, StoreError>;
    fn principal_exists(&self, principal_id: &str) -> Result<bool, StoreError>;
    fn project(&self, workspace_id: &str, project_id: &str) -> Result<Option<Project>, StoreError>;
    fn list_projects(&self, workspace_id: &str) -> Result<Vec<Project>, StoreError>;
    /// Run `f` over one consistent read snapshot of the workspace.
    fn read_view(
        &self,
        workspace_id: &str,
        f: &mut dyn FnMut(&dyn crate::review::ReadView) -> Result<(), StoreError>,
    ) -> Result<(), StoreError>;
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
    /// BM25 over the eligible records only (ADR-0041), best first; equal scores newest commit
    /// first, then identifier. Also returns the sharing-policy revision of the read snapshot.
    fn search(
        &self,
        workspace_id: &str,
        clauses: &[crate::search::Clause],
        eligibility: &crate::search::Eligibility,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<SearchHit>, u64), StoreError>;
    /// Commit log, newest first; `memory_id` restricts to commits that touched that memory.
    fn list_commits(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        before_seq: Option<u64>,
        limit: usize,
    ) -> Result<Vec<CommitSummary>, StoreError>;
    /// WP-03: the workspace as of commit `seq` of `main`, in ONE read transaction (revisions,
    /// relations, validity marks, current redaction targets, the current sharing policy with
    /// every label). Refused (`TooLarge`) rather than cut when it exceeds `caps`.
    fn historical_snapshot(
        &self,
        workspace_id: &str,
        seq: u64,
        caps: &crate::history::HistoryCaps,
    ) -> Result<crate::history::HistoricalRead, StoreError>;
    /// BM25 of the index (same tokenizer, normalisation, column weights and formula) over
    /// exactly `docs` (`(id, title, content)`), the whole corpus as far as statistics go. Reads
    /// nothing from the vault.
    fn bm25_over(
        &self,
        workspace_id: &str,
        normalization: crate::search::Normalization,
        docs: &[(String, String, String)],
        clauses: &[crate::search::Clause],
    ) -> Result<std::collections::HashMap<String, f64>, StoreError>;
    /// Which of `ids` a redaction targets now.
    fn redaction_targets(
        &self,
        workspace_id: &str,
        ids: &[String],
    ) -> Result<std::collections::BTreeSet<String>, StoreError>;
    /// Every branch of a workspace, any state. The service filters by who may see them.
    /// One read of a branch for `principal_id`, in ONE read transaction: authorization (the same
    /// `NotFound` for an unknown and a hidden branch), the sharing policy and the data.
    fn branch_read(
        &self,
        workspace_id: &str,
        principal_id: &str,
        branch_id: &str,
        query: &crate::branch::BranchQuery,
    ) -> Result<crate::branch::BranchRead, StoreError>;
    /// The two parents of a commit of main made by a merge or a pick.
    fn merge_parents(
        &self,
        workspace_id: &str,
        main_seq: u64,
    ) -> Result<Option<crate::branch::MergeParents>, StoreError>;
    fn list_branches(&self, workspace_id: &str) -> Result<Vec<crate::branch::Branch>, StoreError>;
    fn get_branch(
        &self,
        workspace_id: &str,
        branch_id: &str,
    ) -> Result<Option<crate::branch::Branch>, StoreError>;
    /// Principals the owner granted the branch to (not its creator, not workspace admins).
    fn branch_grantees(
        &self,
        workspace_id: &str,
        branch_id: &str,
    ) -> Result<Vec<String>, StoreError>;
    fn get_commit(&self, workspace_id: &str, seq: u64)
    -> Result<Option<CommitSummary>, StoreError>;
    /// `head`, a sequence number, a commit id or a tag name -> commit sequence number.
    fn resolve_commit(
        &self,
        workspace_id: &str,
        reference: &str,
    ) -> Result<Option<u64>, StoreError>;
    fn list_evidence(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        rev: Option<u64>,
    ) -> Result<Vec<EvidenceRecord>, StoreError>;
    fn get_evidence(
        &self,
        workspace_id: &str,
        id: &str,
    ) -> Result<Option<EvidenceRecord>, StoreError>;
    fn list_relations(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        include_removed: bool,
    ) -> Result<Vec<Relation>, StoreError>;
    fn get_relation(&self, workspace_id: &str, id: &str) -> Result<Option<Relation>, StoreError>;
    /// Revision of a memory as of a commit sequence (`None`: it did not exist yet).
    fn memory_rev_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
    ) -> Result<Option<u64>, StoreError>;
    /// Whether the revision current at a commit sequence was archived.
    fn memory_archived_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
    ) -> Result<bool, StoreError>;
    /// The marks active on a memory as of a commit sequence (kind, trigger, path; no reason).
    fn memory_marks_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
    ) -> Result<Vec<crate::graph::AsOfMark>, StoreError>;
    /// One page of the relations touching a memory that existed at a commit sequence and match
    /// the scan's kinds and direction (applied BEFORE the limit), strictly after `after`, in
    /// `(kind, id)` order.
    fn relations_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
        scan: &crate::graph::EdgeScan,
        after: crate::graph::After,
        limit: usize,
    ) -> Result<Vec<crate::graph::AsOfEdge>, StoreError>;
    fn list_tags(&self, workspace_id: &str) -> Result<Vec<Tag>, StoreError>;
    /// Read-only dependency evaluation on a consistent snapshot (the Impact Analyzer).
    fn impact(
        &self,
        workspace_id: &str,
        seeds: &[Seed],
        limits: &DependencyLimits,
    ) -> Result<ImpactResult, StoreError>;
    /// Bounded, durable write: returns only after COMMIT.
    fn submit(&self, cmd: WriteCommand) -> Result<WriteOutcome, StoreError>;
    fn health(&self) -> Result<Health, StoreError>;
    fn status(&self) -> Result<StorageStatus, StoreError>;
    fn backup_to(&self, dest: &Path) -> Result<BackupInfo, StoreError>;
}
