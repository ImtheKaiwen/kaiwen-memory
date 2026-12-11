//! M5-G integration: the background indexing worker of a daemon. It is explicit (nothing here
//! starts by itself), bounded (one batch at a time, paced by the resource schedule), lazy (the
//! model is loaded only when due work exists and the machine fits it, and unloaded after an idle
//! time) and honest (every decision has a stable reason and is visible in [`SchedulerStatus`]).
//!
//! What it never does: change the embedding space (a loaded model whose space differs from the
//! source's declared space is refused), take the canonical writer while a model runs (that is the
//! worker's own claim / embed / complete split), speed up beyond the configured batch, or treat an
//! unknown hardware value as "enough". Canonical writes never call into this module.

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

/// Where the embedder of ONE space comes from. Loading is lazy and may be repeated after an idle
/// unload; the declared space is known without loading anything.
pub trait EmbedderSource: Send + Sync {
    fn space(&self) -> SpaceSpec;
    fn plan(&self) -> LoadPlan;
    fn load(&self) -> Result<Arc<dyn Embedder>, &'static str>;
    /// The scheduler no longer needs the model: free what it holds (idle unload, shutdown). The
    /// next `load` must work again. The default holds nothing.
    fn release(&self) {}
}

#[derive(Clone, Debug)]
pub struct SchedulerConfig {
    pub worker: WorkerConfig,
    /// How long a loaded model stays loaded without work.
    pub idle_unload: Duration,
    /// How long to wait before looking again when idle, paused by pressure or in fallback.
    pub poll: Duration,
    pub settings: Settings,
    pub thresholds: Thresholds,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            worker: WorkerConfig::default(),
            idle_unload: Duration::from_secs(300),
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
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SchedulerStatus {
    pub state: SchedulerState,
    /// Stable machine-readable reasons of the last decision.
    pub reasons: Vec<&'static str>,
    pub loaded: bool,
    pub loads: u32,
    pub unloads: u32,
    pub batches: u64,
    pub claimed: u64,
    pub stored: u64,
    pub obsolete: u64,
    pub failed: u64,
    pub lease_lost: u64,
    /// The space this scheduler serves; it never changes.
    pub space_id: String,
}

struct Ctl {
    paused: bool,
    stop: bool,
    wake: bool,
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

    /// Wait up to `d` (or until woken, paused/resumed or stopped). `None` = until woken.
    fn wait(&self, d: Option<Duration>) {
        let mut g = self.lock();
        if g.stop || g.wake {
            g.wake = false;
            return;
        }
        match d {
            Some(d) => {
                let (mut g, _) = self
                    .cv
                    .wait_timeout(g, d)
                    .unwrap_or_else(|e| e.into_inner());
                g.wake = false;
            }
            None => {
                let mut g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                g.wake = false;
            }
        }
    }

    fn set(&self, state: SchedulerState, reasons: Vec<&'static str>, loaded: bool) {
        let mut g = self.lock();
        g.status.state = state;
        g.status.reasons = reasons;
        g.status.loaded = loaded;
    }
}

pub type Workspaces = Arc<dyn Fn() -> Vec<String> + Send + Sync>;
type Probe = Arc<dyn Fn() -> Probes + Send + Sync>;

pub struct IndexScheduler {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl IndexScheduler {
    /// Start the background worker. Only an explicit call starts it.
    pub fn start<S: IndexStore>(
        store: Arc<S>,
        source: Arc<dyn EmbedderSource>,
        workspaces: Workspaces,
        probe: Probe,
        config: SchedulerConfig,
    ) -> Self {
        let space_id = source.space().id();
        let shared = Arc::new(Shared {
            ctl: Mutex::new(Ctl {
                paused: false,
                stop: false,
                wake: false,
                status: SchedulerStatus {
                    state: SchedulerState::Idle,
                    reasons: Vec::new(),
                    loaded: false,
                    loads: 0,
                    unloads: 0,
                    batches: 0,
                    claimed: 0,
                    stored: 0,
                    obsolete: 0,
                    failed: 0,
                    lease_lost: 0,
                    space_id,
                },
            }),
            cv: Condvar::new(),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("kaiwen-index-scheduler".into())
            .spawn(move || run(&s, store, &*source, &workspaces, &probe, &config))
            .ok();
        Self { shared, thread }
    }

    pub fn status(&self) -> SchedulerStatus {
        self.shared.lock().status.clone()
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

    /// Look for work now instead of after the poll interval (new canonical writes call this; it
    /// never waits for the worker).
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
    loop {
        {
            let g = shared.lock();
            if g.stop {
                break;
            }
            if g.paused {
                drop(g);
                shared.set(
                    SchedulerState::Paused,
                    vec!["PAUSED_BY_OWNER"],
                    loaded.is_some(),
                );
                shared.wait(None);
                continue;
            }
        }
        // (1) pressure: pace is decided before every batch from a fresh probe
        let probes = probe();
        let sched = schedule(&probes, &cfg.settings, &cfg.thresholds);
        if sched.pace == Pace::Pause {
            shared.set(
                SchedulerState::PressurePaused,
                sched.reasons,
                loaded.is_some(),
            );
            shared.wait(Some(cfg.poll));
            continue;
        }
        // (2) due work: a count only, no model is loaded to ask
        let pending: u64 = workspaces()
            .iter()
            .filter_map(|ws| store.space_statuses(ws).ok())
            .flatten()
            .filter(|s| s.space_id == space_id)
            .map(|s| s.pending)
            .sum();
        if pending == 0 {
            if loaded.is_some() && last_work.elapsed() >= cfg.idle_unload {
                loaded = None;
                source.release();
                shared.lock().status.unloads += 1;
            }
            shared.set(SchedulerState::Idle, Vec::new(), loaded.is_some());
            shared.wait(Some(cfg.poll));
            continue;
        }
        // (3) fit and same-space backend, from measured values only
        if loaded.is_none() {
            let plan = source.plan();
            let rec = recommend(&probes, &cfg.settings, &cfg.thresholds);
            let fit = model_fit(
                &rec.budgets,
                &probes,
                plan.package_mb,
                plan.runtime_ram_mb,
                &cfg.thresholds,
            );
            let mut with_backend = probes.clone();
            with_backend.cpu_backend = Some(plan.cpu_backend);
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
                shared.set(SchedulerState::LexicalFallback, reasons, false);
                shared.wait(Some(cfg.poll));
                continue;
            }
            // (4) lazy load; a model of another space is never used
            match source.load() {
                Ok(e) if e.space().id() == space_id => {
                    loaded = Some(Loaded {
                        worker: IndexWorker::new(store.clone(), e, "scheduler", cfg.worker),
                    });
                    shared.lock().status.loads += 1;
                }
                Ok(_) => {
                    shared.set(SchedulerState::LoadFailed, vec!["SPACE_MISMATCH"], false);
                    shared.wait(Some(cfg.poll));
                    continue;
                }
                Err(code) => {
                    shared.set(SchedulerState::LoadFailed, vec![code], false);
                    shared.wait(Some(cfg.poll));
                    continue;
                }
            }
        }
        // (5) one batch at the size the schedule allows, then the pacing pause
        let Some(l) = loaded.as_ref() else { continue };
        let shrink = sched.pace == Pace::Shrink;
        let batch = if shrink {
            shrunk_batch(cfg.worker.batch)
        } else {
            cfg.worker.batch
        };
        shared.set(SchedulerState::Running, sched.reasons, true);
        let result: Result<Progress, StoreError> = l.worker.run_batch(batch);
        match result {
            Ok(p) => {
                let mut g = shared.lock();
                g.status.batches += 1;
                g.status.claimed += p.claimed as u64;
                g.status.stored += p.stored as u64;
                g.status.obsolete += p.obsolete as u64;
                g.status.failed += p.failed as u64;
                g.status.lease_lost += p.lease_lost as u64;
                drop(g);
                if p.claimed > 0 {
                    last_work = Instant::now();
                    // the same pacing guarantee as `run_until_idle`
                    let pause = if shrink {
                        cfg.worker.pause_us.max(SHRUNK_PAUSE_US)
                    } else {
                        cfg.worker.pause_us
                    };
                    if pause > 0 {
                        shared.wait(Some(Duration::from_micros(pause)));
                    }
                } else {
                    // due work that was not claimable yet (a retry waits for its time)
                    shared.wait(Some(cfg.poll));
                }
            }
            Err(_) => {
                shared.set(SchedulerState::Idle, vec!["STORE_ERROR"], true);
                shared.wait(Some(cfg.poll));
            }
        }
    }
    if loaded.take().is_some() {
        source.release();
    }
    let mut g = shared.lock();
    g.status.state = SchedulerState::Stopped;
    g.status.loaded = false;
}
