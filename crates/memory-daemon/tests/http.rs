//! Production tests of the HTTP daemon on temporary SYNTHETIC vaults.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, VaultConfig, VaultPaths, init_vault, lock_is_held};
use serde_json::{Value, json};
use std::time::Duration;
use tempfile::TempDir;

struct Fx {
    dir: TempDir,
    daemon: Option<Daemon>,
    owner: Client,
    token: String,
}

fn start(cfg: VaultConfig, tweak: Option<memory_daemon::StoreTweak>) -> Fx {
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg,
            ..Default::default()
        },
    )
    .unwrap();
    let mut o = DaemonOptions::new(dir.path());
    o.tweak_store = tweak;
    let daemon = Daemon::start(o).unwrap();
    let owner = Client::new(daemon.addr(), Some(init.owner_token.clone()));
    Fx {
        dir,
        daemon: Some(daemon),
        owner,
        token: init.owner_token,
    }
}

fn fx() -> Fx {
    start(VaultConfig::default(), None)
}

impl Fx {
    fn anon(&self) -> Client {
        Client::new(self.owner.addr, None)
    }
    fn with(&self, token: &str) -> Client {
        Client::new(self.owner.addr, Some(token.into()))
    }
    fn ok(&self, c: &Client, m: &str, p: &str, b: Option<Value>, want: u16) -> Value {
        let r = c.send(m, p, b.as_ref(), &[]).unwrap();
        assert_eq!(
            r.status,
            want,
            "{m} {p} -> {}",
            String::from_utf8_lossy(&r.body)
        );
        r.json()
    }
    fn workspace(&self, name: &str) -> String {
        self.ok(
            &self.owner,
            "POST",
            "/v1/workspaces",
            Some(json!({"name": name})),
            201,
        )["id"]
            .as_str()
            .unwrap()
            .into()
    }
    /// Create a principal granted `grant` on `ws`; returns its client.
    fn principal(&self, name: &str, kind: &str, ws: &str, grant: Value) -> Client {
        let c = self.ok(
            &self.owner,
            "POST",
            "/v1/principals",
            Some(json!({"name": name, "kind": kind})),
            201,
        );
        let (id, token) = (
            c["principal"]["id"].as_str().unwrap().to_string(),
            c["token"].as_str().unwrap().to_string(),
        );
        self.ok(
            &self.owner,
            "PUT",
            &format!("/v1/workspaces/{ws}/grants/{id}"),
            Some(grant),
            200,
        );
        if kind == "agent" {
            self.ok(
                &self.owner,
                "PUT",
                &format!("/v1/workspaces/{ws}/sharing/bindings"),
                Some(json!({"principal_id": id, "destination": "local"})),
                200,
            );
        }
        self.with(&token)
    }
    fn stop(&mut self) {
        self.daemon.take().unwrap().stop();
    }
}

fn mem(title: &str, content: &str) -> Value {
    json!({"title": title, "content": content})
}

#[test]
fn binds_to_loopback_only_and_publishes_runtime_info_without_secrets() {
    let f = fx();
    let addr = f.daemon.as_ref().unwrap().addr();
    assert!(addr.ip().is_loopback() && addr.is_ipv4(), "{addr}");
    let rt = std::fs::read_to_string(VaultPaths::new(f.dir.path()).runtime()).unwrap();
    assert!(rt.contains(&addr.port().to_string()));
    assert!(!rt.contains(&f.token) && !rt.contains("kwn_"));
}

#[test]
fn health_is_public_and_leaks_nothing_else() {
    let f = fx();
    let r = f.anon().send("GET", "/v1/health", None, &[]).unwrap();
    assert_eq!(r.status, 200);
    let j = r.json();
    assert_eq!(j["status"], "ok");
    assert_eq!(j["api_version"], "v1");
    assert!(j.get("workspaces").is_none() && j.get("memories").is_none());
    assert!(
        r.header("access-control-allow-origin").is_none(),
        "no CORS headers, ever"
    );
    assert_eq!(r.header("cache-control"), Some("no-store"));
    assert!(r.header("x-request-id").is_some());
}

#[test]
fn every_other_route_requires_a_valid_bearer_token() {
    let mut cfg = VaultConfig::default();
    cfg.daemon.auth_max_failures = 10_000;
    let f = start(cfg, None);
    let ws = f.workspace("w");
    let routes: Vec<(&str, String)> = vec![
        ("GET", "/v1/status".into()),
        ("GET", "/v1/workspaces".into()),
        ("POST", "/v1/workspaces".into()),
        ("GET", format!("/v1/workspaces/{ws}/memories")),
        ("POST", format!("/v1/workspaces/{ws}/search")),
        ("POST", "/v1/admin/shutdown".into()),
        ("GET", "/v1/no/such/route".into()),
    ];
    let bad_tokens = [
        None,
        Some(""),
        Some("kwn_"),
        Some("garbage"),
        Some("kwn_0000000000000000000000000000000000000000000000000000000000000000"),
    ];
    for (m, p) in &routes {
        for t in bad_tokens {
            let c = match t {
                None => f.anon(),
                Some(t) => f.with(t),
            };
            let r = c.send(m, p, Some(&json!({})), &[]).unwrap();
            {
                assert_eq!(r.status, 401, "{m} {p} {t:?}");
                assert_eq!(r.json()["error"]["code"], "UNAUTHENTICATED");
                assert_eq!(r.header("www-authenticate"), Some("Bearer"));
            }
        }
    }
    // wrong scheme and a token inside the query string do not authenticate either
    let r = f
        .anon()
        .send(
            "GET",
            "/v1/workspaces",
            None,
            &[("Authorization", &format!("Basic {}", f.token))],
        )
        .unwrap();
    assert_eq!(r.status, 401);
    let r = f
        .anon()
        .send(
            "GET",
            &format!("/v1/workspaces?token={}", f.token),
            None,
            &[],
        )
        .unwrap();
    assert_eq!(r.status, 401);
    // the server survived all of it
    assert_eq!(
        f.ok(&f.owner, "GET", "/v1/workspaces", None, 200)["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn browser_origins_and_foreign_host_headers_are_refused() {
    let f = fx();
    let r = f
        .owner
        .send(
            "GET",
            "/v1/workspaces",
            None,
            &[("Origin", "http://evil.example")],
        )
        .unwrap();
    assert_eq!(r.status, 403);
    assert!(r.header("access-control-allow-origin").is_none());
    let pre = f
        .anon()
        .send(
            "OPTIONS",
            "/v1/workspaces",
            None,
            &[
                ("Origin", "http://evil.example"),
                ("Access-Control-Request-Method", "GET"),
            ],
        )
        .unwrap();
    assert_eq!(pre.status, 403, "no CORS preflight is ever granted");
    assert!(pre.header("access-control-allow-origin").is_none());
    for host in [
        "evil.example",
        "evil.example:80",
        "127.0.0.1",
        "127.0.0.1:1",
        "0.0.0.0:80",
    ] {
        let r = f
            .owner
            .send("GET", "/v1/workspaces", None, &[("Host", host)])
            .unwrap();
        assert_eq!(r.status, 403, "Host {host}");
    }
    let port = f.owner.addr.port();
    let r = f
        .owner
        .send(
            "GET",
            "/v1/workspaces",
            None,
            &[("Host", &format!("localhost:{port}"))],
        )
        .unwrap();
    assert_eq!(
        r.status, 200,
        "localhost is a legitimate way to reach a loopback daemon"
    );
}

#[test]
fn malformed_requests_get_precise_client_errors() {
    let f = fx();
    let ws = f.workspace("w");
    let mp = format!("/v1/workspaces/{ws}/memories");
    let post = |body: &[u8], ct: bool| f.owner.send_raw("POST", &mp, Some(body), &[], ct).unwrap();
    assert_eq!(post(b"{not json", true).status, 400);
    assert_eq!(post(b"[]", true).status, 400);
    let unknown = post(br#"{"title":"t","is_admin":true}"#, true);
    assert_eq!(unknown.status, 400);
    assert_eq!(unknown.json()["error"]["code"], "INVALID_ARGUMENT");
    assert_eq!(
        post(br#"{"title":"t","kind":"nonsense"}"#, true).json()["error"]["field"],
        "kind"
    );
    assert_eq!(post(br#"{"title":""}"#, true).status, 400);
    assert_eq!(
        post(br#"{"title":"t"}"#, false).status,
        415,
        "JSON content type is required"
    );
    assert_eq!(
        f.owner
            .send("GET", &format!("{mp}?bogus=1"), None, &[])
            .unwrap()
            .status,
        400
    );
    assert_eq!(
        f.owner
            .send("GET", &format!("{mp}?limit=abc"), None, &[])
            .unwrap()
            .status,
        400
    );
    assert_eq!(
        f.owner
            .send("GET", &format!("{mp}?limit=0"), None, &[])
            .unwrap()
            .status,
        400
    );
    assert_eq!(
        f.owner
            .send("GET", &format!("{mp}?status=weird"), None, &[])
            .unwrap()
            .status,
        400
    );
    assert_eq!(
        f.owner
            .send("GET", &format!("{mp}?cursor=%zz"), None, &[])
            .unwrap()
            .status,
        400
    );
    assert_eq!(
        f.owner
            .send("GET", "/v1/workspaces/%2e%2e/memories", None, &[])
            .unwrap()
            .status,
        404
    );
    assert_eq!(f.owner.send("DELETE", &mp, None, &[]).unwrap().status, 405);
    assert_eq!(
        f.owner.send("GET", "/v1/nope", None, &[]).unwrap().status,
        404
    );
    assert_eq!(f.owner.send("GET", "/", None, &[]).unwrap().status, 404);
    // none of the above created anything
    assert!(
        f.ok(&f.owner, "GET", &mp, None, 200)["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn oversized_bodies_are_rejected_before_they_are_stored() {
    let mut cfg = VaultConfig::default();
    cfg.daemon.max_body_bytes = 2048;
    let f = start(cfg, None);
    let ws = f.workspace("w");
    let mp = format!("/v1/workspaces/{ws}/memories");
    let big = json!({"title": "t", "content": "x".repeat(5000)});
    let r = f.owner.send("POST", &mp, Some(&big), &[]).unwrap();
    assert_eq!(r.status, 413);
    assert_eq!(r.json()["error"]["code"], "PAYLOAD_TOO_LARGE");
    // chunk-less liar: no content-length is not possible here, but a body just over the limit is still refused
    let r = f
        .owner
        .send_raw("POST", &mp, Some(&vec![b' '; 2049]), &[], true)
        .unwrap();
    assert_eq!(r.status, 413);
    // within the HTTP limit but over the memory content limit is refused by the service
    let mut cfg2 = VaultConfig::default();
    cfg2.daemon.max_body_bytes = 1024 * 1024;
    let g = start(cfg2, None);
    let ws2 = g.workspace("w");
    let r = g
        .owner
        .send(
            "POST",
            &format!("/v1/workspaces/{ws2}/memories"),
            Some(&json!({"title":"t","content":"x".repeat(70_000)})),
            &[],
        )
        .unwrap();
    assert_eq!(r.status, 413);
    assert!(
        f.ok(&f.owner, "GET", &mp, None, 200)["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn memory_api_round_trip_with_revisions_conflicts_and_history() {
    let f = fx();
    let ws = f.workspace("alpha");
    let proj = f.ok(
        &f.owner,
        "POST",
        &format!("/v1/workspaces/{ws}/projects"),
        Some(json!({"name": "core"})),
        201,
    );
    let pid = proj["id"].as_str().unwrap();
    let base = format!("/v1/workspaces/{ws}/memories");
    let created = f.ok(&f.owner, "POST", &base, Some(json!({"title": "Use SQLite", "content": "WAL and FULL sync", "kind": "decision", "project_id": pid, "importance": 90})), 201);
    let id = created["memory"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        (
            created["memory"]["revision"].as_u64(),
            created["commit"]["seq"].as_u64()
        ),
        (Some(1), Some(1))
    );
    assert_eq!(created["memory"]["verification"], "unverified");
    let one = format!("{base}/{id}");
    let upd = f.ok(&f.owner, "PATCH", &one, Some(json!({"expected_revision": 1, "content": "WAL, FULL sync, one writer", "valid_to": "2030-01-01T00:00:00Z"})), 200);
    assert_eq!(upd["memory"]["revision"], 2);
    // stale writer
    let stale = f
        .owner
        .send(
            "PATCH",
            &one,
            Some(&json!({"expected_revision": 1, "content": "stale"})),
            &[],
        )
        .unwrap();
    assert_eq!(stale.status, 409);
    let e = &stale.json()["error"];
    assert_eq!(
        (
            e["code"].as_str(),
            e["expected_revision"].as_u64(),
            e["current_revision"].as_u64()
        ),
        (Some("CONFLICT"), Some(1), Some(2))
    );
    // null clears a validity bound, absence keeps it
    let cleared = f.ok(
        &f.owner,
        "PATCH",
        &one,
        Some(json!({"expected_revision": 2, "valid_to": null})),
        200,
    );
    assert!(cleared["memory"]["valid_to"].is_null());
    let got = f.ok(&f.owner, "GET", &one, None, 200);
    assert_eq!(got["content"], "WAL, FULL sync, one writer");
    // search is POST, body-carried, relevance separate from trust
    let hits = f.ok(
        &f.owner,
        "POST",
        &format!("/v1/workspaces/{ws}/search"),
        Some(json!({"query": "writer", "project_id": pid})),
        200,
    );
    assert_eq!(hits["items"].as_array().unwrap().len(), 1);
    assert_eq!(hits["items"][0]["memory"]["id"], id.as_str());
    assert!(hits["items"][0]["score"].as_f64().unwrap() > 0.0);
    assert_eq!(hits["items"][0]["memory"]["verification"], "unverified");
    // list + filters
    assert_eq!(
        f.ok(
            &f.owner,
            "GET",
            &format!("{base}?project_id={pid}"),
            None,
            200
        )["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // history
    let h = f.ok(
        &f.owner,
        "GET",
        &format!("{one}/history?include_content=true"),
        None,
        200,
    );
    let ops: Vec<&str> = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["op"].as_str().unwrap())
        .collect();
    assert_eq!(ops, ["create", "update", "update"]);
    assert_eq!(
        h["items"][0]["content"], "WAL and FULL sync",
        "original content preserved"
    );
    assert_eq!(
        f.ok(&f.owner, "GET", &format!("{one}/history"), None, 200)["items"][0]["content"],
        ""
    );
    // archive: no longer listed or found, still readable and in history
    let arch = f.ok(
        &f.owner,
        "POST",
        &format!("{one}/archive"),
        Some(json!({"expected_revision": 3, "message": "obsolete"})),
        200,
    );
    assert_eq!(arch["memory"]["status"], "archived");
    assert!(
        f.ok(&f.owner, "GET", &base, None, 200)["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        f.ok(
            &f.owner,
            "POST",
            &format!("/v1/workspaces/{ws}/search"),
            Some(json!({"query": "writer"})),
            200
        )["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        f.ok(
            &f.owner,
            "GET",
            &format!("{base}?status=archived"),
            None,
            200
        )["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(f.ok(&f.owner, "GET", &one, None, 200)["status"], "archived");
    assert_eq!(
        f.ok(&f.owner, "GET", &format!("{one}/history"), None, 200)["items"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn idempotency_keys_make_retries_safe_over_http() {
    let f = fx();
    let ws = f.workspace("w");
    let base = format!("/v1/workspaces/{ws}/memories");
    let body = mem("once", "payload");
    let k = [("Idempotency-Key", "retry-1")];
    let a = f.owner.send("POST", &base, Some(&body), &k).unwrap();
    let b = f.owner.send("POST", &base, Some(&body), &k).unwrap();
    assert_eq!((a.status, b.status), (201, 200));
    assert_eq!(a.json()["memory"]["id"], b.json()["memory"]["id"]);
    assert_eq!(
        (
            a.json()["replayed"].as_bool(),
            b.json()["replayed"].as_bool()
        ),
        (Some(false), Some(true))
    );
    let c = f
        .owner
        .send("POST", &base, Some(&mem("different", "payload")), &k)
        .unwrap();
    assert_eq!(c.status, 422);
    assert_eq!(c.json()["error"]["code"], "IDEMPOTENCY_MISMATCH");
    let bad = f
        .owner
        .send(
            "POST",
            &base,
            Some(&body),
            &[("Idempotency-Key", "has spaces")],
        )
        .unwrap();
    assert_eq!(bad.status, 400);
    assert_eq!(
        f.ok(&f.owner, "GET", &base, None, 200)["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn workspace_isolation_and_permissions_hold_over_http() {
    let f = fx();
    let (w1, w2) = (f.workspace("one"), f.workspace("two"));
    let alice = f.principal("alice", "user", &w1, json!({"read": true, "write": true}));
    let bob = f.principal("bob", "user", &w2, json!({"read": true, "write": true}));
    let reader = f.principal("rita", "user", &w1, json!({"read": true}));
    let secret = f.ok(
        &alice,
        "POST",
        &format!("/v1/workspaces/{w1}/memories"),
        Some(mem("alice secret", "zebra codes")),
        201,
    )["memory"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let missing = "ws_00000000000000000000000000000000";
    for (m, tail, body) in [
        ("GET", format!("memories/{secret}"), None),
        ("GET", "memories".to_string(), None),
        ("GET", format!("memories/{secret}/history"), None),
        (
            "PATCH",
            format!("memories/{secret}"),
            Some(json!({"expected_revision": 1, "title": "pwned"})),
        ),
        (
            "POST",
            format!("memories/{secret}/archive"),
            Some(json!({"expected_revision": 1})),
        ),
        ("POST", "memories".to_string(), Some(mem("x", "y"))),
        (
            "POST",
            "search".to_string(),
            Some(json!({"query": "zebra"})),
        ),
        ("GET", "projects".to_string(), None),
        ("POST", "projects".to_string(), Some(json!({"name": "p"}))),
    ] {
        let foreign = bob
            .send(
                m,
                &format!("/v1/workspaces/{w1}/{tail}"),
                body.as_ref(),
                &[],
            )
            .unwrap();
        let absent = bob
            .send(
                m,
                &format!("/v1/workspaces/{missing}/{tail}"),
                body.as_ref(),
                &[],
            )
            .unwrap();
        assert_eq!(
            (foreign.status, foreign.body.clone()),
            (404, absent.body.clone()),
            "{m} {tail}: foreign must look exactly like missing"
        );
        assert_eq!(absent.status, 404);
    }
    assert!(
        !bob.send(
            "POST",
            &format!("/v1/workspaces/{w2}/search"),
            Some(&json!({"query": "zebra"})),
            &[]
        )
        .unwrap()
        .json()
        .to_string()
        .contains("alice")
    );
    assert_eq!(
        f.ok(&bob, "GET", "/v1/workspaces", None, 200)["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // read-only principals and non-admins
    assert_eq!(
        reader
            .send(
                "POST",
                &format!("/v1/workspaces/{w1}/memories"),
                Some(&mem("x", "y")),
                &[]
            )
            .unwrap()
            .status,
        403
    );
    assert_eq!(
        f.ok(
            &reader,
            "GET",
            &format!("/v1/workspaces/{w1}/memories/{secret}"),
            None,
            200
        )["title"],
        "alice secret"
    );
    for (m, p, b) in [
        ("GET", "/v1/status", None),
        ("POST", "/v1/workspaces", Some(json!({"name": "n"}))),
        (
            "POST",
            "/v1/principals",
            Some(json!({"name":"x","kind":"user"})),
        ),
        ("POST", "/v1/admin/backup", Some(json!({"path": "/tmp/x"}))),
        ("POST", "/v1/admin/shutdown", None),
    ] {
        assert_eq!(
            alice.send(m, p, b.as_ref(), &[]).unwrap().status,
            403,
            "{m} {p}"
        );
    }
    assert_eq!(
        f.ok(&f.owner, "GET", "/v1/status", None, 200)["journal_mode"],
        "wal",
        "the daemon is still running after the shutdown attempt"
    );
}

#[test]
fn agents_cannot_forge_user_authority_over_http() {
    let f = fx();
    let ws = f.workspace("w");
    let agent = f.principal(
        "codex",
        "agent",
        &ws,
        json!({"read": true, "write": true, "verify": true}),
    );
    let base = format!("/v1/workspaces/{ws}/memories");
    for body in [
        json!({"title": "t", "kind": "decision"}),
        json!({"title": "t", "kind": "verified_result", "verification": "user_confirmed"}),
        json!({"title": "t", "verification": "user_confirmed"}),
    ] {
        assert_eq!(
            agent.send("POST", &base, Some(&body), &[]).unwrap().status,
            403,
            "{body}"
        );
    }
    let ok = f.ok(
        &agent,
        "POST",
        &base,
        Some(json!({"title": "maybe", "kind": "proposal"})),
        201,
    );
    assert_eq!(
        (
            ok["memory"]["source_kind"].as_str(),
            ok["memory"]["verification"].as_str()
        ),
        (Some("agent"), Some("unverified"))
    );
}

#[test]
fn logs_never_contain_tokens_bodies_queries_or_memory_content() {
    let f = fx();
    let ws = f.workspace("w");
    let marker = "ZEBRA-CONTENT-MARKER-7731";
    f.ok(
        &f.owner,
        "POST",
        &format!("/v1/workspaces/{ws}/memories"),
        Some(mem(marker, marker)),
        201,
    );
    f.ok(
        &f.owner,
        "POST",
        &format!("/v1/workspaces/{ws}/search"),
        Some(json!({"query": marker})),
        200,
    );
    let _ = f.owner.send(
        "GET",
        &format!("/v1/workspaces/{ws}/memories?cursor={marker}"),
        None,
        &[],
    );
    let _ = f
        .with("kwn_deadbeef")
        .send("GET", "/v1/workspaces", None, &[]);
    let other = f.principal("p2", "user", &ws, json!({"read": true}));
    let _ = other.send("GET", "/v1/status", None, &[]);
    let mut f = f;
    let (dir, token) = (f.dir.path().to_path_buf(), f.token.clone());
    let other_token = other.token.clone().unwrap();
    f.stop();
    let log = std::fs::read_to_string(dir.join("logs").join("daemon.log")).unwrap();
    assert!(log.lines().count() >= 6);
    for secret in [
        marker,
        token.as_str(),
        other_token.as_str(),
        "kwn_deadbeef",
        "Bearer",
    ] {
        assert!(!log.contains(secret), "the log must not contain {secret:?}");
    }
    assert!(
        log.contains("\"route\":\"/v1/workspaces/{workspace_id}/memories\""),
        "routes are logged as templates"
    );
    assert!(
        log.lines()
            .all(|l| serde_json::from_str::<Value>(l).is_ok()),
        "structured JSON lines"
    );
    // keep the temp dir alive until here
    drop(f);
}

#[test]
fn single_daemon_per_vault_and_clean_shutdown_via_the_api() {
    let mut f = fx();
    let paths = VaultPaths::new(f.dir.path());
    assert!(lock_is_held(&paths));
    let second = Daemon::start(DaemonOptions::new(f.dir.path()));
    assert!(
        matches!(
            second,
            Err(memory_daemon::DaemonError::Store(
                memory_core::StoreError::AlreadyExists(_)
            ))
        ),
        "a second daemon must not start"
    );
    // shutdown through the API: acknowledged, then drained
    let r = f
        .owner
        .send("POST", "/v1/admin/shutdown", None, &[])
        .unwrap();
    assert_eq!(r.status, 202);
    f.daemon.take().unwrap().wait();
    assert!(
        !paths.runtime().exists(),
        "runtime.json removed on shutdown"
    );
    assert!(!lock_is_held(&paths), "lock released");
    assert!(
        f.owner.send("GET", "/v1/health", None, &[]).is_err(),
        "the port is closed"
    );
}

#[test]
fn acknowledged_data_survives_a_daemon_restart() {
    let mut f = fx();
    let ws = f.workspace("persist");
    let base = format!("/v1/workspaces/{ws}/memories");
    let id = f.ok(&f.owner, "POST", &base, Some(mem("durable", "first")), 201)["memory"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    f.ok(
        &f.owner,
        "PATCH",
        &format!("{base}/{id}"),
        Some(json!({"expected_revision": 1, "content": "second"})),
        200,
    );
    f.stop();
    let d2 = Daemon::start(DaemonOptions::new(f.dir.path())).unwrap();
    let c = Client::new(d2.addr(), Some(f.token.clone()));
    let got = c
        .send("GET", &format!("{base}/{id}"), None, &[])
        .unwrap()
        .json();
    assert_eq!(
        (got["revision"].as_u64(), got["content"].as_str()),
        (Some(2), Some("second"))
    );
    assert_eq!(
        c.send("GET", &format!("{base}/{id}/history"), None, &[])
            .unwrap()
            .json()["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        c.send(
            "POST",
            &format!("/v1/workspaces/{ws}/search"),
            Some(&json!({"query": "second"})),
            &[]
        )
        .unwrap()
        .json()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    d2.stop();
}

#[test]
fn a_full_write_queue_returns_503_and_loses_no_acknowledged_write() {
    let f = start(
        VaultConfig::default(),
        Some(Box::new(|o| {
            o.queue_capacity = 2;
            o.group_max = 1;
            o.writer_delay = Duration::from_millis(100);
            o.enqueue_wait = Duration::from_millis(5);
        })),
    );
    let ws = f.workspace("w");
    let base = format!("/v1/workspaces/{ws}/memories");
    let handles: Vec<_> = (0..24)
        .map(|i| {
            let (c, base) = (f.owner.clone(), base.clone());
            std::thread::spawn(move || {
                c.send(
                    "POST",
                    &base,
                    Some(&mem(&format!("m{i}"), "x")),
                    &[("Idempotency-Key", &format!("k{i}"))],
                )
                .unwrap()
            })
        })
        .collect();
    let rs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let created = rs.iter().filter(|r| r.status == 201).count();
    let busy: Vec<_> = rs.iter().filter(|r| r.status == 503).collect();
    assert!(!busy.is_empty(), "a bounded queue must push back");
    assert!(
        busy.iter()
            .all(|r| r.json()["error"]["code"] == "QUEUE_FULL")
    );
    assert_eq!(created + busy.len(), 24);
    let listed = f.ok(&f.owner, "GET", &format!("{base}?limit=200"), None, 200);
    assert_eq!(
        listed["items"].as_array().unwrap().len(),
        created,
        "exactly the acknowledged writes exist"
    );
}

/// Small smoke measurement (NOT a benchmark): sequential HTTP round trips on a synthetic vault
/// with `synchronous=FULL`. Run with `cargo test -p memory-daemon --test http smoke -- --ignored --nocapture`.
#[test]
#[ignore = "smoke measurement; prints preliminary numbers"]
fn smoke_latency_of_sequential_writes_and_searches() {
    let f = fx();
    let ws = f.workspace("smoke");
    let base = format!("/v1/workspaces/{ws}/memories");
    let pct = |v: &mut Vec<f64>, p: f64| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
    };
    let (mut w, mut s) = (Vec::new(), Vec::new());
    let t0 = std::time::Instant::now();
    for i in 0..300 {
        let t = std::time::Instant::now();
        f.ok(
            &f.owner,
            "POST",
            &base,
            Some(mem(
                &format!("note {i}"),
                &format!("smoke alpha beta gamma {i} lorem ipsum"),
            )),
            201,
        );
        w.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let write_secs = t0.elapsed().as_secs_f64();
    for i in 0..300 {
        let t = std::time::Instant::now();
        f.ok(
            &f.owner,
            "POST",
            &format!("/v1/workspaces/{ws}/search"),
            Some(json!({"query": format!("gamma {i}"), "limit": 10})),
            200,
        );
        s.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!(
        "SMOKE writes: n=300 p50={:.1}ms p95={:.1}ms p99={:.1}ms ({:.0}/s) | searches: n=300 p50={:.1}ms p95={:.1}ms",
        pct(&mut w, 0.5),
        pct(&mut w, 0.95),
        pct(&mut w, 0.99),
        300.0 / write_secs,
        pct(&mut s, 0.5),
        pct(&mut s, 0.95)
    );
}

// ----------------------------------------------------------------------------- M1 remediation (A2)

fn raw_conn(f: &Fx) -> std::net::TcpStream {
    let s = std::net::TcpStream::connect(f.owner.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s
}

fn read_all(s: &mut std::net::TcpStream) -> String {
    use std::io::Read;
    let mut b = Vec::new();
    let _ = s.read_to_end(&mut b);
    String::from_utf8_lossy(&b).to_string()
}

fn fast_cfg() -> VaultConfig {
    let mut cfg = VaultConfig::default();
    cfg.daemon.request_timeout_ms = 400;
    cfg
}

#[test]
fn slow_or_incomplete_requests_hit_a_real_deadline_and_free_their_connection() {
    use std::io::Write;
    let f = start(fast_cfg(), None);
    let ws = f.workspace("w");
    // header block never finished (slow drip keeps the socket "active")
    let t = std::time::Instant::now();
    let mut s = raw_conn(&f);
    for b in format!(
        "POST /v1/workspaces/{ws}/memories HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n",
        f.owner.addr.port()
    )
    .bytes()
    {
        if s.write_all(&[b]).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        if t.elapsed() > Duration::from_secs(3) {
            break;
        }
    }
    let resp = read_all(&mut s);
    assert!(
        resp.starts_with("HTTP/1.1 408") || resp.is_empty(),
        "{resp}"
    );
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "deadline is not extended by dribbling: {:?}",
        t.elapsed()
    );
    // body announced but never completed
    let mut s = raw_conn(&f);
    s.write_all(format!("POST /v1/workspaces/{ws}/memories HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n{{\"title\":\"half", f.owner.addr.port(), f.token).as_bytes()).unwrap();
    let resp = read_all(&mut s);
    assert!(resp.starts_with("HTTP/1.1 408"), "{resp}");
    // nothing was created, and the daemon still serves
    assert!(
        f.ok(
            &f.owner,
            "GET",
            &format!("/v1/workspaces/{ws}/memories"),
            None,
            200
        )["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn oversized_headers_and_forbidden_shapes_are_rejected_without_state_change() {
    use std::io::Write;
    let f = fx();
    let port = f.owner.addr.port();
    let cases: Vec<(String, &str)> = vec![
        (
            format!(
                "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Big: {}\r\n\r\n",
                "a".repeat(20_000)
            ),
            "HTTP/1.1 431",
        ),
        (
            format!(
                "POST /v1/workspaces HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
            ),
            "HTTP/1.1 501",
        ),
        (
            format!(
                "POST /v1/workspaces HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 4\r\nContent-Length: 4\r\n\r\nabcd"
            ),
            "HTTP/1.1 400",
        ),
        ("garbage\r\n\r\n".to_string(), "HTTP/1.1 400"),
        (
            format!(
                "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nExpect: 100-continue\r\n\r\n"
            ),
            "HTTP/1.1 501",
        ),
    ];
    for (raw, want) in cases {
        let mut s = raw_conn(&f);
        let _ = s.write_all(raw.as_bytes());
        let resp = read_all(&mut s);
        assert!(
            resp.starts_with(want),
            "want {want}, got {:?}",
            resp.lines().next()
        );
        assert!(!resp.contains("Access-Control"));
    }
    assert!(
        f.ok(&f.owner, "GET", "/v1/workspaces", None, 200)["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn connection_limit_refuses_excess_connections_and_recovers() {
    use std::io::Write;
    let mut cfg = fast_cfg();
    cfg.daemon.max_connections = 3;
    let f = start(cfg, None);
    // three idle connections occupy every slot (they send nothing)
    let idle: Vec<_> = (0..3).map(|_| raw_conn(&f)).collect();
    std::thread::sleep(Duration::from_millis(100));
    let mut extra = raw_conn(&f);
    let _ = extra.write_all(b"GET /v1/health HTTP/1.1\r\n\r\n");
    let resp = read_all(&mut extra);
    assert!(
        resp.starts_with("HTTP/1.1 503"),
        "{:?}",
        resp.lines().next()
    );
    assert!(resp.contains("QUEUE_FULL") && resp.contains("Retry-After"));
    // the idle connections are cut by the deadline, capacity returns
    drop(idle);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        f.anon()
            .send("GET", "/v1/health", None, &[])
            .unwrap()
            .status,
        200
    );
}

#[test]
fn repeated_failed_authentication_is_throttled_but_valid_tokens_are_never_blocked() {
    let mut cfg = VaultConfig::default();
    cfg.daemon.auth_max_failures = 3;
    cfg.daemon.auth_window_secs = 30;
    cfg.daemon.auth_tarpit_ms = 100;
    let f = start(cfg, None);
    let bad = f.with("kwn_nope");
    let statuses: Vec<u16> = (0..6)
        .map(|_| bad.send("GET", "/v1/workspaces", None, &[]).unwrap().status)
        .collect();
    assert_eq!(&statuses[..3], &[401, 401, 401]);
    assert!(statuses[3..].iter().all(|s| *s == 429), "{statuses:?}");
    let r = bad.send("GET", "/v1/workspaces", None, &[]).unwrap();
    assert_eq!(r.json()["error"]["code"], "RATE_LIMITED");
    assert!(r.header("retry-after").is_some());
    let t = std::time::Instant::now();
    bad.send("GET", "/v1/workspaces", None, &[]).unwrap();
    assert!(
        t.elapsed() >= Duration::from_millis(90),
        "throttled attempts are delayed"
    );
    // the owner is not locked out, and health stays public
    assert_eq!(
        f.owner
            .send("GET", "/v1/workspaces", None, &[])
            .unwrap()
            .status,
        200
    );
    assert_eq!(
        f.anon()
            .send("GET", "/v1/health", None, &[])
            .unwrap()
            .status,
        200
    );
}

#[test]
fn graceful_stop_completes_in_flight_writes_and_never_loses_an_acknowledged_one() {
    let mut f = start(
        VaultConfig::default(),
        Some(Box::new(|o| o.writer_delay = Duration::from_millis(300))),
    );
    let ws = f.workspace("w");
    let base = format!("/v1/workspaces/{ws}/memories");
    // start several slow writes, then ask the daemon to stop while they are in flight
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let (c, base) = (f.owner.clone(), base.clone());
            std::thread::spawn(move || {
                c.send(
                    "POST",
                    &base,
                    Some(&mem(&format!("inflight {i}"), "x")),
                    &[("Idempotency-Key", &format!("k{i}"))],
                )
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500)); // writes take 300 ms each: some are still in flight
    let handle = f.daemon.as_ref().unwrap().stop_handle();
    handle.stop(); // what the Ctrl+C handler does
    f.daemon.take().unwrap().wait();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let acked: Vec<String> = results
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .filter(|r| r.status == 201)
        .map(|r| r.json()["memory"]["id"].as_str().unwrap().to_string())
        .collect();
    assert!(
        !acked.is_empty(),
        "requests already in flight must be completed, not dropped"
    );
    // after the stop the port is closed
    assert!(f.owner.send("GET", "/v1/health", None, &[]).is_err());
    // restart: every acknowledged memory is present
    let d2 = Daemon::start(DaemonOptions::new(f.dir.path())).unwrap();
    let c = Client::new(d2.addr(), Some(f.token.clone()));
    for id in &acked {
        assert_eq!(
            c.send("GET", &format!("{base}/{id}"), None, &[])
                .unwrap()
                .status,
            200,
            "acknowledged {id} lost"
        );
    }
    d2.stop();
}
