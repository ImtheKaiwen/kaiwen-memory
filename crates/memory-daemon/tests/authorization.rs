//! WP-06C follow-up: representative WRITE operations of every catalogued authorization class,
//! probed against the real daemon with synthetic principals (positive and negative). The catalogue
//! (`contracts/api-catalogue.json`) must say the same class for each probed operation.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, init_vault};
use serde_json::{Value, json};
use std::path::Path;

struct World {
    _dir: tempfile::TempDir,
    daemon: Option<Daemon>,
    owner: Client,
    ws: String,
}

impl World {
    fn new() -> World {
        let dir = tempfile::TempDir::new().unwrap();
        let init = init_vault(dir.path(), &InitOptions::default()).unwrap();
        let daemon = Daemon::start(DaemonOptions::new(dir.path())).unwrap();
        let owner = Client::new(daemon.addr(), Some(init.owner_token));
        let ws = call(
            &owner,
            "POST",
            "/v1/workspaces",
            Some(json!({"name": "authz"})),
            201,
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        World {
            _dir: dir,
            daemon: Some(daemon),
            owner,
            ws,
        }
    }
    /// A principal of `kind` with `grant` on the workspace (grant `null`: none).
    fn principal(&self, name: &str, kind: &str, grant: Value) -> (Client, String) {
        let made = call(
            &self.owner,
            "POST",
            "/v1/principals",
            Some(json!({"name": name, "kind": kind})),
            201,
        );
        let id = made["principal"]["id"].as_str().unwrap().to_string();
        if !grant.is_null() {
            call(
                &self.owner,
                "PUT",
                &format!("/v1/workspaces/{}/grants/{id}", self.ws),
                Some(grant),
                200,
            );
        }
        let c = Client::new(
            self.owner.addr,
            Some(made["token"].as_str().unwrap().to_string()),
        );
        (c, id)
    }
    fn p(&self, tail: &str) -> String {
        format!("/v1/workspaces/{}/{tail}", self.ws)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(d) = self.daemon.take() {
            d.stop();
        }
    }
}

fn call(c: &Client, m: &str, p: &str, b: Option<Value>, want: u16) -> Value {
    let r = c.send(m, p, b.as_ref(), &[]).unwrap();
    assert_eq!(
        r.status,
        want,
        "{m} {p} -> {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

fn catalogued(op: &str) -> String {
    let c: Value = serde_json::from_slice(
        &std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/api-catalogue.json"),
        )
        .unwrap(),
    )
    .unwrap();
    c["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["operation_id"] == op)
        .unwrap_or_else(|| panic!("{op} not catalogued"))["auth"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn every_authorization_class_holds_for_a_representative_write() {
    let w = World::new();
    let (reader, _) = w.principal("reader", "user", json!({"read": true}));
    let (writer, writer_id) = w.principal("writer", "user", json!({"read": true, "write": true}));
    let (verifier, _) = w.principal(
        "verifier",
        "user",
        json!({"read": true, "write": true, "verify": true}),
    );
    let (ws_admin, _) = w.principal(
        "ws-admin",
        "user",
        json!({"read": true, "write": true, "admin": true}),
    );
    let (agent, agent_id) = w.principal("agent", "agent", json!({"read": true, "write": true}));
    let (agent_admin, _) = w.principal(
        "agent-admin",
        "agent",
        json!({"read": true, "write": true, "admin": true}),
    );

    // workspace_write: create_memory
    assert_eq!(catalogued("create_memory"), "workspace_write");
    let body = json!({"title": "authz", "content": "synthetic"});
    call(&reader, "POST", &w.p("memories"), Some(body.clone()), 403);
    let m = call(&writer, "POST", &w.p("memories"), Some(body), 201)["memory"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // workspace_verify_user: verify_evidence (write alone is not enough; an agent never)
    assert_eq!(catalogued("verify_evidence"), "workspace_verify_user");
    let ev = call(
        &writer,
        "POST",
        &w.p(&format!("memories/{m}/evidence")),
        Some(json!({"kind": "external_source", "reference": "synthetic-ref"})),
        201,
    )["evidence"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let verify = json!({"state": "verified"});
    call(
        &writer,
        "POST",
        &w.p(&format!("evidence/{ev}/verify")),
        Some(verify.clone()),
        403,
    );
    call(
        &agent,
        "POST",
        &w.p(&format!("evidence/{ev}/verify")),
        Some(verify.clone()),
        403,
    );
    call(
        &verifier,
        "POST",
        &w.p(&format!("evidence/{ev}/verify")),
        Some(verify),
        200,
    );

    // workspace_write_user: process_events (an agent with write is refused)
    assert_eq!(catalogued("process_events"), "workspace_write_user");
    call(&agent, "POST", &w.p("events/process"), Some(json!({})), 403);
    call(
        &writer,
        "POST",
        &w.p("events/process"),
        Some(json!({})),
        200,
    );

    // workspace_admin: create_project (write is not enough)
    assert_eq!(catalogued("create_project"), "workspace_admin");
    call(
        &writer,
        "POST",
        &w.p("projects"),
        Some(json!({"name": "p1"})),
        403,
    );
    call(
        &ws_admin,
        "POST",
        &w.p("projects"),
        Some(json!({"name": "p1"})),
        201,
    );

    // workspace_admin_user: grant_consent (an AGENT with the admin grant is refused)
    assert_eq!(catalogued("grant_consent"), "workspace_admin_user");
    let consent = json!({
        "principal_id": agent_id, "client": "claude-code",
        "conversation": "00112233445566778899aabbccddeeff", "capture": true, "read": true
    });
    call(
        &writer,
        "POST",
        &w.p("consents"),
        Some(consent.clone()),
        403,
    );
    call(
        &agent_admin,
        "POST",
        &w.p("consents"),
        Some(consent.clone()),
        403,
    );
    call(&ws_admin, "POST", &w.p("consents"), Some(consent), 201);

    // admin (global): create_workspace (a workspace admin is not a global admin)
    assert_eq!(catalogued("create_workspace"), "admin");
    call(
        &ws_admin,
        "POST",
        "/v1/workspaces",
        Some(json!({"name": "x"})),
        403,
    );
    call(
        &w.owner,
        "POST",
        "/v1/workspaces",
        Some(json!({"name": "x"})),
        201,
    );

    // self_or_admin: rotate_token (another principal's token is NOT_FOUND by design)
    assert_eq!(catalogued("rotate_token"), "self_or_admin");
    let me = call(&reader, "GET", "/v1/me", None, 200)["id"]
        .as_str()
        .unwrap()
        .to_string();
    call(
        &reader,
        "POST",
        &format!("/v1/principals/{writer_id}/rotate-token"),
        None,
        404,
    );
    call(
        &reader,
        "POST",
        &format!("/v1/principals/{me}/rotate-token"),
        None,
        200,
    );
}
