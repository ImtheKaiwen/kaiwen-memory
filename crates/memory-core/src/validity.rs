//! M2 domain types: validity, relations, evidence records, commit inspection.
//!
//! Three independent axes are never merged into one flag:
//! * lifecycle (`Status`: active/archived) and trust (`Verification` plus evidence states) are
//!   authored facts;
//! * validity (`Validity`) is DERIVED from active validity marks written by the dependency engine.
//!   The strongest mark wins: superseded > disputed > needs_review > current.

use crate::model::{ChangeOp, CommitInfo, SourceKind};
use serde::{Deserialize, Serialize};

macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn as_str(self) -> &'static str { match self { $($name::$variant => $text),+ } }
            pub fn parse(s: &str) -> Option<$name> { match s { $($text => Some($name::$variant),)+ _ => None } }
        }
    };
}

text_enum!(Validity { Current => "current", NeedsReview => "needs_review", Disputed => "disputed", Superseded => "superseded" });

text_enum!(RelationKind { RelatedTo => "related_to", DependsOn => "depends_on", DerivedFrom => "derived_from", Supports => "supports", Contradicts => "contradicts", Supersedes => "supersedes" });

impl RelationKind {
    /// Only these kinds are necessary dependencies: a change of the target can invalidate the source.
    pub fn is_dependency(self) -> bool {
        matches!(self, RelationKind::DependsOn | RelationKind::DerivedFrom)
    }
    /// Symmetric kinds are stored once with the smaller memory id as `src`.
    pub fn is_symmetric(self) -> bool {
        matches!(self, RelationKind::RelatedTo | RelationKind::Contradicts)
    }
}

text_enum!(EvidenceKind { UserDecision => "user_decision", AgentAssertion => "agent_assertion", ToolResult => "tool_result", TestResult => "test_result", FileContent => "file_content", GitCommit => "git_commit", ExternalSource => "external_source" });

// asserted: a reference was supplied, nothing was checked. integrity_checked: bytes supplied to the
// service hashed to the stated digest (proves equality of bytes, not truth). verified: an
// authorised verifier attested it. user_approved: a user approved this decision. rejected: terminal.
text_enum!(EvidenceState { Asserted => "asserted", IntegrityChecked => "integrity_checked", Verified => "verified", UserApproved => "user_approved", Rejected => "rejected" });

impl EvidenceKind {
    /// Kinds whose verification makes a memory `tool_verified` (derived, never stored).
    pub fn is_tool_evidence(self) -> bool {
        matches!(self, EvidenceKind::ToolResult | EvidenceKind::TestResult)
    }

    /// Accepts the M1 reference kinds as aliases.
    pub fn parse_alias(s: &str) -> Option<EvidenceKind> {
        EvidenceKind::parse(s).or(match s {
            "transcript" | "other" => Some(EvidenceKind::AgentAssertion),
            "file_hash" => Some(EvidenceKind::FileContent),
            "test_artifact" => Some(EvidenceKind::TestResult),
            "url" => Some(EvidenceKind::ExternalSource),
            _ => None,
        })
    }
}

impl EvidenceState {
    /// States an authorised party stood behind (as opposed to a bare reference or a hash match).
    pub fn is_relied_upon(self) -> bool {
        matches!(self, EvidenceState::Verified | EvidenceState::UserApproved)
    }
}

/// Which validities a read returns. Default is `Current`: valid current records only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ValidityFilter {
    #[default]
    Current,
    Only(Validity),
    Any,
}

impl ValidityFilter {
    pub fn parse(s: &str) -> Option<ValidityFilter> {
        match s {
            "current" => Some(ValidityFilter::Current),
            "any" => Some(ValidityFilter::Any),
            other => Validity::parse(other).map(ValidityFilter::Only),
        }
    }
    pub fn as_sql(self) -> Option<&'static str> {
        match self {
            ValidityFilter::Current => Some("current"),
            ValidityFilter::Only(v) => Some(v.as_str()),
            ValidityFilter::Any => None,
        }
    }
}

/// Why a memory is not plainly current (an active validity mark).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidityMark {
    pub id: String,
    pub kind: Validity,
    /// `support_changed`, `support_archived`, `support_superseded`, `support_disputed`,
    /// `support_needs_review`, `evidence_rejected`, `contradicted`, `superseded_by`.
    pub reason: String,
    pub trigger_memory_id: Option<String>,
    pub trigger_rev: Option<u64>,
    pub relation_id: Option<String>,
    pub depth: u32,
    /// Memory ids from the origin of the change to this memory.
    pub path: Vec<String>,
    pub created_at_us: i64,
}

/// Counts of the evidence bound to the CURRENT revision of a memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceSummary {
    pub total: u32,
    pub asserted: u32,
    pub integrity_checked: u32,
    pub verified: u32,
    pub user_approved: u32,
    pub rejected: u32,
    /// Derived: a verified `tool_result`/`test_result` is bound to the current revision.
    pub tool_verified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRecord {
    pub workspace_id: String,
    pub id: String,
    pub memory_id: String,
    pub memory_rev: u64,
    pub kind: EvidenceKind,
    pub reference: String,
    pub digest_sha256: Option<String>,
    pub note: Option<String>,
    /// Who supplied the reference.
    pub source_kind: SourceKind,
    pub author: String,
    pub created_at_us: i64,
    pub commit_id: String,
    pub state: EvidenceState,
    /// Who set the current state (verifier or approver), if anyone.
    pub state_by: Option<String>,
    pub state_at_us: Option<i64>,
    pub state_note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    pub workspace_id: String,
    pub id: String,
    pub kind: RelationKind,
    pub src: String,
    pub dst: String,
    /// Revision of `dst` this dependency was made against (`None` = identity-level).
    pub bound_rev: Option<u64>,
    pub created_by: String,
    pub created_at_us: i64,
    pub created_commit_id: String,
    pub removed_commit_id: Option<String>,
    pub removed_by: Option<String>,
    pub removed_at_us: Option<i64>,
}

/// One validity transition caused by a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidityChange {
    pub memory_id: String,
    pub from: Validity,
    pub to: Validity,
    pub reason: String,
    pub mark_id: Option<String>,
    pub depth: u32,
    pub path: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitChange {
    pub memory_id: String,
    pub op: ChangeOp,
    pub before_rev: Option<u64>,
    pub after_rev: u64,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitEvent {
    /// `evidence_added`, `evidence_state`, `relation_added`, `relation_removed`,
    /// `validity_marked`, `validity_cleared`.
    pub kind: String,
    pub ref_id: String,
    pub memory_id: Option<String>,
    pub detail: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSummary {
    pub commit: CommitInfo,
    pub changes: Vec<CommitChange>,
    pub events: Vec<CommitEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub commit_id: String,
    pub commit_seq: u64,
    pub created_by: String,
    pub created_at_us: i64,
    pub message: String,
}
