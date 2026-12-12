//! M5-G: the background indexing scheduler against the real store, with the deterministic fake
//! embedder and injected probes. Synthetic data only; no model, no network.

mod dense_common;
use dense_common::*;

use memory_core::index::{Embedder, FakeEmbedder, IndexStore, SpaceSpec, WorkerConfig};
use memory_core::index_scheduler::{
    EmbedderSource, IndexScheduler, LoadPlan, Residency, SchedulerConfig, SchedulerState,
};
use memory_core::resources::Probes;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Source {
    embedder: Arc<dyn Embedder>,
    declared: SpaceSpec,
    plan: LoadPlan,
    loads: AtomicU32,
    fail: Mutex<Option<&'static str>>,
}

impl EmbedderSource for Source {
    fn space(&self) -> SpaceSpec {
        self.declared.clone()
    }
    fn plan(&self) -> LoadPlan {
        self.plan
    }
    fn load(&self) -> Result<Arc<dyn Embedder>, &'static str> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = *self.fail.lock().unwrap() {
            return Err(code);
        }
        Ok(self.embedder.clone())
    }
}

fn fitting() -> LoadPlan {
    LoadPlan {
        package_mb: Some(100),
        runtime_ram_mb: Some(200),
        cpu_backend: true,
    }
}

fn source(v: &Vault, plan: LoadPlan) -> Arc<Source> {
    let spec = Embedder::space(&*v.embedder).clone();
    Arc::new(Source {
        embedder: v.embedder.clone(),
        declared: spec,
        plan,
        loads: AtomicU32::new(0),
        fail: Mutex::new(None),
    })
}

fn good_probes(load: u32) -> Probes {
    Probes {
        cpu_threads: Some(8),
        ram_available_mb: Some(16_384),
        disk_free_mb: Some(100_000),
        load_percent: Some(load),
        on_battery: Some(false),
        ..Probes::default()
    }
}

fn fast() -> SchedulerConfig {
    SchedulerConfig {
        worker: WorkerConfig {
            batch: 4,
            ..WorkerConfig::default()
        },
        idle_unload: Duration::from_millis(150),
        poll: Duration::from_millis(20),
        ..SchedulerConfig::default()
    }
}

fn start(
    v: &Vault,
    src: Arc<Source>,
    load: Arc<Mutex<u32>>,
    cfg: SchedulerConfig,
) -> IndexScheduler {
    let ws = vec![v.ws.clone(), v.other_ws.clone()];
    IndexScheduler::start(
        v.store.clone(),
        src,
        Arc::new(move || Ok(ws.clone())),
        Arc::new(move || good_probes(*load.lock().unwrap())),
        cfg,
    )
    .expect("the scheduler thread starts")
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pending(v: &Vault) -> u64 {
    [&v.ws, &v.other_ws]
        .iter()
        .flat_map(|w| v.store.space_statuses(w).unwrap())
        .filter(|s| s.space_id == v.space_id())
        .map(|s| s.pending)
        .sum()
}

fn vault(n: usize) -> Vault {
    let v = Vault::new();
    for i in 0..n {
        v.add(&format!("r{i}"), &format!("lantern harbour {i}"));
    }
    let space = Embedder::space(&*v.embedder).clone();
    for ws in [&v.ws, &v.other_ws] {
        v.svc.index_create_space(&v.owner, ws, &space).unwrap();
    }
    v
}

#[test]
fn it_loads_lazily_indexes_unloads_when_idle_and_reloads_for_new_work() {
    let v = vault(10);
    let src = source(&v, fitting());
    let s = start(&v, src.clone(), Arc::new(Mutex::new(5)), fast());
    until("indexed", || pending(&v) == 0 && s.status().stored >= 10);
    assert_eq!(src.loads.load(Ordering::SeqCst), 1, "one lazy load");
    // nothing due: the model is released after the idle time
    until("unloaded", || s.status().model == Residency::NotLoaded);
    assert_eq!(s.status().unloads, 1);
    assert_eq!(s.status().state, SchedulerState::Idle);
    // canonical writes never wait for it, and new work loads it again
    let t = Instant::now();
    v.add("late", "lantern harbour late");
    assert!(t.elapsed() < Duration::from_secs(5));
    s.wake();
    until("reindexed", || s.status().stored >= 11);
    assert_eq!(src.loads.load(Ordering::SeqCst), 2);
    let end = s.shutdown();
    assert_eq!(end.state, SchedulerState::Stopped);
    assert_eq!(end.model, Residency::NotLoaded);
    assert_eq!(end.space_id, v.space_id(), "the space never changed");
    assert_eq!(pending(&v), 0);
}

#[test]
fn pressure_and_the_owner_pause_it_and_it_resumes_with_nothing_lost() {
    let v = vault(8);
    let src = source(&v, fitting());
    let load = Arc::new(Mutex::new(97)); // above the pause threshold
    let s = start(&v, src.clone(), load.clone(), fast());
    until("pressure pause", || {
        s.status().state == SchedulerState::PressurePaused
    });
    assert!(s.status().reasons.contains(&"LOAD_HIGH"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(s.status().claimed, 0, "nothing is claimed under pressure");
    assert_eq!(src.loads.load(Ordering::SeqCst), 0, "and nothing is loaded");
    assert_eq!(pending(&v), 8);
    // the owner pauses, then the pressure ends: it still waits for resume
    s.pause();
    *load.lock().unwrap() = 5;
    until("owner pause", || s.status().state == SchedulerState::Paused);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.status().claimed, 0);
    s.resume();
    until("done", || s.status().stored == 8);
    assert_eq!(s.status().failed, 0);
    s.shutdown();
    assert_eq!(pending(&v), 0);
}

#[test]
fn an_unmeasured_or_unfitting_model_means_lexical_fallback_and_queued_work_waits() {
    let v = vault(6);
    // runtime memory not measured: never read as "fits"
    let unmeasured = LoadPlan {
        runtime_ram_mb: None,
        ..fitting()
    };
    let src = source(&v, unmeasured);
    let s = start(&v, src.clone(), Arc::new(Mutex::new(5)), fast());
    until("fallback", || {
        s.status().state == SchedulerState::LexicalFallback
    });
    assert!(s.status().reasons.contains(&"MODEL_RAM_NOT_MEASURED"));
    // a model larger than the RAM budget, and one with no CPU backend of the same space
    s.shutdown();
    for (plan, reason) in [
        (
            LoadPlan {
                runtime_ram_mb: Some(10_000_000),
                ..fitting()
            },
            "MODEL_RAM_EXCEEDS_BUDGET",
        ),
        (
            LoadPlan {
                cpu_backend: false,
                ..fitting()
            },
            "NO_CPU_BACKEND_KNOWN",
        ),
    ] {
        let src = source(&v, plan);
        let s = start(&v, src.clone(), Arc::new(Mutex::new(5)), fast());
        until("fallback", || {
            s.status().state == SchedulerState::LexicalFallback
        });
        assert!(s.status().reasons.contains(&reason), "{:?}", s.status());
        s.shutdown();
        assert_eq!(
            src.loads.load(Ordering::SeqCst),
            0,
            "{reason}: never loaded"
        );
    }
    assert_eq!(pending(&v), 6, "no job was claimed, none failed");
    assert_eq!(v.space_id(), Embedder::space(&*v.embedder).id());
}

#[test]
fn a_failed_load_or_another_space_is_refused_and_no_job_is_harmed() {
    let v = vault(5);
    let src = source(&v, fitting());
    *src.fail.lock().unwrap() = Some("MODEL_FILES_MISSING");
    let s = start(&v, src.clone(), Arc::new(Mutex::new(5)), fast());
    until("load failed", || {
        s.status().state == SchedulerState::LoadFailed
    });
    assert_eq!(s.status().reasons, vec!["MODEL_FILES_MISSING"]);
    s.shutdown();
    // a source whose loaded embedder is another space than the one it declared
    let other = Arc::new(FakeEmbedder::new(24));
    let bad = Arc::new(Source {
        embedder: other,
        declared: Embedder::space(&*v.embedder).clone(),
        plan: fitting(),
        loads: AtomicU32::new(0),
        fail: Mutex::new(None),
    });
    let s = start(&v, bad, Arc::new(Mutex::new(5)), fast());
    until("mismatch", || s.status().reasons == vec!["SPACE_MISMATCH"]);
    s.shutdown();
    assert_eq!(pending(&v), 5, "nothing claimed, nothing failed");
}

#[test]
fn under_a_shrink_load_batches_are_small_and_paced() {
    let v = vault(9);
    let src = source(&v, fitting());
    // 75 percent: above the shrink threshold, below the pause threshold
    let s = start(&v, src, Arc::new(Mutex::new(75)), fast());
    until("done", || s.status().stored == 9);
    let st = s.status();
    // configured batch 4 shrinks to 1: one job per batch
    assert!(st.batches >= 9, "{st:?}");
    s.shutdown();
}

// ------------------------------------------------------------- WP-02 findings

#[test]
fn wake_ups_never_shorten_the_pacing_pause_under_load() {
    let v = vault(6);
    let src = source(&v, fitting());
    // shrink load: one job per batch and at least 100 ms between batches
    let s = Arc::new(start(&v, src, Arc::new(Mutex::new(75)), fast()));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let spam = {
        let (s, stop) = (s.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                s.wake();
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    until("first", || s.status().stored >= 1);
    let t = Instant::now();
    until("done", || s.status().stored == 6);
    let took = t.elapsed();
    stop.store(true, Ordering::SeqCst);
    spam.join().unwrap();
    // five more batches, each after a full pause, however often it was woken
    // five pauses of 100 ms after the first batch, less the observation lag of `until`
    assert!(took >= Duration::from_millis(4 * 100), "{took:?}");
    assert!(s.status().batches >= 6);
}

#[test]
fn a_sustained_owner_pause_or_pressure_releases_the_model_and_loses_no_job() {
    let v = vault(3);
    let src = source(&v, fitting());
    let load = Arc::new(Mutex::new(5));
    let cfg = SchedulerConfig {
        pressure_unload: Duration::from_millis(150),
        idle_unload: Duration::from_secs(3600),
        ..fast()
    };
    let s = start(&v, src.clone(), load.clone(), cfg);
    until("indexed", || s.status().stored == 3);
    // idle for less than idle_unload: still held
    assert_eq!(s.status().model, Residency::Loaded);
    // the owner pauses: after pressure_unload the model is released, without a running batch
    s.pause();
    until("released while paused", || {
        s.status().model == Residency::NotLoaded
    });
    assert_eq!(s.status().state, SchedulerState::Paused);
    v.add("while paused", "lantern harbour later");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(s.status().stored, 3, "nothing runs while paused");
    s.resume();
    until("reloaded and indexed", || s.status().stored == 4);
    assert_eq!(src.loads.load(Ordering::SeqCst), 2);
    // pressure (judged only when work is due): the same release, and the queue survives
    *load.lock().unwrap() = 97;
    v.add("under pressure", "lantern harbour pressure");
    until("pressure paused", || {
        s.status().state == SchedulerState::PressurePaused
    });
    until("released under pressure", || {
        s.status().model == Residency::NotLoaded
    });
    *load.lock().unwrap() = 5;
    until("recovered", || s.status().stored == 5);
    let end = s.shutdown();
    assert!(end.unloads >= 2, "{end:?}");
    assert_eq!(pending(&v), 0);
}

#[test]
fn a_scheduler_whose_thread_cannot_start_is_an_error_not_a_running_worker() {
    let v = vault(1);
    let src = source(&v, fitting());
    let ws = vec![v.ws.clone()];
    // a stack size no system grants: the thread is refused
    let r = IndexScheduler::start_with(
        v.store.clone(),
        src,
        Arc::new(move || Ok(ws.clone())),
        Arc::new(|| good_probes(5)),
        fast(),
        std::thread::Builder::new().stack_size(usize::MAX / 2),
    );
    assert!(
        r.is_err(),
        "a refused thread must not look like a started scheduler"
    );
    assert_eq!(pending(&v), 1);
}

#[test]
fn an_unreadable_queue_is_a_store_failure_never_an_empty_queue() {
    let v = vault(2);
    let src = source(&v, fitting());
    let s = start(&v, src, Arc::new(Mutex::new(97)), fast());
    // under pressure it waits; now make the queue unreadable and lift the pressure
    until("pressure", || {
        s.status().state == SchedulerState::PressurePaused
    });
    v.sql("ALTER TABLE embedding_space_state RENAME TO embedding_space_state_hidden");
    let s2 = start(&v, source(&v, fitting()), Arc::new(Mutex::new(5)), fast());
    until("store failed", || {
        s2.status().state == SchedulerState::StoreFailed
    });
    assert_eq!(s2.status().reasons, vec!["STORE_ERROR"]);
    assert_eq!(s2.status().stored, 0);
    // readable again: it recovers and indexes
    v.sql("ALTER TABLE embedding_space_state_hidden RENAME TO embedding_space_state");
    until("recovered", || s2.status().stored == 2);
    drop(s);
}

// ------------------------------------------------------------- WP-02 review findings

fn start_ws(
    v: &Vault,
    src: Arc<Source>,
    ws: memory_core::index_scheduler::Workspaces,
    cfg: SchedulerConfig,
) -> IndexScheduler {
    IndexScheduler::start(v.store.clone(), src, ws, Arc::new(|| good_probes(5)), cfg)
        .expect("the scheduler thread starts")
}

#[test]
fn a_model_that_cannot_load_is_a_backed_off_load_failure_and_no_job_fails() {
    let v = vault(4);
    let src = source(&v, fitting());
    *src.fail.lock().unwrap() = Some("integrity_failed");
    let s = start(&v, src.clone(), Arc::new(Mutex::new(5)), fast());
    until("load failed", || {
        s.status().state == SchedulerState::LoadFailed
    });
    std::thread::sleep(Duration::from_millis(1000));
    let attempts = src.loads.load(Ordering::SeqCst);
    // poll 20 ms: without backoff about 50 attempts in a second; with it a handful
    assert!(attempts <= 8, "{attempts} load attempts in a second");
    let st = s.status();
    assert_eq!(
        (st.failed, st.claimed, st.stored),
        (0, 0, 0),
        "no job was touched"
    );
    assert_eq!(pending(&v), 4);
    // the package is fixed: it loads and indexes everything
    *src.fail.lock().unwrap() = None;
    until("indexed", || s.status().stored == 4);
    assert_eq!(s.status().failed, 0);
}

#[test]
fn an_unreadable_workspace_list_is_a_store_failure_and_releases_a_held_model() {
    let v = vault(2);
    let src = source(&v, fitting());
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ws = {
        let (b, ws) = (broken.clone(), vec![v.ws.clone(), v.other_ws.clone()]);
        Arc::new(move || {
            if b.load(Ordering::SeqCst) {
                Err(memory_core::StoreError::Internal("synthetic".into()))
            } else {
                Ok(ws.clone())
            }
        })
    };
    let cfg = SchedulerConfig {
        idle_unload: Duration::from_secs(3600),
        pressure_unload: Duration::from_millis(150),
        ..fast()
    };
    let s = start_ws(&v, src, ws, cfg);
    until("indexed", || s.status().stored == 2);
    assert_eq!(s.status().model, Residency::Loaded);
    broken.store(true, Ordering::SeqCst);
    until("store failed", || {
        s.status().state == SchedulerState::StoreFailed
    });
    assert_ne!(s.status().state, SchedulerState::Idle);
    until("released", || s.status().model == Residency::NotLoaded);
    broken.store(false, Ordering::SeqCst);
    v.add("later", "lantern harbour later");
    until("recovered", || s.status().stored == 3);
}

// ------------------------------------------------------------- WP-02 closure corrections

fn start_probe(
    v: &Vault,
    src: Arc<Source>,
    probe: memory_core::index_scheduler::Probe,
    cfg: SchedulerConfig,
) -> IndexScheduler {
    let ws = vec![v.ws.clone(), v.other_ws.clone()];
    IndexScheduler::start(
        v.store.clone(),
        src,
        Arc::new(move || Ok(ws.clone())),
        probe,
        cfg,
    )
    .expect("the scheduler thread starts")
}

#[test]
fn sustained_batch_store_failures_release_a_resident_model() {
    let v = vault(2);
    let src = source(&v, fitting());
    let cfg = SchedulerConfig {
        idle_unload: Duration::from_secs(3600),
        pressure_unload: Duration::from_millis(50),
        ..fast()
    };
    let s = start(&v, src, Arc::new(Mutex::new(5)), cfg);
    until("indexed", || s.status().stored == 2);
    assert_eq!(s.status().model, Residency::Loaded);
    // claiming jobs fails from now on (reading the queue still works): every batch fails
    v.sql("CREATE TRIGGER wp02_no_claim BEFORE UPDATE ON index_jobs BEGIN SELECT RAISE(ABORT, 'synthetic'); END");
    v.add("blocked", "lantern harbour blocked");
    until("store failed", || {
        s.status().state == SchedulerState::StoreFailed
    });
    // the failures are consecutive batches, not workspace reads: the blocked interval is kept
    until("released after sustained batch failures", || {
        s.status().model == Residency::NotLoaded
    });
    assert_eq!(s.status().stored, 2);
    // and it is not loaded again and again while the store keeps failing: reloads back off
    let loads = s.status().loads;
    std::thread::sleep(Duration::from_millis(2000));
    let more = s.status().loads - loads;
    // without the backoff: one reload every ~70 ms (about 28); with it: about 6
    assert!(more <= 9, "{more} reloads in 2 s while every batch fails");
    v.sql("DROP TRIGGER wp02_no_claim");
    until("recovered", || s.status().stored == 3);
    assert_eq!(pending(&v), 0);
}

#[test]
fn wake_ups_never_bring_a_load_retry_forward() {
    let v = vault(2);
    let src = source(&v, fitting());
    *src.fail.lock().unwrap() = Some("integrity_failed");
    let s = Arc::new(start(&v, src.clone(), Arc::new(Mutex::new(5)), fast()));
    until("load failed", || {
        s.status().state == SchedulerState::LoadFailed
    });
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let spam = {
        let (s, stop) = (s.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                s.wake();
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let before = src.loads.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(1200));
    let tried = src.loads.load(Ordering::SeqCst) - before;
    stop.store(true, Ordering::SeqCst);
    spam.join().unwrap();
    // backoff 20, 40, 80, 160, 320, 640 ms...: a handful at most, never one per wake-up
    assert!(tried <= 6, "{tried} load attempts under a wake-up storm");
    // the owner can still pause and resume at once
    s.pause();
    until("paused", || s.status().state == SchedulerState::Paused);
    s.resume();
    until("not paused", || s.status().state != SchedulerState::Paused);
}

#[test]
fn rapid_pause_and_resume_never_cut_the_pacing_pause() {
    let v = vault(6);
    let src = source(&v, fitting());
    let s = Arc::new(start(&v, src, Arc::new(Mutex::new(75)), fast()));
    until("first", || s.status().stored >= 1);
    let t = Instant::now();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let toggler = {
        let (s, stop) = (s.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                s.pause();
                std::thread::sleep(Duration::from_millis(1));
                s.resume();
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    until("done", || s.status().stored == 6);
    let took = t.elapsed();
    stop.store(true, Ordering::SeqCst);
    toggler.join().unwrap();
    s.resume();
    // five pauses of 100 ms after the first batch, less the observation lag of `until`
    assert!(took >= Duration::from_millis(4 * 100), "{took:?}");
}

#[test]
fn low_ram_while_resident_stops_indexing_and_releases_the_model() {
    let v = vault(2);
    let src = source(&v, fitting());
    let free = Arc::new(Mutex::new(16_384u64));
    let probe: memory_core::index_scheduler::Probe = {
        let free = free.clone();
        Arc::new(move || Probes {
            ram_available_mb: Some(*free.lock().unwrap()),
            ..good_probes(5)
        })
    };
    let cfg = SchedulerConfig {
        idle_unload: Duration::from_secs(3600),
        pressure_unload: Duration::from_millis(200),
        ..fast()
    };
    let s = start_probe(&v, src.clone(), probe, cfg);
    until("indexed", || s.status().stored == 2);
    // the model stays resident; 1.5 GB free is enough to keep it (above the 1 GB headroom),
    // although a NEW load of this model would need its full budget
    *free.lock().unwrap() = 1_500;
    v.add("still fine", "lantern harbour still");
    until("indexed with the model resident", || s.status().stored == 3);
    // below the headroom: no batch, and after the sustained low the model is released
    *free.lock().unwrap() = 500;
    v.add("low", "lantern harbour low");
    until("pressure", || {
        s.status().reasons == vec!["RAM_LOW_WHILE_LOADED"]
    });
    until("released", || s.status().model == Residency::NotLoaded);
    assert_eq!(s.status().stored, 3);
    // memory comes back: a new load (with its full fit check) and the queue drains
    *free.lock().unwrap() = 16_384;
    until("recovered", || s.status().stored == 4);
    assert_eq!(src.loads.load(Ordering::SeqCst), 2);
}
