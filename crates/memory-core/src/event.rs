//! The canonical event protocol (ADR-0013), sessions, checkpoints and the sharing policy: domain
//! types only. Everything a client sends here is untrusted DATA: it never carries authority.

use serde::{Deserialize, Serialize};

pub const PROTOCOL: &str = "kaiwen.event/0.1";
pub const MAX_EVENT_PAYLOAD_BYTES: usize = 64 * 1024;
pub const MAX_CANDIDATES: usize = 20;
/// Task text of every automatic checkpoint. It marks it as a recovery point, not a summary.
pub const RECOVERY_CHECKPOINT_TASK: &str =
    "Automatic recovery checkpoint: not a summary of progress";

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

text_enum!(EventType {
    SessionStarted => "SESSION_STARTED",
    SessionResumed => "SESSION_RESUMED",
    UserMessageCaptured => "USER_MESSAGE_CAPTURED",
    AssistantMessageCaptured => "ASSISTANT_MESSAGE_CAPTURED",
    ToolResultCaptured => "TOOL_RESULT_CAPTURED",
    CheckpointRequested => "CHECKPOINT_REQUESTED",
    ContextCompactionStarted => "CONTEXT_COMPACTION_STARTED",
    ContextCompactionCompleted => "CONTEXT_COMPACTION_COMPLETED",
    SessionEnded => "SESSION_ENDED",
});

// accepted -> processing -> processed | quarantined; processing -> accepted (retry or crash
// recovery); quarantined -> accepted (operator retry) | rejected (operator discard).
// processed and rejected are terminal.
text_enum!(EventState {
    Accepted => "accepted",
    Processing => "processing",
    Processed => "processed",
    Quarantined => "quarantined",
    Rejected => "rejected",
});

// Ordered from most to least restrictive. Captured data defaults to LocalOnly.
text_enum!(Privacy {
    LocalOnly => "local_only",
    TrustedAgents => "trusted_agents",
    Shareable => "shareable",
});

impl Privacy {
    pub fn rank(self) -> u8 {
        match self {
            Privacy::LocalOnly => 0,
            Privacy::TrustedAgents => 1,
            Privacy::Shareable => 2,
        }
    }
}

text_enum!(SessionState { Active => "active", Completed => "completed", Interrupted => "interrupted" });

text_enum!(CheckpointTrigger {
    Manual => "manual",
    StateChange => "state_change",
    TaskCompletion => "task_completion",
    Periodic => "periodic",
    Compaction => "compaction",
    SessionEnd => "session_end",
    // saved by an agent on its own account: never an explicit user request
    AgentInitiated => "agent",
});

/// One event as stored. `principal_id` and `workspace_id` come from authentication and the URL,
/// never from the client body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventRecord {
    pub workspace_id: String,
    pub id: String,
    pub principal_id: String,
    pub project_id: Option<String>,
    pub session_id: Option<String>,
    pub protocol: String,
    pub event_type: EventType,
    pub client_type: String,
    pub client_version: Option<String>,
    pub event_ts: String,
    pub ingested_at_us: i64,
    pub source_kind: String,
    pub source_ref: String,
    pub source_offset: Option<u64>,
    pub privacy: Privacy,
    pub idempotency_key: String,
    pub payload_sha256: String,
    /// `None` after retention purged it.
    pub payload: Option<serde_json::Value>,
    pub state: EventState,
    pub attempts: u32,
    pub reason: Option<String>,
    pub processed_commit_seq: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventLimits {
    /// Unfinished (accepted/processing/quarantined) events per principal and workspace.
    pub max_pending_per_principal: u64,
    /// Events holding a payload, per workspace.
    pub max_retained_per_workspace: u64,
    pub max_attempts: u32,
    pub retention_days: u32,
}

impl Default for EventLimits {
    fn default() -> Self {
        Self {
            max_pending_per_principal: 2_000,
            max_retained_per_workspace: 50_000,
            max_attempts: 3,
            retention_days: 30,
        }
    }
}

/// Upper bounds on stored operational records. Reaching one REFUSES new work; nothing already
/// acknowledged is ever deleted to make room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quotas {
    pub max_active_sessions_per_principal: u64,
    pub max_sessions_per_workspace: u64,
    pub max_checkpoints_per_workspace: u64,
    pub max_receipts_per_workspace: u64,
}

impl Default for Quotas {
    fn default() -> Self {
        Self {
            max_active_sessions_per_principal: 200,
            max_sessions_per_workspace: 10_000,
            max_checkpoints_per_workspace: 20_000,
            max_receipts_per_workspace: 100_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub workspace_id: String,
    pub id: String,
    pub principal_id: String,
    pub project_id: Option<String>,
    pub client_type: String,
    pub state: SessionState,
    pub revision: u64,
    /// Context epoch: bumped on compaction, resume and explicit reset.
    pub epoch: u64,
    pub unsaved_events: u64,
    pub checkpoint_requested: bool,
    pub created_at_us: i64,
    pub last_activity_us: i64,
}

impl Session {
    /// A hint to the agent. Automatic checkpoints never summarise anything.
    pub fn checkpoint_recommended(&self, every: u64) -> bool {
        self.checkpoint_requested || (every > 0 && self.unsaved_events >= every)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRef {
    pub memory_id: String,
    pub rev: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointBody {
    pub task: String,
    pub completed: Vec<String>,
    pub remaining: Vec<String>,
    pub decisions: Vec<MemoryRef>,
    pub blockers: Vec<String>,
    pub evidence: Vec<String>,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
    pub next_action: Option<String>,
    /// Every memory revision the summary names, found by the service. Absent in older records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<MemoryRef>,
}

impl CheckpointBody {
    pub fn is_recovery(&self) -> bool {
        self.task == RECOVERY_CHECKPOINT_TASK
    }

    /// `(memory id, revision if written as `id@n`)` for every id named in the free text.
    pub fn named_in_text(&self) -> Vec<(String, Option<u64>)> {
        let lists = [
            &self.completed,
            &self.remaining,
            &self.blockers,
            &self.evidence,
        ];
        std::iter::once(&self.task)
            .chain(lists.into_iter().flatten())
            .chain(self.next_action.iter())
            .flat_map(|s| memory_mentions(s))
            .collect()
    }
}

fn memory_mentions(text: &str) -> Vec<(String, Option<u64>)> {
    text.match_indices("mem_")
        .filter_map(|(at, _)| {
            let rest = &text[at + 4..];
            let hex = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
            (hex == 32).then(|| {
                let rev = rest[32..].strip_prefix('@').and_then(|r| {
                    let digits = r.bytes().take_while(u8::is_ascii_digit).count();
                    r[..digits].parse().ok()
                });
                (text[at..at + 36].to_string(), rev)
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub workspace_id: String,
    pub id: String,
    pub session_id: String,
    pub principal_id: String,
    pub project_id: Option<String>,
    pub number: u64,
    pub session_revision: u64,
    /// Workspace commit head when the checkpoint was taken (0 = no commits yet).
    pub memory_commit_seq: u64,
    pub trigger: CheckpointTrigger,
    pub privacy: Privacy,
    pub digest_sha256: String,
    pub body: CheckpointBody,
    pub created_at_us: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyEntry {
    pub rev: u64,
    /// `provider` (name -> trusted|external), `binding` (principal -> local|provider name) or
    /// `label` (memory id -> privacy).
    pub subject_kind: String,
    pub subject: String,
    pub value: String,
    pub changed_by: String,
    pub changed_at_us: i64,
}

/// The effective sharing policy of a workspace. Everything unknown is the most restrictive value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharingPolicy {
    pub revision: u64,
    pub providers: std::collections::BTreeMap<String, String>,
    pub bindings: std::collections::BTreeMap<String, String>,
    pub labels: std::collections::BTreeMap<String, Privacy>,
}

impl SharingPolicy {
    pub fn label(&self, memory_id: &str) -> Privacy {
        self.labels
            .get(memory_id)
            .copied()
            .unwrap_or(Privacy::LocalOnly)
    }
}
