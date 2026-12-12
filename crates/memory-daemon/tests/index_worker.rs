//! The opt-in background indexing worker inside the daemon (M5-G, WP-02): off by default, never
//! reported running if it did not start, controlled over HTTP by human administrators only,
//! stopped before the store closes. Synthetic vault, fake embedder, no model.

use memory_core::index::{Embedder, FakeEmbedder, IndexStore, SpaceSpec};
use memory_core::index_scheduler::{EmbedderSource, LoadPlan, SchedulerConfig};
use memory_core::resources::Probes;
use memory_core::{Limits, MemoryService, NewMemory};
use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions, IndexOptions, IndexSetup};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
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

struct Vault {
    dir: TempDir,
    token: String,
    ws: String,
    space: SpaceSpec,
}

/// A vault with `n` records and a building space, store closed again.
fn vault(n: usize) -> Vault {
    let dir = TempDir::new().unwrap();
    let mut cfg = VaultConfig::default();
    cfg.daemon.auth_max_failures = 100_000;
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
    let space = Embedder::space(&FakeEmbedder::new(16)).clone();
    svc.index_create_space(&owner, &ws, &space).unwrap();
    store.close();
    Vault {
        dir,
        token: init.owner_token,
        ws,
        space,
    }
}

fn pending(v: &Vault) -> (u64, u64) {
    let cfg = VaultConfig::default();
    let store = SqliteStore::open(StoreOptions::new(v.dir.path(), &cfg).unwrap()).unwrap();
    let s = store.space_statuses(&v.ws).unwrap();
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

fn enabled(v: &Vault, space_id: &str, src: Arc<dyn EmbedderSource>) -> DaemonOptions {
    let mut o = DaemonOptions::new(v.dir.path());
    o.index = Some(IndexSetup::Enabled(Box::new(IndexOptions {
        space_id: space_id.into(),
        make_source: Box::new(move |_| Ok(src)),
        config: cfg(),
        probe: Some(Arc::new(good)),
    })));
    o
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn call(c: &Client, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
    let r = c.send(m, p, b.as_ref(), &[]).unwrap();
    (r.status, r.json())
}

/// An agent with read and write access to the workspace.
fn agent(owner: &Client, ws: &str) -> Client {
    let (s, c) = call(
        owner,
        "POST",
        "/v1/principals",
        Some(json!({"name": "agent", "kind": "agent"})),
    );
    assert_eq!(s, 201, "{c}");
    let id = c["principal"]["id"].as_str().unwrap();
    let (s, _) = call(
        owner,
        "PUT",
        &format!("/v1/workspaces/{ws}/grants/{id}"),
        Some(json!({"read": true, "write": true, "verify": false, "admin": false})),
    );
    assert_eq!(s, 200);
    Client::new(owner.addr, Some(c["token"].as_str().unwrap().into()))
}

#[test]
fn no_worker_runs_unless_it_is_explicitly_enabled() {
    let v = vault(4);
    let d = Daemon::start(DaemonOptions::new(v.dir.path())).unwrap();
    let owner = Client::new(d.addr(), Some(v.token.clone()));
    let (s, st) = call(&owner, "GET", "/v1/admin/indexing", None);
    assert_eq!(s, 200);
    assert_eq!(
        (st["enabled"].clone(), st["state"].clone()),
        (json!(false), json!("disabled"))
    );
    let (s, _) = call(&owner, "POST", "/v1/admin/indexing/pause", None);
    assert_eq!(s, 409, "nothing to pause");
    std::thread::sleep(Duration::from_millis(300));
    d.stop();
    assert_eq!(pending(&v), (4, 0), "nothing was indexed");
}

#[test]
fn the_enabled_worker_indexes_and_only_a_human_administrator_controls_it() {
    let v = vault(7);
    let src = Arc::new(Fake(Arc::new(FakeEmbedder::new(16))));
    let d = Daemon::start(enabled(&v, &v.space.id(), src)).unwrap();
    let owner = Client::new(d.addr(), Some(v.token.clone()));
    until("indexed", || d.index_status().stored == 7);
    let (s, st) = call(&owner, "GET", "/v1/admin/indexing", None);
    assert_eq!(s, 200, "{st}");
    assert_eq!(st["space_id"], json!(v.space.id()));
    assert_eq!(st["stored"], json!(7));
    // no token or path in the answer
    let text = st.to_string();
    assert!(!text.contains(&v.token));
    assert!(!text.contains("\\\\") && !text.contains("/tmp"), "{text}");
    // a restricted agent can neither read nor control the daemon-wide worker
    let a = agent(&owner, &v.ws);
    for (m, p) in [
        ("GET", "/v1/admin/indexing"),
        ("POST", "/v1/admin/indexing/pause"),
        ("POST", "/v1/admin/indexing/resume"),
    ] {
        let (s, body) = call(&a, m, p, None);
        assert_eq!(s, 403, "{m} {p}: {body}");
        assert!(!body.to_string().contains("spc_"), "{body}");
    }
    // ... nor the workspace's spaces
    let (s, _) = call(
        &a,
        "GET",
        &format!("/v1/workspaces/{}/index/spaces", v.ws),
        None,
    );
    assert!(s == 403 || s == 404, "{s}");
    assert_ne!(
        d.index_status().state,
        "paused",
        "the agent's pause did nothing"
    );
    // the owner pauses and resumes
    let (s, st) = call(&owner, "POST", "/v1/admin/indexing/pause", None);
    assert_eq!(s, 200, "{st}");
    until("paused", || d.index_status().state == "paused");
    let (s, _) = call(&owner, "POST", "/v1/admin/indexing/resume", None);
    assert_eq!(s, 200);
    until("resumed", || d.index_status().state != "paused");
    let (s, spaces) = call(
        &owner,
        "GET",
        &format!("/v1/workspaces/{}/index/spaces", v.ws),
        None,
    );
    assert_eq!(s, 200);
    assert_eq!(spaces["items"][0]["indexed"], json!(7));
    d.stop();
    assert_eq!(pending(&v), (0, 7));
}

#[test]
fn a_worker_that_cannot_start_is_reported_failed_never_running() {
    let v = vault(3);
    // a build or configuration that cannot index
    let mut o = DaemonOptions::new(v.dir.path());
    o.index = Some(IndexSetup::Unavailable("INFERENCE_NOT_BUILT"));
    let d = Daemon::start(o).unwrap();
    let st = d.index_status();
    assert_eq!((st.enabled, st.state.as_str()), (true, "failed"));
    assert_eq!(st.reasons, vec!["INFERENCE_NOT_BUILT"]);
    d.stop();
    // a space that does not exist in this vault
    let src = Arc::new(Fake(Arc::new(FakeEmbedder::new(16))));
    let d = Daemon::start(enabled(&v, "spc_00000000000000000000000000000000", src)).unwrap();
    assert_eq!(d.index_status().reasons, vec!["SPACE_NOT_FOUND"]);
    d.stop();
    // a source that declares another space than the stored one: refused before anything loads
    let other = Arc::new(Fake(Arc::new(FakeEmbedder::new(24))));
    let d = Daemon::start(enabled(&v, &v.space.id(), other)).unwrap();
    assert_eq!(d.index_status().reasons, vec!["SPACE_MISMATCH"]);
    d.stop();
    // a source that could not be built
    let mut o = DaemonOptions::new(v.dir.path());
    o.index = Some(IndexSetup::Enabled(Box::new(IndexOptions {
        space_id: v.space.id(),
        make_source: Box::new(|_| Err("PACKAGE_INVALID")),
        config: cfg(),
        probe: Some(Arc::new(good)),
    })));
    let d = Daemon::start(o).unwrap();
    assert_eq!(d.index_status().reasons, vec!["PACKAGE_INVALID"]);
    // the daemon itself serves normally
    let owner = Client::new(d.addr(), Some(v.token.clone()));
    let (s, _) = call(
        &owner,
        "GET",
        &format!("/v1/workspaces/{}/memories", v.ws),
        None,
    );
    assert_eq!(s, 200);
    d.stop();
    assert_eq!(pending(&v), (3, 0));
}

#[test]
fn spaces_are_declared_and_listed_through_the_api_by_workspace_administrators() {
    let v = vault(2);
    let d = Daemon::start(DaemonOptions::new(v.dir.path())).unwrap();
    let owner = Client::new(d.addr(), Some(v.token.clone()));
    let spec = Embedder::space(&FakeEmbedder::new(8)).clone();
    let body = serde_json::to_value(memory_protocol::SpaceSpecDto::from(&spec)).unwrap();
    let a = agent(&owner, &v.ws);
    let path = format!("/v1/workspaces/{}/index/spaces", v.ws);
    let (s, _) = call(&a, "POST", &path, Some(body.clone()));
    assert!(s == 403 || s == 404, "{s}");
    let (s, created) = call(&owner, "POST", &path, Some(body));
    assert_eq!(s, 201, "{created}");
    assert_eq!(created["space_id"], json!(spec.id()));
    assert_eq!(
        created["pending"],
        json!(2),
        "every current record is queued"
    );
    let (s, list) = call(&owner, "GET", &path, None);
    assert_eq!(s, 200);
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    // an incomplete space cannot be activated
    let (s, _) = call(
        &owner,
        "POST",
        &format!("{path}/{}/activate", spec.id()),
        None,
    );
    assert!(s >= 400, "{s}");
    d.stop();
}
