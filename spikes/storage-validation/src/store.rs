//! Single-writer / multi-reader SQLite store (experimental).
//!
//! * One dedicated OS thread owns the only write connection (never a Tokio worker).
//! * Intake is a bounded `sync_channel`; a full queue is reported, never dropped.
//! * The writer drains up to `group_max` queued requests into ONE SQLite transaction
//!   (group commit). Each request runs in its own SAVEPOINT, so a conflicting request is
//!   rolled back alone and every request keeps its own commit row and idempotency record.
//!   Acknowledgements are sent only after the outer transaction COMMIT succeeded.
//! * Readers are independent read-only connections (one per client thread).

use crate::model::{FaultPoint, Receipt, StoreError, Timing, WriteRequest, sha256_hex};
use crate::schema::{SCHEMA_V1, SCHEMA_VERSION};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct StoreConfig {
    pub queue_capacity: usize,
    /// Max requests folded into one SQLite transaction. 1 = no group commit.
    pub group_max: usize,
    pub busy_timeout: Duration,
    /// Test hook: sleep this long before each writer transaction (simulates a slow disk).
    pub writer_delay: Duration,
    /// Permit paths that look like cloud-synchronised folders. Default false.
    pub allow_synced_dir: bool,
    /// SQLite `synchronous` for the writer. MUST stay "FULL" outside diagnostics.
    pub synchronous: &'static str,
}

impl Default for StoreConfig {
    fn default() -> Self {
        Self {
            queue_capacity: 256,
            group_max: 32,
            busy_timeout: Duration::from_millis(5000),
            writer_delay: Duration::ZERO,
            allow_synced_dir: false,
            synchronous: "FULL",
        }
    }
}

/// Heuristic guard: a live SQLite/WAL database must not sit inside a file-sync folder.
pub fn looks_synchronised(path: &Path) -> Option<String> {
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy().to_ascii_lowercase();
        if s.starts_with("onedrive")
            || s == "dropbox"
            || s.starts_with("google drive")
            || s == "googledrive"
            || s == "icloud drive"
            || s == "iclouddrive"
        {
            return Some(comp.as_os_str().to_string_lossy().into_owned());
        }
    }
    None
}

/// Runtime-settable fault injection (one-shot for error faults).
#[derive(Clone, Default)]
pub struct Faults(Arc<AtomicU8>);

impl Faults {
    pub fn set(&self, p: Option<FaultPoint>) {
        self.0.store(p.map_or(0, |p| p as u8), Ordering::SeqCst);
    }
    fn peek(&self) -> Option<FaultPoint> {
        FaultPoint::from_u8(self.0.load(Ordering::SeqCst))
    }
    /// Error-type fault: consume it and fail the current request.
    fn hit(&self, p: FaultPoint) -> Result<(), StoreError> {
        if self.peek() == Some(p) {
            self.0.store(0, Ordering::SeqCst);
            return Err(StoreError::Injected(p));
        }
        Ok(())
    }
    /// Crash-type fault: terminate the process without any cleanup.
    fn crash_if(&self, p: FaultPoint, exit_code: i32) {
        if self.peek() == Some(p) {
            std::process::exit(exit_code);
        }
    }
}

pub const CRASH_BEFORE_COMMIT_EXIT: i32 = 86;
pub const CRASH_AFTER_COMMIT_EXIT: i32 = 87;

fn now_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0)
}

fn apply_pragmas(conn: &Connection, cfg: &StoreConfig, read_only: bool) -> Result<(), StoreError> {
    conn.busy_timeout(cfg.busy_timeout)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "trusted_schema", "OFF")?;
    if read_only {
        conn.pragma_update(None, "query_only", "ON")?;
    } else {
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Sqlite(format!(
                "journal_mode is {mode}, expected wal"
            )));
        }
        conn.pragma_update(None, "synchronous", cfg.synchronous)?;
    }
    Ok(())
}

fn open_writer_conn(path: &Path, cfg: &StoreConfig) -> Result<Connection, StoreError> {
    if !cfg.allow_synced_dir
        && let Some(c) = looks_synchronised(path)
    {
        return Err(StoreError::InvalidRequest(format!(
            "refusing to place a live SQLite/WAL database under synchronised folder '{c}'"
        )));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Sqlite(e.to_string()))?;
    }
    let conn = Connection::open(path)?;
    apply_pragmas(&conn, cfg, false)?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    match version {
        0 => {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(SCHEMA_V1)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        v if v == SCHEMA_VERSION => {}
        v => {
            return Err(StoreError::Sqlite(format!(
                "unsupported schema version {v} (this spike supports {SCHEMA_VERSION})"
            )));
        }
    }
    Ok(conn)
}

// ---------------------------------------------------------------------------------------
// Direct (queue-less) writer: the transaction logic, also used by the writer thread.
// ---------------------------------------------------------------------------------------

pub struct DirectWriter {
    conn: Connection,
    faults: Faults,
}

impl DirectWriter {
    pub fn open(path: &Path, cfg: &StoreConfig) -> Result<Self, StoreError> {
        Ok(Self {
            conn: open_writer_conn(path, cfg)?,
            faults: Faults::default(),
        })
    }

    pub fn faults(&self) -> &Faults {
        &self.faults
    }

    /// Apply requests in one outer transaction. Results are positional.
    pub fn apply(&mut self, reqs: &[WriteRequest]) -> Vec<Result<Receipt, StoreError>> {
        apply_group(&mut self.conn, reqs, &self.faults)
    }

    pub fn apply_one(&mut self, req: &WriteRequest) -> Result<Receipt, StoreError> {
        self.apply(std::slice::from_ref(req))
            .pop()
            .expect("one result per request")
    }

    pub fn checkpoint(&self, mode: &str) -> Result<(i64, i64, i64), StoreError> {
        checkpoint(&self.conn, mode)
    }
}

fn checkpoint(conn: &Connection, mode: &str) -> Result<(i64, i64, i64), StoreError> {
    let mode = match mode.to_ascii_uppercase().as_str() {
        m @ ("PASSIVE" | "FULL" | "RESTART" | "TRUNCATE") => m.to_string(),
        _ => return Err(StoreError::InvalidRequest("bad checkpoint mode".into())),
    };
    Ok(
        conn.query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?,
    )
}

fn apply_group(
    conn: &mut Connection,
    reqs: &[WriteRequest],
    faults: &Faults,
) -> Vec<Result<Receipt, StoreError>> {
    let t_begin = Instant::now();
    let mut tx = match conn.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(tx) => tx,
        Err(e) => {
            let e: StoreError = e.into();
            return reqs.iter().map(|_| Err(e.clone())).collect();
        }
    };
    let begin_us = t_begin.elapsed().as_micros() as u64;
    let t_exec = Instant::now();
    let mut results: Vec<Result<Receipt, StoreError>> = Vec::with_capacity(reqs.len());
    for req in reqs {
        let r = (|| {
            req.validate()?;
            let digest = req.digest();
            let sp = tx.savepoint()?;
            let receipt = apply_one(&sp, req, &digest, faults)?; // Err => sp dropped => rolled back
            sp.commit()?;
            Ok(receipt)
        })();
        results.push(r);
    }
    let exec_us = t_exec.elapsed().as_micros() as u64;
    faults.crash_if(FaultPoint::CrashBeforeCommit, CRASH_BEFORE_COMMIT_EXIT);
    let t_commit = Instant::now();
    if let Err(e) = tx.commit() {
        // Nothing in this group became durable: nobody may be acknowledged.
        let e: StoreError = e.into();
        return results.into_iter().map(|_| Err(e.clone())).collect();
    }
    let commit_us = t_commit.elapsed().as_micros() as u64;
    faults.crash_if(FaultPoint::CrashAfterCommit, CRASH_AFTER_COMMIT_EXIT);
    for rc in results.iter_mut().flatten() {
        if !rc.replayed {
            rc.timing = Some(Timing {
                queue_wait_us: 0,
                begin_us,
                exec_us,
                commit_us,
                group_size: reqs.len() as u32,
            });
        }
    }
    results
}

fn receipt_to_json(rc: &Receipt) -> String {
    serde_json::json!({ "commit_seq": rc.commit_seq, "revisions": rc.revisions }).to_string()
}

fn receipt_from_json(s: &str) -> Result<Receipt, StoreError> {
    let v: serde_json::Value =
        serde_json::from_str(s).map_err(|e| StoreError::Sqlite(format!("corrupt result: {e}")))?;
    let bad = || StoreError::Sqlite("corrupt operation result".into());
    let commit_seq = v["commit_seq"].as_u64().ok_or_else(bad)?;
    let revisions = v["revisions"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|p| Some((p[0].as_str()?.to_string(), p[1].as_u64()?)))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    Ok(Receipt {
        commit_seq,
        revisions,
        replayed: true,
        timing: None,
    })
}

enum Plan {
    Create,
    Update { before: u64 },
}

fn apply_one(
    c: &Connection,
    req: &WriteRequest,
    digest: &str,
    faults: &Faults,
) -> Result<Receipt, StoreError> {
    // 0. Idempotency: an identical earlier operation returns its stored result.
    let prior: Option<(String, String)> = c
        .prepare_cached(
            "SELECT digest, result_json FROM operations WHERE workspace = ?1 AND principal = ?2 AND idempotency_key = ?3",
        )?
        .query_row(
            params![req.workspace, req.principal, req.idempotency_key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((d, json)) = prior {
        return if d == digest {
            receipt_from_json(&json)
        } else {
            Err(StoreError::IdempotencyMismatch)
        };
    }

    // 1. Validate every expected revision BEFORE writing anything.
    let mut plans = Vec::with_capacity(req.changes.len());
    {
        // Lookups are always (workspace, id): another workspace's record is simply not visible,
        // so foreign and missing records are the same case by construction (SEC-1).
        let mut sel = c.prepare_cached(
            "SELECT rev, workspace FROM current_state WHERE workspace = ?1 AND memory_id = ?2",
        )?;
        for ch in &req.changes {
            let cur: Option<(i64, String)> = sel
                .query_row(params![req.workspace, ch.memory_id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            let plan = match (ch.expected_rev, cur) {
                (None, None) => Plan::Create,
                (None, Some((actual, _))) => {
                    return Err(StoreError::Conflict {
                        memory_id: ch.memory_id.clone(),
                        expected: None,
                        actual: Some(actual as u64),
                    });
                }
                (Some(expected), None) => {
                    return Err(StoreError::Conflict {
                        memory_id: ch.memory_id.clone(),
                        expected: Some(expected),
                        actual: None,
                    });
                }
                (Some(expected), Some((actual, _))) if actual as u64 != expected => {
                    return Err(StoreError::Conflict {
                        memory_id: ch.memory_id.clone(),
                        expected: Some(expected),
                        actual: Some(actual as u64),
                    });
                }
                (Some(expected), Some(_)) => Plan::Update { before: expected },
            };
            plans.push(plan);
        }
    }

    let now = now_us();
    let hashes: Vec<String> = req
        .changes
        .iter()
        .map(|ch| sha256_hex(&ch.content))
        .collect();

    // 2. Commit row (linear history: parent = current head).
    let head: i64 = c
        .prepare_cached("SELECT COALESCE(MAX(seq), 0) FROM commits")?
        .query_row([], |r| r.get(0))?;
    let seq = head + 1;
    let parent = (head > 0).then_some(head);
    c.prepare_cached(
        "INSERT INTO commits(seq, parent_seq, workspace, principal, author, message, created_at_us)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        seq,
        parent,
        req.workspace,
        req.principal,
        req.author,
        req.message,
        now
    ])?;
    faults.hit(FaultPoint::AfterCommitRow)?;

    // 3. Immutable revisions.
    let mut revisions = Vec::with_capacity(req.changes.len());
    for ((ch, plan), sha) in req.changes.iter().zip(&plans).zip(&hashes) {
        let new_rev = match plan {
            Plan::Create => {
                c.prepare_cached(
                    "INSERT INTO memories(workspace, memory_id, created_commit_seq) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![req.workspace, ch.memory_id, seq])?;
                1u64
            }
            Plan::Update { before } => before + 1,
        };
        c.prepare_cached(
            "INSERT INTO memory_revisions(workspace, memory_id, rev, commit_seq, author, content, content_sha256, recorded_at_us)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            req.workspace,
            ch.memory_id,
            new_rev as i64,
            seq,
            req.author,
            ch.content,
            sha,
            now
        ])?;
        revisions.push((ch.memory_id.clone(), new_rev));
    }
    faults.hit(FaultPoint::AfterRevisions)?;

    // 4. Commit change records.
    for (plan, (id, new_rev)) in plans.iter().zip(&revisions) {
        let (op, before): (&str, Option<i64>) = match plan {
            Plan::Create => ("create", None),
            Plan::Update { before } => ("update", Some(*before as i64)),
        };
        c.prepare_cached(
            "INSERT INTO commit_changes(commit_seq, workspace, memory_id, op, before_rev, after_rev)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute(params![seq, req.workspace, id, op, before, *new_rev as i64])?;
    }
    faults.hit(FaultPoint::AfterChanges)?;

    // 5. Current-state projection.
    for (((ch, plan), sha), (_, new_rev)) in
        req.changes.iter().zip(&plans).zip(&hashes).zip(&revisions)
    {
        match plan {
            Plan::Create => c
                .prepare_cached(
                    "INSERT INTO current_state(memory_id, workspace, rev, commit_seq, content, content_sha256, updated_at_us)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?
                .execute(params![ch.memory_id, req.workspace, *new_rev as i64, seq, ch.content, sha, now])?,
            Plan::Update { .. } => c
                .prepare_cached(
                    "UPDATE current_state SET rev = ?2, commit_seq = ?3, content = ?4, content_sha256 = ?5, updated_at_us = ?6
                     WHERE memory_id = ?1 AND workspace = ?7",
                )?
                .execute(params![
                    ch.memory_id,
                    *new_rev as i64,
                    seq,
                    ch.content,
                    sha,
                    now,
                    req.workspace
                ])?,
        };
    }
    faults.hit(FaultPoint::AfterProjection)?;

    // 6. Operation record (idempotency result).
    let receipt = Receipt {
        commit_seq: seq as u64,
        revisions,
        replayed: false,
        timing: None,
    };
    c.prepare_cached(
        "INSERT INTO operations(workspace, principal, idempotency_key, digest, commit_seq, result_json, created_at_us)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        req.workspace,
        req.principal,
        req.idempotency_key,
        digest,
        seq,
        receipt_to_json(&receipt),
        now
    ])?;
    faults.hit(FaultPoint::AfterOperation)?;
    Ok(receipt)
}

// ---------------------------------------------------------------------------------------
// Queue + writer thread
// ---------------------------------------------------------------------------------------

enum Job {
    Write {
        req: WriteRequest,
        reply: SyncSender<Result<Receipt, StoreError>>,
        enqueued: Instant,
    },
    Checkpoint {
        mode: String,
        reply: SyncSender<Result<(i64, i64, i64), StoreError>>,
    },
}

/// Pending acknowledgement of an admitted request.
pub struct Ticket {
    rx: Receiver<Result<Receipt, StoreError>>,
}

impl Ticket {
    /// `AckTimeout` means the outcome is unknown; retry with the same idempotency key.
    pub fn wait(self, timeout: Duration) -> Result<Receipt, StoreError> {
        match self.rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(StoreError::AckTimeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(StoreError::WriterStopped),
        }
    }
}

pub struct Store {
    path: PathBuf,
    cfg: StoreConfig,
    faults: Faults,
    tx: Option<SyncSender<Job>>,
    handle: Option<JoinHandle<()>>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>, cfg: StoreConfig) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        let mut writer = DirectWriter::open(&path, &cfg)?;
        let faults = writer.faults.clone();
        let (tx, rx) = sync_channel::<Job>(cfg.queue_capacity.max(1));
        let wcfg = cfg.clone();
        let handle = std::thread::Builder::new()
            .name("kaiwen-writer".into())
            .spawn(move || writer_loop(&mut writer, &rx, &wcfg))
            .map_err(|e| StoreError::Sqlite(e.to_string()))?;
        Ok(Self {
            path,
            cfg,
            faults,
            tx: Some(tx),
            handle: Some(handle),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn faults(&self) -> &Faults {
        &self.faults
    }

    fn sender(&self) -> Result<&SyncSender<Job>, StoreError> {
        self.tx.as_ref().ok_or(StoreError::WriterStopped)
    }

    /// Non-blocking admission. `QueueFull` = not admitted, nothing happened.
    pub fn try_submit(&self, req: WriteRequest) -> Result<Ticket, StoreError> {
        let (reply, rx) = sync_channel(1);
        match self.sender()?.try_send(Job::Write {
            req,
            reply,
            enqueued: Instant::now(),
        }) {
            Ok(()) => Ok(Ticket { rx }),
            Err(TrySendError::Full(_)) => Err(StoreError::QueueFull),
            Err(TrySendError::Disconnected(_)) => Err(StoreError::WriterStopped),
        }
    }

    /// Admission with bounded waiting (backpressure). `EnqueueTimeout` = not admitted.
    pub fn submit_timeout(
        &self,
        req: WriteRequest,
        timeout: Duration,
    ) -> Result<Ticket, StoreError> {
        let deadline = Instant::now() + timeout;
        let (reply, rx) = sync_channel(1);
        let mut job = Job::Write {
            req,
            reply,
            enqueued: Instant::now(),
        };
        let mut backoff = Duration::from_micros(100);
        loop {
            match self.sender()?.try_send(job) {
                Ok(()) => return Ok(Ticket { rx }),
                Err(TrySendError::Disconnected(_)) => return Err(StoreError::WriterStopped),
                Err(TrySendError::Full(j)) => {
                    if Instant::now() >= deadline {
                        return Err(StoreError::EnqueueTimeout);
                    }
                    job = j;
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_millis(5));
                }
            }
        }
    }

    /// Submit and wait for the durable acknowledgement.
    pub fn write(&self, req: WriteRequest, timeout: Duration) -> Result<Receipt, StoreError> {
        let deadline = Instant::now() + timeout;
        let ticket = self.submit_timeout(req, timeout)?;
        ticket.wait(deadline.saturating_duration_since(Instant::now()))
    }

    /// WAL checkpoint executed on the writer thread: `(busy, wal_frames, checkpointed)`.
    pub fn checkpoint(&self, mode: &str) -> Result<(i64, i64, i64), StoreError> {
        let (reply, rx) = sync_channel(1);
        self.sender()?
            .send(Job::Checkpoint {
                mode: mode.to_string(),
                reply,
            })
            .map_err(|_| StoreError::WriterStopped)?;
        rx.recv().map_err(|_| StoreError::WriterStopped)?
    }

    pub fn reader(&self) -> Result<Reader, StoreError> {
        Reader::open(&self.path, &self.cfg)
    }

    /// Consistent online backup using the SQLite Online Backup API from a read connection;
    /// does not block the writer. Refuses to overwrite an existing file.
    pub fn backup_to(&self, dest: &Path) -> Result<u64, StoreError> {
        use rusqlite::backup::{Backup, StepResult};
        if dest.exists() {
            return Err(StoreError::InvalidRequest(
                "backup destination exists".into(),
            ));
        }
        if !self.cfg.allow_synced_dir && looks_synchronised(dest).is_some() {
            return Err(StoreError::InvalidRequest(
                "backup destination is a synchronised folder".into(),
            ));
        }
        let src = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        src.busy_timeout(self.cfg.busy_timeout)?;
        let mut dst = Connection::open(dest)?;
        {
            let backup = Backup::new(&src, &mut dst)?;
            // -1 = copy all remaining pages in one step, i.e. one read snapshot.
            loop {
                match backup.step(-1)? {
                    StepResult::Done => break,
                    _ => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        }
        drop(dst);
        Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
    }

    /// Stop accepting work, let queued work finish, join the writer.
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn writer_loop(writer: &mut DirectWriter, rx: &Receiver<Job>, cfg: &StoreConfig) {
    let mut carry: Option<Job> = None;
    loop {
        let first = match carry.take() {
            Some(j) => j,
            None => match rx.recv() {
                Ok(j) => j,
                Err(_) => return,
            },
        };
        let (req, reply, enq) = match first {
            Job::Checkpoint { mode, reply } => {
                let _ = reply.send(writer.checkpoint(&mode));
                continue;
            }
            Job::Write {
                req,
                reply,
                enqueued,
            } => (req, reply, enqueued),
        };
        let mut reqs = vec![req];
        let mut replies = vec![reply];
        let mut enqs = vec![enq];
        while reqs.len() < cfg.group_max.max(1) {
            match rx.try_recv() {
                Ok(Job::Write {
                    req,
                    reply,
                    enqueued,
                }) => {
                    reqs.push(req);
                    replies.push(reply);
                    enqs.push(enqueued);
                }
                Ok(other) => {
                    carry = Some(other);
                    break;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if !cfg.writer_delay.is_zero() {
            std::thread::sleep(cfg.writer_delay);
        }
        let started = Instant::now();
        let results = writer.apply(&reqs);
        for ((reply, enq), mut res) in replies.into_iter().zip(enqs).zip(results) {
            if let Ok(rc) = &mut res
                && let Some(t) = &mut rc.timing
            {
                t.queue_wait_us = started.saturating_duration_since(enq).as_micros() as u64;
            }
            let _ = reply.send(res); // receiver may have timed out; the outcome is durable anyway
        }
    }
}

// ---------------------------------------------------------------------------------------
// Readers
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryView {
    pub memory_id: String,
    pub workspace: String,
    pub rev: u64,
    pub commit_seq: u64,
    pub content: String,
    pub content_sha256: String,
}

#[derive(Clone, Debug, Default)]
pub struct SnapshotReport {
    pub head_seq: u64,
    pub commits: u64,
    pub memories: u64,
    pub revisions: u64,
    pub operations: u64,
    pub violations: Vec<String>,
}

pub struct Reader {
    conn: Connection,
}

impl Reader {
    pub fn open(path: &Path, cfg: &StoreConfig) -> Result<Self, StoreError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        apply_pragmas(&conn, cfg, true)?;
        Ok(Self { conn })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Exact lookup by `(workspace, memory_id)`; other workspaces' records do not exist here.
    pub fn get(&self, workspace: &str, memory_id: &str) -> Result<Option<MemoryView>, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT memory_id, workspace, rev, commit_seq, content, content_sha256
                 FROM current_state WHERE workspace = ?1 AND memory_id = ?2",
            )?
            .query_row(params![workspace, memory_id], |r| {
                Ok(MemoryView {
                    memory_id: r.get(0)?,
                    workspace: r.get(1)?,
                    rev: r.get::<_, i64>(2)? as u64,
                    commit_seq: r.get::<_, i64>(3)? as u64,
                    content: r.get(4)?,
                    content_sha256: r.get(5)?,
                })
            })
            .optional()?)
    }

    pub fn head_seq(&self) -> Result<u64, StoreError> {
        Ok(self
            .conn
            .prepare_cached("SELECT COALESCE(MAX(seq), 0) FROM commits")?
            .query_row([], |r| r.get::<_, i64>(0))? as u64)
    }

    /// `(rev, commit_seq)` of every revision of a memory, oldest first.
    pub fn history(&self, workspace: &str, memory_id: &str) -> Result<Vec<(u64, u64)>, StoreError> {
        let mut st = self.conn.prepare_cached(
            "SELECT rev, commit_seq FROM memory_revisions WHERE workspace = ?1 AND memory_id = ?2 ORDER BY rev",
        )?;
        let rows = st.query_map(params![workspace, memory_id], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Check structural invariants inside ONE read snapshot (O(data); for tests/verification).
    pub fn snapshot_check(&mut self) -> Result<SnapshotReport, StoreError> {
        let tx = self.conn.transaction()?; // deferred: snapshot starts at the first read
        let count = |sql: &str| -> Result<u64, StoreError> {
            Ok(tx.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64)
        };
        let mut rep = SnapshotReport {
            head_seq: count("SELECT COALESCE(MAX(seq), 0) FROM commits")?,
            commits: count("SELECT COUNT(*) FROM commits")?,
            memories: count("SELECT COUNT(*) FROM memories")?,
            revisions: count("SELECT COUNT(*) FROM memory_revisions")?,
            operations: count("SELECT COUNT(*) FROM operations")?,
            violations: Vec::new(),
        };
        let checks: &[(&str, &str)] = &[
            (
                "projection rev differs from latest revision",
                "SELECT COUNT(*) FROM current_state cs WHERE cs.rev !=
                   (SELECT MAX(rev) FROM memory_revisions r WHERE r.workspace = cs.workspace AND r.memory_id = cs.memory_id)",
            ),
            (
                "memory without projection row",
                "SELECT COUNT(*) FROM memories m WHERE NOT EXISTS
                   (SELECT 1 FROM current_state cs WHERE cs.workspace = m.workspace AND cs.memory_id = m.memory_id)",
            ),
            (
                "revision numbers not contiguous",
                "SELECT COUNT(*) FROM (SELECT workspace, memory_id FROM memory_revisions
                   GROUP BY workspace, memory_id HAVING COUNT(*) != MAX(rev))",
            ),
            (
                "projection content/commit differs from its revision",
                "SELECT COUNT(*) FROM current_state cs JOIN memory_revisions r
                   ON r.workspace = cs.workspace AND r.memory_id = cs.memory_id AND r.rev = cs.rev
                   WHERE r.content_sha256 != cs.content_sha256 OR r.commit_seq != cs.commit_seq",
            ),
            (
                "record whose workspace differs from its commit's workspace",
                "SELECT (SELECT COUNT(*) FROM memory_revisions r JOIN commits c ON c.seq = r.commit_seq WHERE r.workspace != c.workspace)
                      + (SELECT COUNT(*) FROM commit_changes x JOIN commits c ON c.seq = x.commit_seq WHERE x.workspace != c.workspace)
                      + (SELECT COUNT(*) FROM current_state cs JOIN commits c ON c.seq = cs.commit_seq WHERE cs.workspace != c.workspace)
                      + (SELECT COUNT(*) FROM operations o JOIN commits c ON c.seq = o.commit_seq WHERE o.workspace != c.workspace)",
            ),
            (
                "commit without change records",
                "SELECT COUNT(*) FROM commits c WHERE NOT EXISTS
                   (SELECT 1 FROM commit_changes x WHERE x.commit_seq = c.seq)",
            ),
            (
                "commit without operation record",
                "SELECT COUNT(*) FROM commits c WHERE NOT EXISTS
                   (SELECT 1 FROM operations o WHERE o.commit_seq = c.seq)",
            ),
            (
                "revision count differs from change-record count",
                "SELECT (SELECT COUNT(*) FROM memory_revisions) - (SELECT COUNT(*) FROM commit_changes)",
            ),
        ];
        for (name, sql) in checks {
            let n = tx.query_row(sql, [], |r| r.get::<_, i64>(0))?;
            if n != 0 {
                rep.violations.push(format!("{name}: {n}"));
            }
        }
        if rep.head_seq != rep.commits {
            rep.violations.push(format!(
                "commit seq not contiguous: head {} count {}",
                rep.head_seq, rep.commits
            ));
        }
        if rep.operations != rep.commits {
            rep.violations.push(format!(
                "operations {} != commits {}",
                rep.operations, rep.commits
            ));
        }
        Ok(rep)
    }

    /// `PRAGMA integrity_check` + `PRAGMA foreign_key_check`. Empty vec = healthy.
    pub fn integrity_problems(&self) -> Result<Vec<String>, StoreError> {
        let mut problems = Vec::new();
        let mut st = self.conn.prepare("PRAGMA integrity_check")?;
        for row in st.query_map([], |r| r.get::<_, String>(0))? {
            let line = row?;
            if line != "ok" {
                problems.push(format!("integrity_check: {line}"));
            }
        }
        let mut st = self.conn.prepare("PRAGMA foreign_key_check")?;
        let n = st.query_map([], |_| Ok(()))?.count();
        if n > 0 {
            problems.push(format!("foreign_key_check: {n} violations"));
        }
        Ok(problems)
    }
}
