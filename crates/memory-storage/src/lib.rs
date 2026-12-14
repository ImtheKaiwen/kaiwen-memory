//! SQLite implementation of the Kaiwen Memory storage port.
//!
//! * ONE dedicated OS thread owns the only write connection (never an async worker).
//! * Writes enter a BOUNDED queue; a full queue is reported (`QueueFull`), never buffered
//!   without limit. Queued commands are folded into group transactions (one fsync, one SAVEPOINT
//!   per command); acknowledgement happens only after COMMIT returned (`synchronous=FULL`).
//! * Reads use a small pool of read-only connections (WAL snapshots).
//! * All SQL lives in this crate; callers speak only the `Store` port.

pub mod acl;
pub mod anchor;
mod barrier;
mod branch;
mod branch_access;
mod branch_commit;
pub mod config;
mod dense;
mod eligibility;
mod history;
/// The SQL of the historical snapshot (exposed for the query-plan test only).
#[doc(hidden)]
pub mod history_sql {
    pub use crate::history::{MARKS_AT_SQL, RECORDS_AS_OF_SQL, RELATIONS_AS_OF_SQL};
}
mod inbox;
mod index;
pub mod ledger;
pub mod lineage;
mod merge;
pub mod migrate;
mod probe;
#[cfg_attr(not(feature = "profile"), allow(unused_imports, dead_code))]
pub mod prof;
pub use probe::{TimeoutOrigin, TimeoutReport, WriterPhase};
mod operations;
mod overlay;
pub mod rank;
mod read;
mod redact;
mod segment;
mod segment_map;
pub mod vault;
mod versioning;
mod write;

pub use config::{CaptureSettings, DaemonSettings, EventSettings, SearchSettings, VaultConfig};
pub use dense::{DenseEngine, DenseTuning};
pub use eligibility::EligibilityCounters;
pub use ledger::{
    Durability, LedgerStatus, Receipt, ReceiptCheck, verify_receipt as ledger_verify_receipt,
};
pub use redact::MARKER as REDACTION_MARKER;
pub use segment::fault_fail_restore_wipe;
pub use segment::{ScanTimes, SegmentCounters};
pub use vault::{
    Check, CheckStatus, InitOptions, Initialized, ManagedBackup, Restored, VaultPaths,
    acquire_daemon_lock, backup_database, check_location, compact, default_data_dir,
    delete_managed_backup, diagnose, init_vault, legacy_purge_ledger_path, lock_is_held,
    managed_backups, manifest_path, purge_ledger_path, rebuild_index, replace_secret,
    reset_owner_token, restore_protected, upgrade_schema, verify_backup, write_new_secret,
};
pub use vault::{
    Protection, RESTORE_MARKER, RestoreRequest, ledger_status, ledger_upgrade,
    refuse_interrupted_restore,
};
#[doc(hidden)]
pub use versioning::{MARKS_AS_OF_SQL, relations_as_of_sql};
pub use write::{Fault, Faults};

use crate::migrate::db_err;
use memory_core::StoreError;
use memory_core::model::*;
use memory_core::search::SearchConfig;
use memory_core::store::*;
use memory_core::validity::*;
use rusqlite::Connection;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct StoreOptions {
    pub dir: std::path::PathBuf,
    pub search: SearchConfig,
    pub queue_capacity: usize,
    pub group_max: usize,
    pub readers: usize,
    pub busy_timeout: Duration,
    /// How long a write may wait for queue space before `QueueFull`.
    pub enqueue_wait: Duration,
    /// How long a caller waits for the acknowledgement before `Timeout` (outcome unknown).
    pub ack_timeout: Duration,
    /// Test hook: pause before every writer transaction (simulates a slow disk).
    pub writer_delay: Duration,
    /// Build and use derived vector segments for dense search (ADR-0045). Off: SQLite scan only.
    pub segments: bool,
    /// Use the in-memory materialized eligibility metadata when it is fresh (ADR-0046). Off:
    /// SQLite decides every request.
    pub eligibility: bool,
    /// Memory budget of the materialized eligibility metadata (all workspaces together).
    pub eligibility_cache_bytes: usize,
    /// A workspace with at most this many records is answered by SQLite (the snapshot was
    /// measured slower at 1 000 records, ADR-0046). 0 disables the bypass.
    pub eligibility_min_records: usize,
    /// How long a purge waits for reader leases and a build in flight before it fails the
    /// acknowledgement (the data is already gone from SQLite and the segments are unusable).
    pub purge_wait: Duration,
}

impl StoreOptions {
    pub fn new(dir: impl Into<std::path::PathBuf>, cfg: &VaultConfig) -> Result<Self, StoreError> {
        Ok(Self {
            dir: dir.into(),
            search: cfg.search_config()?,
            queue_capacity: cfg.daemon.queue_capacity,
            group_max: 32,
            readers: cfg.daemon.readers,
            busy_timeout: Duration::from_secs(5),
            enqueue_wait: Duration::from_millis(250),
            ack_timeout: Duration::from_millis(cfg.daemon.request_timeout_ms),
            writer_delay: Duration::ZERO,
            segments: true,
            eligibility: true,
            eligibility_cache_bytes: 64 << 20,
            eligibility_min_records: 1000,
            purge_wait: Duration::from_secs(20),
        })
    }
}

struct Job {
    cmd: WriteCommand,
    reply: SyncSender<Result<WriteOutcome, StoreError>>,
    #[cfg_attr(not(feature = "profile"), allow(dead_code))]
    submitted: Instant,
    /// set by the writer when it takes the job into a transaction (diagnostics)
    taken: std::sync::Arc<std::sync::OnceLock<Instant>>,
}

// the channel slot was a `Job` before; boxing would add an allocation to every canonical write
#[allow(clippy::large_enum_variant)]
enum Msg {
    Fg(Job),
    /// Background work was queued; wakes an idle writer. Carries nothing.
    Wake,
}

/// Maximum background jobs waiting for the writer. Index work waits here, not in the foreground
/// queue, so canonical writes are never queued behind it.
const BACKGROUND_CAP: usize = 4;
/// A background job starts only after the writer has seen no foreground job for this long, so a
/// canonical write that follows closely does not find the writer busy with derived data.
const QUIET: Duration = Duration::from_millis(2);
/// While foreground writes are active (seen within `ACTIVE`), the writer rests this many times
/// as long as a background job took before starting the next: the background duty cycle is at
/// most 1 in `REST_FACTOR + 1`, so few canonical writes can find the writer busy with it.
/// With no recent foreground write the index catches up at full speed.
const REST_FACTOR: u32 = 15;
const ACTIVE: Duration = Duration::from_secs(1);
/// While background work waits, one job is let through at least this often even if foreground
/// writes never pause, so that indexing cannot starve (about 2 transactions per second).
const STARVATION_LIMIT: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Background {
    queue: Mutex<std::collections::VecDeque<Job>>,
    room: Condvar,
}

impl Background {
    fn pop(&self) -> Option<Job> {
        let job = self
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        if job.is_some() {
            self.room.notify_one();
        }
        job
    }
}

struct ReadPool {
    probe: std::sync::Arc<probe::Probe>,
    path: std::path::PathBuf,
    busy: Duration,
    cap: usize,
    state: Mutex<(Vec<Connection>, usize)>,
    cv: Condvar,
}

struct Lease<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
}

impl std::ops::Deref for Lease<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("lease holds a connection")
    }
}

impl Lease<'_> {
    fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("lease holds a connection")
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let Some(c) = self.conn.take() {
            self.pool.state.lock().unwrap().0.push(c);
            self.pool.cv.notify_one();
        }
    }
}

impl ReadPool {
    fn get(&self) -> Result<Lease<'_>, StoreError> {
        let began = Instant::now();
        let deadline = began + self.busy;
        let mut st = self.state.lock().unwrap();
        loop {
            if let Some(c) = st.0.pop() {
                return Ok(Lease {
                    pool: self,
                    conn: Some(c),
                });
            }
            if st.1 < self.cap {
                st.1 += 1;
                drop(st);
                return match vault::open_reader(&self.path, self.busy) {
                    Ok(c) => Ok(Lease {
                        pool: self,
                        conn: Some(c),
                    }),
                    Err(e) => {
                        self.state.lock().unwrap().1 -= 1;
                        Err(e)
                    }
                };
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.probe
                    .record(TimeoutOrigin::ReaderLease, began.elapsed(), None, false);
                return Err(StoreError::Timeout);
            }
            st = self.cv.wait_timeout(st, left).unwrap().0;
        }
    }
}

/// A held reference to a published eligibility snapshot (tests): as a running request holds one.
pub struct EligibilityLease(std::sync::Arc<eligibility::Snapshot>);

impl EligibilityLease {
    pub fn generation(&self) -> u64 {
        self.0.generation
    }
    /// Records the snapshot would admit for a scope.
    pub fn eligible_count(&self, e: &memory_core::search::Eligibility) -> usize {
        self.0.compact(e).len()
    }
}

/// A held reader lease on a segment (tests): while it lives the file cannot be deleted.
pub struct SegmentLease(std::sync::Arc<segment::Segment>);

impl SegmentLease {
    pub fn path(&self) -> &std::path::Path {
        &self.0.path
    }
}

pub struct SqliteStore {
    probe: std::sync::Arc<probe::Probe>,
    paths: VaultPaths,
    opts: StoreOptions,
    readers: ReadPool,
    tx: Mutex<Option<SyncSender<Msg>>>,
    background: std::sync::Arc<Background>,
    handle: Mutex<Option<JoinHandle<()>>>,
    faults: Faults,
    read_hook: ReadHook,
    receipt_hook: ReadHook,
    basis_hook: ReadHook,
    group_hook: std::sync::Arc<GroupHook>,
    claim_hook: ReadHook,
    barrier: std::sync::Arc<barrier::Barrier>,
    schema_version: u32,
    segments: std::sync::Arc<segment::Segments>,
    /// the purge-commit counter value up to which every obligation was found fulfilled
    swept: std::sync::atomic::AtomicU64,
    /// purge obligations committed by this store's writer
    purges: std::sync::Arc<std::sync::atomic::AtomicU64>,
    elig: std::sync::Arc<eligibility::EligCache>,
    tuning: Mutex<dense::DenseTuning>,
    pools: Mutex<std::collections::HashMap<usize, std::sync::Arc<rayon::ThreadPool>>>,
    last_scan: Mutex<Option<segment::ScanTimes>>,
}

/// Test facility, like `Faults`: runs before a search or a context snapshot is read, so that a
/// concurrent change can be placed exactly there.
#[derive(Default)]
pub struct ReadHook(std::sync::Mutex<Option<Box<dyn FnMut() + Send>>>);

/// What the writer is about to run in ONE transaction, by command name (tests only).
type GroupFn = Box<dyn FnMut(&[&'static str]) + Send>;

/// Test seam: sees every foreground and background group before its transaction begins, and may
/// hold the writer there; `queued` counts the foreground commands admitted so far.
#[doc(hidden)]
#[derive(Default)]
pub struct GroupHook {
    hook: Mutex<Option<GroupFn>>,
    queued: std::sync::atomic::AtomicUsize,
}

impl GroupHook {
    pub fn set(&self, hook: Option<GroupFn>) {
        *self.hook.lock().unwrap_or_else(|e| e.into_inner()) = hook;
    }
    pub fn queued(&self) -> usize {
        self.queued.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn run(&self, jobs: &[Job]) {
        if let Some(hook) = self.hook.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let names: Vec<&'static str> = jobs.iter().map(|j| write::name(&j.cmd)).collect();
            hook(&names);
        }
    }
}

impl ReadHook {
    pub fn set(&self, hook: Option<Box<dyn FnMut() + Send>>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = hook;
    }
    pub(crate) fn run(&self) {
        // taken out while it runs, so that its own reads do not call it again
        let taken = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut hook) = taken {
            hook();
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
        }
    }
}

impl SqliteStore {
    /// Open an EXISTING vault (created by `init_vault`), apply pending migrations, verify the search
    /// index configuration and start the writer thread. The caller is responsible for holding the
    /// daemon ownership lock (`acquire_daemon_lock`) when running as the vault's daemon.
    pub fn open(opts: StoreOptions) -> Result<Self, StoreError> {
        let paths = VaultPaths::new(&opts.dir);
        vault::refuse_interrupted_restore(&paths)?;
        if !paths.db().is_file() {
            return Err(StoreError::Invalid(format!(
                "no vault at {}: run `kaiwen-memory init` first",
                opts.dir.display()
            )));
        }
        let mut conn = Connection::open(paths.db()).map_err(migrate::db_err)?;
        vault::apply_pragmas(&conn, opts.busy_timeout, false)?;
        let schema_version = vault::upgrade_schema(&paths, &mut conn, migrate::MIGRATIONS)?;
        vault::ensure_fts(&conn, opts.search)?;
        vault::finish_redactions(&mut conn, &paths, opts.search)?;
        // ADR-0053: lineage identity, anchor establishment or verification (a ledger that lacks
        // an anchored position refuses the start)
        anchor::reconcile_start(&conn, &paths.dir)?;
        // start-up completed what was owed or refused the vault; what is left belongs to
        // workspaces this (restored) vault does not have
        let barrier = std::sync::Arc::new(barrier::Barrier::default());
        barrier.settle(Ok(ledger::owed_workspaces(&conn)?), Default::default());
        let bar2 = barrier.clone();
        let group_hook = std::sync::Arc::new(GroupHook::default());
        let hook2 = group_hook.clone();
        let faults = Faults::default();
        let (tx, rx) = sync_channel::<Msg>(opts.queue_capacity.max(1));
        let background = std::sync::Arc::new(Background::default());
        let bg = background.clone();
        let purges = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let p2 = purges.clone();
        let probe = std::sync::Arc::new(probe::Probe::default());
        let probe2 = probe.clone();
        let (cfg, group_max, delay, f2) = (
            opts.search,
            opts.group_max.max(1),
            opts.writer_delay,
            faults.clone(),
        );
        let handle = std::thread::Builder::new()
            .name("kaiwen-writer".into())
            .spawn(move || {
                writer_loop(
                    conn, &rx, &bg, cfg, group_max, delay, &f2, &p2, &probe2, &bar2, &hook2,
                )
            })
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        let readers = ReadPool {
            probe: probe.clone(),
            path: paths.db(),
            busy: opts.busy_timeout,
            cap: opts.readers.max(1),
            state: Mutex::new((Vec::new(), 0)),
            cv: Condvar::new(),
        };
        let segments = segment::Segments::new(
            paths.root_derived(),
            paths.db(),
            opts.busy_timeout,
            opts.segments,
        );
        let elig = eligibility::EligCache::new(
            paths.db(),
            opts.busy_timeout,
            opts.eligibility,
            opts.eligibility_cache_bytes,
            opts.eligibility_min_records,
        );
        Ok(Self {
            probe,
            paths,
            opts,
            readers,
            tx: Mutex::new(Some(tx)),
            background,
            handle: Mutex::new(Some(handle)),
            faults,
            read_hook: ReadHook::default(),
            receipt_hook: ReadHook::default(),
            basis_hook: ReadHook::default(),
            group_hook,
            claim_hook: ReadHook::default(),
            barrier,
            schema_version,
            segments,
            // u64::MAX: the first sweep of a process always looks at every obligation
            swept: std::sync::atomic::AtomicU64::new(u64::MAX),
            purges,
            elig,
            tuning: Mutex::new(dense::DenseTuning::default()),
            pools: Mutex::new(std::collections::HashMap::new()),
            last_scan: Mutex::new(None),
        })
    }

    /// The stored identity of an embedding space, if it exists in this vault (any workspace).
    pub fn space_spec(
        &self,
        space_id: &str,
    ) -> Result<Option<memory_core::index::SpaceSpec>, StoreError> {
        use rusqlite::OptionalExtension;
        self.readers
            .get()?
            .conn()
            .query_row(
                "SELECT model, model_sha256, precision, dimension, pooling, prompt_template, chunking_version, normalization FROM embedding_spaces WHERE id = ?1",
                [space_id],
                |r| {
                    Ok(memory_core::index::SpaceSpec {
                        model: r.get(0)?,
                        model_sha256: r.get(1)?,
                        precision: r.get(2)?,
                        dimension: r.get(3)?,
                        pooling: r.get(4)?,
                        prompt_template: r.get(5)?,
                        chunking_version: r.get(6)?,
                        normalization: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(migrate::db_err)
            // a row whose parameters do not give back its own id is not this space
            .map(|o| o.filter(|s| s.id() == space_id))
    }

    #[doc(hidden)]
    pub fn read_hook(&self) -> &ReadHook {
        &self.read_hook
    }

    /// Test seam: runs after a compilation's last read, right before its receipt is submitted.
    #[doc(hidden)]
    pub fn receipt_hook(&self) -> &ReadHook {
        &self.receipt_hook
    }

    /// Test seam: runs after a batch of events was claimed.
    #[doc(hidden)]
    pub fn claim_hook(&self) -> &ReadHook {
        &self.claim_hook
    }

    #[doc(hidden)]
    pub fn group_hook(&self) -> &GroupHook {
        &self.group_hook
    }

    /// Test seam: runs before each read of the redaction count (before the first content read of an
    /// answer made of several, and before its final check).
    #[doc(hidden)]
    pub fn basis_hook(&self) -> &ReadHook {
        &self.basis_hook
    }

    /// Every read of workspace content goes through here: see [`barrier`].
    pub(crate) fn content<T>(
        &self,
        ws: &str,
        f: impl FnMut() -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.barrier.read(ws, self.opts.busy_timeout, f)
    }

    /// Diagnostics of the most recent `Timeout` of this store, if any (tests and investigation).
    ///
    /// This is a store-wide snapshot of the latest timeout, not a per-request causal trace: with
    /// several concurrent failures the report may belong to a different request than the caller's,
    /// and an earlier report is overwritten by a later one.
    #[doc(hidden)]
    pub fn last_timeout(&self) -> Option<TimeoutReport> {
        self.probe.last()
    }

    pub fn faults(&self) -> &Faults {
        &self.faults
    }

    pub fn paths(&self) -> &VaultPaths {
        &self.paths
    }

    /// Stop accepting writes, let queued writes finish and join the writer thread.
    pub fn close(&self) {
        self.tx.lock().unwrap().take();
        if let Some(h) = self.handle.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

impl Drop for SqliteStore {
    fn drop(&mut self) {
        self.close();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_jobs(
    conn: &mut Connection,
    jobs: Vec<Job>,
    cfg: SearchConfig,
    delay: Duration,
    faults: &Faults,
    purges: &std::sync::atomic::AtomicU64,
    probe: &probe::Probe,
    barrier: &barrier::Barrier,
    group_hook: &GroupHook,
    background: bool,
) {
    probe.lane(background);
    group_hook.run(&jobs);
    for job in &jobs {
        let _ = job.taken.set(Instant::now());
    }
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
    let cmds: Vec<WriteCommand> = jobs.iter().map(|j| j.cmd.clone()).collect();
    // Derived-data transactions (job claims, vectors) skip the log flush at COMMIT: the WAL is
    // sequential, so the next canonical commit's flush makes them durable too, and a lost tail
    // only returns jobs to leased/pending, which expiry and `reconcile` repair. Canonical
    // transactions always run with FULL: it is restored before anything else is executed.
    if background {
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
    }
    #[cfg(feature = "profile")]
    let began = Instant::now();
    let began_group = Instant::now();
    let results = write::exec_group(conn, &cmds, cfg, faults, probe, barrier);
    // `Timeout` out of a group means SQLite stayed busy; the phase is still the failing one
    if results
        .iter()
        .any(|r| matches!(r, Err(StoreError::Timeout)))
    {
        probe.record(
            TimeoutOrigin::SqliteBusy,
            began_group.elapsed(),
            None,
            false,
        );
    }
    probe.enter(WriterPhase::AfterCommit);
    // before the replies, so a caller sees its own job once it has the answer
    #[cfg(feature = "profile")]
    if !background {
        let exec = began.elapsed();
        for job in &jobs {
            let wait = began.saturating_duration_since(job.submitted);
            prof::write_job(wait.as_nanos() as u64, exec.as_nanos() as u64);
        }
    }
    // a purge obligation that committed is made visible to the sweeps before any reply is sent
    segment::publish_committed(purges);
    if background {
        conn.pragma_update(None, "synchronous", "FULL")
            .expect("cannot restore synchronous=FULL on the writer connection");
    }
    for (job, res) in jobs.into_iter().zip(results) {
        let _ = job.reply.send(res); // the caller may have timed out; the outcome is durable anyway
    }
    probe.enter(WriterPhase::Idle);
}

/// The next waiting foreground job, without blocking. `Err` once the store is closed.
fn try_foreground(rx: &Receiver<Msg>) -> Result<Option<Job>, ()> {
    loop {
        match rx.try_recv() {
            Ok(Msg::Fg(j)) => return Ok(Some(j)),
            Ok(Msg::Wake) => {}
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => return Err(()),
        }
    }
}

/// Foreground groups first; one background job (derived data: the vector index) only after a quiet
/// period without foreground jobs, or when it has waited too long (`STARVATION_LIMIT`). A
/// background transaction is one bounded job; a foreground write that arrives meanwhile waits for
/// it, never for more. An idle writer blocks, it does not poll.
#[allow(clippy::too_many_arguments)]
fn writer_loop(
    mut conn: Connection,
    rx: &Receiver<Msg>,
    background: &Background,
    cfg: SearchConfig,
    group_max: usize,
    delay: Duration,
    faults: &Faults,
    purges: &std::sync::atomic::AtomicU64,
    probe: &probe::Probe,
    barrier: &barrier::Barrier,
    group_hook: &GroupHook,
) {
    let mut carry: Option<Job> = None;
    let mut last_background = Instant::now();
    let mut last_foreground = Instant::now();
    let mut rest_until = Instant::now();
    loop {
        let first = match carry.take() {
            Some(j) => Some(j),
            None => match try_foreground(rx) {
                Ok(j) => j,
                Err(()) => return,
            },
        };
        let now = Instant::now();
        let quiet = last_foreground.elapsed() >= QUIET && now >= rest_until;
        if ((first.is_none() && quiet) || last_background.elapsed() >= STARVATION_LIMIT)
            && let Some(job) = background.pop()
        {
            let began = Instant::now();
            run_jobs(
                &mut conn,
                vec![job],
                cfg,
                Duration::ZERO,
                faults,
                purges,
                probe,
                barrier,
                group_hook,
                true,
            );
            last_background = Instant::now();
            rest_until = if last_foreground.elapsed() < ACTIVE {
                last_background + (last_background - began) * REST_FACTOR
            } else {
                last_background
            };
            carry = first;
            continue;
        }
        let Some(first) = first else {
            // nothing to run now: block until a message arrives, or, with background work
            // waiting for the quiet period, until that period is over. Never a polling loop.
            let waiting = !background
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty();
            let got = if waiting && !quiet {
                let wait = QUIET
                    .saturating_sub(last_foreground.elapsed())
                    .max(rest_until.saturating_duration_since(Instant::now()))
                    .max(Duration::from_micros(200));
                match rx.recv_timeout(wait) {
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    Ok(m) => m,
                }
            } else {
                match rx.recv() {
                    Ok(m) => m,
                    Err(_) => return,
                }
            };
            if let Msg::Fg(j) = got {
                carry = Some(j);
            }
            continue;
        };
        // a receipt is recorded in a transaction of its own, in its place in the queue: it neither
        // gathers later commands nor joins earlier ones (the one job taken is carried over)
        let mut jobs = vec![first];
        while jobs.len() < group_max && !write::runs_alone(&jobs[0].cmd) {
            match try_foreground(rx) {
                Ok(Some(j)) if write::runs_alone(&j.cmd) => {
                    carry = Some(j);
                    break;
                }
                Ok(Some(j)) => jobs.push(j),
                Ok(None) | Err(()) => break,
            }
        }
        run_jobs(
            &mut conn, jobs, cfg, delay, faults, purges, probe, barrier, group_hook, false,
        );
        last_foreground = Instant::now();
    }
}

impl memory_core::index::IndexStore for SqliteStore {
    fn create_space(
        &self,
        workspace_id: &str,
        spec: &memory_core::index::SpaceSpec,
        now_us: i64,
    ) -> Result<memory_core::index::SpaceStatus, StoreError> {
        match self.index_cmd(memory_core::index::IndexCommand::CreateSpace {
            workspace_id: workspace_id.into(),
            spec: spec.clone(),
            now_us,
        })? {
            memory_core::index::IndexOutcome::Status(s) => Ok(s),
            _ => Err(StoreError::Internal("unexpected outcome".into())),
        }
    }
    fn space_statuses(
        &self,
        workspace_id: &str,
    ) -> Result<Vec<memory_core::index::SpaceStatus>, StoreError> {
        let lease = self.readers.get()?;
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        index::statuses(&tx, workspace_id)
    }
    fn activate_space(
        &self,
        workspace_id: &str,
        space_id: &str,
        now_us: i64,
    ) -> Result<(), StoreError> {
        self.index_cmd(memory_core::index::IndexCommand::Activate {
            workspace_id: workspace_id.into(),
            space_id: space_id.into(),
            now_us,
        })
        .map(drop)
    }
    fn discard_space(&self, workspace_id: &str, space_id: &str) -> Result<(), StoreError> {
        self.index_cmd(memory_core::index::IndexCommand::Discard {
            workspace_id: workspace_id.into(),
            space_id: space_id.into(),
        })
        .map(drop)
    }
    fn rebuild_space(&self, workspace_id: &str, space_id: &str) -> Result<(), StoreError> {
        self.index_cmd(memory_core::index::IndexCommand::Rebuild {
            workspace_id: workspace_id.into(),
            space_id: space_id.into(),
        })
        .map(drop)
    }
    fn retry_dead_jobs(&self, workspace_id: &str, space_id: &str) -> Result<u64, StoreError> {
        match self.index_cmd(memory_core::index::IndexCommand::RetryDead {
            workspace_id: workspace_id.into(),
            space_id: space_id.into(),
        })? {
            memory_core::index::IndexOutcome::Count(n) => Ok(n),
            _ => Err(StoreError::Internal("unexpected outcome".into())),
        }
    }
    fn reconcile(
        &self,
        workspace_id: &str,
    ) -> Result<memory_core::index::ReconcileReport, StoreError> {
        match self.index_cmd(memory_core::index::IndexCommand::Reconcile {
            workspace_id: workspace_id.into(),
        })? {
            memory_core::index::IndexOutcome::Report(r) => Ok(r),
            _ => Err(StoreError::Internal("unexpected outcome".into())),
        }
    }
    fn claim_jobs(
        &self,
        space_id: &str,
        worker: &str,
        now_us: i64,
        lease_us: i64,
        max: usize,
    ) -> Result<Vec<memory_core::index::IndexJob>, StoreError> {
        match self.index_cmd(memory_core::index::IndexCommand::Claim {
            space_id: space_id.into(),
            worker: worker.into(),
            now_us,
            lease_us,
            max,
        })? {
            memory_core::index::IndexOutcome::Jobs(j) => Ok(j),
            _ => Err(StoreError::Internal("unexpected outcome".into())),
        }
    }
    fn complete_jobs(
        &self,
        items: &[(memory_core::index::IndexJob, Vec<Vec<f32>>)],
    ) -> Result<Vec<memory_core::index::Completion>, StoreError> {
        match self.index_cmd(memory_core::index::IndexCommand::CompleteBatch {
            items: items.to_vec(),
        })? {
            memory_core::index::IndexOutcome::Completions(c) => Ok(c),
            _ => Err(StoreError::Internal("unexpected outcome".into())),
        }
    }
    fn fail_job(
        &self,
        job: &memory_core::index::IndexJob,
        error_code: &str,
        now_us: i64,
    ) -> Result<(), StoreError> {
        self.index_cmd(memory_core::index::IndexCommand::Fail {
            job: job.clone(),
            error_code: error_code.into(),
            now_us,
        })
        .map(drop)
    }
    fn eligible_vectors(
        &self,
        workspace_id: &str,
        space_id: Option<&str>,
        eligibility: &memory_core::search::Eligibility,
    ) -> Result<memory_core::index::EligibleVectors, StoreError> {
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            // one snapshot: eligibility, current revisions and vectors agree
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            index::eligible(&tx, workspace_id, space_id, eligibility)
        })
    }
    fn dense_search(
        &self,
        workspace_id: &str,
        expected_space: &str,
        query: &memory_core::dense::QueryVector,
        eligibility: &memory_core::search::Eligibility,
        limit: usize,
        offset: usize,
    ) -> Result<(memory_core::dense::DenseRead, u64), StoreError> {
        self.read_hook.run();
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            // one snapshot: eligibility, vectors, records and the policy revision agree
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            let tuning = *self.tuning.lock().unwrap_or_else(|e| e.into_inner());
            let rt = dense::Runtime {
                segments: &self.segments,
                tuning,
                pool: self.pool_for(tuning.threads),
                times: &self.last_scan,
                elig: &self.elig,
            };
            let read = dense::search(
                &tx,
                workspace_id,
                expected_space,
                query,
                eligibility,
                limit,
                offset,
                Some(&rt),
            )?;
            let revision = inbox::policy_revision(&tx, workspace_id)?;
            drop(tx);
            Ok((read, revision))
        })
    }

    fn hybrid_search(
        &self,
        workspace_id: &str,
        clauses: &[memory_core::search::Clause],
        expected_space: &str,
        query: &memory_core::dense::QueryVector,
        eligibility: &memory_core::search::Eligibility,
        depth: usize,
    ) -> Result<(memory_core::dense::HybridRead, u64), StoreError> {
        self.read_hook.run();
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            // one read transaction for both channels: a commit that lands meanwhile is seen by
            // neither, so they cannot disagree about a record or its revision
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            let (lexical, shares) = if clauses.is_empty() {
                (Vec::new(), Vec::new())
            } else {
                read::search_with_shares(
                    &tx,
                    workspace_id,
                    clauses,
                    eligibility,
                    depth,
                    Some(&self.elig),
                )?
            };
            // a write committed here must not change what the dense channel reads
            self.read_hook.run();
            let tuning = *self.tuning.lock().unwrap_or_else(|e| e.into_inner());
            let rt = dense::Runtime {
                segments: &self.segments,
                tuning,
                pool: self.pool_for(tuning.threads),
                times: &self.last_scan,
                elig: &self.elig,
            };
            let found = dense::search(
                &tx,
                workspace_id,
                expected_space,
                query,
                eligibility,
                depth,
                0,
                Some(&rt),
            )?;
            let revision = inbox::policy_revision(&tx, workspace_id)?;
            let head_seq: i64 = tx
                .query_row(
                    "SELECT commit_head FROM workspaces WHERE id = ?1",
                    [workspace_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            drop(tx);
            Ok((
                memory_core::dense::HybridRead {
                    lexical,
                    shares,
                    dense: found,
                    head_seq: head_seq as u64,
                },
                revision,
            ))
        })
    }
}

impl SqliteStore {
    /// `background`: derived-data work that must not delay canonical writes (ADR-0042).
    fn submit_lane(&self, cmd: WriteCommand, background: bool) -> Result<WriteOutcome, StoreError> {
        let before = self.purges.load(std::sync::atomic::Ordering::Acquire);
        let about = cmd.workspace_hint().map(str::to_string);
        let out = self.submit_lane_inner(cmd, background);
        // after the commit and before the caller hears about it: segments that hold vectors of
        // purged records are removed (or the acknowledgement is refused). The sweep always runs
        // (it retries unfinished obligations); its failure is reported to a caller only if a
        // purge committed while this call was in flight, so an unrelated writer is not told
        // about somebody else's pending purge, and a purging caller is never told "done" while
        // anything is left (concurrent callers can only err on the cautious side).
        let swept = self.sweep_derived();
        match (out, swept) {
            (Ok(o), Ok(())) => Ok(o),
            (Ok(o), Err(e)) => {
                // refused when a purge committed during this call, and also when the command is
                // about a workspace whose cleanup is still open: a retry or no-op of an already
                // committed purge must not be acknowledged while its obligation is unfinished
                let own = about.as_deref().is_some_and(|ws| {
                    self.segments
                        .unfinished
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .contains(ws)
                });
                if own || self.purges.load(std::sync::atomic::Ordering::Acquire) != before {
                    Err(e)
                } else {
                    Ok(o)
                }
            }
            (Err(e), _) => Err(e),
        }
    }

    /// Retire the derived segments of every workspace with an unfulfilled purge obligation (the
    /// rows of `derived_purge_seq`, committed together with the deletion of the vectors). One
    /// sweep at a time; a caller that finds the obligation already fulfilled by another sweep
    /// returns Ok (the files really are gone: a sweep marks an obligation fulfilled only after
    /// the workspace directory was removed and verified empty). A failure for one workspace never
    /// loses another's obligation: every workspace is attempted, and everything unfinished stays
    /// recorded and is retried by the next call.
    pub fn sweep_derived(&self) -> Result<(), StoreError> {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        if self.purges.load(Acquire) == self.swept.load(Acquire) {
            return Ok(());
        }
        let _g = self.segments.sweep_lock();
        // read before the table: a purge that committed before this value was taken is visible
        // to the read below
        let seen = self.purges.load(Acquire);
        if seen == self.swept.load(Acquire) {
            return Ok(());
        }
        self.segments.sweeps_started.fetch_add(1, AcqRel);
        let rows: Vec<(String, u64)> = {
            let lease = self.readers.get()?;
            let mut stmt = lease
                .conn()
                .prepare("SELECT workspace_id, seq FROM derived_purge_seq ORDER BY workspace_id")
                .map_err(db_err)?;
            stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?
        };
        let mut failed = 0usize;
        let mut open = std::collections::HashSet::new();
        for (ws, seq) in rows {
            if self.segments.retired_seq(&ws) >= seq {
                continue;
            }
            // metadata of purged records must not linger in memory either
            self.elig.drop_workspace(&ws);
            match self.segments.retire_workspace(&ws, self.opts.purge_wait) {
                Ok(()) => self.segments.mark_retired(&ws, seq),
                Err(()) => {
                    failed += 1;
                    open.insert(ws);
                }
            }
        }
        *self
            .segments
            .unfinished
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = open;
        if failed == 0 {
            self.swept.store(seen, std::sync::atomic::Ordering::Release);
            Ok(())
        } else {
            Err(StoreError::Internal(format!(
                "committed, but derived vector segments of {failed} workspace(s) may still retain purged data (a reader, a build or a file removal did not finish): the purge is not complete, retry"
            )))
        }
    }

    /// Dense-search engine settings (evaluation and tests; the default is the segment engine).
    pub fn set_dense_tuning(&self, t: dense::DenseTuning) {
        *self.tuning.lock().unwrap_or_else(|e| e.into_inner()) = t;
    }

    pub fn set_dense_tuning_get(&self) -> dense::DenseTuning {
        *self.tuning.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn segment_counters(&self) -> segment::SegmentCounters {
        self.segments.counters()
    }

    /// Wait until no segment build is running.
    pub fn wait_segments_idle(&self, wait: Duration) -> bool {
        self.segments.wait_idle(wait)
    }

    /// Timings of the last segment scan (scan, selection, rescoring), for the evaluation.
    pub fn last_scan_times(&self) -> Option<segment::ScanTimes> {
        self.last_scan
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    #[doc(hidden)]
    pub fn fault_damage_next_segment(&self, mode: u8) {
        self.segments
            .corrupt_next
            .store(mode, std::sync::atomic::Ordering::Release);
    }

    #[doc(hidden)]
    pub fn fault_slow_segment_builds(&self, micros_per_row: u64) {
        self.segments
            .build_delay_us
            .store(micros_per_row, std::sync::atomic::Ordering::Release);
    }

    #[doc(hidden)]
    pub fn last_segment_error(&self) -> Option<String> {
        self.segments
            .last_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Hold a reader lease on the workspace's segment, as a running search would (tests).
    pub fn eligibility_counters(&self) -> EligibilityCounters {
        self.elig.counters()
    }

    /// Tests: hold the published snapshot of a workspace, as a running request would.
    #[doc(hidden)]
    pub fn hold_eligibility_snapshot(&self, ws: &str) -> Option<EligibilityLease> {
        self.elig.hold(ws).map(EligibilityLease)
    }

    /// Tests: park every finished build before it is published (`true`), or release them.
    #[doc(hidden)]
    pub fn fault_pause_eligibility_publish(&self, on: bool) {
        self.elig.set_pause_publish(on);
    }

    /// Tests: builds currently parked by the pause above.
    #[doc(hidden)]
    pub fn eligibility_builds_parked(&self) -> u64 {
        self.elig.parked()
    }

    /// Wait until no eligibility snapshot is being built (tests and benchmarks).
    pub fn wait_eligibility_idle(&self, wait: Duration) -> bool {
        self.elig.wait_idle(wait)
    }

    /// Tests: the eligible records of a workspace as decided by SQLite (the reference) and, if a
    /// fresh snapshot exists for the current generation, by the materialization:
    /// `(rid, revision, commit, token count)`, sorted. The snapshot is read in the same read
    /// transaction as the reference, as a request would.
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn eligibility_sets_for_test(
        &self,
        workspace_id: &str,
        e: &memory_core::search::Eligibility,
    ) -> Result<(Vec<(i64, i64, i64, i64)>, Option<Vec<(i64, i64, i64, i64)>>), StoreError> {
        let lease = self.readers.get()?;
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        let tokens = rank::eligible_rows(&tx, workspace_id, e)?;
        let mut reference: Vec<(i64, i64, i64, i64)> =
            rank::eligible_compact(&tx, workspace_id, e)?
                .into_iter()
                .map(|m| {
                    (
                        m.rid,
                        m.rev,
                        m.commit,
                        tokens.get(&m.rid).copied().unwrap_or(-1),
                    )
                })
                .collect();
        reference.sort_unstable();
        let fresh = eligibility::generation(&tx, workspace_id)
            .and_then(|g| self.elig.get(workspace_id, g))
            .map(|s| {
                let rows = s.rows(e);
                let mut v: Vec<(i64, i64, i64, i64)> = s
                    .compact(e)
                    .into_iter()
                    .map(|m| {
                        (
                            m.rid,
                            m.rev,
                            m.commit,
                            rows.get(&m.rid).copied().unwrap_or(-1),
                        )
                    })
                    .collect();
                v.sort_unstable();
                v
            });
        Ok((reference, fresh))
    }

    /// Tests: ask for a snapshot of the workspace without waiting for the build.
    #[doc(hidden)]
    pub fn request_eligibility_build_for_test(&self, workspace_id: &str) {
        let g = {
            let lease = self.readers.get().expect("reader");
            eligibility::generation(lease.conn(), workspace_id).unwrap_or(0)
        };
        self.elig.request_build(workspace_id, g);
    }

    /// Tests: ask for a snapshot of the workspace and wait for the build.
    #[doc(hidden)]
    pub fn build_eligibility_snapshot_for_test(&self, workspace_id: &str) {
        self.elig.wait_idle(Duration::from_secs(60));
        self.request_eligibility_build_for_test(workspace_id);
        self.elig.wait_idle(Duration::from_secs(60));
    }

    #[doc(hidden)]
    pub fn fault_fail_segment_removals(&self, on: bool) {
        self.segments
            .fail_removals
            .store(on, std::sync::atomic::Ordering::Release);
    }

    #[doc(hidden)]
    pub fn sweeps_started(&self) -> u64 {
        self.segments
            .sweeps_started
            .load(std::sync::atomic::Ordering::Acquire)
    }

    #[doc(hidden)]
    pub fn hold_segment_lease(&self, ws: &str) -> Option<SegmentLease> {
        self.segments.any_lease(ws).map(SegmentLease)
    }

    /// Directory of the derived segments (they are sensitive; tests assert where they are not).
    pub fn derived_dir(&self) -> std::path::PathBuf {
        self.segments.root().to_path_buf()
    }

    fn pool_for(&self, threads: usize) -> Option<std::sync::Arc<rayon::ThreadPool>> {
        if threads <= 1 {
            return None;
        }
        let mut pools = self.pools.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = pools.get(&threads) {
            return Some(p.clone());
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("kaiwen-scan-{i}"))
            .build()
            .ok()?;
        let pool = std::sync::Arc::new(pool);
        pools.insert(threads, pool.clone());
        Some(pool)
    }

    fn submit_lane_inner(
        &self,
        cmd: WriteCommand,
        background: bool,
    ) -> Result<WriteOutcome, StoreError> {
        let (reply, rx) = sync_channel(1);
        let sender = self
            .tx
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| StoreError::Internal("the store is shutting down".into()))?;
        let deadline = Instant::now() + self.opts.enqueue_wait;
        let submitted = Instant::now();
        let taken = std::sync::Arc::new(std::sync::OnceLock::new());
        let job = Job {
            cmd,
            reply,
            submitted,
            taken: taken.clone(),
        };
        if background {
            // wait for room in the small background queue, then wake the writer if it is idle
            let mut q = self
                .background
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            while q.len() >= BACKGROUND_CAP {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(StoreError::QueueFull); // nothing was admitted
                }
                q = self
                    .background
                    .room
                    .wait_timeout(q, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            q.push_back(job);
            drop(q);
            // a full channel already holds messages that wake the writer
            let _ = sender.try_send(Msg::Wake);
            return self.await_reply(&rx, submitted, &taken);
        }
        let mut backoff = Duration::from_micros(200);
        let mut msg = Msg::Fg(job);
        loop {
            match sender.try_send(msg) {
                Ok(()) => {
                    self.group_hook
                        .queued
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => {
                    return Err(StoreError::Internal("the store is shutting down".into()));
                }
                Err(TrySendError::Full(m)) => {
                    if Instant::now() >= deadline {
                        return Err(StoreError::QueueFull); // nothing was admitted
                    }
                    msg = m;
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_millis(10));
                }
            }
        }
        drop(sender);
        self.await_reply(&rx, submitted, &taken)
    }

    fn await_reply(
        &self,
        rx: &Receiver<Result<WriteOutcome, StoreError>>,
        submitted: Instant,
        taken: &std::sync::OnceLock<Instant>,
    ) -> Result<WriteOutcome, StoreError> {
        let began = Instant::now();
        match rx.recv_timeout(self.opts.ack_timeout) {
            Ok(r) => r,
            // admitted: outcome unknown
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                self.probe.record(
                    TimeoutOrigin::AckWait,
                    began.elapsed(),
                    taken.get().map(|t| t.duration_since(submitted)),
                    // only observed: the reply is dropped either way, the contract is unchanged
                    rx.try_recv().is_ok(),
                );
                Err(StoreError::Timeout)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err(StoreError::Internal("the writer stopped".into()))
            }
        }
    }

    fn index_cmd(
        &self,
        cmd: memory_core::index::IndexCommand,
    ) -> Result<memory_core::index::IndexOutcome, StoreError> {
        use memory_core::index::IndexCommand as C;
        let background = matches!(
            cmd,
            C::Claim { .. } | C::CompleteBatch { .. } | C::Fail { .. }
        );
        let cmd = WriteCommand::Index(Box::new(cmd));
        let out = if background {
            self.submit_lane(cmd, true)?
        } else {
            self.submit(cmd)?
        };
        match out {
            WriteOutcome::Index(o) => Ok(o),
            _ => Err(StoreError::Internal("unexpected outcome".into())),
        }
    }
}

impl Store for SqliteStore {
    fn read_view(
        &self,
        workspace_id: &str,
        f: &mut dyn FnMut(&dyn memory_core::review::ReadView) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        // the visitor keeps what it was shown, so it is never run twice
        self.barrier
            .read_once(workspace_id, self.opts.busy_timeout, || {
                let lease = self.readers.get()?;
                let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
                f(&versioning::SqlGraph {
                    c: &tx,
                    ws: workspace_id,
                })
            })
    }

    fn write_purge_ledger(&self) -> Result<(), StoreError> {
        let c = rusqlite::Connection::open(self.paths.db()).map_err(migrate::db_err)?;
        c.busy_timeout(self.opts.busy_timeout)
            .map_err(migrate::db_err)?;
        vault::write_purge_ledger(&c, &self.paths)
    }
    fn truncate_wal(&self) -> Result<bool, StoreError> {
        let c = rusqlite::Connection::open(self.paths.db()).map_err(migrate::db_err)?;
        c.busy_timeout(self.opts.busy_timeout)
            .map_err(migrate::db_err)?;
        let busy: i64 = c
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
            .map_err(migrate::db_err)?;
        Ok(busy == 0)
    }
    fn authenticate(&self, token_sha256: &str) -> Result<Option<Principal>, StoreError> {
        read::authenticate(self.readers.get()?.conn(), token_sha256)
    }
    fn workspace(&self, id: &str) -> Result<Option<Workspace>, StoreError> {
        read::workspace(self.readers.get()?.conn(), id)
    }
    fn grant(&self, principal_id: &str, workspace_id: &str) -> Result<Option<Grant>, StoreError> {
        read::grant(self.readers.get()?.conn(), principal_id, workspace_id)
    }
    fn list_workspaces(&self, principal: &Principal) -> Result<Vec<Workspace>, StoreError> {
        read::list_workspaces(self.readers.get()?.conn(), principal)
    }
    fn principal_exists(&self, principal_id: &str) -> Result<bool, StoreError> {
        read::principal_exists(self.readers.get()?.conn(), principal_id)
    }
    fn project(&self, workspace_id: &str, project_id: &str) -> Result<Option<Project>, StoreError> {
        read::project(self.readers.get()?.conn(), workspace_id, project_id)
    }
    fn list_projects(&self, workspace_id: &str) -> Result<Vec<Project>, StoreError> {
        read::list_projects(self.readers.get()?.conn(), workspace_id)
    }
    fn get_memory(
        &self,
        workspace_id: &str,
        memory_id: &str,
    ) -> Result<Option<MemoryRecord>, StoreError> {
        self.content(workspace_id, || {
            read::get_memory(self.readers.get()?.conn(), workspace_id, memory_id)
        })
    }
    fn list_memories(
        &self,
        workspace_id: &str,
        q: &ListQuery,
    ) -> Result<Vec<MemoryRecord>, StoreError> {
        self.content(workspace_id, || {
            read::list_memories(self.readers.get()?.conn(), workspace_id, q)
        })
    }
    fn history(
        &self,
        workspace_id: &str,
        memory_id: &str,
    ) -> Result<Vec<RevisionEntry>, StoreError> {
        self.content(workspace_id, || {
            read::history(self.readers.get()?.conn(), workspace_id, memory_id)
        })
    }
    fn search(
        &self,
        workspace_id: &str,
        clauses: &[memory_core::search::Clause],
        eligibility: &memory_core::search::Eligibility,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<SearchHit>, u64), StoreError> {
        self.read_hook.run();
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            // one read transaction: eligibility, statistics, records and policy revision agree
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            let hits = read::search_with(
                &tx,
                workspace_id,
                clauses,
                eligibility,
                limit,
                offset,
                Some(&self.elig),
            )?;
            let revision = inbox::policy_revision(&tx, workspace_id)?;
            drop(tx);
            Ok((hits, revision))
        })
    }

    fn historical_snapshot(
        &self,
        workspace_id: &str,
        seq: u64,
        caps: &memory_core::history::HistoryCaps,
    ) -> Result<memory_core::history::HistoricalRead, StoreError> {
        self.read_hook.run();
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            // one read transaction: every row of the snapshot comes from the same WAL snapshot
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            let out = history::snapshot(&tx, workspace_id, seq, caps);
            drop(tx);
            out
        })
    }
    fn bm25_over(
        &self,
        workspace_id: &str,
        normalization: memory_core::search::Normalization,
        docs: &[(String, String, String)],
        clauses: &[memory_core::search::Clause],
    ) -> Result<std::collections::HashMap<String, f64>, StoreError> {
        history::bm25_over(workspace_id, normalization, docs, clauses)
    }
    fn redaction_targets(
        &self,
        workspace_id: &str,
        ids: &[String],
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        self.read_hook.run();
        // a last check before an answer: it also refuses when a redaction is owed by now
        self.content(workspace_id, || {
            history::redaction_targets(self.readers.get()?.conn(), workspace_id, ids)
        })
    }
    fn branch_read(
        &self,
        workspace_id: &str,
        principal_id: &str,
        branch_id: &str,
        query: &memory_core::branch::BranchQuery,
    ) -> Result<memory_core::branch::BranchRead, StoreError> {
        self.read_hook.run();
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
            branch::read(&tx, workspace_id, principal_id, branch_id, query)
        })
    }
    fn merge_parents(
        &self,
        workspace_id: &str,
        main_seq: u64,
    ) -> Result<Option<memory_core::branch::MergeParents>, StoreError> {
        branch::merge_parents(self.readers.get()?.conn(), workspace_id, main_seq)
    }
    fn list_branches(
        &self,
        workspace_id: &str,
    ) -> Result<Vec<memory_core::branch::Branch>, StoreError> {
        branch::list(self.readers.get()?.conn(), workspace_id)
    }
    fn get_branch(
        &self,
        workspace_id: &str,
        branch_id: &str,
    ) -> Result<Option<memory_core::branch::Branch>, StoreError> {
        branch::get(self.readers.get()?.conn(), workspace_id, branch_id)
    }
    fn branch_grantees(
        &self,
        workspace_id: &str,
        branch_id: &str,
    ) -> Result<Vec<String>, StoreError> {
        branch::grantees(self.readers.get()?.conn(), workspace_id, branch_id)
    }
    fn list_commits(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        before_seq: Option<u64>,
        limit: usize,
    ) -> Result<Vec<CommitSummary>, StoreError> {
        self.content(workspace_id, || {
            versioning::list_commits(
                self.readers.get()?.conn(),
                workspace_id,
                memory_id,
                before_seq,
                limit,
            )
        })
    }
    fn get_commit(
        &self,
        workspace_id: &str,
        seq: u64,
    ) -> Result<Option<CommitSummary>, StoreError> {
        self.content(workspace_id, || {
            versioning::get_commit(self.readers.get()?.conn(), workspace_id, seq)
        })
    }
    fn resolve_commit(
        &self,
        workspace_id: &str,
        reference: &str,
    ) -> Result<Option<u64>, StoreError> {
        self.content(workspace_id, || {
            versioning::resolve_commit(self.readers.get()?.conn(), workspace_id, reference)
        })
    }
    fn list_evidence(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        rev: Option<u64>,
    ) -> Result<Vec<EvidenceRecord>, StoreError> {
        self.content(workspace_id, || {
            versioning::list_evidence(self.readers.get()?.conn(), workspace_id, memory_id, rev)
        })
    }
    fn get_evidence(
        &self,
        workspace_id: &str,
        id: &str,
    ) -> Result<Option<EvidenceRecord>, StoreError> {
        self.content(workspace_id, || {
            versioning::get_evidence(self.readers.get()?.conn(), workspace_id, id)
        })
    }
    fn list_relations(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        include_removed: bool,
    ) -> Result<Vec<Relation>, StoreError> {
        self.content(workspace_id, || {
            versioning::list_relations(
                self.readers.get()?.conn(),
                workspace_id,
                memory_id,
                include_removed,
            )
        })
    }
    fn get_relation(&self, workspace_id: &str, id: &str) -> Result<Option<Relation>, StoreError> {
        self.content(workspace_id, || {
            versioning::get_relation(self.readers.get()?.conn(), workspace_id, id)
        })
    }
    fn memory_rev_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
    ) -> Result<Option<u64>, StoreError> {
        self.content(workspace_id, || {
            versioning::memory_rev_as_of(self.readers.get()?.conn(), workspace_id, memory_id, seq)
        })
    }
    fn memory_archived_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
    ) -> Result<bool, StoreError> {
        self.content(workspace_id, || {
            versioning::memory_archived_as_of(
                self.readers.get()?.conn(),
                workspace_id,
                memory_id,
                seq,
            )
        })
    }
    fn memory_marks_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
    ) -> Result<Vec<memory_core::graph::AsOfMark>, StoreError> {
        self.content(workspace_id, || {
            versioning::marks_as_of(self.readers.get()?.conn(), workspace_id, memory_id, seq)
        })
    }
    fn relations_as_of(
        &self,
        workspace_id: &str,
        memory_id: &str,
        seq: u64,
        scan: &memory_core::graph::EdgeScan,
        after: memory_core::graph::After,
        limit: usize,
    ) -> Result<Vec<memory_core::graph::AsOfEdge>, StoreError> {
        self.read_hook.run();
        self.content(workspace_id, || {
            versioning::relations_as_of(
                self.readers.get()?.conn(),
                workspace_id,
                memory_id,
                seq,
                scan,
                after,
                limit,
            )
        })
    }
    fn list_tags(&self, workspace_id: &str) -> Result<Vec<Tag>, StoreError> {
        self.content(workspace_id, || {
            versioning::list_tags(self.readers.get()?.conn(), workspace_id)
        })
    }
    fn impact(
        &self,
        workspace_id: &str,
        seeds: &[memory_core::deps::Seed],
        limits: &memory_core::deps::DependencyLimits,
    ) -> Result<ImpactResult, StoreError> {
        self.content(workspace_id, || {
            let lease = self.readers.get()?;
            // one read snapshot: the whole evaluation sees a single consistent state
            let g = versioning::SqlGraph {
                c: lease.conn(),
                ws: workspace_id,
            };
            let plan = memory_core::deps::plan(&g, seeds, limits, false).map_err(|e| match e {
                memory_core::deps::PlanError::Store(s) => s,
                memory_core::deps::PlanError::Overflow { .. } => {
                    StoreError::Internal("unexpected overflow".into())
                }
            })?;
            Ok(ImpactResult { plan })
        })
    }

    fn submit(&self, cmd: WriteCommand) -> Result<WriteOutcome, StoreError> {
        if let WriteCommand::M3(m) = &cmd
            && matches!(**m, memory_core::inbox::M3Command::SaveReceipt(..))
        {
            self.receipt_hook.run();
        }
        let claim = matches!(&cmd, WriteCommand::M3(m)
            if matches!(**m, memory_core::inbox::M3Command::ClaimEvents { .. }));
        let out = self.submit_lane(cmd, false);
        if claim {
            self.claim_hook.run();
        }
        out
    }
    fn health(&self) -> Result<Health, StoreError> {
        let c = self.readers.get()?;
        c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0))
            .map_err(migrate::db_err)?;
        Ok(Health {
            status: "ok".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            schema_version: self.schema_version,
            queue_capacity: self.opts.queue_capacity,
        })
    }

    fn status(&self) -> Result<StorageStatus, StoreError> {
        let c = self.readers.get()?;
        let cnt = |sql: &str| -> Result<u64, StoreError> {
            c.query_row(sql, [], |r| r.get::<_, i64>(0))
                .map(|v| v as u64)
                .map_err(migrate::db_err)
        };
        let txt = |sql: &str| -> Result<String, StoreError> {
            c.query_row(sql, [], |r| r.get::<_, String>(0))
                .map_err(migrate::db_err)
        };
        let len = |p: std::path::PathBuf| std::fs::metadata(p).map_or(0, |m| m.len());
        let mut wal = self.paths.db().into_os_string();
        wal.push("-wal");
        Ok(StorageStatus {
            schema_version: self.schema_version,
            journal_mode: txt("PRAGMA journal_mode")?,
            synchronous: "FULL (enforced on the writer connection)".into(),
            foreign_keys: cnt("PRAGMA foreign_keys")? == 1,
            // On a fresh connection: one that checked the FTS5 index before another connection
            // wrote to it reports a false checksum mismatch (seen with SQLite 3.54.1).
            integrity: vault::open_reader(&self.paths.db(), self.opts.busy_timeout)?
                .query_row("PRAGMA quick_check", [], |r| r.get(0))
                .map_err(migrate::db_err)?,
            database_bytes: len(self.paths.db()),
            wal_bytes: len(wal.into()),
            workspaces: cnt("SELECT COUNT(*) FROM workspaces")?,
            memories: cnt("SELECT COUNT(*) FROM current_state")?,
            commits: cnt("SELECT COUNT(*) FROM commits")?,
            normalization: self.opts.search.normalization.as_str().to_string(),
        })
    }

    fn backup_to(&self, dest: &Path) -> Result<BackupInfo, StoreError> {
        backup_database(&self.paths.db(), dest, self.opts.busy_timeout)
    }
}
