//! Request/response types and errors of the experimental store.

use sha2::{Digest, Sha256};
use std::fmt;

pub const MAX_ID_LEN: usize = 128;
pub const MAX_CONTENT_BYTES: usize = 64 * 1024;
pub const MAX_BATCH: usize = 1000;

/// One object change inside a commit request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub memory_id: String,
    /// `None` = create (must not exist). `Some(n)` = update, requires current revision == n.
    pub expected_rev: Option<u64>,
    pub content: String,
}

/// A commit request: the unit of atomicity and idempotency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteRequest {
    pub principal: String,
    pub idempotency_key: String,
    pub workspace: String,
    pub author: String,
    pub message: String,
    pub changes: Vec<Change>,
}

impl WriteRequest {
    /// SHA-256 over a length-prefixed canonical encoding of everything except the
    /// `(principal, idempotency_key)` pair that identifies the operation.
    pub fn digest(&self) -> String {
        fn field(h: &mut Sha256, bytes: &[u8]) {
            h.update((bytes.len() as u64).to_le_bytes());
            h.update(bytes);
        }
        let mut h = Sha256::new();
        field(&mut h, self.workspace.as_bytes());
        field(&mut h, self.author.as_bytes());
        field(&mut h, self.message.as_bytes());
        h.update((self.changes.len() as u64).to_le_bytes());
        for c in &self.changes {
            field(&mut h, c.memory_id.as_bytes());
            match c.expected_rev {
                None => h.update([0u8]),
                Some(r) => {
                    h.update([1u8]);
                    h.update(r.to_le_bytes());
                }
            }
            field(&mut h, c.content.as_bytes());
        }
        hex(&h.finalize())
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        let bad = |m: &str| Err(StoreError::InvalidRequest(m.to_string()));
        let ok_id = |s: &str| {
            !s.is_empty()
                && s.len() <= MAX_ID_LEN
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
        };
        if !ok_id(&self.principal) {
            return bad("invalid principal");
        }
        if !ok_id(&self.idempotency_key) {
            return bad("invalid idempotency key");
        }
        if !ok_id(&self.workspace) {
            return bad("invalid workspace");
        }
        if self.author.is_empty() || self.author.len() > MAX_ID_LEN {
            return bad("invalid author");
        }
        if self.message.len() > 1024 {
            return bad("message too long");
        }
        if self.changes.is_empty() || self.changes.len() > MAX_BATCH {
            return bad("change count out of bounds");
        }
        let mut seen = std::collections::HashSet::new();
        for c in &self.changes {
            if !ok_id(&c.memory_id) {
                return bad("invalid memory id");
            }
            if c.content.len() > MAX_CONTENT_BYTES {
                return bad("content too large");
            }
            if !seen.insert(c.memory_id.as_str()) {
                return bad("duplicate memory id in request");
            }
        }
        Ok(())
    }
}

pub fn hex(bytes: &[u8]) -> String {
    use fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/// Result of a committed (or replayed) request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub commit_seq: u64,
    /// `(memory_id, new_revision)` in request order.
    pub revisions: Vec<(String, u64)>,
    /// True when this is the stored result of an earlier identical request.
    pub replayed: bool,
    /// Writer-side phase timings (None for replayed receipts).
    pub timing: Option<Timing>,
}

/// Where the time of one acknowledged write went (microseconds). `begin`, `exec`, `commit`
/// and `group_size` describe the SQLite transaction the request was part of (shared by all
/// requests of a group); `queue_wait` is per request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// Enqueue until the writer started the transaction containing this request.
    pub queue_wait_us: u64,
    /// `BEGIN IMMEDIATE` (acquiring the write lock).
    pub begin_us: u64,
    /// Applying every request of the group (statements, constraints, triggers).
    pub exec_us: u64,
    /// `COMMIT`: WAL append, fsync (`synchronous=FULL`) and any automatic checkpoint.
    pub commit_us: u64,
    pub group_size: u32,
}

/// Points at which a failure can be injected inside the write transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FaultPoint {
    /// Error after the commit row is inserted.
    AfterCommitRow = 1,
    /// Error after revision rows are inserted.
    AfterRevisions = 2,
    /// Error after commit_changes rows are inserted.
    AfterChanges = 3,
    /// Error after the current-state projection is updated.
    AfterProjection = 4,
    /// Error after the operation (idempotency) record is inserted.
    AfterOperation = 5,
    /// Process exits (no cleanup) with everything written but not committed.
    CrashBeforeCommit = 6,
    /// Process exits right after the durable COMMIT, before any acknowledgement.
    CrashAfterCommit = 7,
}

impl FaultPoint {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::AfterCommitRow,
            2 => Self::AfterRevisions,
            3 => Self::AfterChanges,
            4 => Self::AfterProjection,
            5 => Self::AfterOperation,
            6 => Self::CrashBeforeCommit,
            7 => Self::CrashAfterCommit,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// Stale or inconsistent expected revision. Nothing was written.
    Conflict {
        memory_id: String,
        expected: Option<u64>,
        actual: Option<u64>,
    },
    /// Same (principal, key) reused with a different payload.
    IdempotencyMismatch,
    /// Update attempted in a different workspace than the record's.
    ScopeMismatch {
        memory_id: String,
    },
    InvalidRequest(String),
    /// Bounded intake queue is full; request was NOT admitted. Retry with backoff.
    QueueFull,
    /// Could not be admitted before the deadline; request was NOT admitted.
    EnqueueTimeout,
    /// Admitted but no acknowledgement within the deadline. Outcome UNKNOWN: retry with
    /// the same idempotency key.
    AckTimeout,
    WriterStopped,
    Injected(FaultPoint),
    Busy,
    Sqlite(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode;
        if let rusqlite::Error::SqliteFailure(f, _) = &e
            && matches!(f.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
        {
            return StoreError::Busy;
        }
        StoreError::Sqlite(e.to_string())
    }
}
