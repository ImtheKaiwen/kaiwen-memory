//! M3 HTTP routes and their configuration, against a real daemon and a synthetic vault.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
use tempfile::TempDir;

struct Fx {
    _dir: TempDir,
    daemon: Option<Daemon>,
    owner: Client,
    base: String,
}

impl Drop for Fx {
    fn drop(&mut self) {
        if let Some(d) = self.daemon.take() {
            d.stop();
        }
    }
}

fn fx(config: VaultConfig) -> Fx {
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config,
            ..Default::default()
        },
    )
    .unwrap();
    let daemon = Daemon::start(DaemonOptions::new(dir.path())).unwrap();
    let owner = Client::new(daemon.addr(), Some(init.owner_token));
    let (status, ws) = call(&owner, "POST", "/v1/workspaces", Some(json!({"name": "w"})));
    assert_eq!(status, 201, "{ws}");
    let base = format!("/v1/workspaces/{}", ws["id"].as_str().unwrap());
    Fx {
        _dir: dir,
        daemon: Some(daemon),
        owner,
        base,
    }
}

fn call(c: &Client, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
    let r = c.send(m, p, b.as_ref(), &[]).unwrap();
    (r.status, r.json())
}

impl Fx {
    fn call(&self, m: &str, path: &str, b: Option<Value>) -> (u16, Value) {
        call(&self.owner, m, &format!("{}{path}", self.base), b)
    }
    fn ok(&self, m: &str, path: &str, b: Option<Value>) -> Value {
        let (status, j) = self.call(m, path, b);
        assert!(status < 300, "{m} {path}: {status} {j}");
        j
    }
}

fn code(r: &(u16, Value)) -> (u16, &str) {
    (r.0, r.1["error"]["code"].as_str().unwrap_or_default())
}

#[test]
fn configured_quotas_reach_the_wire_as_429() {
    let mut config = VaultConfig::default();
    config.quotas.max_active_sessions_per_principal = 1;
    config.quotas.max_receipts_per_workspace = 1;
    config.quotas.max_checkpoints_per_workspace = 1;
    let f = fx(config);
    let session = f.ok("POST", "/sessions", Some(json!({"client_type": "t"})))["id"].clone();
    let r = f.call("POST", "/sessions", Some(json!({"client_type": "t"})));
    assert_eq!(code(&r), (429, "QUOTA_EXCEEDED"));
    for (path, first, second) in [
        (
            "/checkpoints",
            json!({"session_id": session, "task": "one"}),
            json!({"session_id": session, "task": "two"}),
        ),
        (
            "/context",
            json!({"session_id": session}),
            json!({"session_id": session}),
        ),
    ] {
        f.ok("POST", path, Some(first));
        let r = f.call("POST", path, Some(second));
        assert_eq!(code(&r), (429, "QUOTA_EXCEEDED"), "{path}");
    }
}

#[test]
fn invalid_configuration_is_refused() {
    let mut config = VaultConfig::default();
    config.quotas.max_receipts_per_workspace = 0;
    assert!(config.validate().is_err());
    for text in [
        r#"{"quotas": {"max_receipt_per_workspace": 5}}"#,
        r#"{"quotas": {"max_receipts_per_workspace": -1}}"#,
    ] {
        assert!(serde_json::from_str::<VaultConfig>(text).is_err(), "{text}");
    }
    let partial: VaultConfig =
        serde_json::from_str(r#"{"quotas": {"max_receipts_per_workspace": 5}}"#).unwrap();
    assert_eq!(partial.quotas.max_receipts_per_workspace, 5);
    assert_eq!(partial.quotas.max_sessions_per_workspace, 10_000);
}

#[test]
fn m3_routes_validate_input_and_methods() {
    let f = fx(VaultConfig::default());
    let session = f.ok("POST", "/sessions", Some(json!({"client_type": "t"})))["id"]
        .as_str()
        .unwrap()
        .to_string();
    for path in [
        "/events",
        "/sessions",
        "/checkpoints",
        "/context",
        "/sharing/defaults",
    ] {
        let (status, _) = f.call("DELETE", path, None);
        assert_eq!(status, 405, "{path}");
    }
    for (path, body) in [
        ("/sessions", json!({"client_type": "t", "extra": 1})),
        (
            "/context",
            json!({"session_id": session, "profile": "nope"}),
        ),
        ("/events", json!({"events": "nope"})),
        ("/checkpoints", json!({"session_id": session})),
    ] {
        let (status, j) = f.call("POST", path, Some(body));
        assert_eq!(status, 400, "{path}: {j}");
    }
    let (status, _) = f.call("GET", "/events?state=nope", None);
    assert_eq!(status, 400);
    let (status, _) = f.call("GET", "/sessions?unknown=1", None);
    assert_eq!(status, 400);
    // capture is disabled until a directory is authorized
    let path = std::env::temp_dir().join("t.jsonl");
    let (status, j) = f.call(
        "POST",
        "/capture",
        Some(json!({"session_id": session, "path": path})),
    );
    assert!((400..500).contains(&status), "{status} {j}");
    // delivery states only move forward
    let ctx = f.ok("POST", "/context", Some(json!({"session_id": session})))["context_id"]
        .as_str()
        .unwrap()
        .to_string();
    let delivery = format!("/context/{ctx}/delivery");
    let r = f.call("POST", &delivery, Some(json!({"state": "confirmed"})));
    assert_eq!(r.0, 409, "{}", r.1);
    f.ok("POST", &delivery, Some(json!({"state": "dispatched"})));
    f.ok("POST", &delivery, Some(json!({"state": "confirmed"})));
}

#[test]
fn only_the_owner_sets_the_default_label_and_it_applies_to_new_agent_records() {
    let f = fx(VaultConfig::default());
    let (status, made) = call(
        &f.owner,
        "POST",
        "/v1/principals",
        Some(json!({"name": "a", "kind": "agent"})),
    );
    assert_eq!(status, 201);
    let id = made["principal"]["id"].as_str().unwrap().to_string();
    f.ok(
        "PUT",
        &format!("/grants/{id}"),
        Some(json!({"read": true, "write": true, "verify": false, "admin": false})),
    );
    let agent = Client::new(f.owner.addr, made["token"].as_str().map(str::to_string));
    f.ok(
        "PUT",
        "/sharing/providers",
        Some(json!({"name": "cloud", "level": "external"})),
    );
    f.ok(
        "PUT",
        "/sharing/bindings",
        Some(json!({"principal_id": id, "destination": "cloud"})),
    );
    let defaults = format!("{}/sharing/defaults", f.base);
    let memories = format!("{}/memories", f.base);
    let body = json!({"principal_id": id, "privacy": "shareable"});
    let (status, _) = call(&agent, "PUT", &defaults, Some(body.clone()));
    assert_eq!(status, 403);
    let write = |title: &str| {
        let (status, j) = call(
            &agent,
            "POST",
            &memories,
            Some(json!({"title": title, "content": title})),
        );
        assert_eq!(status, 201, "{j}");
        format!("{memories}/{}", j["memory"]["id"].as_str().unwrap())
    };
    // without a default the agent cannot read back what it wrote
    let before = write("before");
    assert_eq!(call(&agent, "GET", &before, None).0, 404);
    f.ok("PUT", "/sharing/defaults", Some(body));
    let after = write("after");
    assert_eq!(call(&agent, "GET", &after, None).0, 200);
    assert_eq!(call(&agent, "GET", &before, None).0, 404);
}

#[test]
fn a_runaway_agent_is_rate_limited_and_the_owner_is_not() {
    let mut config = VaultConfig::default();
    config.daemon.agent_requests_per_minute = 3;
    let f = fx(config);
    let (status, made) = call(
        &f.owner,
        "POST",
        "/v1/principals",
        Some(json!({"name": "a", "kind": "agent"})),
    );
    assert_eq!(status, 201);
    let agent = Client::new(f.owner.addr, made["token"].as_str().map(str::to_string));
    for _ in 0..3 {
        assert_eq!(call(&agent, "GET", "/v1/me", None).0, 200);
    }
    let r = call(&agent, "GET", "/v1/me", None);
    assert_eq!(code(&r), (429, "RATE_LIMITED"));
    // `Retry-After` is whole seconds until the one-minute window ends (contract: 1..=60)
    let again = agent.send("GET", "/v1/me", None, &[]).unwrap();
    assert_eq!(again.status, 429);
    let secs: u64 = again
        .header("retry-after")
        .expect("Retry-After on a rate-limited response")
        .parse()
        .expect("Retry-After is an integer number of seconds");
    assert!((1..=60).contains(&secs), "{secs}");
    for _ in 0..10 {
        assert_eq!(call(&f.owner, "GET", "/v1/me", None).0, 200);
    }
    // an agent cannot extend its own lifetime
    let id = made["principal"]["id"].as_str().unwrap();
    let (status, _) = call(
        &f.owner,
        "POST",
        &format!("/v1/principals/{id}/expiry"),
        Some(json!({"expires_in_seconds": 400 * 86400})),
    );
    assert_eq!(status, 400);
}
