//! Automatic consolidation, automatic checkpoints, transcript capture and shorter repeats: the real
//! binary and daemon on a temporary SYNTHETIC vault. Hook payloads and transcripts are hand-written
//! in the ASSUMED client formats; no client is started and no real transcript is opened.

use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_kaiwen-memory");

struct Vault {
    tmp: TempDir,
    ws: String,
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = self.run(&["stop"], None);
    }
}

impl Vault {
    fn new() -> Self {
        let mut v = Vault {
            tmp: TempDir::new().unwrap(),
            ws: String::new(),
        };
        v.ok(&["init"]);
        v.ok(&["start"]);
        v.ws = s(&v.ok(&["workspace", "create", "synthetic"])["id"]);
        v
    }
    fn dir(&self, name: &str) -> PathBuf {
        let p = self.tmp.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn run(&self, args: &[&str], stdin: Option<&str>) -> (i32, String, String) {
        let mut child = Command::new(BIN)
            .args(args)
            .arg("--dir")
            .arg(self.tmp.path().join("vault"))
            .env_remove("KAIWEN_MEMORY_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(stdin.unwrap_or("").as_bytes()).unwrap();
        drop(pipe);
        let o = child.wait_with_output().unwrap();
        (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into(),
            String::from_utf8_lossy(&o.stderr).into(),
        )
    }
    fn ok(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        if args != ["start"] {
            a.push("--json");
        }
        let (code, out, err) = self.run(&a, None);
        assert_eq!(code, 0, "{args:?}\n{out}\n{err}");
        serde_json::from_str(out.trim()).unwrap_or(Value::Null)
    }
    fn w(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.extend(["--workspace", &self.ws]);
        self.ok(&a)
    }
    fn connect(&self, client: &str, project: &Path, extra: &[&str]) {
        let mut a = vec![
            "connect",
            client,
            "--project-dir",
            project.to_str().unwrap(),
        ];
        a.extend(["--trust", "trusted", "--share-new", "trusted_agents"]);
        a.extend_from_slice(extra);
        self.w(&a);
    }
    /// Returns the injected context.
    fn hook(&self, client: &str, event: &str, session: &str, cwd: &Path, extra: Value) -> String {
        let mut p = json!({"hook_event_name": event, "session_id": session, "cwd": cwd});
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (code, out, err) = self.run(&["agent-hook", client], Some(&p.to_string()));
        assert_eq!(code, 0, "{err}");
        if out.trim().is_empty() {
            return String::new();
        }
        let v: Value = serde_json::from_str(out.trim()).unwrap();
        s(&v["hookSpecificOutput"]["additionalContext"])
    }
    fn prompt(&self, client: &str, session: &str, cwd: &Path, text: &str) -> String {
        self.hook(
            client,
            "UserPromptSubmit",
            session,
            cwd,
            json!({"prompt": text}),
        )
    }
    fn events(&self) -> Vec<Value> {
        self.w(&["event", "list", "--limit", "200"])["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    /// Wait until the daemon has processed every event.
    fn settle(&self) {
        let until = Instant::now() + Duration::from_secs(20);
        while self
            .events()
            .iter()
            .any(|e| e["state"] == "accepted" || e["state"] == "processing")
        {
            assert!(Instant::now() < until, "events were not processed");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fn memories(&self) -> Vec<Value> {
        self.w(&["list", "--limit", "100"])["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn checkpoints(&self) -> Vec<Value> {
        self.w(&["checkpoint", "list"])["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn assistant_texts(&self) -> Vec<(String, bool)> {
        self.events()
            .iter()
            .filter(|e| e["event_type"] == "ASSISTANT_MESSAGE_CAPTURED")
            .map(|e| {
                let full = self.w(&["event", "status", e["id"].as_str().unwrap()]);
                (
                    s(&full["payload"]["text"]),
                    full["payload"]["interrupted"] == json!(true),
                )
            })
            .collect()
    }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

#[test]
fn marked_statements_become_unverified_memory_once_and_checkpoints_follow_activity() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    v.connect("codex", &project, &[]);

    let start = v.hook(
        "claude-code",
        "SessionStart",
        "a",
        &project,
        json!({"source": "startup"}),
    );
    assert!(start.contains("memory_remember"), "{start}");
    v.prompt(
        "claude-code",
        "a",
        &project,
        "We talked.\nDecision: the retry queue is a ring buffer\n> Decision: a quoted line",
    );
    v.hook(
        "claude-code",
        "Stop",
        "a",
        &project,
        json!({"last_assistant_message": "Decision: the assistant says otherwise"}),
    );
    // the same statement from the other client adds nothing
    v.prompt(
        "codex",
        "b",
        &project,
        "decision: The retry queue is a ring   buffer",
    );
    v.settle();
    let m = v.memories();
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!(m[0]["kind"], "proposal");
    assert_eq!(m[0]["verification"], "unverified");
    assert_eq!(m[0]["content"], "the retry queue is a ring buffer");
    let evidence = v.w(&["evidence", "list", m[0]["id"].as_str().unwrap()]);
    assert!(evidence.to_string().contains("event:evt_"), "{evidence}");
    assert!(v.checkpoints().is_empty());

    // ---- compaction and session end checkpoint what is known, without repetition
    v.hook("claude-code", "PreCompact", "a", &project, json!({}));
    v.settle();
    let c = v.checkpoints();
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!(c[0]["trigger"], "compaction");
    assert_eq!(c[0]["completed"], json!([]));
    assert!(
        s(&c[0]["task"]).starts_with("Automatic checkpoint"),
        "{c:?}"
    );
    v.hook("claude-code", "SessionEnd", "a", &project, json!({}));
    v.settle();
    assert_eq!(
        v.checkpoints().len(),
        1,
        "nothing happened since the compaction"
    );
    // activity threshold (default 25)
    for i in 0..25 {
        v.hook(
            "codex",
            "PostToolUse",
            "b",
            &project,
            json!({"tool_name": "Bash", "tool_input": {"n": i}, "tool_response": "ok"}),
        );
    }
    v.settle();
    assert!(v.checkpoints().iter().any(|c| c["trigger"] == "periodic"));
}

#[test]
fn repeated_context_is_named_until_the_epoch_changes_or_the_record_does() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    let id = s(&v.w(&[
        "remember",
        "--title",
        "Codec",
        "--content",
        "codec ALPHA is chosen",
    ])["memory"]["id"]);
    v.w(&["sharing", "label", &id, "shareable"]);
    let ask = || v.prompt("claude-code", "a", &project, "which codec");
    assert!(ask().contains("codec ALPHA"));
    let second = ask();
    assert!(
        second.contains(&id) && !second.contains("codec ALPHA"),
        "{second}"
    );
    assert!(second.contains("memory_get"));
    ask();
    ask();
    assert!(ask().contains("codec ALPHA"), "sent in full again");
    v.hook("claude-code", "PreCompact", "a", &project, json!({}));
    assert!(ask().contains("codec ALPHA"), "a new epoch");
    v.w(&[
        "update",
        &id,
        "--expected-revision",
        "1",
        "--content",
        "codec BETA is chosen",
    ]);
    assert!(ask().contains("codec BETA"), "a new revision");
    // filler is not looked up (a checkpoint hint may still be added)
    let filler = v.prompt("claude-code", "a", &project, "ok thanks");
    assert!(!filler.contains("kaiwen-context"), "{filler}");
}

fn lines(path: &Path, values: &[Value]) {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for v in values {
        writeln!(f, "{v}").unwrap();
    }
}

const LATER: &str = "2099-01-01T00:00:00.000Z";

fn claude(session: &str, cwd: &Path, kind: &str, ts: &str, version: &str, content: Value) -> Value {
    json!({"type": kind, "sessionId": session, "cwd": cwd, "version": version, "timestamp": ts,
        "message": {"role": kind, "content": content}})
}

#[test]
fn authorized_transcripts_add_intermediate_and_interrupted_content_only() {
    let v = Vault::new();
    let project = v.dir("project");
    let store = v.dir("client-store");
    let outside = v.dir("outside");
    v.connect(
        "claude-code",
        &project,
        &[
            "--transcripts",
            "--transcript-root",
            store.to_str().unwrap(),
        ],
    );
    let text = |t: &str| json!([{"type": "text", "text": t}]);
    let line = |kind: &str, content: Value| claude("a", &project, kind, LATER, "2.1.81", content);
    let file = store.join("a.jsonl");
    lines(
        &file,
        &[
            claude(
                "a",
                &project,
                "assistant",
                "2000-01-01T00:00:00Z",
                "2.1.81",
                text("BEFORE-AUTH"),
            ),
            claude(
                "a",
                &project,
                "assistant",
                LATER,
                "9.0.0",
                text("UNKNOWN-VERSION"),
            ),
            claude(
                "other",
                &project,
                "assistant",
                LATER,
                "2.1.81",
                text("OTHER-SESSION"),
            ),
            claude(
                "a",
                &outside,
                "assistant",
                LATER,
                "2.1.81",
                text("OTHER-DIRECTORY"),
            ),
            line("user", text("USER-TEXT")),
            line(
                "assistant",
                json!([{"type": "thinking", "thinking": "PRIVATE-THOUGHT"},
                    {"type": "text", "text": "looking at the queue api_key=sk-synthetic0123456789abcdefghij"},
                    {"type": "tool_use", "name": "Bash", "input": {"command": "TOOL-INPUT"}}]),
            ),
            line("user", text("[Request interrupted by user]")),
            line("assistant", text("final answer")),
        ],
    );
    let hook = |event: &str, path: &Path, extra: Value| {
        let mut p = json!({"transcript_path": path});
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v.hook("claude-code", event, "a", &project, p)
    };
    hook(
        "Stop",
        &file,
        json!({"last_assistant_message": "final answer"}),
    );
    let got = v.assistant_texts();
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got.iter().filter(|g| g.1).count(), 1, "one interruption");
    assert_eq!(got.iter().filter(|g| g.0 == "final answer").count(), 1);
    let all = format!("{got:?}");
    for absent in [
        "BEFORE-AUTH",
        "UNKNOWN-VERSION",
        "OTHER-",
        "USER-TEXT",
        "PRIVATE-THOUGHT",
        "TOOL-INPUT",
        "sk-synthetic0123456789",
    ] {
        assert!(!all.contains(absent), "{absent}: {all}");
    }
    // durable offset: only what is new
    hook("Stop", &file, json!({}));
    assert_eq!(v.assistant_texts().len(), 3);
    lines(&file, &[line("assistant", text("one more"))]);
    hook("PreCompact", &file, json!({}));
    assert_eq!(v.assistant_texts().len(), 4);
    // outside the authorized root, or by another name: never opened
    let stray = outside.join("a.jsonl");
    lines(&stray, &[line("assistant", text("STRAY"))]);
    hook("Stop", &stray, json!({}));
    hook(
        "Stop",
        &store.join("..").join("outside").join("a.jsonl"),
        json!({}),
    );
    assert_eq!(v.assistant_texts().len(), 4);

    // ---- Codex, and no capture at all without authorization
    let rollout = store.join("b.jsonl");
    let item =
        |ty: &str, payload: Value| json!({"timestamp": LATER, "type": ty, "payload": payload});
    let meta = |version: &str| {
        item(
            "session_meta",
            json!({"id": "b", "cwd": project, "cli_version": version}),
        )
    };
    let said = |t: &str| {
        item(
            "response_item",
            json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": t}]}),
        )
    };
    lines(&rollout, &[meta("0.167.0-alpha.4.1"), said("codex step")]);
    let codex = |session: &str, path: &Path| {
        v.hook(
            "codex",
            "Stop",
            session,
            &project,
            json!({"transcript_path": path}),
        );
    };
    v.connect("codex", &project, &[]);
    codex("b", &rollout);
    assert_eq!(v.assistant_texts().len(), 4, "not authorized");
    v.connect(
        "codex",
        &project,
        &[
            "--transcripts",
            "--transcript-root",
            store.to_str().unwrap(),
        ],
    );
    codex("b", &rollout);
    assert_eq!(v.assistant_texts().len(), 5);
    lines(
        &rollout,
        &[
            item(
                "response_item",
                json!({"type": "reasoning", "summary": "PRIVATE-THOUGHT"}),
            ),
            item("event_msg", json!({"type": "turn_aborted"})),
        ],
    );
    codex("b", &rollout);
    assert_eq!(v.assistant_texts().len(), 6);
    let unknown = store.join("c.jsonl");
    lines(
        &unknown,
        &[
            item(
                "session_meta",
                json!({"id": "c", "cwd": project, "cli_version": "1.0.0"}),
            ),
            said("NOPE"),
        ],
    );
    codex("c", &unknown);
    assert_eq!(v.assistant_texts().len(), 6);
}
