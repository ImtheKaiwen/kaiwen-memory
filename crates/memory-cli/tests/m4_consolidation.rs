//! Opt-in statement extraction, recovery checkpoints, experimental transcript capture and context: the real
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
    allowed: std::cell::RefCell<std::collections::HashSet<String>>,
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
            allowed: Default::default(),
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
    /// Owner opt-in: record marked statements of these projects. Restarts the daemon.
    fn enable_extraction(&self, projects: &[&str]) {
        let path = self.tmp.path().join("vault").join("config.json");
        let mut config: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        config["events"]["extract_statements_projects"] = json!(projects);
        self.ok(&["stop"]);
        std::fs::write(&path, config.to_string()).unwrap();
        self.ok(&["start"]);
    }
    fn project(&self, name: &str) -> String {
        s(&self.w(&["project", "create", name])["id"])
    }
    fn shared(&self, title: &str, content: &str) {
        let id = s(&self.w(&["remember", "--title", title, "--content", content])["memory"]["id"]);
        self.w(&["sharing", "label", &id, "shareable"]);
    }
    /// One call of the real MCP server over stdio.
    /// A call announced by an allowed conversation, then made with the same call id.
    fn mcp_call_from(&self, session: &str, cwd: &Path, tool: &str, args: Value) -> String {
        // a call id is used once
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = format!(
            "toolu_synthetic_{}",
            CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let extra = json!({"tool_name": format!("mcp__kaiwen-memory__{tool}"), "tool_input": args,
            "tool_use_id": id});
        self.hook("claude-code", "PreToolUse", session, cwd, extra);
        self.rpc(
            "claude-code",
            cwd,
            tool,
            args,
            json!({"claudecode/toolUseId": id}),
        )
    }
    fn rpc(&self, client: &str, cwd: &Path, tool: &str, args: Value, meta: Value) -> String {
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": args, "_meta": meta}}),
        ];
        let mut child = Command::new(BIN)
            .args(["mcp-serve", client, "--dir"])
            .arg(self.tmp.path().join("vault"))
            .env_remove("CLAUDE_PROJECT_DIR")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        for line in input {
            writeln!(pipe, "{line}").unwrap();
        }
        drop(pipe);
        let o = child.wait_with_output().unwrap();
        String::from_utf8_lossy(&o.stdout).into()
    }
    /// The owner allows each conversation the first time it appears.
    fn allow(&self, client: &str, session: &str, cwd: &Path) {
        if self
            .allowed
            .borrow()
            .contains(&format!("{client} {session} {cwd:?}"))
        {
            return;
        }
        let p = json!({"hook_event_name": "UserPromptSubmit", "session_id": session, "cwd": cwd,
            "prompt": "unseen"});
        let (_, out, _) = self.run(&["agent-hook", client], Some(&p.to_string()));
        if out.contains("not capturing") {
            self.ok(&["consent", "allow", client, session]);
            self.allowed
                .borrow_mut()
                .insert(format!("{client} {session} {cwd:?}"));
        }
    }
    /// Returns the injected context.
    fn hook(&self, client: &str, event: &str, session: &str, cwd: &Path, extra: Value) -> String {
        self.allow(client, session, cwd);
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
fn ordinary_language_is_enough_and_extraction_is_off_by_default() {
    let v = Vault::new();
    let project = v.dir("project");
    let pr = v.project("demo");
    v.connect("claude-code", &project, &["--project", &pr]);
    v.shared(
        "Yeniden deneme kuyruğu",
        "Yeniden deneme kuyruğu halka tampon olacak",
    );
    let start = v.hook(
        "claude-code",
        "SessionStart",
        "a",
        &project,
        json!({"source": "startup"}),
    );
    assert!(
        start.contains("any language") && !start.contains("Decision:"),
        "{start}"
    );
    // a normal Turkish question, no command or prefix
    let got = v.prompt(
        "claude-code",
        "a",
        &project,
        "Yeniden deneme kuyruğu için ne karar vermiştik?",
    );
    assert!(got.contains("halka tampon olacak"), "{got}");
    v.prompt(
        "claude-code",
        "a",
        &project,
        "Decision: nothing is extracted by default",
    );
    v.settle();
    assert_eq!(v.memories().len(), 1);
}

#[test]
fn extraction_is_per_project_unverified_and_never_shared_by_itself() {
    let v = Vault::new();
    let (on, off) = (v.dir("on"), v.dir("off"));
    let (pr_on, pr_off) = (v.project("on"), v.project("off"));
    v.enable_extraction(&[&pr_on]);
    // other new records of these clients are labelled for trusted agents
    v.connect("claude-code", &on, &["--project", &pr_on]);
    v.connect("claude-code", &off, &["--project", &pr_off]);
    v.connect("codex", &on, &["--project", &pr_on]);

    v.prompt(
        "claude-code",
        "a",
        &on,
        "Decision: the retry queue is a ring buffer\n> Decision: a quoted line\n<pasted_content id=\"x\">\nDecision: pasted text decides nothing\n</pasted_content id=\"x\">",
    );
    v.hook(
        "claude-code",
        "Stop",
        "a",
        &on,
        json!({"last_assistant_message": "Decision: the assistant says otherwise"}),
    );
    v.prompt(
        "claude-code",
        "b",
        &off,
        "Decision: this project did not opt in",
    );
    v.prompt(
        "codex",
        "c",
        &on,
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
    // local only: no provider receives it until the owner labels it
    for (client, session) in [("claude-code", "d"), ("codex", "e")] {
        let got = v.prompt(client, session, &on, "which retry queue ring buffer");
        assert!(!got.contains("ring buffer"), "{client}: {got}");
    }
}

#[test]
fn recovery_checkpoints_summarise_nothing_and_do_not_hide_that_a_summary_is_old() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    let latest = || {
        v.mcp_call_from(
            "reader",
            &project,
            "memory_checkpoint",
            json!({"action": "latest"}),
        )
    };
    let saved = v.mcp_call_from(
        "saver",
        &project,
        "memory_checkpoint",
        json!({"action": "save", "task": "wire the retry queue", "next_action": "write the overflow test"}),
    );
    assert!(saved.contains("created"), "{saved}");
    let fresh = latest();
    assert!(!fresh.contains("after the last summary"), "{fresh}");

    v.prompt(
        "claude-code",
        "a",
        &project,
        "now something entirely different",
    );
    v.hook("claude-code", "PreCompact", "a", &project, json!({}));
    v.settle();
    v.hook("claude-code", "SessionEnd", "a", &project, json!({}));
    v.settle();
    let c = v.checkpoints();
    assert_eq!(c.len(), 2, "no repeat without new activity: {c:?}");
    let recovery = c.iter().find(|c| c["trigger"] == "compaction").unwrap();
    assert!(s(&recovery["task"]).contains("not a summary"), "{recovery}");
    for field in ["completed", "remaining", "decisions", "blockers"] {
        assert_eq!(recovery[field], json!([]), "{field}");
    }
    assert_eq!(recovery["next_action"], Value::Null);
    assert!(
        recovery["evidence"]
            .to_string()
            .contains("not been summarised")
    );

    let start = v.hook(
        "claude-code",
        "SessionStart",
        "b",
        &project,
        json!({"source": "startup"}),
    );
    assert!(
        start.contains("wire the retry queue") && start.contains("after the last summary"),
        "{start}"
    );
    let stale = latest();
    assert!(stale.contains("after the last summary"), "{stale}");

    // the activity threshold (default 25), in a session that never saved a summary
    for i in 0..25 {
        v.hook(
            "claude-code",
            "PostToolUse",
            "c",
            &project,
            json!({"tool_name": "Bash", "tool_input": {"n": i}, "tool_response": "ok"}),
        );
    }
    v.settle();
    assert!(v.checkpoints().iter().any(|c| c["trigger"] == "periodic"));
}

#[test]
fn context_content_is_never_replaced_by_a_pointer() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    v.shared("Codec", "codec ALPHA is chosen");
    for _ in 0..3 {
        let got = v.prompt("claude-code", "a", &project, "which codec");
        assert!(got.contains("codec ALPHA is chosen"), "{got}");
    }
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
            "--experimental-transcripts",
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
            "--experimental-transcripts",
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

#[test]
fn transcript_text_survives_partial_lines_turkish_duplicates_and_replacement() {
    let v = Vault::new();
    let project = v.dir("project");
    let store = v.dir("client-store");
    v.connect(
        "codex",
        &project,
        &[
            "--experimental-transcripts",
            "--transcript-root",
            store.to_str().unwrap(),
        ],
    );
    let item =
        |kind: &str, payload: Value| json!({"type": kind, "timestamp": LATER, "payload": payload});
    let meta = item(
        "session_meta",
        json!({"id": "t", "cwd": project, "cli_version": "0.171.0-alpha.13.2"}),
    );
    let said = |phase: &str, t: &str| {
        item(
            "response_item",
            json!({"type": "message", "role": "assistant", "phase": phase,
                "content": [{"type": "output_text", "text": t}]}),
        )
    };
    let file = store.join("t.jsonl");
    let early = "Önce ölü mektupları inceliyorum: ığüşöç İ.";
    lines(&file, &[meta.clone(), said("commentary", early)]);
    // a line still being written
    let late = said("final_answer", "Yedi gün saklanacak.").to_string();
    let (head, tail) = late.split_at(late.len() / 2);
    let append = |t: &str| {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        f.write_all(t.as_bytes()).unwrap();
    };
    append(head);
    let hook = |extra: Value| {
        let mut e = json!({"transcript_path": file});
        e.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v.hook("codex", "Stop", "t", &project, e);
    };
    hook(json!({}));
    assert_eq!(v.assistant_texts(), [(early.to_string(), false)]);
    append(&format!("{tail}\n"));
    // the Stop hook carries the same final message: stored once
    hook(json!({"last_assistant_message": "Yedi gün saklanacak."}));
    hook(json!({"last_assistant_message": "Yedi gün saklanacak."}));
    assert_eq!(v.assistant_texts().len(), 2);
    // replaced by a shorter file: identified again, nothing taken twice
    std::fs::remove_file(&file).unwrap();
    lines(&file, &[meta, said("commentary", "Yeni dosya.")]);
    hook(json!({}));
    let texts = v.assistant_texts();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(texts.iter().any(|t| t.0 == "Yeni dosya."), "{texts:?}");
}
