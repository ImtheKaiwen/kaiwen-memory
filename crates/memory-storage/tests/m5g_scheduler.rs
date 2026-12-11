//! M5-G: the background indexing scheduler against the real store, with the deterministic fake
//! embedder and injected probes. Synthetic data only; no model, no network.

mod dense_common;
use dense_common::*;

use memory_core::index::{Embedder, FakeEmbedder, IndexStore, SpaceSpec, WorkerConfig};
use memory_core::index_scheduler::{
    EmbedderSource, IndexScheduler, LoadPlan, SchedulerConfig, SchedulerState,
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
        Arc::new(move || ws.clone()),
        Arc::new(move || good_probes(*load.lock().unwrap())),
        cfg,
    )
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
    until("unloaded", || !s.status().loaded);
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
    assert!(!end.loaded);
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
