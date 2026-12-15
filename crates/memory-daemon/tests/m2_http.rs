//! HTTP-level tests of the M2 routes: authentication, workspace isolation, permissions, strict
//! input handling, structured errors and token rotation. Synthetic temporary vaults only.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
use tempfile::TempDir;

struct Fx {
    _dir: TempDir,
    daemon: Option<Daemon>,
    owner: Client,
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let mut cfg = VaultConfig::default();
    cfg.daemon.auth_max_failures = 100_000;
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg,
            ..Default::default()
        },
    )
    .unwrap();
    let daemon = Daemon::start(DaemonOptions::new(dir.path())).unwrap();
    let owner = Client::new(daemon.addr(), Some(init.owner_token));
    Fx {
        _dir: dir,
        daemon: Some(daemon),
        owner,
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        if let Some(d) = self.daemon.take() {
            d.stop();
        }
    }
}

impl Fx {
    fn call(&self, c: &Client, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
        let r = c.send(m, p, b.as_ref(), &[]).unwrap();
        (r.status, r.json())
    }
    fn ok(&self, m: &str, p: &str, b: Option<Value>, want: u16) -> Value {
        let (s, j) = self.call(&self.owner, m, p, b);
        assert_eq!(s, want, "{m} {p}: {j}");
        j
    }
    fn principal(&self, name: &str, kind: &str, ws: &str, grant: Value) -> Client {
        let c = self.ok(
            "POST",
            "/v1/principals",
            Some(json!({"name": name, "kind": kind})),
            201,
        );
        let id = c["principal"]["id"].as_str().unwrap();
        self.ok(
            "PUT",
            &format!("/v1/workspaces/{ws}/grants/{id}"),
            Some(grant),
            200,
        );
        if kind == "agent" {
            self.ok(
                "PUT",
                &format!("/v1/workspaces/{ws}/sharing/bindings"),
                Some(json!({"principal_id": id, "destination": "local"})),
                200,
            );
        }
        Client::new(self.owner.addr, Some(c["token"].as_str().unwrap().into()))
    }
    fn mem(&self, ws: &str, title: &str) -> String {
        self.ok(
            "POST",
            &format!("/v1/workspaces/{ws}/memories"),
            Some(json!({"title": title, "content": format!("{title} body")})),
            201,
        )["memory"]["id"]
            .as_str()
            .unwrap()
            .into()
    }
}

fn routes(ws: &str, m: &str, rel: &str, ev: &str) -> Vec<(&'static str, String, Option<Value>)> {
    let w = format!("/v1/workspaces/{ws}");
    vec![
        ("GET", format!("{w}/commits"), None),
        ("GET", format!("{w}/commits/1"), None),
        ("GET", format!("{w}/commits/1/diff"), None),
        ("POST", format!("{w}/commits/1/revert"), Some(json!({}))),
        ("GET", format!("{w}/memories/{m}/diff"), None),
        ("GET", format!("{w}/memories/{m}/blame"), None),
        (
            "POST",
            format!("{w}/memories/{m}/revert"),
            Some(json!({"to_revision": 1, "expected_revision": 1})),
        ),
        (
            "POST",
            format!("{w}/memories/{m}/revalidate"),
            Some(json!({"expected_revision": 1})),
        ),
        (
            "POST",
            format!("{w}/memories/{m}/impact"),
            Some(json!({"proposal": "archive", "expected_revision": 1})),
        ),
        ("POST", format!("{w}/tags"), Some(json!({"name": "t1"}))),
        ("GET", format!("{w}/tags"), None),
        (
            "POST",
            format!("{w}/memories/{m}/evidence"),
            Some(json!({"kind": "test_result", "reference": "x"})),
        ),
        ("GET", format!("{w}/memories/{m}/evidence"), None),
        (
            "POST",
            format!("{w}/evidence/{ev}/verify"),
            Some(json!({"state": "verified"})),
        ),
        (
            "POST",
            format!("{w}/relations"),
            Some(json!({"kind": "related_to", "src": m, "dst": m})),
        ),
        ("GET", format!("{w}/relations"), None),
        ("DELETE", format!("{w}/relations/{rel}"), None),
    ]
}

#[test]
fn every_m2_route_requires_authentication() {
    let f = fx();
    let ws = f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})), 201)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let m = f.mem(&ws, "a");
    for (method, path, body) in routes(&ws, &m, "rel_x", "ev_x") {
        let none = Client::new(f.owner.addr, None);
        let (s, j) = f.call(&none, method, &path, body.clone());
        assert_eq!(s, 401, "{method} {path}");
        assert_eq!(j["error"]["code"], "UNAUTHENTICATED");
        let bad = Client::new(f.owner.addr, Some("kwn_nope".into()));
        assert_eq!(f.call(&bad, method, &path, body).0, 401, "{method} {path}");
    }
}

#[test]
fn foreign_workspaces_look_exactly_like_missing_ones_on_the_m2_routes() {
    let f = fx();
    let (w1, w2) = (
        f.ok("POST", "/v1/workspaces", Some(json!({"name": "one"})), 201)["id"]
            .as_str()
            .unwrap()
            .to_string(),
        f.ok("POST", "/v1/workspaces", Some(json!({"name": "two"})), 201)["id"]
            .as_str()
            .unwrap()
            .to_string(),
    );
    let bob = f.principal(
        "bob",
        "user",
        &w2,
        json!({"read": true, "write": true, "verify": true}),
    );
    let m = f.mem(&w1, "secret");
    let missing = "ws_00000000000000000000000000000000";
    for (method, path, body) in routes(&w1, &m, "rel_x", "ev_x") {
        let (fs, fb) = f.call(&bob, method, &path, body.clone());
        let (ms, mb) = f.call(&bob, method, &path.replace(&w1, missing), body);
        assert_eq!(
            (fs, &fb),
            (ms, &mb),
            "{method} {path}: a foreign workspace must be indistinguishable from a missing one"
        );
        assert_eq!(fs, 404, "{method} {path}");
    }
}

#[test]
fn permissions_agents_and_strict_inputs_over_http() {
    let f = fx();
    let ws = f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})), 201)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let reader = f.principal("rita", "user", &ws, json!({"read": true}));
    let agent = f.principal(
        "codex",
        "agent",
        &ws,
        json!({"read": true, "write": true, "verify": true}),
    );
    let plain = f.principal("pat", "user", &ws, json!({"read": true, "write": true}));
    let m = f.mem(&ws, "claim");
    let w = format!("/v1/workspaces/{ws}");
    // readers can read history and cannot write anything
    assert_eq!(f.call(&reader, "GET", &format!("{w}/commits"), None).0, 200);
    assert_eq!(
        f.call(&reader, "GET", &format!("{w}/memories/{m}/blame"), None)
            .0,
        200
    );
    for (path, body) in [
        (format!("{w}/tags"), json!({"name": "x"})),
        (
            format!("{w}/memories/{m}/evidence"),
            json!({"kind": "test_result", "reference": "r"}),
        ),
        (
            format!("{w}/memories/{m}/revert"),
            json!({"to_revision": 1, "expected_revision": 1}),
        ),
    ] {
        assert_eq!(f.call(&reader, "POST", &path, Some(body)).0, 403, "{path}");
    }
    // evidence authority: an agent can supply, never verify (even with a verify grant); neither can a plain user
    let ev = f.ok(
        "POST",
        &format!("{w}/memories/{m}/evidence"),
        Some(json!({"kind": "test_result", "reference": "ci-1"})),
        201,
    );
    let ev_id = ev["evidence"]["id"].as_str().unwrap().to_string();
    let supplied = f.call(
        &agent,
        "POST",
        &format!("{w}/memories/{m}/evidence"),
        Some(json!({"kind": "test_result", "reference": "ci-2"})),
    );
    assert_eq!(
        (supplied.0, supplied.1["evidence"]["state"].as_str()),
        (201, Some("asserted"))
    );
    assert_eq!(
        f.call(
            &agent,
            "POST",
            &format!("{w}/memories/{m}/evidence"),
            Some(json!({"kind": "user_decision", "reference": "I decided"}))
        )
        .0,
        403
    );
    for c in [&agent, &plain, &reader] {
        assert_eq!(
            f.call(
                c,
                "POST",
                &format!("{w}/evidence/{ev_id}/verify"),
                Some(json!({"state": "verified"}))
            )
            .0,
            403
        );
    }
    let verified = f.ok(
        "POST",
        &format!("{w}/evidence/{ev_id}/verify"),
        Some(json!({"state": "verified", "note": "checked"})),
        200,
    );
    assert_eq!(verified["evidence"]["state"], "verified");
    assert_eq!(
        verified["evidence"]["state_by"],
        f.ok("GET", "/v1/me", None, 200)["id"]
    );
    assert_eq!(
        f.ok("GET", &format!("{w}/memories/{m}"), None, 200)["evidence_summary"]["tool_verified"],
        true
    );
    // strict inputs
    for (method, path, body, field) in [
        (
            "POST",
            format!("{w}/relations"),
            json!({"kind": "friend_of", "src": m, "dst": m}),
            "kind",
        ),
        (
            "POST",
            format!("{w}/relations"),
            json!({"kind": "related_to", "src": m, "dst": m, "track": "identity"}),
            "track",
        ),
        (
            "POST",
            format!("{w}/memories/{m}/evidence"),
            json!({"kind": "gossip", "reference": "x"}),
            "kind",
        ),
        (
            "POST",
            format!("{w}/evidence/{ev_id}/verify"),
            json!({"state": "maybe"}),
            "state",
        ),
        (
            "POST",
            format!("{w}/memories/{m}/impact"),
            json!({"proposal": "teleport"}),
            "proposal",
        ),
        (
            "POST",
            format!("{w}/memories/{m}/impact"),
            json!({"proposal": "update"}),
            "expected_revision",
        ),
        (
            "GET",
            format!("{w}/memories?validity=bogus"),
            json!(null),
            "validity",
        ),
    ] {
        let (s, j) = f.call(&f.owner, method, &path, (!body.is_null()).then_some(body));
        assert_eq!(s, 400, "{path}: {j}");
        assert_eq!(j["error"]["field"], field, "{path}");
    }
    let unknown = f.call(
        &f.owner,
        "POST",
        &format!("{w}/tags"),
        Some(json!({"name": "x", "force": true})),
    );
    assert_eq!(unknown.0, 400);
    assert_eq!(
        f.call(&f.owner, "GET", &format!("{w}/commits?bogus=1"), None)
            .0,
        400
    );
    assert_eq!(
        f.call(&f.owner, "GET", &format!("{w}/commits/not-a-commit"), None)
            .0,
        404
    );
    assert_eq!(
        f.call(&f.owner, "PUT", &format!("{w}/tags"), Some(json!({})))
            .0,
        405
    );
    assert_eq!(
        f.call(&f.owner, "DELETE", &format!("{w}/commits/1"), None)
            .0,
        405
    );
}

#[test]
fn structured_conflicts_and_validity_flow_over_http() {
    let f = fx();
    let ws = f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})), 201)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let w = format!("/v1/workspaces/{ws}");
    let (s, d) = (f.mem(&ws, "support"), f.mem(&ws, "dependent"));
    let rel = f.ok(
        "POST",
        &format!("{w}/relations"),
        Some(json!({"kind": "depends_on", "src": d, "dst": s})),
        201,
    );
    assert_eq!(rel["relation"]["bound_revision"], 1);
    // cycle -> 409 with a code and the offending ids
    let (st, j) = f.call(
        &f.owner,
        "POST",
        &format!("{w}/relations"),
        Some(json!({"kind": "depends_on", "src": s, "dst": d})),
    );
    assert_eq!(
        (st, j["error"]["code"].as_str()),
        (409, Some("RELATION_CYCLE"))
    );
    assert_eq!(j["error"]["items"].as_array().unwrap().len(), 2);
    // a change flags the dependent; the response says so
    let upd = f.ok(
        "PATCH",
        &format!("{w}/memories/{s}"),
        Some(json!({"expected_revision": 1, "content": "changed"})),
        200,
    );
    assert_eq!(upd["validity_changes"][0]["memory_id"], d.as_str());
    assert_eq!(
        f.ok("GET", &format!("{w}/memories/{d}"), None, 200)["validity"],
        "needs_review"
    );
    assert_eq!(
        f.ok(
            "GET",
            &format!("{w}/memories?validity=needs_review"),
            None,
            200
        )["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        f.ok("GET", &format!("{w}/memories"), None, 200)["items"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "default listing: valid current only"
    );
    let s1 = f.ok(
        "POST",
        &format!("{w}/search"),
        Some(json!({"query": "dependent"})),
        200,
    );
    assert!(s1["items"].as_array().unwrap().is_empty());
    let s2 = f.ok(
        "POST",
        &format!("{w}/search"),
        Some(json!({"query": "dependent", "validity": "any"})),
        200,
    );
    assert_eq!(
        s2["items"][0]["memory"]["validity_marks"][0]["reason"],
        "support_changed"
    );
    // revert conflicts are structured and idempotency keys replay
    let rv = f.ok(
        "POST",
        &format!("{w}/memories/{s}/revert"),
        Some(json!({"to_revision": 1, "expected_revision": 2})),
        200,
    );
    assert_eq!(rv["memory"]["revision"], 3);
    let c2 = f.ok("GET", &format!("{w}/memories/{s}/history"), None, 200)["items"][1]["commit"]["commit_id"].as_str().unwrap().to_string();
    let (st, j) = f.call(
        &f.owner,
        "POST",
        &format!("{w}/commits/{c2}/revert"),
        Some(json!({})),
    );
    assert_eq!(
        (st, j["error"]["code"].as_str()),
        (409, Some("REVERT_CONFLICT"))
    );
    assert!(j["error"]["items"][0].as_str().unwrap().contains(&s));
    let k = [("Idempotency-Key", "rv-1")];
    let a = f
        .owner
        .send(
            "POST",
            &format!("{w}/memories/{d}/revalidate"),
            Some(&json!({"expected_revision": 1})),
            &k,
        )
        .unwrap();
    let b = f
        .owner
        .send(
            "POST",
            &format!("{w}/memories/{d}/revalidate"),
            Some(&json!({"expected_revision": 1})),
            &k,
        )
        .unwrap();
    assert_eq!(a.status, 200, "{}", String::from_utf8_lossy(&a.body));
    assert_eq!(
        (b.status, b.json()["replayed"].as_bool()),
        (200, Some(true))
    );
}

#[test]
fn token_rotation_over_http_invalidates_the_old_token_at_once() {
    let f = fx();
    let me = f.ok("GET", "/v1/me", None, 200);
    assert_eq!(
        (me["name"].as_str(), me["is_admin"].as_bool()),
        (Some("owner"), Some(true))
    );
    let ws = f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})), 201)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bob = f.principal("bob", "user", &ws, json!({"read": true, "write": true}));
    let bob_id = f.call(&bob, "GET", "/v1/me", None).1["id"]
        .as_str()
        .unwrap()
        .to_string();
    // bob rotates his own token
    let (st, j) = f.call(
        &bob,
        "POST",
        &format!("/v1/principals/{bob_id}/rotate-token"),
        None,
    );
    assert_eq!(st, 200);
    let new = j["token"].as_str().unwrap().to_string();
    assert_eq!(
        f.call(&bob, "GET", "/v1/me", None).0,
        401,
        "the old token is dead immediately"
    );
    let bob2 = Client::new(f.owner.addr, Some(new));
    assert_eq!(f.call(&bob2, "GET", "/v1/me", None).0, 200);
    // bob cannot touch anyone else's token or revoke anybody
    let owner_id = me["id"].as_str().unwrap();
    assert_eq!(
        f.call(
            &bob2,
            "POST",
            &format!("/v1/principals/{owner_id}/rotate-token"),
            None
        )
        .0,
        404
    );
    assert_eq!(
        f.call(
            &bob2,
            "POST",
            &format!("/v1/principals/{owner_id}/revoke"),
            None
        )
        .0,
        403
    );
    // revoke by the owner
    assert_eq!(
        f.call(
            &f.owner,
            "POST",
            &format!("/v1/principals/{bob_id}/revoke"),
            None
        )
        .0,
        200
    );
    assert_eq!(f.call(&bob2, "GET", "/v1/me", None).0, 401);
    // the token never appears in the log
    let tok = j["token"].as_str().unwrap().to_string();
    let log = std::fs::read_to_string(f._dir.path().join("logs").join("daemon.log")).unwrap();
    assert!(!log.contains(&tok));
}

/// WP-06C contract: the evidence `kind` enum of `POST .../evidence` is enforced (an unknown value
/// is `400 INVALID_ARGUMENT`, field `kind`), every accepted value comes back unchanged, and a
/// listing never returns a kind outside the set. The OpenAPI enum is derived from the same list.
#[test]
fn evidence_kind_is_a_closed_enum_on_requests_and_responses() {
    let f = fx();
    let ws = f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})), 201)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let m = f.mem(&ws, "claim");
    let path = format!("/v1/workspaces/{ws}/memories/{m}/evidence");
    let accepted = [
        "user_decision",
        "agent_assertion",
        "tool_result",
        "test_result",
        "file_content",
        "git_commit",
        "external_source",
    ];
    for kind in accepted {
        let r = f.ok(
            "POST",
            &path,
            Some(json!({"kind": kind, "reference": format!("ref-{kind}")})),
            201,
        );
        assert_eq!(r["evidence"]["kind"], kind);
    }
    for bad in ["note", "url", "transcript", "External_Source", ""] {
        let (status, body) = f.call(
            &f.owner,
            "POST",
            &path,
            Some(json!({"kind": bad, "reference": "r"})),
        );
        assert_eq!(status, 400, "{bad}: {body}");
        assert_eq!(body["error"]["code"], "INVALID_ARGUMENT", "{bad}");
        assert_eq!(body["error"]["field"], "kind", "{bad}: {body}");
    }
    let listed = f.ok("GET", &path, None, 200);
    let items = listed["items"].as_array().unwrap();
    assert_eq!(items.len(), accepted.len(), "{listed}");
    for item in items {
        assert!(accepted.contains(&item["kind"].as_str().unwrap()), "{item}");
    }
}

/// WP-06C contract: consent can name only an existing, enabled AGENT principal, and only a user
/// who administers the workspace may grant, revoke or list it.
#[test]
fn consent_names_an_agent_principal_and_only_a_user_admin_decides() {
    let f = fx();
    let ws = f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})), 201)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let w = format!("/v1/workspaces/{ws}");
    let made = f.ok(
        "POST",
        "/v1/principals",
        Some(json!({"name": "codex", "kind": "agent"})),
        201,
    );
    let agent_id = made["principal"]["id"].as_str().unwrap().to_string();
    let owner_id = f.ok("GET", "/v1/me", None, 200)["id"]
        .as_str()
        .unwrap()
        .to_string();
    let consent = |principal: &str| {
        json!({"principal_id": principal, "client": "claude-code",
            "conversation": "00112233445566778899aabbccddeeff", "capture": true, "read": true})
    };
    // a user principal and an unknown id are not agent principals
    for target in [owner_id.as_str(), "prn_does_not_exist"] {
        let (s, b) = f.call(
            &f.owner,
            "POST",
            &format!("{w}/consents"),
            Some(consent(target)),
        );
        assert_eq!(
            (s, b["error"]["code"].as_str()),
            (400, Some("INVALID_ARGUMENT")),
            "{b}"
        );
    }
    // nothing to allow
    let mut empty = consent(&agent_id);
    empty["capture"] = json!(false);
    empty["read"] = json!(false);
    let (s, b) = f.call(&f.owner, "POST", &format!("{w}/consents"), Some(empty));
    assert_eq!(
        (s, b["error"]["field"].as_str()),
        (400, Some("capture")),
        "{b}"
    );
    f.ok(
        "POST",
        &format!("{w}/consents"),
        Some(consent(&agent_id)),
        201,
    );
    // an agent, even one with the admin grant, decides nothing; neither does a user without it
    f.ok(
        "PUT",
        &format!("{w}/grants/{agent_id}"),
        Some(json!({"read": true, "write": true, "admin": true})),
        200,
    );
    let agent = Client::new(f.owner.addr, Some(made["token"].as_str().unwrap().into()));
    let plain = f.principal("pat", "user", &ws, json!({"read": true, "write": true}));
    for who in [&agent, &plain] {
        for (m, path, body) in [
            ("POST", format!("{w}/consents"), Some(consent(&agent_id))),
            ("GET", format!("{w}/consents"), None),
        ] {
            let (s, b) = f.call(who, m, &path, body);
            assert_eq!(
                (s, b["error"]["code"].as_str()),
                (403, Some("FORBIDDEN")),
                "{m} {b}"
            );
        }
    }
}
