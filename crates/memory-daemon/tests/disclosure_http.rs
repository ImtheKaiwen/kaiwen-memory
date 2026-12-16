//! ADR-0027 regression: a provider-bound or unbound agent must not obtain withheld records through
//! ANY API operation. Real daemon, real HTTP requests, synthetic vault. A withheld record is marked
//! with a unique string; no response to the agent may contain it or the record's identifier.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
use tempfile::TempDir;

const MARK: &str = "WITHHELDMARKER";

struct Fx {
    _dir: TempDir,
    daemon: Option<Daemon>,
    owner: Client,
}

impl Drop for Fx {
    fn drop(&mut self) {
        if let Some(d) = self.daemon.take() {
            d.stop();
        }
    }
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: VaultConfig::default(),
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

fn call(c: &Client, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
    let r = c.send(m, p, b.as_ref(), &[]).unwrap();
    (r.status, r.json())
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

impl Fx {
    fn ok(&self, m: &str, p: &str, b: Option<Value>) -> Value {
        let (status, j) = call(&self.owner, m, p, b);
        assert!(status < 300, "{m} {p}: {status} {j}");
        j
    }
    fn agent(&self, ws: &str, name: &str) -> (String, Client) {
        let c = self.ok(
            "POST",
            "/v1/principals",
            Some(json!({"name": name, "kind": "agent"})),
        );
        let id = s(&c["principal"]["id"]);
        self.ok(
            "PUT",
            &format!("/v1/workspaces/{ws}/grants/{id}"),
            // even a verify and admin grant must not widen disclosure
            Some(json!({"read": true, "write": true, "verify": true, "admin": true})),
        );
        let addr = self.owner.addr;
        (id, Client::new(addr, Some(s(&c["token"]))))
    }
}

struct World {
    f: Fx,
    base: String,
    visible: String,
    hidden: String,
    agent_id: String,
    agent: Client,
    hidden_commit: String,
    hidden_event: String,
    hidden_checkpoint: String,
    owner_context: String,
    relation: String,
    evidence: String,
}

fn world() -> World {
    let f = fx();
    let ws = s(&f.ok("POST", "/v1/workspaces", Some(json!({"name": "w"})))["id"]);
    let base = format!("/v1/workspaces/{ws}");
    let mem = |title: &str, content: &str| {
        s(&f.ok(
            "POST",
            &format!("{base}/memories"),
            Some(json!({"title": title, "content": content})),
        )["memory"]["id"])
    };
    let visible = mem("codec public", "codec public content");
    let hidden = mem(&format!("codec {MARK}"), &format!("codec {MARK} content"));
    let relation = s(&f.ok(
        "POST",
        &format!("{base}/relations"),
        Some(json!({"kind": "depends_on", "src": visible, "dst": hidden})),
    )["relation"]["id"]);
    let evidence = s(&f.ok(
        "POST",
        &format!("{base}/memories/{hidden}/evidence"),
        Some(json!({"kind": "test_result", "reference": MARK})),
    )["evidence"]["id"]);
    let changed = f.ok(
        "PATCH",
        &format!("{base}/memories/{hidden}"),
        Some(json!({"expected_revision": 1, "content": format!("codec {MARK} two"), "message": MARK})),
    );
    let hidden_commit = changed["commit"]["seq"].to_string();
    f.ok(
        "POST",
        &format!("{base}/tags"),
        Some(json!({"name": "secret-tag", "message": MARK})),
    );
    let session = s(&f.ok(
        "POST",
        &format!("{base}/sessions"),
        Some(json!({"client_type": "owner"})),
    )["id"]);
    let hidden_event = s(&f.ok(
        "POST",
        &format!("{base}/events"),
        Some(json!({"events": [{
            "protocol": "kaiwen.event/0.1", "idempotency_key": "o1",
            "event_type": "USER_MESSAGE_CAPTURED", "client": {"type": "owner"},
            "source": {"kind": "test", "ref": "t"}, "payload": {"text": MARK}}]})),
    )["events"][0]["event_id"]);
    let hidden_checkpoint = s(&f.ok(
        "POST",
        &format!("{base}/checkpoints"),
        Some(json!({"session_id": session, "task": MARK,
                    "decisions": [{"memory_id": hidden, "revision": 2}]})),
    )["checkpoint"]["id"]);
    let owner_context = s(&f.ok(
        "POST",
        &format!("{base}/context"),
        Some(
            json!({"session_id": session, "query": "codec", "profile": "detailed",
                    "include_historical": true}),
        ),
    )["context_id"]);
    let (agent_id, agent) = f.agent(&ws, "cloud-agent");
    f.ok(
        "PUT",
        &format!("{base}/sharing/providers"),
        Some(json!({"name": "cloud", "level": "external"})),
    );
    f.ok(
        "PUT",
        &format!("{base}/sharing/memories/{visible}"),
        Some(json!({"privacy": "shareable"})),
    );
    World {
        f,
        base,
        visible,
        hidden,
        agent_id,
        agent,
        hidden_commit,
        hidden_event,
        hidden_checkpoint,
        owner_context,
        relation,
        evidence,
    }
}

/// Every read and every write that could return or confirm a record.
fn probes(w: &World) -> Vec<(&'static str, String, Option<Value>)> {
    let b = &w.base;
    let (v, h, c) = (&w.visible, &w.hidden, &w.hidden_commit);
    let mut p: Vec<(&'static str, String, Option<Value>)> = Vec::new();
    for path in [
        format!("{b}/memories"),
        format!("{b}/memories?validity=any&limit=1"),
        format!("{b}/memories/{v}"),
        format!("{b}/memories/{h}"),
        format!("{b}/memories/{v}/history?include_content=true"),
        format!("{b}/memories/{h}/history?include_content=true"),
        format!("{b}/memories/{v}/diff"),
        format!("{b}/memories/{h}/diff"),
        format!("{b}/memories/{v}/blame"),
        format!("{b}/memories/{h}/blame"),
        format!("{b}/memories/{v}/evidence"),
        format!("{b}/memories/{h}/evidence"),
        format!("{b}/commits"),
        format!("{b}/commits?limit=1"),
        format!("{b}/commits?memory_id={h}"),
        format!("{b}/commits?memory_id={v}"),
        format!("{b}/commits/{c}"),
        format!("{b}/commits/{c}/diff"),
        format!("{b}/commits/head"),
        format!("{b}/commits/secret-tag/diff"),
        format!("{b}/tags"),
        format!("{b}/relations"),
        format!("{b}/relations?include_removed=true"),
        format!("{b}/relations?memory_id={h}"),
        format!("{b}/events"),
        format!("{b}/events/{}", w.hidden_event),
        format!("{b}/sessions"),
        format!("{b}/checkpoints"),
        format!("{b}/checkpoints/{}", w.hidden_checkpoint),
        format!("{b}/context/{}", w.owner_context),
        format!("{b}/context/{}/replay", w.owner_context),
        format!("{b}/sharing"),
        "/v1/status".to_string(),
    ] {
        p.push(("GET", path, None));
    }
    let mut post = |path: String, body: Value| p.push(("POST", path, Some(body)));
    post(
        format!("{b}/search"),
        json!({"query": "codec", "validity": "any"}),
    );
    post(
        format!("{b}/search"),
        json!({"query": MARK.to_lowercase(), "validity": "any"}),
    );
    for id in [v, h] {
        post(
            format!("{b}/memories/{id}/impact"),
            json!({"proposal": "archive", "expected_revision": 1}),
        );
    }
    post(
        format!("{b}/memories/{v}/impact"),
        json!({"proposal": "revert_commit", "commit": c}),
    );
    post(format!("{b}/commits/{c}/revert"), json!({"confirm": true}));
    post(
        format!("{b}/memories/{h}/revert"),
        json!({"to_revision": 1, "expected_revision": 2}),
    );
    post(
        format!("{b}/memories/{h}/revalidate"),
        json!({"expected_revision": 2}),
    );
    post(
        format!("{b}/memories/{h}/archive"),
        json!({"expected_revision": 2}),
    );
    post(
        format!("{b}/memories/{h}/evidence"),
        json!({"kind": "test_result", "reference": "probe"}),
    );
    post(
        format!("{b}/evidence/{}/verify", w.evidence),
        json!({"state": "rejected"}),
    );
    post(
        format!("{b}/relations"),
        json!({"kind": "related_to", "src": v, "dst": h}),
    );
    post(format!("{b}/tags"), json!({"name": "mine"}));
    post(
        format!("{b}/checkpoints/{}/handoff", w.hidden_checkpoint),
        json!({}),
    );
    post(
        format!("{b}/checkpoints/{}/handoff", w.hidden_checkpoint),
        json!({"destination": "local"}),
    );
    post(format!("{b}/events/process"), json!({}));
    p.push((
        "PATCH",
        format!("{b}/memories/{h}"),
        Some(json!({"expected_revision": 1, "content": "probe"})),
    ));
    p.push(("DELETE", format!("{b}/relations/{}", w.relation), None));
    p
}

fn assert_nothing_leaks(w: &World) {
    for (method, path, body) in probes(w) {
        let (status, j) = call(&w.agent, method, &path, body.clone());
        let text = j.to_string();
        assert!(!text.contains(MARK), "{method} {path} -> {status} {text}");
        // a response may echo an identifier the caller itself put in the request
        let asked = format!("{path}{}", body.map(|b| b.to_string()).unwrap_or_default());
        if !asked.contains(&w.hidden) {
            assert!(!text.contains(&w.hidden), "{method} {path} -> {text}");
        }
        assert!(status < 500, "{method} {path} -> {status} {text}");
    }
}

#[test]
fn a_provider_bound_agent_gets_nothing_withheld_from_any_operation() {
    let w = world();
    w.f.ok(
        "PUT",
        &format!("{}/sharing/bindings", w.base),
        Some(json!({"principal_id": w.agent_id, "destination": "cloud"})),
    );
    assert_nothing_leaks(&w);
    // what is permitted still works
    let (b, v, h) = (&w.base, &w.visible, &w.hidden);
    let (status, got) = call(&w.agent, "GET", &format!("{b}/memories/{v}"), None);
    assert_eq!(status, 200, "{got}");
    let (_, list) = call(&w.agent, "GET", &format!("{b}/memories?validity=any"), None);
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    assert!(list.as_object().unwrap().contains_key("next_cursor") && list["next_cursor"].is_null());
    // withheld and nonexistent records are indistinguishable
    let missing = "mem_00000000000000000000000000000000";
    let hid = call(&w.agent, "GET", &format!("{b}/memories/{h}"), None);
    let none = call(&w.agent, "GET", &format!("{b}/memories/{missing}"), None);
    assert_eq!(hid.0, 404);
    assert_eq!(hid.0, none.0);
    assert_eq!(hid.1["error"]["code"], none.1["error"]["code"]);
    assert_eq!(hid.1["error"]["message"], none.1["error"]["message"]);
    // nothing was changed by the probes
    let owner = w.f.ok("GET", &format!("{b}/memories/{h}"), None);
    assert_eq!(owner["revision"], 2);
    assert_eq!(owner["status"], "active");
}

#[test]
fn an_unbound_agent_fails_closed_and_a_local_one_keeps_access() {
    let w = world();
    assert_nothing_leaks(&w);
    let (b, v) = (&w.base, &w.visible);
    let (status, j) = call(&w.agent, "GET", &format!("{b}/memories/{v}"), None);
    assert_eq!(
        (status, j["error"]["code"].as_str()),
        (409, Some("SHARING_POLICY_UNKNOWN"))
    );
    // a caller-supplied claim changes nothing
    let (status, _) = call(
        &w.agent,
        "POST",
        &format!("{b}/search"),
        Some(json!({"query": "codec", "destination": "local"})),
    );
    assert_eq!(status, 400);
    w.f.ok(
        "PUT",
        &format!("{b}/sharing/bindings"),
        Some(json!({"principal_id": w.agent_id, "destination": "local"})),
    );
    let (status, j) = call(&w.agent, "GET", &format!("{b}/memories/{}", w.hidden), None);
    assert_eq!(status, 200, "{j}");
}

#[test]
fn reverting_a_visible_commit_never_names_a_withheld_dependent() {
    let w = world();
    let b = &w.base;
    w.f.ok(
        "PUT",
        &format!("{b}/sharing/bindings"),
        Some(json!({"principal_id": w.agent_id, "destination": "cloud"})),
    );
    // the agent's own record and change, so that it may revert them
    let (status, made) = call(
        &w.agent,
        "POST",
        &format!("{b}/memories"),
        Some(json!({"title": "base", "content": "base content"})),
    );
    assert_eq!(status, 201, "{made}");
    let v = &s(&made["memory"]["id"]);
    w.f.ok(
        "PUT",
        &format!("{b}/sharing/memories/{v}"),
        Some(json!({"privacy": "shareable"})),
    );
    let (status, changed) = call(
        &w.agent,
        "PATCH",
        &format!("{b}/memories/{v}"),
        Some(json!({"expected_revision": 1, "content": "base content two"})),
    );
    assert_eq!(status, 200, "{changed}");
    let commit = changed["commit"]["seq"].to_string();
    let dependent = s(&w.f.ok(
        "POST",
        &format!("{b}/memories"),
        Some(json!({"title": MARK, "content": MARK})),
    )["memory"]["id"]);
    w.f.ok(
        "POST",
        &format!("{b}/relations"),
        Some(json!({"kind": "depends_on", "src": dependent, "dst": v})),
    );
    let path = format!("{b}/commits/{commit}/revert");
    // first execution, then an idempotent replay
    for _ in 0..2 {
        let r = w
            .agent
            .send(
                "POST",
                &path,
                Some(&json!({"confirm": false})),
                &[("Idempotency-Key", "revert-1")],
            )
            .unwrap();
        let text = r.json().to_string();
        assert!(r.status == 200 || r.status == 409, "{} {text}", r.status);
        eprintln!("revert -> {} {text}", r.status);
        assert!(!text.contains(MARK), "{text}");
        assert!(!text.contains(&dependent), "{text}");
        assert!(!text.contains(&w.hidden), "{text}");
    }
}

#[test]
fn a_commit_that_touches_only_hidden_records_changes_nothing_a_restricted_agent_is_shown() {
    let w = world();
    w.f.ok(
        "PUT",
        &format!("{}/sharing/bindings", w.base),
        Some(json!({"principal_id": w.agent_id, "destination": "cloud"})),
    );
    let session = s(&{
        let (status, j) = call(
            &w.agent,
            "POST",
            &format!("{}/sessions", w.base),
            Some(json!({"client_type": "synthetic-client"})),
        );
        assert!(status < 300, "{j}");
        j
    }["id"]);
    // everything that may differ between two compilations of the same state
    let same = |mut j: Value| {
        for k in ["context_id", "created_at", "latency_us"] {
            j[k] = Value::Null;
        }
        j
    };
    let shown = |c: &Client, session: &str| {
        let body = json!({"session_id": session, "query": "codec"});
        let (status, made) = call(c, "POST", &format!("{}/context", w.base), Some(body));
        assert_eq!(status, 201, "{made}");
        let id = s(&made["context_id"]);
        let (status, seen) = call(c, "GET", &format!("{}/context/{id}", w.base), None);
        assert_eq!(status, 200, "{seen}");
        let (status, sent) = call(
            c,
            "POST",
            &format!("{}/context/{id}/delivery", w.base),
            Some(json!({"state": "dispatched"})),
        );
        assert_eq!(status, 200, "{sent}");
        let (status, replay) = call(c, "GET", &format!("{}/context/{id}/replay", w.base), None);
        assert_eq!((status, &replay["fidelity"]), (200, &json!("exact")));
        (
            s(&made["text"]),
            [made["receipt"].clone(), seen, sent].map(same),
        )
    };
    let before = shown(&w.agent, &session);
    for r in &before.1 {
        // withheld, not replaced by another number
        assert!(r.as_object().unwrap().contains_key("memory_commit_seq"));
        assert_eq!(r["memory_commit_seq"], Value::Null);
    }
    w.f.ok(
        "POST",
        &format!("{}/memories", w.base),
        Some(json!({"title": format!("more {MARK}"), "content": "unrelated hidden text"})),
    );
    assert_eq!(shown(&w.agent, &session), before);
    // checkpoints carry the same number: withheld from the agent, exact for the owner
    let checkpoint = |c: &Client, session: &str| {
        let (status, j) = call(
            c,
            "POST",
            &format!("{}/checkpoints", w.base),
            Some(json!({"session_id": session, "task": "t", "remaining": ["r"]})),
        );
        assert!(status < 300, "{j}");
        let id = s(&j["checkpoint"]["id"]);
        let one = call(c, "GET", &format!("{}/checkpoints/{id}", w.base), None).1;
        let all = call(c, "GET", &format!("{}/checkpoints", w.base), None).1;
        let in_list = all["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == json!(id))
            .unwrap()
            .clone();
        [j, one]
            .map(|x| x["checkpoint"]["memory_commit_seq"].clone())
            .into_iter()
            .chain([in_list["memory_commit_seq"].clone()])
            .collect::<Vec<_>>()
    };
    assert_eq!(checkpoint(&w.agent, &session), vec![Value::Null; 3]);
    // the owner keeps the exact numbers
    let own = s(&w.f.ok(
        "POST",
        &format!("{}/sessions", w.base),
        Some(json!({"client_type": "synthetic-client"})),
    )["id"]);
    let owner = shown(&w.f.owner, &own);
    for n in checkpoint(&w.f.owner, &own)
        .into_iter()
        .chain(owner.1.iter().map(|r| r["memory_commit_seq"].clone()))
    {
        assert!(n.as_u64().is_some_and(|n| n > 0), "{n}");
    }
}

// ---------------------------------------------------------------- destination claims (WP-06C.6)

/// A workspace with a registered external provider `cloud`, a session for the owner (a USER
/// principal) and an agent with its own session. Synthetic data only.
struct Dest {
    f: Fx,
    base: String,
    owner_session: String,
    agent_id: String,
    agent: Client,
    agent_session: String,
}

fn dest_world() -> Dest {
    let f = fx();
    let ws = s(&f.ok("POST", "/v1/workspaces", Some(json!({"name": "d"})))["id"]);
    let base = format!("/v1/workspaces/{ws}");
    f.ok(
        "POST",
        &format!("{base}/memories"),
        Some(json!({"title": "codec public", "content": "codec public content"})),
    );
    f.ok(
        "PUT",
        &format!("{base}/sharing/providers"),
        Some(json!({"name": "cloud", "level": "external"})),
    );
    let owner_session = s(&f.ok(
        "POST",
        &format!("{base}/sessions"),
        Some(json!({"client_type": "owner"})),
    )["id"]);
    let (agent_id, agent) = f.agent(&ws, "dest-agent");
    let agent_session = s(&call(
        &agent,
        "POST",
        &format!("{base}/sessions"),
        Some(json!({"client_type": "agent"})),
    )
    .1["id"]);
    Dest {
        f,
        base,
        owner_session,
        agent_id,
        agent,
        agent_session,
    }
}

impl Dest {
    fn context(&self, c: &Client, session: &str, destination: Option<&str>) -> (u16, Value) {
        let mut body = json!({"session_id": session, "query": "codec"});
        if let Some(d) = destination {
            body["destination"] = json!(d);
        }
        call(c, "POST", &format!("{}/context", self.base), Some(body))
    }
    fn bind(&self, destination: &str) {
        self.f.ok(
            "PUT",
            &format!("{}/sharing/bindings", self.base),
            Some(json!({"principal_id": self.agent_id, "destination": destination})),
        );
    }
}

fn code(r: &(u16, Value)) -> (u16, Option<&str>) {
    (r.0, r.1["error"]["code"].as_str())
}

#[test]
fn a_user_naming_an_unknown_destination_gets_sharing_policy_unknown() {
    let d = dest_world();
    let r = d.context(&d.f.owner, &d.owner_session, Some("nowhere"));
    assert_eq!(code(&r), (409, Some("SHARING_POLICY_UNKNOWN")), "{}", r.1);
    // the request-side fix: omit the destination (a user means `local`), or name `local`
    let r = d.context(&d.f.owner, &d.owner_session, None);
    assert_eq!(r.0, 201, "{}", r.1);
    let r = d.context(&d.f.owner, &d.owner_session, Some("local"));
    assert_eq!(r.0, 201, "{}", r.1);
    // naming a registered provider is valid for a user too
    let r = d.context(&d.f.owner, &d.owner_session, Some("cloud"));
    assert_eq!(r.0, 201, "{}", r.1);
}

#[test]
fn an_agent_without_a_binding_gets_sharing_policy_unknown_whatever_it_requests() {
    let d = dest_world();
    for requested in [None, Some("local"), Some("cloud"), Some("nowhere")] {
        let r = d.context(&d.agent, &d.agent_session, requested);
        assert_eq!(
            code(&r),
            (409, Some("SHARING_POLICY_UNKNOWN")),
            "{requested:?}: {}",
            r.1
        );
    }
}

#[test]
fn a_bound_agent_may_narrow_but_not_widen_and_cannot_name_an_unknown_destination() {
    let d = dest_world();
    d.bind("cloud");
    // its own binding, and an omitted destination (= the binding)
    assert_eq!(d.context(&d.agent, &d.agent_session, None).0, 201);
    assert_eq!(d.context(&d.agent, &d.agent_session, Some("cloud")).0, 201);
    // wider than the binding (`local` is wider than an external provider): 403, not retryable
    let r = d.context(&d.agent, &d.agent_session, Some("local"));
    assert_eq!(code(&r), (403, Some("FORBIDDEN")), "{}", r.1);
    // not a configured provider: 409 SHARING_POLICY_UNKNOWN (correct or omit the destination)
    let r = d.context(&d.agent, &d.agent_session, Some("nowhere"));
    assert_eq!(code(&r), (409, Some("SHARING_POLICY_UNKNOWN")), "{}", r.1);
    // a binding to `local` then allows narrowing to the external provider
    d.bind("local");
    assert_eq!(d.context(&d.agent, &d.agent_session, Some("cloud")).0, 201);
}
