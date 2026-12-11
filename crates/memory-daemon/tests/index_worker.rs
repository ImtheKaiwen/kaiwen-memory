//! The opt-in background indexing worker inside the daemon: off by default, lazy, paced by the
//! resource probes, stopped before the store closes. Synthetic vault, fake embedder, no model.

use memory_core::index::{Embedder, FakeEmbedder, IndexStore, SpaceSpec};
use memory_core::index_scheduler::{EmbedderSource, LoadPlan, SchedulerConfig, SchedulerState};
use memory_core::resources::Probes;
use memory_core::{Limits, MemoryService, NewMemory};
use memory_daemon::{Daemon, DaemonOptions, IndexOptions};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Fake(Arc<FakeEmbedder>);
impl EmbedderSource for Fake {
    fn space(&self) -> SpaceSpec {
        Embedder::space(&*self.0).clone()
    }
    fn plan(&self) -> LoadPlan {
        LoadPlan {
            package_mb: Some(10),
            runtime_ram_mb: Some(20),
            cpu_backend: true,
        }
    }
    fn load(&self) -> Result<Arc<dyn Embedder>, &'static str> {
        Ok(self.0.clone())
    }
}

/// A vault with `n` records and a building space, store closed again.
fn vault(n: usize) -> (TempDir, Arc<FakeEmbedder>, String) {
    let dir = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    for i in 0..n {
        svc.create_memory(
            &owner,
            &ws,
            NewMemory {
                title: format!("r{i}"),
                content: format!("lantern harbour {i}"),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    }
    let e = Arc::new(FakeEmbedder::new(16));
    svc.index_create_space(&owner, &ws, Embedder::space(&*e))
        .unwrap();
    store.close();
    (dir, e, ws)
}

fn pending(dir: &TempDir, ws: &str) -> (u64, u64) {
    let cfg = VaultConfig::default();
    let store = SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap();
    let s = store.space_statuses(ws).unwrap();
    store.close();
    (s[0].pending, s[0].indexed)
}

fn good() -> Probes {
    Probes {
        cpu_threads: Some(8),
        ram_available_mb: Some(16_384),
        disk_free_mb: Some(100_000),
        load_percent: Some(5),
        on_battery: Some(false),
        ..Probes::default()
    }
}

fn cfg() -> SchedulerConfig {
    SchedulerConfig {
        poll: Duration::from_millis(20),
        idle_unload: Duration::from_millis(100),
        ..SchedulerConfig::default()
    }
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn no_worker_runs_unless_it_is_explicitly_enabled() {
    let (dir, _e, ws) = vault(4);
    let d = Daemon::start(DaemonOptions::new(dir.path())).unwrap();
    assert!(d.index_status().is_none());
    std::thread::sleep(Duration::from_millis(300));
    d.stop();
    assert_eq!(pending(&dir, &ws), (4, 0), "nothing was indexed");
}

#[test]
fn the_enabled_worker_indexes_in_the_background_and_stops_with_the_daemon() {
    let (dir, e, ws) = vault(7);
    let mut o = DaemonOptions::new(dir.path());
    o.index = Some(IndexOptions {
        source: Arc::new(Fake(e)),
        config: cfg(),
        probe: Some(Arc::new(good)),
    });
    let d = Daemon::start(o).unwrap();
    until("indexed", || {
        d.index_status().is_some_and(|s| s.stored == 7)
    });
    // the owner can pause it; the daemon keeps serving
    d.pause_indexing(true);
    until("paused", || {
        d.index_status().unwrap().state == SchedulerState::Paused
    });
    d.stop();
    assert_eq!(pending(&dir, &ws), (0, 7));
}

#[test]
fn with_the_standard_probes_an_unknown_disk_means_lexical_fallback_not_a_guess() {
    let (dir, e, ws) = vault(3);
    let mut o = DaemonOptions::new(dir.path());
    o.index = Some(IndexOptions {
        source: Arc::new(Fake(e)),
        config: cfg(),
        probe: None,
    });
    let d = Daemon::start(o).unwrap();
    until("fallback or pressure decision", || {
        let s = d.index_status().unwrap();
        s.state == SchedulerState::LexicalFallback || s.state == SchedulerState::PressurePaused
    });
    let s = d.index_status().unwrap();
    if s.state == SchedulerState::LexicalFallback {
        assert!(s.reasons.contains(&"DISK_UNKNOWN"), "{s:?}");
    }
    assert_eq!(s.stored, 0);
    d.stop();
    assert_eq!(pending(&dir, &ws), (3, 0));
}
