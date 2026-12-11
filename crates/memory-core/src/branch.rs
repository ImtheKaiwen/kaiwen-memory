//! M5-I foundation (ADR-0054, Proposed): branch identity, access and lifecycle. A branch here is
//! a named, private, immutable-base position on the main history; it holds no records yet.
//! Identity, base and creator never change; the state only moves forward.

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
}

/// Provisional retention of an abandoned branch (maintainer decision 2026-12-11). Expiry is NOT
/// a purge authority: nothing is deleted physically or automatically.
pub const ABANDONED_RETENTION_DAYS: u32 = 90;

#[derive(Clone, Debug)]
pub enum BranchCommand {
    /// `base_seq` is read by the writer from the workspace head INSIDE the transaction.
    Create {
        workspace_id: String,
        id: String,
        name: String,
        created_by: String,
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
    },
    Abandon {
        workspace_id: String,
        branch_id: String,
        now_us: i64,
    },
}

#[derive(Clone, Debug)]
pub enum BranchOutcome {
    Branch(Branch),
    Done,
    /// The branch does not exist, or is not open for this change.
    Refused,
}
