//! M5-I (ADR-0054): branches. A branch is a named, private position on the main history (its
//! immutable base) plus an overlay of its own commits, revisions and relations. Identity, base and
//! creator never change; history only grows; the state only moves forward. Main never sees any of
//! it before a merge.

use crate::deps::DependencyLimits;
use crate::event::{Privacy, SharingPolicy};
use crate::history::{HistoricalRead, HistoryCaps};
use crate::merge::{Decision, MergePlan};
use crate::model::{ChangeOp, Grant, MemoryRecord, RevisionBody, RevisionEntry};
use crate::store::{CommitOutcome, NewRelation};
use crate::validity::Relation;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchState {
    Open,
    Merged,
    Abandoned,
}

impl BranchState {
    pub fn as_str(self) -> &'static str {
        match self {
            BranchState::Open => "open",
            BranchState::Merged => "merged",
            BranchState::Abandoned => "abandoned",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "open" => BranchState::Open,
            "merged" => BranchState::Merged,
            "abandoned" => BranchState::Abandoned,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub workspace_id: String,
    pub id: String,
    pub name: String,
    /// The main commit this branch forked from. Immutable.
    pub base_seq: u64,
    pub created_by: String,
    pub created_at_us: i64,
    pub state: BranchState,
    pub abandoned_at_us: Option<i64>,
    /// The branch's last commit; 0 = none, the branch equals its base.
    pub head_seq: u64,
    pub merged_at_us: Option<i64>,
}

/// Open branches one principal may hold (a defensive bound; it reveals nothing about others).
pub const MAX_OPEN_PER_CREATOR: u64 = 64;

/// One change of a branch commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BranchOp {
    Create {
        memory_id: String,
        body: RevisionBody,
    },
    Update {
        memory_id: String,
        /// The revision the caller saw ON THE BRANCH.
        expected_rev: u64,
        op: ChangeOp,
        body: RevisionBody,
    },
    AddRelation(NewRelation),
    RemoveRelation {
        relation_id: String,
    },
}

#[derive(Clone, Debug)]
pub struct BranchCommitRequest {
    pub workspace_id: String,
    pub branch_id: String,
    pub principal_id: String,
    /// The permissions the service decided with; the writer refuses the commit if they changed.
    pub grant: Grant,
    pub idempotency_key: Option<String>,
    pub request_digest: String,
    pub message: String,
    pub now_us: i64,
    pub op: BranchOp,
    /// Upper bound of the label of a created record (a held conversation: `local_only`).
    pub label_cap: Privacy,
    pub limits: DependencyLimits,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchCommitInfo {
    pub branch_id: String,
    pub seq: u64,
    pub commit_id: String,
    pub author: String,
    pub message: String,
    pub created_at_us: i64,
}

/// A record as the branch shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchRecord {
    pub record: MemoryRecord,
    /// The most restrictive of its current main label and the labels its branch text was written
    /// under.
    pub label: Privacy,
    /// The branch changed (or created) it; otherwise it is the base revision.
    pub on_branch: bool,
    /// Redacted: the text is a marker and the record takes no further change.
    pub redacted: bool,
    /// Every mark that makes it not current, for the reader's own view of its validity.
    pub marks: Vec<crate::graph::AsOfMark>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchCommitEntry {
    pub commit: BranchCommitInfo,
    /// `(memory, before, after)` revisions on the branch.
    pub changes: Vec<(String, Option<u64>, u64)>,
    pub relations_added: Vec<Relation>,
    pub relations_removed: Vec<String>,
    /// Every record it touches, with its label: a reader must be allowed to see all of them.
    pub touched: Vec<(String, Privacy)>,
}

/// Permanent record of a commit of main that has two parents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeParents {
    pub main_seq: u64,
    pub main_commit_id: String,
    /// `merge` or `cherry_pick`.
    pub kind: String,
    pub main_parent_seq: u64,
    pub main_parent_commit_id: Option<String>,
    pub branch_id: String,
    pub branch_seq: u64,
    pub branch_commit_id: String,
    pub base_seq: u64,
    pub applied_by: String,
    pub applied_at_us: i64,
}

/// What to read of a branch. `at`: a branch commit; `None` is the branch head.
#[derive(Clone, Debug)]
pub enum BranchQuery {
    Info,
    Record {
        memory_id: String,
        at: Option<u64>,
    },
    Snapshot {
        at: Option<u64>,
        caps: HistoryCaps,
    },
    Revisions {
        memory_id: String,
    },
    Commits {
        before: Option<u64>,
        limit: usize,
    },
    Commit {
        seq: u64,
    },
    /// A commit id or number of the branch.
    Resolve {
        reference: String,
    },
    Plan {
        pick: Option<u64>,
    },
}

#[derive(Clone, Debug)]
pub enum BranchData {
    Info,
    Record(Option<Box<BranchRecord>>),
    Snapshot(HistoricalRead),
    /// Revisions of the base, then the branch's own, oldest first; how many are of the base (their
    /// commits are commits of main); and the current label.
    Revisions(Vec<RevisionEntry>, usize, Privacy),
    Commits(Vec<BranchCommitEntry>),
    Resolved(Option<u64>),
    Plan(Box<MergePlan>),
}

/// Everything of ONE read transaction: the caller was authorized in it, and the policy is the one
/// its answer must be disclosed under.
#[derive(Clone, Debug)]
pub struct BranchRead {
    pub branch: Branch,
    /// The caller is a human administrator of the workspace.
    pub maintainer: bool,
    /// Providers, bindings and revision (labels come with the data).
    pub policy: SharingPolicy,
    pub data: BranchData,
}

/// Provisional retention of an abandoned branch (maintainer decision 2026-12-11). Expiry is NOT
/// a purge authority: nothing is deleted physically or automatically.
pub const ABANDONED_RETENTION_DAYS: u32 = 90;

/// Every command names the principal it acts for: the writer authorizes it again inside the
/// transaction, against the principal, workspace grant, branch access and branch state it finds.
#[derive(Clone, Debug)]
pub enum BranchCommand {
    Create {
        workspace_id: String,
        id: String,
        name: String,
        created_by: String,
        /// A commit of main; `None`: the head, read INSIDE the transaction.
        base_seq: Option<u64>,
        now_us: i64,
    },
    Grant {
        workspace_id: String,
        branch_id: String,
        principal_id: String,
        granted_by: String,
        now_us: i64,
    },
    Revoke {
        workspace_id: String,
        branch_id: String,
        principal_id: String,
        by: String,
    },
    Abandon {
        workspace_id: String,
        branch_id: String,
        by: String,
        now_us: i64,
    },
    Commit(Box<BranchCommitRequest>),
    /// Record the conflicts of the present plan in the inbox.
    RecordConflicts {
        workspace_id: String,
        branch_id: String,
        by: String,
        pick: Option<u64>,
        now_us: i64,
    },
    Decide {
        workspace_id: String,
        branch_id: String,
        by: String,
        pick: Option<u64>,
        conflict_id: String,
        /// What the decider saw; another basis is refused (`STALE_CONFLICT`).
        basis: String,
        decision: Decision,
        now_us: i64,
    },
    /// Apply the plan `token` identifies to main, as one commit with two parents.
    Merge {
        workspace_id: String,
        branch_id: String,
        by: String,
        pick: Option<u64>,
        token: String,
        idempotency_key: Option<String>,
        request_digest: String,
        message: String,
        limits: DependencyLimits,
        /// The service could not validate what `token` names: only a finished request may be
        /// answered, nothing new applied.
        replay_only: bool,
        now_us: i64,
    },
}

impl BranchCommand {
    pub fn workspace_id(&self) -> &str {
        match self {
            BranchCommand::Create { workspace_id, .. }
            | BranchCommand::Grant { workspace_id, .. }
            | BranchCommand::Revoke { workspace_id, .. }
            | BranchCommand::Abandon { workspace_id, .. }
            | BranchCommand::RecordConflicts { workspace_id, .. }
            | BranchCommand::Decide { workspace_id, .. }
            | BranchCommand::Merge { workspace_id, .. } => workspace_id,
            BranchCommand::Commit(r) => &r.workspace_id,
        }
    }
    /// Stores or answers with record content (it waits for an owed redaction).
    pub fn carries_content(&self) -> bool {
        matches!(
            self,
            BranchCommand::Commit(_)
                | BranchCommand::RecordConflicts { .. }
                | BranchCommand::Decide { .. }
                | BranchCommand::Merge { .. }
        )
    }
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum BranchOutcome {
    Branch(Branch),
    Done,
    Committed {
        commit: BranchCommitInfo,
        memory_id: Option<String>,
        relation_id: Option<String>,
        replayed: bool,
    },
    Merged {
        parents: MergeParents,
        /// `None` for a replayed request.
        commit: Option<CommitOutcome>,
        replayed: bool,
    },
}
