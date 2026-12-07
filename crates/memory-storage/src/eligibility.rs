//! Materialized eligibility metadata (ADR-0046): an immutable, in-memory, compact copy of exactly
//! the inputs of the eligibility decision of one workspace at one canonical generation, evaluated
//! per request with the request's own scope. SQLite (`rank::eligible_rows`) stays the reference;
//! this module is used only when its generation equals the one read in the request's snapshot.
//!
//! Nothing here decides authorization from anything but the scope argument: no principal, no
//! grant, no cached decision. A snapshot is refused (the caller falls back to SQLite) for any
//! value it cannot represent exactly.

use crate::rank::EligibleMeta;
use crate::segment::id_hash;
use memory_core::search::{Eligibility, ProjectScope};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering as AtOrd};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Record handles above this are not materialized (the dense mask has the same limit).
const MAX_RID: i64 = 32 << 20;
const MISSING: u32 = u32::MAX;

const ACTIVE: u8 = 1;
const HAS_TOKENS: u8 = 2;
const CURRENT: u8 = 4;

pub(crate) struct Snapshot {
    pub(crate) ws: String,
    pub(crate) generation: u64,
    rid: Vec<u32>,
    flags: Vec<u8>,
    validity: Vec<u8>,
    privacy: Vec<i64>,
    /// 0: no project, else 1 + index into `projects`
    project: Vec<u32>,
    tokens: Vec<u32>,
    rev: Vec<u64>,
    commit: Vec<u64>,
    hash: Vec<u64>,
    projects: Vec<String>,
    validities: Vec<String>,
    /// live `depends_on` / `derived_from` edges (source, destination or `MISSING`)
    edges: Vec<(u32, u32)>,
    /// edges grouped by destination: `rev_src[rev_off[d]..rev_off[d + 1]]` are their sources
    rev_off: Vec<u32>,
    rev_src: Vec<u32>,
}

impl Snapshot {
    pub(crate) fn bytes(&self) -> usize {
        let n = self.rid.len();
        n * (4 + 1 + 1 + 8 + 4 + 4 + 8 + 8 + 8)
            + self.edges.len() * 8
            + self.rev_off.len() * 4
            + self.rev_src.len() * 4
            + self.projects.iter().map(|p| p.len() + 24).sum::<usize>()
            + 256
    }

    /// Read the snapshot of one workspace from `c`, which must be inside one read transaction.
    /// `None` when something cannot be represented exactly (the caller then never uses it).
    fn read(c: &Connection, ws: &str, generation: u64) -> Result<Option<Snapshot>, String> {
        let e = |x: rusqlite::Error| x.to_string();
        let mut s = Snapshot {
            ws: ws.to_string(),
            generation,
            rid: Vec::new(),
            flags: Vec::new(),
            validity: Vec::new(),
            privacy: Vec::new(),
            project: Vec::new(),
            tokens: Vec::new(),
            rev: Vec::new(),
            commit: Vec::new(),
            hash: Vec::new(),
            projects: Vec::new(),
            validities: Vec::new(),
            edges: Vec::new(),
            rev_off: Vec::new(),
            rev_src: Vec::new(),
        };
        let mut project_ix: HashMap<String, u32> = HashMap::new();
        let mut validity_ix: HashMap<String, u8> = HashMap::new();
        let mut by_id: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut last_rid = -1i64;
        {
            let mut st = c
                .prepare(
                    "SELECT rid, status, privacy, project_id, validity, fts_tokens, rev, commit_seq, memory_id
                     FROM current_state INDEXED BY idx_current_compact WHERE workspace_id = ?1 ORDER BY rid",
                )
                .map_err(e)?;
            let mut q = st.query([ws]).map_err(e)?;
            while let Some(r) = q.next().map_err(e)? {
                let rid: i64 = r.get(0).map_err(e)?;
                if !(0..=MAX_RID).contains(&rid) || rid <= last_rid {
                    return Ok(None);
                }
                last_rid = rid;
                let status: String = r.get(1).map_err(e)?;
                let privacy: i64 = r.get(2).map_err(e)?;
                let project: Option<String> = r.get(3).map_err(e)?;
                let validity: String = r.get(4).map_err(e)?;
                let tokens: Option<i64> = r.get(5).map_err(e)?;
                let rev: i64 = r.get(6).map_err(e)?;
                let commit: i64 = r.get(7).map_err(e)?;
                let id: String = r.get(8).map_err(e)?;
                if rev <= 0 || commit < 0 {
                    return Ok(None);
                }
                if let Some(t) = tokens
                    && !(0..=i64::from(u32::MAX)).contains(&t)
                {
                    return Ok(None);
                }
                let vcode = match validity_ix.get(&validity) {
                    Some(c) => *c,
                    None => {
                        let c = u8::try_from(validity_ix.len()).map_err(|_| "validity")?;
                        validity_ix.insert(validity.clone(), c);
                        s.validities.push(validity.clone());
                        c
                    }
                };
                let pcode = match project {
                    None => 0,
                    Some(p) => match project_ix.get(&p) {
                        Some(c) => *c,
                        None => {
                            let c = u32::try_from(project_ix.len() + 1).map_err(|_| "project")?;
                            project_ix.insert(p.clone(), c);
                            s.projects.push(p);
                            c
                        }
                    },
                };
                let idx = u32::try_from(s.rid.len()).map_err(|_| "records")?;
                by_id.insert(id.as_bytes().to_vec(), idx);
                let mut flags = 0u8;
                if status == "active" {
                    flags |= ACTIVE;
                }
                if tokens.is_some() {
                    flags |= HAS_TOKENS;
                }
                if validity == "current" {
                    flags |= CURRENT;
                }
                s.rid.push(rid as u32);
                s.flags.push(flags);
                s.validity.push(vcode);
                s.privacy.push(privacy);
                s.project.push(pcode);
                s.tokens.push(tokens.unwrap_or(0) as u32);
                s.rev.push(rev as u64);
                s.commit.push(commit as u64);
                s.hash.push(id_hash(id.as_bytes()));
            }
        }
        {
            let mut st = c
                .prepare(
                    "SELECT src_memory_id, dst_memory_id FROM relations
                     WHERE workspace_id = ?1 AND removed_commit_seq IS NULL AND kind IN ('depends_on', 'derived_from')",
                )
                .map_err(e)?;
            let mut q = st.query([ws]).map_err(e)?;
            while let Some(r) = q.next().map_err(e)? {
                let src: String = r.get(0).map_err(e)?;
                let dst: String = r.get(1).map_err(e)?;
                // a source without a current row is never a candidate: nothing to mark
                let Some(&si) = by_id.get(src.as_bytes()) else {
                    continue;
                };
                let di = by_id.get(dst.as_bytes()).copied().unwrap_or(MISSING);
                s.edges.push((si, di));
            }
        }
        let n = s.rid.len();
        let mut count = vec![0u32; n + 1];
        for (_, d) in &s.edges {
            if *d != MISSING {
                count[*d as usize + 1] += 1;
            }
        }
        for i in 0..n {
            count[i + 1] += count[i];
        }
        s.rev_src = vec![0; count[n] as usize];
        let mut at = count.clone();
        for (src, d) in &s.edges {
            if *d != MISSING {
                s.rev_src[at[*d as usize] as usize] = *src;
                at[*d as usize] += 1;
            }
        }
        s.rev_off = count;
        Ok(Some(s))
    }

    fn project_handle(&self, p: &str) -> Option<u32> {
        self.projects
            .iter()
            .position(|x| x == p)
            .map(|i| i as u32 + 1)
    }

    /// Indices of the eligible records: the same decision as `rank::eligible_rows`.
    fn evaluate(&self, e: &Eligibility) -> Vec<u32> {
        let n = self.rid.len();
        let min_privacy = i64::from(e.min_privacy);
        // the project condition as a closure over the project handle
        let (all, only, handle): (bool, bool, Option<u32>) = match &e.project {
            ProjectScope::All => (true, false, None),
            ProjectScope::Only(p) => (false, true, self.project_handle(p)),
            ProjectScope::Shared(Some(p)) => (false, false, self.project_handle(p)),
            ProjectScope::Shared(None) => (false, false, None),
        };
        let project_ok = |code: u32| -> bool {
            if all {
                true
            } else if only {
                handle.is_some_and(|h| code == h)
            } else {
                code == 0 || handle.is_some_and(|h| code == h)
            }
        };
        let permitted = |i: usize| -> bool {
            self.flags[i] & ACTIVE != 0
                && self.privacy[i] >= min_privacy
                && project_ok(self.project[i])
        };
        let want_validity: Option<Option<u8>> = e
            .validity
            .map(|v| self.validities.iter().position(|x| x == v).map(|p| p as u8));
        let mut bad = vec![false; if e.deliverable_supports { n } else { 0 }];
        if e.deliverable_supports && !self.edges.is_empty() {
            let mut queue: Vec<u32> = Vec::new();
            for &(s, d) in &self.edges {
                let dst_ok =
                    d != MISSING && self.flags[d as usize] & CURRENT != 0 && permitted(d as usize);
                if !dst_ok && !bad[s as usize] {
                    bad[s as usize] = true;
                    queue.push(s);
                }
            }
            while let Some(x) = queue.pop() {
                let (a, b) = (
                    self.rev_off[x as usize] as usize,
                    self.rev_off[x as usize + 1] as usize,
                );
                for &src in &self.rev_src[a..b] {
                    if !bad[src as usize] {
                        bad[src as usize] = true;
                        queue.push(src);
                    }
                }
            }
        }
        let mut out = Vec::new();
        #[allow(clippy::needless_range_loop)]
        for i in 0..n {
            if self.flags[i] & HAS_TOKENS == 0 || !permitted(i) {
                continue;
            }
            if let Some(v) = want_validity
                && v != Some(self.validity[i])
            {
                continue;
            }
            if e.deliverable_supports && bad[i] {
                continue;
            }
            out.push(i as u32);
        }
        out
    }

    /// The compact metadata of the eligible records (same content as `rank::eligible_compact`).
    pub(crate) fn compact(&self, e: &Eligibility) -> Vec<EligibleMeta> {
        self.evaluate(e)
            .into_iter()
            .map(|i| {
                let i = i as usize;
                EligibleMeta {
                    rid: i64::from(self.rid[i]),
                    rev: self.rev[i] as i64,
                    commit: self.commit[i] as i64,
                    hash: self.hash[i],
                }
            })
            .collect()
    }

    /// Eligible record handle to token count (same content as `rank::eligible_rows`).
    pub(crate) fn rows(&self, e: &Eligibility) -> HashMap<i64, i64> {
        self.evaluate(e)
            .into_iter()
            .map(|i| {
                (
                    i64::from(self.rid[i as usize]),
                    i64::from(self.tokens[i as usize]),
                )
            })
            .collect()
    }
}

// ------------------------------------------------------------------ the cache

#[derive(Default)]
pub(crate) struct EligStats {
    pub hits: AtomicU64,
    pub misses: AtomicU64,
    pub builds_published: AtomicU64,
    pub builds_discarded: AtomicU64,
    pub evictions: AtomicU64,
    pub bypassed_small: AtomicU64,
    pub skipped_over_budget: AtomicU64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EligibilityCounters {
    pub hits: u64,
    pub misses: u64,
    pub builds_published: u64,
    pub builds_discarded: u64,
    pub evictions: u64,
    /// builds not attempted or discarded because the workspace is at or below the small-workspace threshold
    pub bypassed_small: u64,
    /// builds not attempted because the estimated construction memory exceeds the budget
    pub skipped_over_budget: u64,
    pub snapshots: u64,
    /// retained cache: published snapshots only (the quantity `eligibility_cache_bytes` bounds)
    pub bytes: u64,
    /// snapshots no longer in the cache that a running request still references (exact)
    pub retired_bytes: u64,
}

#[derive(Default)]
struct CState {
    snaps: HashMap<String, (Arc<Snapshot>, u64)>,
    /// removed from `snaps` (replaced, evicted, purged) but possibly still referenced by a request
    retired: Vec<(std::sync::Weak<Snapshot>, usize)>,
    /// workspaces found at or below the small-workspace threshold, with the generation checked
    small: HashMap<String, u64>,
    building: bool,
    use_seq: u64,
    bytes: usize,
}

impl CState {
    fn retire(&mut self, old: &Arc<Snapshot>) {
        self.retired.retain(|(w, _)| w.strong_count() > 0);
        self.retired.push((Arc::downgrade(old), old.bytes()));
    }
}

pub(crate) struct EligCache {
    db: PathBuf,
    busy: Duration,
    enabled: bool,
    budget: usize,
    min_records: usize,
    state: Mutex<CState>,
    cv: std::sync::Condvar,
    /// advanced by every purge of a workspace: a build that started before it is discarded
    epoch: AtomicU64,
    pub(crate) stats: EligStats,
    /// tests: hold a finished build before it is published
    pause_publish: std::sync::atomic::AtomicBool,
    /// tests: builds currently held by `pause_publish`
    parked: AtomicU64,
}

/// Conservative transient memory per record while a snapshot is constructed (the packed columns
/// plus the identifier index and vector growth), used to refuse a build whose construction alone
/// would exceed the budget. The retained size is about 50 bytes per record.
const CONSTRUCTION_BYTES_PER_RECORD: usize = 256;

impl EligCache {
    pub(crate) fn new(
        db: PathBuf,
        busy: Duration,
        enabled: bool,
        budget: usize,
        min_records: usize,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            busy,
            enabled,
            budget,
            min_records,
            state: Mutex::new(CState::default()),
            cv: std::sync::Condvar::new(),
            epoch: AtomicU64::new(0),
            stats: EligStats::default(),
            pause_publish: std::sync::atomic::AtomicBool::new(false),
            parked: AtomicU64::new(0),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The snapshot of exactly this workspace and generation, else `None`: nothing newer, older
    /// or merely similar is ever returned.
    pub(crate) fn get(&self, ws: &str, generation: u64) -> Option<Arc<Snapshot>> {
        if !self.enabled {
            return None;
        }
        let mut st = self.lock();
        st.use_seq += 1;
        let seq = st.use_seq;
        match st.snaps.get_mut(ws) {
            Some((s, used)) if s.generation == generation && s.ws == ws => {
                *used = seq;
                self.stats.hits.fetch_add(1, AtOrd::Relaxed);
                Some(s.clone())
            }
            _ => {
                self.stats.misses.fetch_add(1, AtOrd::Relaxed);
                None
            }
        }
    }

    /// Ask for a snapshot in the background; one build at a time.
    pub(crate) fn request_build(self: &Arc<Self>, ws: &str, generation: u64) {
        if !self.enabled {
            return;
        }
        {
            let mut st = self.lock();
            // a small workspace is answered by SQLite until its generation moves
            if st.small.get(ws) == Some(&generation) {
                return;
            }
            if st.building {
                return;
            }
            st.building = true;
        }
        let me = self.clone();
        let ws = ws.to_string();
        let epoch = self.epoch.load(AtOrd::Acquire);
        let spawned = std::thread::Builder::new()
            .name("kaiwen-eligibility".into())
            .spawn({
                let me = me.clone();
                move || {
                    me.run_build(&ws, epoch);
                    me.lock().building = false;
                    me.cv.notify_all();
                }
            });
        if spawned.is_err() {
            me.lock().building = false;
        }
    }

    fn run_build(&self, ws: &str, epoch: u64) {
        let Ok(conn) = crate::vault::open_reader(&self.db, self.busy) else {
            return;
        };
        let built = (|| -> Result<Option<Snapshot>, String> {
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            // the generation and the rows come from the same read snapshot
            let generation: Option<i64> = tx
                .query_row(
                    "SELECT generation FROM eligibility_generations WHERE workspace_id = ?1",
                    [ws],
                    |r| r.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    e => Err(e.to_string()),
                })?;
            let Some(generation) = generation else {
                return Ok(None);
            };
            let n: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM current_state WHERE workspace_id = ?1",
                    [ws],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let n = usize::try_from(n).unwrap_or(usize::MAX);
            if n <= self.min_records {
                self.lock().small.insert(ws.to_string(), generation as u64);
                self.stats.bypassed_small.fetch_add(1, AtOrd::Relaxed);
                return Ok(None);
            }
            if n.saturating_mul(CONSTRUCTION_BYTES_PER_RECORD) > self.budget {
                self.stats.skipped_over_budget.fetch_add(1, AtOrd::Relaxed);
                return Ok(None);
            }
            Snapshot::read(&tx, ws, generation as u64)
        })();
        let Ok(Some(snap)) = built else {
            self.stats.builds_discarded.fetch_add(1, AtOrd::Relaxed);
            return;
        };
        let size = snap.bytes();
        // tests: park here, after the rows were read and before anything is published
        if self.pause_publish.load(AtOrd::Acquire) {
            self.parked.fetch_add(1, AtOrd::AcqRel);
            let until = std::time::Instant::now() + Duration::from_secs(60);
            while self.pause_publish.load(AtOrd::Acquire) && std::time::Instant::now() < until {
                std::thread::yield_now();
            }
            self.parked.fetch_sub(1, AtOrd::AcqRel);
        }
        let mut st = self.lock();
        // a purge happened while this was being built: it may describe purged records
        if self.epoch.load(AtOrd::Acquire) != epoch || size > self.budget {
            self.stats.builds_discarded.fetch_add(1, AtOrd::Relaxed);
            return;
        }
        if let Some((old, _)) = st.snaps.remove(ws) {
            st.bytes -= old.bytes();
            st.retire(&old);
        }
        // deterministic eviction: the least recently used first (a counter, no clock), then the
        // smallest workspace identifier
        while st.bytes + size > self.budget {
            let victim = st
                .snaps
                .iter()
                .map(|(k, (_, used))| (*used, k.clone()))
                .min();
            let Some((_, k)) = victim else { break };
            if let Some((old, _)) = st.snaps.remove(&k) {
                st.bytes -= old.bytes();
                st.retire(&old);
                self.stats.evictions.fetch_add(1, AtOrd::Relaxed);
            }
        }
        st.use_seq += 1;
        let seq = st.use_seq;
        st.bytes += size;
        st.snaps.insert(ws.to_string(), (Arc::new(snap), seq));
        self.stats.builds_published.fetch_add(1, AtOrd::Relaxed);
    }

    /// Forget a workspace (a purge): metadata of purged records must not linger in memory.
    pub(crate) fn drop_workspace(&self, ws: &str) {
        self.epoch.fetch_add(1, AtOrd::AcqRel);
        let mut st = self.lock();
        st.small.remove(ws);
        if let Some((old, _)) = st.snaps.remove(ws) {
            st.bytes -= old.bytes();
            st.retire(&old);
        }
    }

    /// Tests: a reference to the workspace's published snapshot, as a running request holds one.
    pub(crate) fn hold(&self, ws: &str) -> Option<Arc<Snapshot>> {
        self.lock().snaps.get(ws).map(|(s, _)| s.clone())
    }

    pub(crate) fn set_pause_publish(&self, on: bool) {
        self.pause_publish.store(on, AtOrd::Release);
    }

    pub(crate) fn parked(&self) -> u64 {
        self.parked.load(AtOrd::Acquire)
    }

    pub(crate) fn wait_idle(&self, wait: Duration) -> bool {
        let until = std::time::Instant::now() + wait;
        let mut st = self.lock();
        while st.building {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self
                .cv
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    pub(crate) fn counters(&self) -> EligibilityCounters {
        let mut st = self.lock();
        st.retired.retain(|(w, _)| w.strong_count() > 0);
        let retired_bytes = st.retired.iter().map(|(_, b)| *b as u64).sum();
        EligibilityCounters {
            hits: self.stats.hits.load(AtOrd::Relaxed),
            misses: self.stats.misses.load(AtOrd::Relaxed),
            builds_published: self.stats.builds_published.load(AtOrd::Relaxed),
            builds_discarded: self.stats.builds_discarded.load(AtOrd::Relaxed),
            evictions: self.stats.evictions.load(AtOrd::Relaxed),
            bypassed_small: self.stats.bypassed_small.load(AtOrd::Relaxed),
            skipped_over_budget: self.stats.skipped_over_budget.load(AtOrd::Relaxed),
            snapshots: st.snaps.len() as u64,
            bytes: st.bytes as u64,
            retired_bytes,
        }
    }
}

/// The generation of a workspace as read in the caller's snapshot (`None`: no row, so SQLite).
pub(crate) fn generation(c: &Connection, ws: &str) -> Option<u64> {
    c.query_row(
        "SELECT generation FROM eligibility_generations WHERE workspace_id = ?1",
        [ws],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .and_then(|g| u64::try_from(g).ok())
}
