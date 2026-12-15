//! WP-06C.2: the language-neutral conformance cases in `contracts/conformance/cases/` run against
//! the REAL daemon (its loopback HTTP listener) on a fresh synthetic vault per case. Every SDK runs
//! the same files with its own runner; this one is the reference. Format: `contracts/conformance/
//! README.md`. Every error code a case expects must exist in `contracts/api-catalogue.json`.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, init_vault};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `{name}` inside strings is replaced by a saved value; a string that is exactly `{name}` takes the
/// saved value with its JSON type.
fn subst(v: &Value, vars: &HashMap<String, Value>) -> Value {
    match v {
        Value::String(s) => {
            if let Some(name) = s.strip_prefix('{').and_then(|x| x.strip_suffix('}'))
                && let Some(val) = vars.get(name)
            {
                return val.clone();
            }
            let mut out = s.clone();
            for (k, val) in vars {
                let text = match val {
                    Value::String(x) => x.clone(),
                    other => other.to_string(),
                };
                out = out.replace(&format!("{{{k}}}"), &text);
            }
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| subst(x, vars)).collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, x)| (k.clone(), subst(x, vars))).collect())
        }
        other => other.clone(),
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

struct Run {
    dir: tempfile::TempDir,
    daemon: Option<Daemon>,
    addr: std::net::SocketAddr,
    owner: String,
    vars: HashMap<String, Value>,
}

impl Run {
    fn start() -> Run {
        let dir = tempfile::TempDir::new().unwrap();
        let init = init_vault(dir.path(), &InitOptions::default()).unwrap();
        let daemon = Daemon::start(DaemonOptions::new(dir.path())).unwrap();
        Run {
            addr: daemon.addr(),
            dir,
            daemon: Some(daemon),
            owner: init.owner_token,
            vars: HashMap::new(),
        }
    }

    fn token(&self, who: &str) -> Option<String> {
        match who {
            "owner" => Some(self.owner.clone()),
            "anonymous" => None,
            "invalid" => Some("kmt_not_a_real_token_000000000000".into()),
            // `{name}` was substituted already: the saved token itself
            other => Some(other.to_string()),
        }
    }

    /// Send without ever reading the answer and drop the connection: a cancelled call or a lost
    /// response, seen from the client.
    fn send_and_drop(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: &[u8],
        headers: &[(String, String)],
    ) {
        let mut s = std::net::TcpStream::connect(self.addr).unwrap();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.addr.port(),
            body.len()
        );
        if let Some(t) = token {
            req.push_str(&format!("Authorization: Bearer {t}\r\n"));
        }
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).unwrap();
        s.write_all(body).unwrap();
        s.flush().unwrap();
        drop(s);
    }
}

fn check(
    case: &str,
    i: usize,
    expect: &Value,
    status: u16,
    body: &Value,
    raw: &str,
) -> Result<(), String> {
    const KNOWN: [&str; 9] = [
        "status",
        "code",
        "equals",
        "length",
        "present",
        "absent",
        "null",
        "contains",
        "not_contains",
    ];
    if let Some(k) = expect
        .as_object()
        .and_then(|o| o.keys().find(|k| !KNOWN.contains(&k.as_str())))
    {
        return Err(format!("{case} step {i}: unknown expectation {k}"));
    }
    if expect.get("status").is_none() {
        return Err(format!(
            "{case} step {i}: every checked step states its status"
        ));
    }
    let at = |m: String| Err(format!("{case} step {i}: {m}; got {status} {raw}"));
    if let Some(s) = expect["status"].as_u64()
        && s as u16 != status
    {
        return at(format!("status {s} expected"));
    }
    if let Some(c) = expect["code"].as_str()
        && body["error"]["code"] != c
    {
        return at(format!("error code {c} expected"));
    }
    if let Some(eq) = expect["equals"].as_object() {
        for (ptr, want) in eq {
            if body.pointer(ptr) != Some(want) {
                return at(format!("{ptr} == {want} expected"));
            }
        }
    }
    if let Some(n) = expect["length"].as_object() {
        for (ptr, want) in n {
            let len = body.pointer(ptr).and_then(Value::as_array).map(Vec::len);
            if len != want.as_u64().map(|x| x as usize) {
                return at(format!("{ptr} length {want} expected"));
            }
        }
    }
    if let Some(ptrs) = expect["present"].as_array() {
        for p in ptrs {
            let p = p.as_str().unwrap();
            if body.pointer(p).is_none_or(Value::is_null) {
                return at(format!("{p} present expected"));
            }
        }
    }
    if let Some(ptrs) = expect["absent"].as_array() {
        for p in ptrs {
            let p = p.as_str().unwrap();
            if body.pointer(p).is_some_and(|v| !v.is_null()) {
                return at(format!("{p} absent expected"));
            }
        }
    }
    // the key is PRESENT in the body and its value is JSON null (`absent` also accepts a missing key)
    if let Some(ptrs) = expect["null"].as_array() {
        for p in ptrs {
            let p = p.as_str().unwrap();
            if !body.pointer(p).is_some_and(Value::is_null) {
                return at(format!("{p} must be present and null"));
            }
        }
    }
    if let Some(t) = expect["contains"].as_str()
        && !raw.contains(t)
    {
        return at(format!("body must contain {t:?}"));
    }
    if let Some(t) = expect["not_contains"].as_str()
        && raw.contains(t)
    {
        return at(format!("body must not contain {t:?}"));
    }
    Ok(())
}

fn run_case(path: &Path, known_codes: &[String]) {
    let case: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(case["format"], "kaiwen-conformance/1", "{}", path.display());
    let name = case["id"].as_str().unwrap().to_string();
    let mut r = Run::start();
    for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
        let step = subst(step, &r.vars);
        if let Some(c) = step["expect"]["code"].as_str() {
            assert!(
                known_codes.iter().any(|k| k == c),
                "{name}: {c} is not in the API catalogue"
            );
        }
        match step["action"].as_str() {
            Some("stop_daemon") => {
                r.daemon.take().unwrap().stop();
                continue;
            }
            Some("send_and_drop") | None => {}
            Some(other) => panic!("{name}: unknown action {other}"),
        }
        let who = step["as"].as_str().unwrap_or("owner");
        let token = r.token(who);
        let method = step["method"].as_str().unwrap();
        let p = step["path"].as_str().unwrap();
        let headers: Vec<(String, String)> = step["headers"]
            .as_object()
            .map(|h| h.iter().map(|(k, v)| (k.clone(), text(v))).collect())
            .unwrap_or_default();
        let body: Option<Vec<u8>> = if let Some(raw) = step["raw_body"].as_str() {
            Some(raw.as_bytes().to_vec())
        } else if step["body"].is_null() {
            None
        } else {
            Some(step["body"].to_string().into_bytes())
        };
        if step["action"] == "send_and_drop" {
            r.send_and_drop(
                method,
                p,
                token.as_deref(),
                body.as_deref().unwrap_or(b""),
                &headers,
            );
            continue;
        }
        let client = Client {
            addr: r.addr,
            token: token.clone(),
            timeout: Duration::from_secs(30),
        };
        let mut extra: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let ct;
        if let Some(c) = step["content_type"].as_str() {
            ct = c.to_string();
            extra.push(("Content-Type", ct.as_str()));
        }
        let attempts = if step["eventually"] == true { 200 } else { 1 };
        let mut last = Err(String::new());
        for _ in 0..attempts {
            let res = client.send_raw(
                method,
                p,
                body.as_deref(),
                &extra,
                step["content_type"].is_null(),
            );
            last = match (res, step["expect"]["transport"].as_str()) {
                (Err(e), Some("unavailable")) => {
                    assert!(
                        e.contains(memory_daemon::client::NOT_CONNECTED),
                        "{name}: {e}"
                    );
                    Ok((0, Value::Null, String::new()))
                }
                (Err(e), _) => Err(format!("{name} step {i}: transport error {e}")),
                (Ok(resp), Some(t)) => Err(format!(
                    "{name} step {i}: transport {t} expected, got {}",
                    resp.status
                )),
                (Ok(resp), None) => {
                    let raw = String::from_utf8_lossy(&resp.body).to_string();
                    let v = resp.json();
                    check(&name, i, &step["expect"], resp.status, &v, &raw)
                        .map(|()| (resp.status, v, raw))
                }
            };
            if last.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let (_, v, _) = last.unwrap_or_else(|e| panic!("{e}"));
        if let Some(save) = step["save"].as_object() {
            for (k, ptr) in save {
                let val = v
                    .pointer(ptr.as_str().unwrap())
                    .cloned()
                    .unwrap_or_else(|| panic!("{name} step {i}: nothing at {ptr} to save"));
                r.vars.insert(k.clone(), val);
            }
        }
        if let Some(set) = step["set"].as_object() {
            for (k, val) in set {
                r.vars.insert(k.clone(), val.clone());
            }
        }
    }
    if let Some(d) = r.daemon.take() {
        d.stop();
    }
    drop(r.dir);
}

#[test]
fn every_conformance_case_passes_against_the_real_daemon() {
    let catalogue: Value = serde_json::from_slice(
        &std::fs::read(root().join("contracts/api-catalogue.json")).unwrap(),
    )
    .unwrap();
    let codes: Vec<String> = catalogue["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap().to_string())
        .collect();
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("contracts/conformance/cases"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    assert!(files.len() >= 10, "{} cases", files.len());
    for f in &files {
        run_case(f, &codes);
    }
    let _ = json!(null);
}

fn catalogue() -> Value {
    serde_json::from_slice(&std::fs::read(root().join("contracts/api-catalogue.json")).unwrap())
        .unwrap()
}

/// Every documented (method, path) reaches a route of the real daemon: never `405`, never the
/// transport's "no such route". Path parameters are filled with a real workspace and dummy ids
/// (a 404 for a missing OBJECT is expected). `shutdown` is not probed.
#[test]
fn every_documented_operation_is_routed_by_the_real_daemon() {
    let r = Run::start();
    let owner = Client::new(r.addr, Some(r.owner.clone()));
    let ws = owner
        .send(
            "POST",
            "/v1/workspaces",
            Some(&json!({"name": "probe"})),
            &[],
        )
        .unwrap()
        .json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut probed = 0;
    for op in catalogue()["operations"].as_array().unwrap() {
        if op["operation_id"] == "shutdown" {
            continue;
        }
        let path = op["path"]
            .as_str()
            .unwrap()
            .replace("{workspace_id}", &ws)
            .split('/')
            .map(|seg| if seg.starts_with('{') { "x_probe" } else { seg })
            .collect::<Vec<_>>()
            .join("/");
        let method = op["method"].as_str().unwrap();
        let body = (method != "GET" && method != "DELETE").then(|| json!({}));
        let res = owner.send(method, &path, body.as_ref(), &[]).unwrap();
        let v = res.json();
        assert_ne!(res.status, 405, "{method} {path}: {v}");
        assert_ne!(
            v["error"]["message"], "no such route",
            "{method} {path} is documented but not routed"
        );
        probed += 1;
    }
    assert_eq!(probed, 76);
    r.daemon.unwrap().stop();
}

/// The authorization classes of the workspace-scoped reads hold against the real daemon: a USER
/// principal with only a read grant gets `200` exactly where the catalogue says `workspace_read`,
/// and `403` where it requires more (admin or verify grants).
#[test]
fn read_only_principal_matches_the_catalogued_authorization() {
    let r = Run::start();
    let owner = Client::new(r.addr, Some(r.owner.clone()));
    let ok = |m: &str, p: &str, b: Value| {
        let res = owner.send(m, p, Some(&b), &[]).unwrap();
        assert!(res.status < 300, "{m} {p}: {}", res.status);
        res.json()
    };
    let ws = ok("POST", "/v1/workspaces", json!({"name": "auth-probe"}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let made = ok(
        "POST",
        "/v1/principals",
        json!({"name": "reader", "kind": "user"}),
    );
    let pid = made["principal"]["id"].as_str().unwrap();
    ok(
        "PUT",
        &format!("/v1/workspaces/{ws}/grants/{pid}"),
        json!({"read": true}),
    );
    let reader = Client::new(r.addr, Some(made["token"].as_str().unwrap().into()));
    let mut checked = 0;
    for op in catalogue()["operations"].as_array().unwrap() {
        let path = op["path"].as_str().unwrap();
        if op["method"] != "GET"
            || path.matches('{').count() != 1
            || !path.contains("{workspace_id}")
        {
            continue;
        }
        let res = reader
            .send("GET", &path.replace("{workspace_id}", &ws), None, &[])
            .unwrap();
        let want = if op["auth"] == "workspace_read" {
            200
        } else {
            403
        };
        assert_eq!(
            res.status,
            want,
            "{} ({}): {}",
            op["operation_id"],
            op["auth"],
            String::from_utf8_lossy(&res.body)
        );
        checked += 1;
    }
    assert!(checked >= 12, "{checked}");
    r.daemon.unwrap().stop();
}
