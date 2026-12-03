//! End-to-end M3 scenario with the real `kaiwen-memory` binary, a detached daemon, its HTTP API
//! and a temporary SYNTHETIC vault. The two "agents" are synthetic principals: this is not a test
//! of any real client integration.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_in(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"))
        .args(args)
        .arg("--dir")
        .arg(dir)
        .env_remove("KAIWEN_MEMORY_TOKEN")
        .env_remove("KAIWEN_MEMORY_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into(),
        stderr: String::from_utf8_lossy(&o.stderr).into(),
    }
}

struct Vault {
    tmp: TempDir,
    ws: String,
}

impl Vault {
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("vault")
    }
    fn run(&self, args: &[&str]) -> Out {
        run_in(&self.dir(), args)
    }
    fn ok(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(&a);
        assert_eq!(
            o.code, 0,
            "{args:?}\nstdout: {}\nstderr: {}",
            o.stdout, o.stderr
        );
        serde_json::from_str(o.stdout.trim()).unwrap_or(Value::Null)
    }
    /// A command inside the scenario workspace.
    fn w(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.extend(["--workspace", &self.ws]);
        self.ok(&a)
    }
    /// A workspace command run with another principal's token file.
    fn with(&self, token: &Path, args: &[&str]) -> Out {
        let mut a = args.to_vec();
        a.extend([
            "--workspace",
            &self.ws,
            "--token-file",
            token.to_str().unwrap(),
            "--json",
        ]);
        self.run(&a)
    }
    fn with_ok(&self, token: &Path, args: &[&str]) -> Value {
        let o = self.with(token, args);
        assert_eq!(
            o.code, 0,
            "{args:?}\nstdout: {}\nstderr: {}",
            o.stdout, o.stderr
        );
        serde_json::from_str(o.stdout.trim()).unwrap()
    }
    fn file(&self, name: &str, v: &Value) -> String {
        let p = self.tmp.path().join(name);
        std::fs::write(&p, v.to_string()).unwrap();
        p.to_str().unwrap().to_string()
    }
    fn agent(&self, name: &str) -> (String, PathBuf) {
        let token = self.tmp.path().join(format!("{name}.token"));
        let c = self.ok(&[
            "principal",
            "create",
            name,
            "--kind",
            "agent",
            "--token-out",
            token.to_str().unwrap(),
        ]);
        let id = s(&c["principal_id"]);
        self.w(&["grant", "--principal", &id, "--read", "--write"]);
        (id, token)
    }
    fn start(&self) {
        let o = self.run(&["start"]);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    }
    fn stop(&self) {
        assert_eq!(self.run(&["stop"]).code, 0);
    }
    /// Wait for the daemon's background processor.
    fn processed(&self, event: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let e = self.w(&["event", "status", event]);
            match e["state"].as_str() {
                Some("processed") => return e,
                Some("quarantined" | "rejected") => panic!("{e}"),
                _ => assert!(Instant::now() < until, "not processed: {e}"),
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = run_in(&self.dir(), &["stop"]);
    }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn event(key: &str, event_type: &str, session: &str, payload: Value) -> Value {
    json!({
        "protocol": "kaiwen.event/0.1",
        "idempotency_key": key,
        "event_type": event_type,
        "session_id": session,
        "client": {"type": "synthetic-client"},
        "source": {"kind": "test", "ref": "synthetic"},
        "payload": payload,
    })
}

#[test]
fn complete_event_context_delta_handoff_scenario_with_daemon_restart() {
    // 1. temporary vault and daemon
    let mut v = Vault {
        tmp: TempDir::new().unwrap(),
        ws: String::new(),
    };
    assert_eq!(v.run(&["init"]).code, 0);
    v.start();
    // 2. workspace, project, two synthetic agent principals, owner-configured sharing
    v.ws = s(&v.ok(&["workspace", "create", "Synthetic Codec"])["id"]);
    let project = s(&v.w(&["project", "create", "codec"])["id"]);
    let (claude, claude_token) = v.agent("synthetic-claude");
    let (codex, codex_token) = v.agent("synthetic-codex");
    v.w(&["sharing", "provider", "vendor-a", "external"]);
    v.w(&["sharing", "provider", "vendor-b", "external"]);
    v.w(&["sharing", "bind", &claude, "vendor-a"]);
    v.w(&["sharing", "bind", &codex, "vendor-b"]);
    let session = s(&v.with_ok(&claude_token, &["session", "create", "--project", &project])["id"]);

    // 3-4. conversation and tool events: durable acceptance and idempotency
    let events = v.file(
        "events.json",
        &json!([
            event("m1", "USER_MESSAGE_CAPTURED", &session, json!({"text": "which codec? Şu karar."})),
            event("t1", "TOOL_RESULT_CAPTURED", &session, json!({
                "tool": "bench", "ok": true,
                "candidates": [
                    {"key": "bench", "title": "Codec benchmark", "content": "codec X decodes fastest"},
                    {"key": "format", "title": "Codec token format", "content": "tokens use codec X framing", "depends_on": ["bench"]}
                ]
            })),
        ]),
    );
    let first = v.with_ok(&claude_token, &["event", "submit", "--file", &events]);
    assert_eq!(first["events"][0]["state"], "accepted");
    let again = v.with_ok(&claude_token, &["event", "submit", "--file", &events]);
    assert_eq!(again["events"][1]["duplicate"], true);
    assert_eq!(
        again["events"][1]["event_id"],
        first["events"][1]["event_id"]
    );
    let mut spoof = event("spoof", "USER_MESSAGE_CAPTURED", &session, json!({}));
    spoof["principal_id"] = json!("prn_someone_else");
    let spoof = v.file("spoof.json", &spoof);
    assert_ne!(
        v.with(&claude_token, &["event", "submit", "--file", &spoof])
            .code,
        0
    );

    // 5-6. structured candidates with evidence, dependent memories
    let tool_event = s(&first["events"][1]["event_id"]);
    assert!(v.processed(&tool_event)["processed_commit_seq"].is_u64());
    let list = v.w(&["list"]);
    let find = |title: &str| {
        let m = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["title"] == title)
            .unwrap_or_else(|| panic!("{title} missing: {list}"));
        assert_eq!(m["verification"], "unverified");
        s(&m["id"])
    };
    let bench = find("Codec benchmark");
    let format = find("Codec token format");
    let evidence = v.w(&["evidence", "list", &bench]);
    assert!(
        evidence
            .to_string()
            .contains(&format!("event:{tool_event}"))
    );
    let decision = s(&v.w(&[
        "remember",
        "--title",
        "Codec decision",
        "--content",
        "Use codec X",
        "--kind",
        "decision",
        "--project",
        &project,
        "--confirmed",
    ])["memory"]["id"]);
    let private = s(&v.w(&[
        "remember",
        "--title",
        "Codec private note",
        "--content",
        "PRIVATE-NOTE codec",
    ])["memory"]["id"]);
    for id in [&bench, &format, &decision] {
        v.w(&["sharing", "label", id, "shareable"]);
    }

    // 7. checkpoint
    let checkpoint_file = v.file(
        "checkpoint.json",
        &json!({
            "task": "port the codec",
            "completed": ["benchmark"],
            "remaining": ["framing"],
            "decisions": [{"memory_id": decision, "revision": 1}],
            "next_action": "write the framing"
        }),
    );
    let checkpoint = v.with_ok(
        &claude_token,
        &[
            "checkpoint",
            "create",
            "--session",
            &session,
            "--file",
            &checkpoint_file,
        ],
    );
    assert_eq!(checkpoint["created"], true);
    let checkpoint = s(&checkpoint["checkpoint"]["id"]);

    // 8-9. task context and its receipt
    let compile = [
        "context",
        "compile",
        "--session",
        &session,
        "--query",
        "codec",
    ];
    let base = v.with_ok(&claude_token, &compile);
    let base_id = s(&base["context_id"]);
    let text = s(&base["text"]);
    for id in [&bench, &format, &decision] {
        assert!(text.contains(id.as_str()), "{id} missing: {text}");
    }
    let receipt = v.with_ok(&claude_token, &["context", "receipt", &base_id]);
    assert_eq!(receipt["delivery_state"], "compiled");
    assert_eq!(receipt["destination"], "external:vendor-a");
    // 14. local-only data never reaches a provider-bound package or its receipt
    let leaked = format!("{base}{receipt}");
    assert!(!leaked.contains(&private) && !leaked.contains("PRIVATE-NOTE"));
    for state in ["dispatched", "confirmed"] {
        v.with_ok(
            &claude_token,
            &["context", "delivery", &base_id, "--state", state],
        );
    }

    // 10-11. change an important memory: dependents are invalidated
    v.w(&[
        "update",
        &bench,
        "--expected-revision",
        "1",
        "--content",
        "codec Y decodes fastest",
    ]);
    assert_eq!(v.w(&["get", &format])["validity"], "needs_review");

    // 12. delta with an update and a removal
    let delta = v.with_ok(
        &claude_token,
        &[
            "context",
            "delta",
            "--base",
            &base_id,
            "--session",
            &session,
            "--query",
            "codec",
        ],
    );
    let delta_id = s(&delta["context_id"]);
    let r = &delta["receipt"];
    assert_eq!(r["kind"], "delta", "{r}");
    assert!(r["delta"]["updated"].to_string().contains(&bench), "{r}");
    assert!(
        r["delta"]["invalidated"].to_string().contains(&format),
        "{r}"
    );
    assert!(s(&delta["text"]).contains(&format!("REMOVED {format}")));

    // 13. handoff to the second principal. An agent-authored checkpoint is shared with trusted
    // providers at most: an external recipient is refused until the owner attests otherwise.
    assert_ne!(v.with(&codex_token, &["handoff", &checkpoint]).code, 0);
    v.w(&["sharing", "provider", "vendor-b", "trusted"]);
    let handoff = v.with_ok(&codex_token, &["handoff", &checkpoint]);
    assert_eq!(handoff["destination"], "trusted:vendor-b");
    let package = s(&handoff["text"]);
    assert!(package.contains("port the codec") && package.contains(&decision));
    assert!(!package.contains(&private) && !package.contains("PRIVATE-NOTE"));
    // 14. the second principal's own context excludes local-only records too
    let other = s(&v.with_ok(&codex_token, &["session", "create", "--project", &project])["id"]);
    let theirs = v.with_ok(
        &codex_token,
        &[
            "context",
            "compile",
            "--session",
            &other,
            "--query",
            "codec",
        ],
    );
    assert!(!theirs.to_string().contains(&private));

    // 15. restart
    v.stop();
    v.start();
    // 16. persistence
    assert_eq!(v.w(&["event", "status", &tool_event])["state"], "processed");
    assert_eq!(v.w(&["checkpoint", "get", &checkpoint])["outdated"], false);
    assert_eq!(v.w(&["get", &bench])["revision"], 2);
    let after = v.with_ok(&claude_token, &["context", "receipt", &base_id]);
    assert_eq!(after["delivery_state"], "confirmed");
    assert_eq!(after["context_sha256"], base["receipt"]["context_sha256"]);
    let replay = v.with_ok(&claude_token, &["context", "replay", &delta_id]);
    assert_eq!(replay["fidelity"], "exact", "{replay}");
    assert_eq!(replay["text"], delta["text"]);
    assert_ne!(
        v.with(&codex_token, &["context", "receipt", &base_id]).code,
        0
    );
}
