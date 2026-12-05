//! Domain model. Independent of SQLite and HTTP.
//!
//! Relevance (a search score) is deliberately separate from trust (`verification`, `source_kind`).
//! An agent assertion never becomes verified automatically.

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

text_enum!(MemoryKind {
    Decision => "decision",
    Preference => "preference",
    Observation => "observation",
    Proposal => "proposal",
    VerifiedResult => "verified_result",
    Note => "note",
    Reference => "reference",
});

text_enum!(Status { Active => "active", Archived => "archived" });

// Verification is a trust state, never a ranking signal. `ToolVerified` is reserved for the
// evidence engine (M2) and is rejected by the M1 service.
text_enum!(Verification { Unverified => "unverified", UserConfirmed => "user_confirmed", ToolVerified => "tool_verified" });

text_enum!(SourceKind { User => "user", Agent => "agent" });

text_enum!(PrincipalKind { User => "user", Agent => "agent" });

text_enum!(ChangeOp { Create => "create", Update => "update", Archive => "archive", Revalidate => "revalidate", Revert => "revert" });

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub id: String,
    pub name: String,
    pub kind: PrincipalKind,
    /// Global administrator: may create workspaces and principals and run administration.
    pub is_admin: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub read: bool,
    pub write: bool,
    pub verify: bool,
    pub admin: bool,
}

impl Grant {
    pub const FULL: Grant = Grant {
        read: true,
        write: true,
        verify: true,
        admin: true,
    };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub created_by: String,
    pub created_at_us: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub workspace_id: String,
    pub id: String,
    pub name: String,
    pub created_by: String,
    pub created_at_us: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// `user_decision`, `transcript`, `file_hash`, `git_commit`, `test_artifact`, `url` or `other`.
    pub kind: String,
    pub reference: String,
    pub note: Option<String>,
}

pub const EVIDENCE_KINDS: [&str; 7] = [
    "user_decision",
    "transcript",
    "file_hash",
    "git_commit",
    "test_artifact",
    "url",
    "other",
];

/// The structured, versioned fields of one memory revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionBody {
    pub project_id: Option<String>,
    pub kind: MemoryKind,
    pub title: String,
    /// Original text, never normalised or rewritten.
    pub content: String,
    pub status: Status,
    pub importance: u8,
    pub pinned: bool,
    pub verification: Verification,
    pub source_kind: SourceKind,
    pub evidence: Vec<Evidence>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRecord {
    pub workspace_id: String,
    pub id: String,
    pub rev: u64,
    pub body: RevisionBody,
    /// Principal that authored the current revision.
    pub author: String,
    /// Kind of that principal. `body.source_kind` is who originally asserted the memory.
    pub author_kind: SourceKind,
    pub created_at_us: i64,
    pub updated_at_us: i64,
    /// Commit that produced the current revision.
    pub commit_id: String,
    pub content_sha256: String,
    /// Derived validity of the current state (never authored).
    #[serde(default = "default_validity")]
    pub validity: crate::validity::Validity,
    /// Active validity marks explaining a non-current validity.
    #[serde(default)]
    pub marks: Vec<crate::validity::ValidityMark>,
    /// Evidence bound to the current revision.
    #[serde(default)]
    pub evidence_summary: crate::validity::EvidenceSummary,
}

fn default_validity() -> crate::validity::Validity {
    crate::validity::Validity::Current
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitInfo {
    pub commit_id: String,
    pub workspace_id: String,
    /// Per-workspace linear sequence number (1, 2, 3, ...).
    pub seq: u64,
    pub parent_commit_id: Option<String>,
    pub author: String,
    pub message: String,
    pub created_at_us: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionEntry {
    pub rev: u64,
    pub op: ChangeOp,
    pub before_rev: Option<u64>,
    pub commit: CommitInfo,
    pub body: RevisionBody,
    /// Kind of the principal that authored this revision.
    pub author_kind: SourceKind,
    pub content_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub record: MemoryRecord,
    /// BM25 relevance (lower is better in SQLite's convention; exposed as a positive score).
    pub score: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub version: String,
    pub schema_version: u32,
    pub queue_capacity: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStatus {
    pub schema_version: u32,
    pub journal_mode: String,
    pub synchronous: String,
    pub foreign_keys: bool,
    pub integrity: String,
    pub database_bytes: u64,
    pub wal_bytes: u64,
    pub workspaces: u64,
    pub memories: u64,
    pub commits: u64,
    pub normalization: String,
}

/// Who asserted a memory and, if someone else, who wrote this revision of it. Says nothing about
/// verification.
pub fn attribution(origin: SourceKind, revision: SourceKind) -> String {
    let mut s = format!("by_{}", origin.as_str());
    if revision != origin {
        s.push_str(&format!(" revised_by_{}", revision.as_str()));
    }
    s
}
