//! The M3 part of the storage port: event inbox, capture cursors, sessions, checkpoints, sharing
//! policy and context receipts. Every write command is atomic and durable like any other.

use crate::capture::Cursor;
use crate::context::{DeliveryState, Receipt, Snapshot};
use crate::event::*;
use crate::model::Principal;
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub dry_run: bool,
    pub events: u64,
    pub checkpoints: u64,
    /// Memories citing events of the session. Their text is NOT removed.
    pub derived_memories: Vec<String>,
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
    },
    /// accepted -> processing (attempts + 1), oldest first.
    ClaimEvents {
        workspace_id: Option<String>,
        limit: usize,
        now_us: i64,
    },
    /// processing -> processed, together with the memory commit and checkpoint it produced.
    FinishEvent {
        workspace_id: String,
        event_id: String,
        commit: Option<CommitRequest>,
        checkpoint: Option<CheckpointDraft>,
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
    /// Owner purge of one session: event payloads and checkpoint text are destroyed, unprocessed
    /// events are rejected and nothing can be added to the session again. Memories are immutable
    /// and only reported.
    PurgeSession {
        workspace_id: String,
        session_id: String,
        by: String,
        dry_run: bool,
        now_us: i64,
    },
    CreateSession(Session, Quotas),
    /// Resume, end or reset the context of a session. Always bumps the session revision.
    UpdateSession {
        workspace_id: String,
        session_id: String,
        state: Option<SessionState>,
        new_epoch: bool,
        now_us: i64,
    },
    CreateCheckpoint(CheckpointDraft),
    SetPolicy {
        workspace_id: String,
        subject_kind: &'static str,
        subject: String,
        value: String,
        changed_by: String,
        now_us: i64,
    },
    /// The number is the per-workspace receipt quota.
    SaveReceipt(Box<Receipt>, u64),
    SetReceiptState {
        workspace_id: String,
        context_id: String,
        from: DeliveryState,
        to: DeliveryState,
    },
}

#[derive(Clone, Debug)]
pub enum M3Outcome {
    /// `(event id, state, duplicate)` in submission order.
    Accepted(Vec<(String, EventState, bool)>),
    Claimed(Vec<EventRecord>),
    /// Commit sequence produced by processing, if any.
    Finished(Option<u64>),
    Count(u64),
    Purged(PurgeReport),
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
    /// Safe FTS5 expression from `search::build_fts_query`.
    pub fts: Option<String>,
    pub fts_limit: usize,
    /// `(exact, prefix)` expressions from `search::expansion_terms`.
    pub expansions: Vec<(String, String)>,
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
    fn list_checkpoints(
        &self,
        ws: &str,
        session_id: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Checkpoint>, StoreError>;
    fn sharing_policy(&self, ws: &str) -> Result<SharingPolicy, StoreError>;
    fn get_receipt(&self, ws: &str, id: &str) -> Result<Option<Receipt>, StoreError>;
    /// Candidates, their dependency closure, the sharing policy and the commit head, all read in
    /// ONE transaction.
    fn context_snapshot(&self, ws: &str, q: &SnapshotQuery) -> Result<Snapshot, StoreError>;
}
