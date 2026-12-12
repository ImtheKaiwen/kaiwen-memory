//! M5-G integration: the background indexing worker of a daemon. It is explicit (nothing here
//! starts by itself), bounded (one batch at a time, paced by the resource schedule), lazy (the
//! model is loaded only when due work exists and the machine fits it, and unloaded after an idle
//! time or a sustained pause) and honest (every decision has a stable reason and is visible in
//! [`SchedulerStatus`]).
//!
//! What it never does: change the embedding space (a loaded model whose space differs from the
//! source's declared space is refused), take the canonical writer while a model runs (that is the
//! worker's own claim / embed / complete split), speed up beyond the configured batch, or treat an
//! unknown hardware value as "enough". Canonical writes never call into this module.
//!
//! Lifecycle (WP-02):
//!
//! * the model is released between batches only, on the scheduler's own thread, so it is never
//!   released while a batch of this scheduler needs it; a source whose engine is shared with
//!   queries releases under the engine's own lock (see `memory_inference::source`);
//! * a model that is held while the scheduler is idle for `idle_unload`, or paused (by the owner
//!   or by resource pressure) or in lexical fallback for `pressure_unload`, is released; queued
//!   jobs stay queued and leased jobs are taken over after their lease;
//! * pacing between batches is a monotonic deadline: a wake-up, a new-work notification or a
//!   spurious condition-variable return never shortens it; pause and shutdown still end it.

use crate::StoreError;
use crate::index::{
    Embedder, IndexStore, IndexWorker, Progress, SHRUNK_PAUSE_US, SpaceSpec, WorkerConfig,
    shrunk_batch,
};
use crate::resources::{
    Backend, Pace, Probes, Settings, Thresholds, fallback, model_fit, recommend, schedule,
};
use serde::Serialize;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What it costs to load the model of a space, as MEASURED by the supplier (`None` = not measured,
/// which the model-fit check never reads as "fits").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadPlan {
    pub package_mb: Option<u64>,
    pub runtime_ram_mb: Option<u64>,
    /// The supplier has an inference backend for this space on the CPU.
    pub cpu_backend: bool,
}

/// Where the embedder of ONE space comes from. Loading is lazy and may be repeated after an
/// unload; the declared space is known without loading anything.
pub trait EmbedderSource: Send + Sync {
    fn space(&self) -> SpaceSpec;
    fn plan(&self) -> LoadPlan;
    fn load(&self) -> Result<Arc<dyn Embedder>, &'static str>;
    /// The scheduler no longer needs the model: free what it holds (idle unload, sustained pause,
    /// shutdown). The next `load` must work again. The default holds nothing.
    fn release(&self) {}
    /// Whether model weights are in memory now; `None` if the source cannot tell.
    fn resident(&self) -> Option<bool> {
        None
    }
}

#[derive(Clone, Debug)]
pub struct SchedulerConfig {
    pub worker: WorkerConfig,
    /// How long a held model stays held without due work.
    pub idle_unload: Duration,
    /// How long a held model stays held while paused (owner or pressure) or in fallback.
    pub pressure_unload: Duration,
    /// How long to wait before looking again when idle, paused, in fallback or after a failure.
    pub poll: Duration,
    pub settings: Settings,
    pub thresholds: Thresholds,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            worker: WorkerConfig::default(),
            idle_unload: Duration::from_secs(300),
            pressure_unload: Duration::from_secs(60),
            poll: Duration::from_secs(5),
            settings: Settings::default(),
            thresholds: Thresholds::default(),
        }
    }
}

/// What the scheduler is doing now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulerState {
    /// Nothing due.
    Idle,
    /// Embedding a batch.
    Running,
    /// Paused by the owner (`pause`); resumes only on `resume`.
    Paused,
    /// Paused by the resource schedule (load, battery); resumes by itself.
    PressurePaused,
    /// The model does not fit or no backend of the same space is known: the dense channel does
    /// not run, queued work waits and retrieval stays lexical.
    LexicalFallback,
    /// The model could not be loaded, or loaded as another space.
    LoadFailed,
    /// The queue could not be read: nothing is assumed about it; retried after `poll`.
    StoreFailed,
    Stopped,
}

/// Where the model is, as far as this scheduler can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Residency {
    /// The source exists; no weights are held.
    NotLoaded,
    /// Weights are in memory, no batch is running.
    Loaded,
    /// A batch is running on the model.
    Active,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SchedulerStatus {
    pub state: SchedulerState,
    /// Stable machine-readable reasons of the last decision.
    pub reasons: Vec<&'static str>,
    pub model: Residency,
    pub loads: u32,
    pub unloads: u32,
    pub batches: u64,
    pub claimed: u64,
    pub stored: u64,
    pub obsolete: u64,
    pub failed: u64,
    pub lease_lost: u64,
    /// Jobs due in this space at the last look (all workspaces of this vault).
    pub pending: u64,
    /// The space this scheduler serves; it never changes.
    pub space_id: String,
}

struct Ctl {
    paused: bool,
    stop: bool,
    wake: bool,
    /// The scheduler holds the model (it acquired it and has not released it).
    held: bool,
    running: bool,
    status: SchedulerStatus,
}

struct Shared {
    ctl: Mutex<Ctl>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Ctl> {
        self.ctl.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait up to `d`, or until woken (new work), paused/resumed or stopped.
    fn wait(&self, d: Duration) {
        let mut g = self.lock();
        if g.stop || g.wake {
            g.wake = false;
            return;
        }
        let (mut g, _) = self
            .cv
            .wait_timeout(g, d)
            .unwrap_or_else(|e| e.into_inner());
        g.wake = false;
    }

    /// The pacing pause: return at `until` and NOT before, whatever wake-ups or spurious returns
    /// happen; only a pause or a shutdown ends it early.
    fn pace_until(&self, until: Instant) {
        let mut g = self.lock();
        loop {
            if g.stop || g.paused {
                return;
            }
            let now = Instant::now();
            if now >= until {
                return;
            }
            g = self
                .cv
                .wait_timeout(g, until - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn set(&self, state: SchedulerState, reasons: Vec<&'static str>) {
        let mut g = self.lock();
        g.status.state = state;
        g.status.reasons = reasons;
    }
}

/// The workspaces to look at; an error is a store failure, never "no workspace".
pub type Workspaces = Arc<dyn Fn() -> Result<Vec<String>, StoreError> + Send + Sync>;

/// The longest wait between two attempts to load a model that failed to load.
pub const MAX_LOAD_BACKOFF: Duration = Duration::from_secs(300);
pub type Probe = Arc<dyn Fn() -> Probes + Send + Sync>;

pub struct IndexScheduler {
    shared: Arc<Shared>,
    source: Arc<dyn EmbedderSource>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl IndexScheduler {
    /// Start the background worker. Only an explicit call starts it. A worker thread that cannot
    /// be created is an error: a scheduler is never reported running if it never started.
    pub fn start<S: IndexStore>(
        store: Arc<S>,
        source: Arc<dyn EmbedderSource>,
        workspaces: Workspaces,
        probe: Probe,
        config: SchedulerConfig,
    ) -> std::io::Result<Self> {
        Self::start_with(
            store,
            source,
            workspaces,
            probe,
            config,
            std::thread::Builder::new().name("kaiwen-index-scheduler".into()),
        )
    }

    /// `start` with the thread builder given (a test seam for a refused thread).
    #[doc(hidden)]
    pub fn start_with<S: IndexStore>(
        store: Arc<S>,
        source: Arc<dyn EmbedderSource>,
        workspaces: Workspaces,
        probe: Probe,
        config: SchedulerConfig,
        builder: std::thread::Builder,
    ) -> std::io::Result<Self> {
        let space_id = source.space().id();
        let shared = Arc::new(Shared {
            ctl: Mutex::new(Ctl {
                paused: false,
                stop: false,
                wake: false,
                held: false,
                running: false,
                status: SchedulerStatus {
                    state: SchedulerState::Idle,
                    reasons: vec!["STARTING"],
                    model: Residency::NotLoaded,
                    loads: 0,
                    unloads: 0,
                    batches: 0,
                    claimed: 0,
                    stored: 0,
                    obsolete: 0,
                    failed: 0,
                    lease_lost: 0,
                    pending: 0,
                    space_id,
                },
            }),
            cv: Condvar::new(),
        });
        let (s, src) = (shared.clone(), source.clone());
        let thread = builder.spawn(move || run(&s, store, &*src, &workspaces, &probe, &config))?;
        Ok(Self {
            shared,
            source,
            thread: Some(thread),
        })
    }

    pub fn status(&self) -> SchedulerStatus {
        let g = self.shared.lock();
        let mut s = g.status.clone();
        let resident = self.source.resident().unwrap_or(g.held);
        s.model = match (resident, g.running) {
            (true, true) => Residency::Active,
            (true, false) => Residency::Loaded,
            (false, _) => Residency::NotLoaded,
        };
        s
    }

    /// Stop taking new batches until `resume`. The batch in flight finishes.
    pub fn pause(&self) {
        self.shared.lock().paused = true;
        self.shared.cv.notify_all();
    }

    pub fn resume(&self) {
        let mut g = self.shared.lock();
        g.paused = false;
        g.wake = true;
        drop(g);
        self.shared.cv.notify_all();
    }

    /// Look for work now instead of after the poll interval. It never shortens the pacing pause
    /// between batches, and never waits for the worker.
    pub fn wake(&self) {
        self.shared.lock().wake = true;
        self.shared.cv.notify_all();
    }

    /// Graceful shutdown: no new batch starts, the batch in flight completes, the model is
    /// released and the thread is joined. Jobs not yet claimed stay queued.
    pub fn shutdown(mut self) -> SchedulerStatus {
        self.stop_and_join();
        self.status()
    }

    fn stop_and_join(&mut self) {
        self.shared.lock().stop = true;
        self.shared.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for IndexScheduler {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

struct Loaded<S: IndexStore> {
    worker: IndexWorker<S, dyn Embedder>,
}

fn run<S: IndexStore>(
    shared: &Shared,
    store: Arc<S>,
    source: &dyn EmbedderSource,
    workspaces: &Workspaces,
    probe: &Probe,
    cfg: &SchedulerConfig,
) {
    let spec = source.space();
    let space_id = spec.id();
    let mut loaded: Option<Loaded<S>> = None;
    let mut last_work = Instant::now();
    // since when the scheduler has been unable to run batches (paused, pressure, fallback)
    let mut blocked_since: Option<Instant> = None;
    // consecutive load failures: each retry re-verifies the package, so they back off until a
    // monotonic deadline that wake-ups cannot shorten
    let mut load_failures: u32 = 0;
    let mut retry_load_at: Option<Instant> = None;
    // the earliest start of the next batch (the pacing pause survives pause/resume)
    let mut next_batch_at = Instant::now();
    let release = |loaded: &mut Option<Loaded<S>>| {
        if loaded.take().is_some() {
            source.release();
            let mut g = shared.lock();
            g.held = false;
            g.status.unloads += 1;
        }
    };
    // exponential, from `poll` up to MAX_LOAD_BACKOFF
    let backoff = |failures: u32| {
        cfg.poll
            .saturating_mul(1u32 << failures.saturating_sub(1).min(16))
            .min(MAX_LOAD_BACKOFF.max(cfg.poll))
    };
    let blocked = |loaded: &mut Option<Loaded<S>>, since: &mut Option<Instant>| {
        let t = *since.get_or_insert_with(Instant::now);
        if loaded.is_some() && t.elapsed() >= cfg.pressure_unload {
            release(loaded);
        }
        // look again no later than the moment a held model must be released
        let left = cfg.pressure_unload.saturating_sub(t.elapsed());
        if loaded.is_some() {
            cfg.poll.min(left.max(Duration::from_millis(1)))
        } else {
            cfg.poll
        }
    };
    loop {
        {
            let g = shared.lock();
            if g.stop {
                break;
            }
            if g.paused {
                drop(g);
                shared.set(SchedulerState::Paused, vec!["PAUSED_BY_OWNER"]);
                let d = blocked(&mut loaded, &mut blocked_since);
                shared.wait(d);
                continue;
            }
        }
        // (1) due work: a count only, no model is loaded and no probe runs to ask. A workspace
        // that cannot be read is a store failure, never an empty queue; the others still count.
        let mut pending: u64 = 0;
        let mut read_failed = false;
        match workspaces() {
            Err(_) => read_failed = true,
            Ok(list) => {
                for ws in &list {
                    match store.space_statuses(ws) {
                        Ok(st) => {
                            pending += st
                                .iter()
                                .filter(|s| s.space_id == space_id)
                                .map(|s| s.pending)
                                .sum::<u64>();
                        }
                        Err(_) => read_failed = true,
                    }
                }
            }
        }
        shared.lock().status.pending = pending;
        if read_failed && pending == 0 {
            shared.set(SchedulerState::StoreFailed, vec!["STORE_ERROR"]);
            let d = blocked(&mut loaded, &mut blocked_since);
            shared.wait(d);
            continue;
        }
        if pending == 0 {
            blocked_since = None;
            if loaded.is_some() && last_work.elapsed() >= cfg.idle_unload {
                release(&mut loaded);
            }
            shared.set(SchedulerState::Idle, Vec::new());
            let d = if loaded.is_some() {
                cfg.poll
                    .min(cfg.idle_unload.saturating_sub(last_work.elapsed()))
                    .max(Duration::from_millis(1))
            } else {
                cfg.poll
            };
            shared.wait(d);
            continue;
        }
        // a model that failed to load is not tried again before its backoff ends, however
        // often new work wakes the scheduler (each attempt verifies the whole package)
        if loaded.is_none()
            && let Some(at) = retry_load_at
        {
            let now = Instant::now();
            if now < at {
                shared.wait((at - now).min(cfg.poll));
                continue;
            }
        }
        // (2) pressure: the pace is decided before every batch from a fresh probe
        let probes = probe();
        let sched = schedule(&probes, &cfg.settings, &cfg.thresholds);
        if sched.pace == Pace::Pause {
            shared.set(SchedulerState::PressurePaused, sched.reasons);
            let d = blocked(&mut loaded, &mut blocked_since);
            shared.wait(d);
            continue;
        }
        // memory pressure while the model is RESIDENT: its weights are already counted in what
        // the operating system reports as used, so the load budget is not asked for again; what
        // must stay true is that the machine keeps `min_ram_headroom_mb` free. Below it (as
        // measured; an unknown value is not read as pressure) indexing stops, and a sustained low
        // releases the model like any other sustained block.
        if loaded.is_some()
            && probes
                .ram_available_mb
                .is_some_and(|free| free < cfg.thresholds.min_ram_headroom_mb)
        {
            shared.set(SchedulerState::PressurePaused, vec!["RAM_LOW_WHILE_LOADED"]);
            let d = blocked(&mut loaded, &mut blocked_since);
            shared.wait(d);
            continue;
        }
        // (3) fit and same-space backend, from measured values only, BEFORE anything is loaded
        if loaded.is_none() {
            let plan = source.plan();
            // the budgets know what the source offers: a CPU backend of this space or not
            let mut with_backend = probes.clone();
            with_backend.cpu_backend = Some(plan.cpu_backend);
            let rec = recommend(&with_backend, &cfg.settings, &cfg.thresholds);
            let fit = model_fit(
                &rec.budgets,
                &with_backend,
                plan.package_mb,
                plan.runtime_ram_mb,
                &cfg.thresholds,
            );
            let fb = fallback(
                false,
                None,
                &with_backend,
                rec.budgets.ram_mb,
                plan.runtime_ram_mb.unwrap_or(u64::MAX),
            );
            if !fit.fits || fb.backend == Backend::LexicalFallback {
                let mut reasons = fit.reasons;
                reasons.extend(fb.reasons);
                shared.set(SchedulerState::LexicalFallback, reasons);
                let d = blocked(&mut loaded, &mut blocked_since);
                shared.wait(d);
                continue;
            }
            // a pause or shutdown that arrived while probing: no model is loaded for it
            {
                let g = shared.lock();
                if g.stop || g.paused {
                    continue;
                }
            }
            // (4) lazy load; a model of another space is never used
            match source.load() {
                Ok(e) if e.space().id() == space_id => {
                    loaded = Some(Loaded {
                        worker: IndexWorker::new(store.clone(), e, "scheduler", cfg.worker),
                    });
                    let mut g = shared.lock();
                    g.held = true;
                    g.status.loads += 1;
                    // a fresh model starts a fresh blocked interval; the failure count is reset
                    // only by a batch that succeeds (a model that loads but cannot work backs off)
                    retry_load_at = None;
                    blocked_since = None;
                }
                failed => {
                    // nothing was claimed: queued jobs are untouched. Retries back off, since each
                    // one verifies the whole package again.
                    let code = match failed {
                        Ok(_) => {
                            source.release();
                            "SPACE_MISMATCH"
                        }
                        Err(code) => code,
                    };
                    load_failures = load_failures.saturating_add(1);
                    shared.set(SchedulerState::LoadFailed, vec![code]);
                    retry_load_at = Some(Instant::now() + backoff(load_failures));
                    continue;
                }
            }
        }
        // (5) one batch at the size the schedule allows, never before the pacing deadline of the
        // previous one (a pause/resume in between does not cut it short)
        let Some(l) = loaded.as_ref() else { continue };
        if Instant::now() < next_batch_at {
            shared.pace_until(next_batch_at);
            continue;
        }
        let shrink = sched.pace == Pace::Shrink;
        let batch = if shrink {
            shrunk_batch(cfg.worker.batch)
        } else {
            cfg.worker.batch
        };
        {
            // a pause or shutdown requested since the top of the loop: no new batch starts
            let mut g = shared.lock();
            if g.stop || g.paused {
                continue;
            }
            g.status.state = SchedulerState::Running;
            let mut reasons = sched.reasons;
            if read_failed {
                reasons.push("STORE_ERROR");
            }
            g.status.reasons = reasons;
            g.running = true;
        }
        let result: Result<Progress, StoreError> = l.worker.run_batch(batch);
        let ended = Instant::now();
        shared.lock().running = false;
        match result {
            Ok(p) => {
                // a batch ran: whatever blocked the scheduler is over
                blocked_since = None;
                load_failures = 0;
                let mut g = shared.lock();
                g.status.batches += 1;
                g.status.claimed += p.claimed as u64;
                g.status.stored += p.stored as u64;
                g.status.obsolete += p.obsolete as u64;
                g.status.failed += p.failed as u64;
                g.status.lease_lost += p.lease_lost as u64;
                drop(g);
                if p.claimed > 0 {
                    last_work = ended;
                    // the same pacing guarantee as `run_until_idle`, as a monotonic deadline
                    let pause = if shrink {
                        cfg.worker.pause_us.max(SHRUNK_PAUSE_US)
                    } else {
                        cfg.worker.pause_us
                    };
                    next_batch_at = ended + Duration::from_micros(pause);
                    if pause > 0 {
                        shared.pace_until(next_batch_at);
                    }
                } else {
                    // due work that was not claimable yet (a retry waits for its time)
                    shared.wait(cfg.poll);
                }
            }
            Err(_) => {
                // consecutive batch failures keep ONE blocked interval: a resident model is
                // released after `pressure_unload` of them
                shared.set(SchedulerState::StoreFailed, vec!["STORE_ERROR"]);
                let held = loaded.is_some();
                let d = blocked(&mut loaded, &mut blocked_since);
                if held && loaded.is_none() {
                    // released because the store keeps failing: reloading at once would verify
                    // and load the whole package again only to fail; back off like a load failure
                    load_failures = load_failures.saturating_add(1);
                    retry_load_at = Some(Instant::now() + backoff(load_failures));
                }
                shared.wait(d);
            }
        }
    }
    release(&mut loaded);
    let mut g = shared.lock();
    g.status.state = SchedulerState::Stopped;
    g.status.reasons = Vec::new();
}
