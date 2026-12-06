//! SQLite implementation of the Kaiwen Memory storage port.
//!
//! * ONE dedicated OS thread owns the only write connection (never an async worker).
//! * Writes enter a BOUNDED queue; a full queue is reported (`QueueFull`), never buffered
//!   without limit. Queued commands are folded into group transactions (one fsync, one SAVEPOINT
//!   per command); acknowledgement happens only after COMMIT returned (`synchronous=FULL`).
//! * Reads use a small pool of read-only connections (WAL snapshots).
//! * All SQL lives in this crate; callers speak only the `Store` port.

pub mod acl;
pub mod config;
mod inbox;
mod index;
pub mod migrate;
pub mod rank;
mod read;
mod redact;
pub mod vault;
mod versioning;
mod write;

pub use config::{CaptureSettings, DaemonSettings, EventSettings, SearchSettings, VaultConfig};
pub use redact::MARKER as REDACTION_MARKER;
pub use vault::{
    Check, CheckStatus, InitOptions, Initialized, ManagedBackup, Restored, VaultPaths,
    acquire_daemon_lock, backup_database, check_location, compact, default_data_dir,
    delete_managed_backup, diagnose, init_vault, ledger_for_restore, lock_is_held, managed_backups,
    manifest_path, purge_ledger_path, rebuild_index, replace_secret, reset_owner_token,
    restore_vault, restore_with_ledger, upgrade_schema, verify_backup, write_new_secret,
};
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
        })
    }
}

struct Job {
    cmd: WriteCommand,
    reply: SyncSender<Result<WriteOutcome, StoreError>>,
}

struct ReadPool {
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
        let deadline = Instant::now() + self.busy;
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
                return Err(StoreError::Timeout);
            }
            st = self.cv.wait_timeout(st, left).unwrap().0;
        }
    }
}

pub struct SqliteStore {
    paths: VaultPaths,
    opts: StoreOptions,
    readers: ReadPool,
    tx: Mutex<Option<SyncSender<Job>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
    faults: Faults,
    read_hook: ReadHook,
    schema_version: u32,
}

/// Test facility, like `Faults`: runs before a search or a context snapshot is read, so that a
/// concurrent change can be placed exactly there.
#[derive(Default)]
pub struct ReadHook(std::sync::Mutex<Option<Box<dyn FnMut() + Send>>>);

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
        vault::finish_redactions(&conn, &paths)?;
        let faults = Faults::default();
        let (tx, rx) = sync_channel::<Job>(opts.queue_capacity.max(1));
        let (cfg, group_max, delay, f2) = (
            opts.search,
            opts.group_max.max(1),
            opts.writer_delay,
            faults.clone(),
        );
        let handle = std::thread::Builder::new()
            .name("kaiwen-writer".into())
            .spawn(move || writer_loop(conn, &rx, cfg, group_max, delay, &f2))
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        let readers = ReadPool {
            path: paths.db(),
            busy: opts.busy_timeout,
            cap: opts.readers.max(1),
            state: Mutex::new((Vec::new(), 0)),
            cv: Condvar::new(),
        };
        Ok(Self {
            paths,
            opts,
            readers,
            tx: Mutex::new(Some(tx)),
            handle: Mutex::new(Some(handle)),
            faults,
            read_hook: ReadHook::default(),
            schema_version,
        })
    }

    #[doc(hidden)]
    pub fn read_hook(&self) -> &ReadHook {
        &self.read_hook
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

fn writer_loop(
    mut conn: Connection,
    rx: &Receiver<Job>,
    cfg: SearchConfig,
    group_max: usize,
    delay: Duration,
    faults: &Faults,
) {
    while let Ok(first) = rx.recv() {
        let mut jobs = vec![first];
        while jobs.len() < group_max {
            match rx.try_recv() {
                Ok(j) => jobs.push(j),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let cmds: Vec<WriteCommand> = jobs.iter().map(|j| j.cmd.clone()).collect();
        let results = write::exec_group(&mut conn, &cmds, cfg, faults);
        for (job, res) in jobs.into_iter().zip(results) {
            let _ = job.reply.send(res); // the caller may have timed out; the outcome is durable anyway
        }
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
    fn complete_job(
        &self,
        job: &memory_core::index::IndexJob,
        vectors: &[Vec<f32>],
    ) -> Result<memory_core::index::Completion, StoreError> {
        match self.index_cmd(memory_core::index::IndexCommand::Complete {
            job: job.clone(),
            vectors: vectors.to_vec(),
        })? {
            memory_core::index::IndexOutcome::Completion(c) => Ok(c),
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
        let lease = self.readers.get()?;
        // one snapshot: eligibility, current revisions and vectors agree
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        index::eligible(&tx, workspace_id, space_id, eligibility)
    }
}

impl SqliteStore {
    fn index_cmd(
        &self,
        cmd: memory_core::index::IndexCommand,
    ) -> Result<memory_core::index::IndexOutcome, StoreError> {
        match self.submit(WriteCommand::Index(Box::new(cmd)))? {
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
        let lease = self.readers.get()?;
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        f(&versioning::SqlGraph {
            c: &tx,
            ws: workspace_id,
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
        read::get_memory(self.readers.get()?.conn(), workspace_id, memory_id)
    }
    fn list_memories(
        &self,
        workspace_id: &str,
        q: &ListQuery,
    ) -> Result<Vec<MemoryRecord>, StoreError> {
        read::list_memories(self.readers.get()?.conn(), workspace_id, q)
    }
    fn history(
        &self,
        workspace_id: &str,
        memory_id: &str,
    ) -> Result<Vec<RevisionEntry>, StoreError> {
        read::history(self.readers.get()?.conn(), workspace_id, memory_id)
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
        let lease = self.readers.get()?;
        // one read transaction: eligibility, statistics, records and policy revision agree
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        let hits = read::search(&tx, workspace_id, clauses, eligibility, limit, offset)?;
        let revision = inbox::policy_revision(&tx, workspace_id)?;
        drop(tx);
        Ok((hits, revision))
    }

    fn list_commits(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        before_seq: Option<u64>,
        limit: usize,
    ) -> Result<Vec<CommitSummary>, StoreError> {
        versioning::list_commits(
            self.readers.get()?.conn(),
            workspace_id,
            memory_id,
            before_seq,
            limit,
        )
    }
    fn get_commit(
        &self,
        workspace_id: &str,
        seq: u64,
    ) -> Result<Option<CommitSummary>, StoreError> {
        versioning::get_commit(self.readers.get()?.conn(), workspace_id, seq)
    }
    fn resolve_commit(
        &self,
        workspace_id: &str,
        reference: &str,
    ) -> Result<Option<u64>, StoreError> {
        versioning::resolve_commit(self.readers.get()?.conn(), workspace_id, reference)
    }
    fn list_evidence(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        rev: Option<u64>,
    ) -> Result<Vec<EvidenceRecord>, StoreError> {
        versioning::list_evidence(self.readers.get()?.conn(), workspace_id, memory_id, rev)
    }
    fn get_evidence(
        &self,
        workspace_id: &str,
        id: &str,
    ) -> Result<Option<EvidenceRecord>, StoreError> {
        versioning::get_evidence(self.readers.get()?.conn(), workspace_id, id)
    }
    fn list_relations(
        &self,
        workspace_id: &str,
        memory_id: Option<&str>,
        include_removed: bool,
    ) -> Result<Vec<Relation>, StoreError> {
        versioning::list_relations(
            self.readers.get()?.conn(),
            workspace_id,
            memory_id,
            include_removed,
        )
    }
    fn get_relation(&self, workspace_id: &str, id: &str) -> Result<Option<Relation>, StoreError> {
        versioning::get_relation(self.readers.get()?.conn(), workspace_id, id)
    }
    fn list_tags(&self, workspace_id: &str) -> Result<Vec<Tag>, StoreError> {
        versioning::list_tags(self.readers.get()?.conn(), workspace_id)
    }
    fn impact(
        &self,
        workspace_id: &str,
        seeds: &[memory_core::deps::Seed],
        limits: &memory_core::deps::DependencyLimits,
    ) -> Result<ImpactResult, StoreError> {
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
    }

    fn submit(&self, cmd: WriteCommand) -> Result<WriteOutcome, StoreError> {
        let (reply, rx) = sync_channel(1);
        let sender = self
            .tx
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| StoreError::Internal("the store is shutting down".into()))?;
        let deadline = Instant::now() + self.opts.enqueue_wait;
        let mut job = Job { cmd, reply };
        let mut backoff = Duration::from_micros(200);
        loop {
            match sender.try_send(job) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => {
                    return Err(StoreError::Internal("the store is shutting down".into()));
                }
                Err(TrySendError::Full(j)) => {
                    if Instant::now() >= deadline {
                        return Err(StoreError::QueueFull); // nothing was admitted
                    }
                    job = j;
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_millis(10));
                }
            }
        }
        drop(sender);
        match rx.recv_timeout(self.opts.ack_timeout) {
            Ok(r) => r,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(StoreError::Timeout), // admitted: outcome unknown
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err(StoreError::Internal("the writer stopped".into()))
            }
        }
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
