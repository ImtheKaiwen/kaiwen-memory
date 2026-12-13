//! The M3 part of the storage port: event inbox, capture cursors, sessions, checkpoints, sharing
//! policy and context receipts. Every write command is atomic and durable like any other.

use crate::capture::Cursor;
use crate::context::{DeliveryState, Receipt, Snapshot};
use crate::event::*;
use crate::model::Principal;
use crate::operation::OperationContext;
use crate::store::{CommitRequest, StoreError};

#[derive(Clone, Debug)]
pub struct CursorAdvance {
    pub workspace_id: String,
    pub principal_id: String,
    pub source_key: String,
    /// The cursor the chunk was read from; a mismatch is a conflict (another reader advanced it).
    pub expected: Option<Cursor>,
    pub next: Cursor,
}

/// What the owner asks to have redacted. Only these records and what is directly linked to them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedactionRequest {
    /// Purge a session: its events and checkpoints, and the other sessions of its conversation.
    pub session_id: Option<String>,
    /// Client conversations to block, named by the owner: for sessions that recorded none.
    pub conversations: Vec<String>,
    pub memory_ids: Vec<String>,
    pub event_ids: Vec<String>,
    pub checkpoint_ids: Vec<String>,
    pub tags: Vec<String>,
}

/// The identifiers one redaction covers, as kept in the ledger: no content, names or digests.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RedactionSpec {
    pub sessions: Vec<String>,
    pub conversations: Vec<String>,
    pub memories: Vec<String>,
    pub events: Vec<String>,
    pub checkpoints: Vec<String>,
    /// `commit sequence/creation time` of each tag.
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedactionReport {
    pub dry_run: bool,
    pub redaction_id: Option<String>,
    /// Confirms exactly this plan; it stops matching when the records change.
    pub token: String,
    pub sessions: Vec<String>,
    pub events: u64,
    pub checkpoints: u64,
    pub memories: Vec<String>,
    pub commits: u64,
    pub operations: u64,
    pub tags: u64,
    /// Possibly derived, NOT redacted unless the owner names them.
    pub derived_memories: Vec<String>,
    pub candidate_events: Vec<String>,
    pub candidate_checkpoints: Vec<String>,
    /// Purged sessions with no recorded conversation and none named: their client conversation is
    /// NOT blocked and could be captured again.
    pub unidentified_sessions: Vec<String>,
    /// Memories resting on a redacted one: marked for review, text kept.
    pub dependents: Vec<String>,
}

/// A statement selected from a captured user message (ADR-0039). Not a memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryCandidate {
    pub workspace_id: String,
    pub id: String,
    pub event_id: String,
    pub session_id: String,
    pub principal_id: String,
    pub project_id: String,
    /// Byte range in the captured message.
    pub span_start: u64,
    pub span_end: u64,
    /// Exact source text, kept only while pending.
    pub text: Option<String>,
    pub kind: String,
    pub label: String,
    pub rule: String,
    pub generator: String,
    pub rules_version: String,
    /// `promote` or `review`.
    pub class: String,
    /// `pending`, `promoted`, `rejected`, `expired`, `duplicate` or `purged`.
    pub state: String,
    pub reason: Option<String>,
    pub memory_id: Option<String>,
    pub created_at_us: i64,
    pub expires_at_us: i64,
}

#[derive(Clone, Debug)]
pub struct CheckpointDraft {
    /// Per-workspace checkpoint quota.
    pub quota: u64,
    pub workspace_id: String,
    pub id: String,
    pub session_id: String,
    pub principal_id: String,
    pub trigger: CheckpointTrigger,
    pub privacy: Privacy,
    pub digest_sha256: String,
    pub body: CheckpointBody,
    pub now_us: i64,
    /// The logical operation that saves it, with the digest of its request (ADR-0052 B).
    pub operation: Option<(OperationContext, String)>,
}

/// What the compiler's decisions rested on besides the receipt itself. The writer compares it with
/// the present state in the very transaction that records the receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptBasis {
    /// The caller's permissions on the workspace.
    pub grant: crate::model::Grant,
    pub session_state: crate::event::SessionState,
    /// Redactions of the workspace applied before the first read of the compilation.
    pub redactions: u64,
}

/// A compiled package's receipt. Recorded only if the caller is still enabled with the same
/// permissions, the sharing policy has the receipt's revision, the session is still the caller's
/// in the same state and epoch, and no redaction was applied since; otherwise the store answers
/// `COMPILATION_STALE` and records nothing. The commit of this command is the linearization point
/// of a compilation's authorization.
#[derive(Clone, Debug)]
pub struct ReceiptSave {
    pub receipt: Receipt,
    pub basis: ReceiptBasis,
    /// Per-workspace receipt quota.
    pub quota: u64,
}

#[derive(Clone, Debug)]
// Each value crosses the writer queue exactly once; boxing variants would only add noise.
#[allow(clippy::large_enum_variant)]
pub enum M3Command {
    /// Insert events (duplicates by idempotency key are reported, a different payload under the
    /// same key fails the whole batch), apply session lifecycle effects of NEW events and advance
    /// the capture cursor, all in one transaction.
    AcceptEvents {
        events: Vec<EventRecord>,
        cursor: Option<CursorAdvance>,
        limits: EventLimits,
        /// The logical operation the (single) event is.
        operation: Option<OperationContext>,
    },
    /// accepted -> processing (attempts + 1), oldest first.
    ClaimEvents {
        workspace_id: Option<String>,
        limit: usize,
        now_us: i64,
    },
    /// processing -> processed, together with the memory commit, checkpoint, candidates and
    /// sharing labels it produced.
    FinishEvent {
        workspace_id: String,
        event_id: String,
        commit: Option<CommitRequest>,
        checkpoint: Option<CheckpointDraft>,
        candidates: Vec<MemoryCandidate>,
        /// `(memory id, label, labelled by)`.
        labels: Vec<(String, String, String)>,
        /// Pending candidates beyond this number are not kept.
        max_pending: u64,
        now_us: i64,
    },
    /// The owner's decision on a pending candidate: with a commit it is promoted, without one it
    /// takes `state`. Atomic with the commit.
    ResolveCandidate {
        workspace_id: String,
        id: String,
        state: &'static str,
        memory_id: Option<String>,
        commit: Option<CommitRequest>,
        now_us: i64,
    },
    TransitionEvent {
        workspace_id: String,
        event_id: String,
        from: EventState,
        to: EventState,
        reason: Option<String>,
        now_us: i64,
    },
    /// Crash recovery: processing -> accepted, or quarantined when attempts are exhausted.
    RecoverProcessing {
        max_attempts: u32,
        now_us: i64,
    },
    /// Retention: drop payloads of finished events older than the cut-off and mark idle sessions
    /// interrupted. Nothing quarantined or unfinished is touched.
    Maintain {
        purge_before_us: i64,
        idle_before_us: i64,
        now_us: i64,
    },
    /// Owner redaction; without `confirm` only a plan is made.
    Redact {
        workspace_id: String,
        request: RedactionRequest,
        confirm: Option<String>,
        by: String,
        now_us: i64,
    },
    CreateSession(Session, Option<String>, Quotas),
    /// Resume, end or reset the context of a session. Always bumps the session revision.
    UpdateSession {
        workspace_id: String,
        session_id: String,
        state: Option<SessionState>,
        new_epoch: bool,
        now_us: i64,
    },
    CreateCheckpoint(CheckpointDraft),
    /// The checkpoint a completed operation saved. Writes nothing.
    ReplayCheckpoint {
        workspace_id: String,
        principal_id: String,
        operation: OperationContext,
        request_digest: String,
    },
    SetPolicy {
        workspace_id: String,
        subject_kind: &'static str,
        subject: String,
        value: String,
        changed_by: String,
        now_us: i64,
    },
    /// The number is the per-workspace receipt quota.
    SaveReceipt(Box<ReceiptSave>),
    SetReceiptState {
        workspace_id: String,
        context_id: String,
        from: DeliveryState,
        to: DeliveryState,
    },
}

impl M3Command {
    /// The workspace the command names, if it names exactly one.
    pub fn workspace_hint(&self) -> Option<&str> {
        match self {
            M3Command::FinishEvent { workspace_id, .. }
            | M3Command::ResolveCandidate { workspace_id, .. }
            | M3Command::TransitionEvent { workspace_id, .. }
            | M3Command::Redact { workspace_id, .. }
            | M3Command::UpdateSession { workspace_id, .. }
            | M3Command::SetPolicy { workspace_id, .. }
            | M3Command::ReplayCheckpoint { workspace_id, .. }
            | M3Command::SetReceiptState { workspace_id, .. } => Some(workspace_id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum M3Outcome {
    /// `(event id, state, duplicate)` in submission order.
    Accepted(Vec<(String, EventState, bool)>),
    Claimed(Vec<EventRecord>),
    /// Commit sequence produced by processing, if any.
    Finished(Option<u64>),
    Count(u64),
    Redacted(RedactionReport),
    Session(Session),
    Checkpoint {
        checkpoint: Box<Checkpoint>,
        created: bool,
    },
    Policy(u64),
    Done,
}

#[derive(Clone, Debug, Default)]
pub struct SnapshotQuery {
    /// What may be ranked and delivered; applied before every limit.
    pub eligibility: crate::search::Eligibility,
    /// Query phrases; empty = no full-text search.
    pub fts: Vec<crate::search::Clause>,
    pub fts_limit: usize,
    /// `(exact, prefix)` clauses from `search::expansion_terms`.
    pub expansions: Vec<(crate::search::Clause, crate::search::Clause)>,
    /// Also include records of these kinds (bounded, newest first).
    pub kinds: Vec<crate::model::MemoryKind>,
    /// Always include these (a previous baseline or a checkpoint's references).
    pub ids: Vec<String>,
}

pub trait InboxReads {
    /// An enabled principal, or `None`.
    fn principal(&self, id: &str) -> Result<Option<Principal>, StoreError>;
    fn get_event(&self, ws: &str, id: &str) -> Result<Option<EventRecord>, StoreError>;
    fn list_events(
        &self,
        ws: &str,
        principal_id: Option<&str>,
        state: Option<EventState>,
        limit: usize,
    ) -> Result<Vec<EventRecord>, StoreError>;
    fn capture_cursor(
        &self,
        ws: &str,
        principal_id: &str,
        source_key: &str,
    ) -> Result<Option<Cursor>, StoreError>;
    fn get_session(&self, ws: &str, id: &str) -> Result<Option<Session>, StoreError>;
    fn list_sessions(
        &self,
        ws: &str,
        principal_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Session>, StoreError>;
    fn get_checkpoint(&self, ws: &str, id: &str) -> Result<Option<Checkpoint>, StoreError>;
    fn get_candidate(&self, ws: &str, id: &str) -> Result<Option<MemoryCandidate>, StoreError>;
    /// Whether this principal (in this session, if named) has a statement that is pending,
    /// rejected or expired, or a user message not yet processed.
    fn held_statements(
        &self,
        ws: &str,
        principal_id: &str,
        session_id: Option<&str>,
    ) -> Result<bool, StoreError>;
    /// Whether this idempotency key already completed a write.
    fn operation_recorded(
        &self,
        ws: &str,
        principal_id: &str,
        key: &str,
    ) -> Result<bool, StoreError>;
    /// Newest first.
    fn list_candidates(
        &self,
        ws: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryCandidate>, StoreError>;
    fn list_checkpoints(
        &self,
        ws: &str,
        session_id: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Checkpoint>, StoreError>;
    /// The newest checkpoint with one of these privacy labels, optionally skipping one task text.
    fn latest_checkpoint(
        &self,
        ws: &str,
        project_id: Option<&str>,
        privacy: &[Privacy],
        without_task: Option<&str>,
    ) -> Result<Option<Checkpoint>, StoreError>;
    /// The whole effective policy, every label included. For the owner's inspection: it reads the
    /// entire ledger. Authorization uses [`Self::sharing_routes`] and [`Self::sharing_label`].
    fn sharing_policy(&self, ws: &str) -> Result<SharingPolicy, StoreError>;
    /// The policy revision with its providers and bindings; `labels` is empty.
    fn sharing_routes(&self, ws: &str) -> Result<SharingPolicy, StoreError>;
    /// Revision of the policy rows that decide what an agent's new record may be labelled:
    /// providers, bindings and that principal's default label. Unlike the workspace revision it
    /// does not move when a record is labelled, so concurrent creations do not invalidate one
    /// another. Read BEFORE the decisions it guards; the writer compares it inside the commit.
    fn policy_gate(&self, ws: &str, principal_id: &str) -> Result<u64, StoreError>;
    /// The label of one record as of `revision`. The ledger is append-only, so the answer for a
    /// revision never changes. No row, or an unreadable one, is `local_only`.
    fn sharing_label(
        &self,
        ws: &str,
        memory_id: &str,
        revision: u64,
    ) -> Result<Privacy, StoreError>;
    fn get_receipt(&self, ws: &str, id: &str) -> Result<Option<Receipt>, StoreError>;
    /// Redactions applied to the workspace so far (a compilation's basis, see [`ReceiptBasis`]).
    fn redaction_count(&self, ws: &str) -> Result<u64, StoreError>;
    /// Candidates, their dependency closure, the sharing policy and the commit head, all read in
    /// ONE transaction.
    fn context_snapshot(&self, ws: &str, q: &SnapshotQuery) -> Result<Snapshot, StoreError>;
}
