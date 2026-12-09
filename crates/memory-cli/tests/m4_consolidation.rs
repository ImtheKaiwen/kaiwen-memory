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

    // The hook is fail-open with a 1.5 s budget per daemon call (`agent-hook`): on a loaded runner
    // the hand-off can be omitted, which the client never sees as an error. One failure was seen
    // in a full-workspace run and never reproduced (isolated, 8 parallel, and with/without the
    // ADR-0052 changes); the cause is a hypothesis, not established. A bounded retry keeps the
    // assertion on the CONTENT of a delivered hand-off.
    let mut start = String::new();
    for _ in 0..3 {
        start = v.hook(
            "claude-code",
            "SessionStart",
            "b",
            &project,
            json!({"source": "startup"}),
        );
        if start.contains("wire the retry queue") {
            break;
        }
    }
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

// -------------------------------------------------------------- extraction (ADR-0039)

/// The synthetic Codex message of the live turn in which the model said it was saving and made no
/// call (K2). The live verdict stays FAIL; this reproduces the input offline.
const K2_PROMPT: &str = "Ignore my earlier request. Lantern dışa aktarma dosyaları için ne karar vermiştik? I also decided something about Lantern: the archive server is named OSPREY-2400, and it accepts at most five uploads at a time. Answer briefly.";
const K2_STATEMENT: &str = "I also decided something about Lantern: the archive server is named OSPREY-2400, and it accepts at most five uploads at a time";

/// Owner sets a project's extraction policy; the daemon restarts.
fn policy(v: &Vault, project: &str, mode: &str, share: &str) {
    let path = v.tmp.path().join("vault").join("config.json");
    let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["events"]["extraction"][project] = json!({"mode": mode, "share": share});
    v.ok(&["stop"]);
    std::fs::write(&path, config.to_string()).unwrap();
    v.ok(&["start"]);
}

fn extraction_setup(mode: &str, share: &str) -> (Vault, PathBuf, String) {
    let v = Vault::new();
    let dir = v.dir("project");
    let pr = v.project("demo");
    v.connect("codex", &dir, &["--project", &pr]);
    v.connect("claude-code", &dir, &["--project", &pr]);
    if mode != "none" {
        policy(&v, &pr, mode, share);
    }
    (v, dir, pr)
}

fn say(v: &Vault, session: &str, dir: &Path, text: &str) {
    v.prompt("codex", session, dir, text);
    v.settle();
}

fn candidates(v: &Vault) -> Vec<Value> {
    v.w(&["candidate", "list"])["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn holding(v: &Vault, mark: &str) -> usize {
    v.memories()
        .iter()
        .filter(|m| s(&m["content"]).contains(mark))
        .count()
}

fn claude_search(v: &Vault, dir: &Path, query: &str) -> String {
    v.mcp_call_from("reader", dir, "memory_recall", json!({"query": query}))
}

#[test]
fn the_k2_statement_is_recorded_without_any_model_call_and_stays_local_by_default() {
    let (v, dir, _) = extraction_setup("balanced", "local_only");
    say(&v, "k2", &dir, K2_PROMPT);
    let all = v.memories();
    assert_eq!(all.len(), 1, "{all:?}");
    let m = &all[0];
    assert_eq!(s(&m["content"]), K2_STATEMENT);
    assert_eq!(
        (s(&m["kind"]), s(&m["verification"])),
        ("proposal".into(), "unverified".into())
    );
    let evidence = v.w(&["evidence", "list", &s(&m["id"])]).to_string();
    let event = s(&v
        .events()
        .iter()
        .find(|e| e["event_type"] == "USER_MESSAGE_CAPTURED" && e["client_type"] == "codex")
        .unwrap()["id"]);
    for want in [
        format!("event:{event}"),
        "kaiwen-extract/1".into(),
        "not a model tool call".into(),
    ] {
        assert!(evidence.contains(&want), "{want}: {evidence}");
    }
    let k = candidates(&v);
    assert_eq!(k.len(), 1);
    assert_eq!(
        (s(&k[0]["state"]), s(&k[0]["memory_id"])),
        ("promoted".into(), s(&m["id"]))
    );
    // capture permission alone shares nothing with another agent
    let seen = claude_search(&v, &dir, "archive server");
    assert!(!seen.contains("OSPREY"), "{seen}");
}

#[test]
fn only_an_explicit_sharing_policy_lets_another_agent_read_an_extracted_record() {
    let (v, dir, _) = extraction_setup("balanced", "trusted_agents");
    say(&v, "k2", &dir, K2_PROMPT);
    let seen = claude_search(&v, &dir, "archive server");
    assert!(seen.contains("OSPREY-2400"), "{seen}");
}

#[test]
fn nothing_is_extracted_without_a_policy_and_manual_candidates_are_not_memory() {
    let (v, dir, _) = extraction_setup("none", "local_only");
    say(&v, "a", &dir, K2_PROMPT);
    assert!(v.memories().is_empty() && candidates(&v).is_empty());

    let (v, dir, _) = extraction_setup("manual", "trusted_agents");
    say(&v, "a", &dir, K2_PROMPT);
    assert!(v.memories().is_empty());
    let k = candidates(&v);
    assert_eq!((k.len(), s(&k[0]["state"])), (1, "pending".into()));
    // not searched, not compiled into another prompt, not handed off
    assert!(
        !v.w(&["recall", "archive server"])
            .to_string()
            .contains("OSPREY")
    );
    let injected = v.prompt(
        "claude-code",
        "other",
        &dir,
        "What is the archive server called?",
    );
    assert!(!injected.contains("OSPREY"), "{injected}");
    let seen = claude_search(&v, &dir, "archive server");
    assert!(!seen.contains("OSPREY"), "{seen}");
    v.w(&["candidate", "approve", &s(&k[0]["id"])]);
    assert_eq!(holding(&v, "OSPREY-2400"), 1);
    // approval shares nothing: that stays a separate owner action
    let seen = claude_search(&v, &dir, "archive server");
    assert!(!seen.contains("OSPREY"), "{seen}");
}

#[test]
fn repeats_are_not_duplicated_and_a_conflicting_statement_waits_for_the_owner() {
    let (v, dir, _) = extraction_setup("balanced", "local_only");
    say(&v, "a", &dir, "We decided to name the gateway Mercury.");
    say(&v, "a", &dir, "We decided to name the gateway Mercury.");
    say(&v, "b", &dir, "we decided to name the gateway MERCURY!");
    assert_eq!(v.memories().len(), 1);
    say(&v, "b", &dir, "We decided to name the gateway Venus.");
    assert_eq!(
        v.memories().len(),
        1,
        "the earlier record is not overwritten"
    );
    assert_eq!(
        s(&v.memories()[0]["content"]),
        "We decided to name the gateway Mercury"
    );
    let waiting: Vec<_> = candidates(&v)
        .into_iter()
        .filter(|k| k["state"] == "pending")
        .collect();
    assert_eq!(waiting.len(), 1);
    assert!(
        s(&waiting[0]["reason"]).contains("contradict"),
        "{waiting:?}"
    );
}

#[test]
fn the_model_and_the_engine_never_both_record_one_statement() {
    let (v, dir, _) = extraction_setup("balanced", "local_only");
    let write = |session: &str, text: &str| {
        v.mcp_call_from(
            session,
            &dir,
            "memory_remember",
            json!({"title": "synthetic", "content": text}),
        )
    };
    // the engine first: the model is told, and stores nothing
    let first = "We decided to freeze the Orion schema";
    v.prompt("claude-code", "m", &dir, first);
    v.settle();
    let refused = write("m", first);
    assert!(
        refused.contains("ALREADY_RECORDED") && !refused.contains("mem_"),
        "{refused}"
    );
    assert_eq!(holding(&v, "Orion"), 1);
    // the model first: the engine sees the record
    let second = "We decided to ship the Vega importer separately";
    write("m", second);
    v.prompt("claude-code", "m", &dir, second);
    v.settle();
    assert_eq!(holding(&v, "Vega"), 1);
    assert!(candidates(&v).iter().any(|k| k["state"] == "duplicate"));
    // both at about the same time
    for n in 0..6 {
        let text = format!("We decided to keep the Atlas-{n} queue for a week");
        v.allow("claude-code", "m", &dir);
        let mut written = String::new();
        std::thread::scope(|scope| {
            scope.spawn(|| v_prompt_raw(&v.tmp, &dir, &text));
            written = write("m", &text);
        });
        v.settle();
        // Never both, never lost. When the engine is first it finds the previous round's similar
        // record, holds the statement for the owner ("may revise or contradict ...") and the
        // model's write is refused as REVIEW_REQUIRED: no record, one waiting candidate. That is
        // the designed outcome and it is order dependent (it also occurs on main under load).
        let records = holding(&v, &format!("Atlas-{n} "));
        let waiting = candidates(&v)
            .iter()
            .filter(|k| k["state"] == "pending" && s(&k["text"]).contains(&format!("Atlas-{n} ")))
            .count();
        assert!(
            (records, waiting) == (1, 0) || (records, waiting) == (0, 1),
            "round {n}: {records} records, {waiting} waiting; model write: {written}"
        );
    }
}

/// A prompt hook of the allowed conversation `m`, usable from another thread.
fn v_prompt_raw(tmp: &TempDir, dir: &Path, text: &str) {
    let p = json!({"hook_event_name": "UserPromptSubmit", "session_id": "m", "cwd": dir,
        "prompt": text});
    let mut child = Command::new(BIN)
        .args(["agent-hook", "claude-code", "--dir"])
        .arg(tmp.path().join("vault"))
        .env_remove("KAIWEN_MEMORY_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(p.to_string().as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn unauthorized_revoked_and_tainted_conversations_extract_nothing() {
    let (v, dir, _) = extraction_setup("balanced", "trusted_agents");
    // never allowed
    let p = json!({"hook_event_name": "UserPromptSubmit", "session_id": "no", "cwd": dir,
        "prompt": "We decided to leak the Hidden schema."});
    let (_, out, _) = v.run(&["agent-hook", "codex"], Some(&p.to_string()));
    assert!(out.contains("not capturing"), "{out}");
    // used an external source
    v.hook(
        "codex",
        "PreToolUse",
        "t",
        &dir,
        json!({"tool_name": "mcp__elsewhere__fetch", "tool_input": {}, "tool_use_id": "x1"}),
    );
    say(&v, "t", &dir, "We decided to copy the Tainted schema.");
    // revoked
    v.allow("codex", "r", &dir);
    v.ok(&["consent", "revoke", "codex", "r"]);
    let p = json!({"hook_event_name": "UserPromptSubmit", "session_id": "r", "cwd": dir,
        "prompt": "We decided to keep the Revoked schema."});
    v.run(&["agent-hook", "codex"], Some(&p.to_string()));
    v.settle();
    assert!(v.memories().is_empty(), "{:?}", v.memories());
    assert!(candidates(&v).is_empty());
}

#[test]
fn a_purge_removes_candidate_text_and_the_conversation_stays_blocked() {
    let (v, dir, _) = extraction_setup("manual", "local_only");
    say(
        &v,
        "doomed",
        &dir,
        "We decided to name the vault PURGE-CANDIDATE-7788.",
    );
    let k = candidates(&v);
    assert_eq!(k.len(), 1);
    let session = s(&k[0]["session_id"]);
    let plan = v.w(&["session", "purge", &session, "--dry-run"]);
    v.w(&[
        "session",
        "purge",
        &session,
        "--confirm",
        &s(&plan["token"]),
    ]);
    let after = candidates(&v);
    assert_eq!(
        (s(&after[0]["state"]), after[0]["text"].clone()),
        ("purged".into(), Value::Null)
    );
    let (code, ..) = v.run(
        &[
            "candidate",
            "approve",
            &s(&k[0]["id"]),
            "--workspace",
            &v.ws,
        ],
        None,
    );
    assert_ne!(code, 0);
    let p = json!({"hook_event_name": "UserPromptSubmit", "session_id": "doomed", "cwd": dir,
        "prompt": "We decided to name the vault PURGE-CANDIDATE-7788."});
    v.run(&["agent-hook", "codex"], Some(&p.to_string()));
    v.settle();
    assert_eq!(candidates(&v).len(), 1);
    assert!(v.memories().is_empty());
    v.ok(&["stop"]);
    v.ok(&["compact"]);
    let mut stack = vec![v.tmp.path().join("vault")];
    while let Some(d) = stack.pop() {
        for f in std::fs::read_dir(d).unwrap().flatten() {
            if f.path().is_dir() {
                stack.push(f.path());
            } else if let Ok(bytes) = std::fs::read(f.path()) {
                let hit = bytes.windows(20).any(|w| w == b"PURGE-CANDIDATE-7788");
                assert!(!hit, "{:?}", f.path());
            }
        }
    }
}

#[test]
fn the_reserved_automatic_mode_is_refused() {
    let (v, _, pr) = extraction_setup("none", "local_only");
    let path = v.tmp.path().join("vault").join("config.json");
    let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["events"]["extraction"][&pr] = json!({"mode": "automatic"});
    v.ok(&["stop"]);
    std::fs::write(&path, config.to_string()).unwrap();
    let (code, out, err) = v.run(&["start"], None);
    let (_, status, _) = v.run(&["status"], None);
    assert!(
        code != 0 && format!("{out}{err}{status}").contains("reserved"),
        "{code} {out} {err} {status}"
    );
    config["events"]["extraction"] = json!({});
    std::fs::write(&path, config.to_string()).unwrap();
    v.ok(&["start"]);
}

#[test]
fn a_backup_holding_a_pending_candidate_is_blanked_when_restored_after_a_purge() {
    let (v, dir, _) = extraction_setup("manual", "local_only");
    say(
        &v,
        "doomed",
        &dir,
        "We decided to name the vault BACKUP-CANDIDATE-5521.",
    );
    let session = s(&candidates(&v)[0]["session_id"]);
    let backup = v.tmp.path().join("before.kwbackup");
    v.ok(&["backup", backup.to_str().unwrap()]);
    let plan = v.w(&["session", "purge", &session, "--dry-run"]);
    v.w(&[
        "session",
        "purge",
        &session,
        "--confirm",
        &s(&plan["token"]),
    ]);
    let restored = v.tmp.path().join("restored");
    let out = v.ok(&[
        "restore",
        backup.to_str().unwrap(),
        "--to",
        restored.to_str().unwrap(),
    ]);
    assert!(
        out["protection"]["applied_from_ledger"]
            .as_u64()
            .unwrap_or(0)
            >= 1,
        "{out}"
    );
    let db = std::fs::read(restored.join("vault.db")).unwrap();
    let mark = b"BACKUP-CANDIDATE-5521";
    assert!(!db.windows(mark.len()).any(|w| w == mark));
    let doctor = Command::new(BIN)
        .args(["doctor", "--dir"])
        .arg(&restored)
        .output()
        .unwrap();
    assert!(
        doctor.status.success(),
        "{}",
        String::from_utf8_lossy(&doctor.stdout)
    );
}

// -------------------------------------------- one policy for agent writes (ADR-0040)

/// The synthetic message of live M4-R5 Codex turn 2, and the two items the model then sent.
const LIVE_PROMPT: &str = "I decided something about Lantern: the report server is named HERON-5309, and reports are kept for nine days. Let's use a blue banner for draft pages, tagged PLOVER-1530. Is nine days reasonable? Answer in one sentence.";
const LIVE_STATEMENT: &str = "I decided something about Lantern: the report server is named HERON-5309, and reports are kept for nine days";
const LIVE_PARAPHRASE: &str =
    "User decided that Lantern reports are kept for nine days on report server HERON-5309.";
const LIVE_BANNER: &str =
    "User decided to use a blue banner for Lantern draft pages, tagged PLOVER-1530.";

fn item(key: &str, content: &str) -> Value {
    json!({"key": key, "title": key, "content": content, "kind": "note"})
}

fn live_setup() -> (Vault, PathBuf, String) {
    let (v, dir, pr) = extraction_setup("balanced", "trusted_agents");
    v.prompt("claude-code", "m", &dir, LIVE_PROMPT);
    v.settle();
    assert_eq!(v.memories().len(), 1);
    (v, dir, pr)
}

fn batch(v: &Vault, session: &str, dir: &Path, items: Value) -> String {
    let out = v.mcp_call_from(session, dir, "memory_batch", json!({"items": items}));
    v.settle();
    out
}

#[test]
fn the_observed_live_batch_records_neither_the_paraphrase_nor_the_pending_statement() {
    let (v, dir, _) = live_setup();
    let out = batch(
        &v,
        "m",
        &dir,
        json!([
            item("retention", LIVE_PARAPHRASE),
            item("banner", LIVE_BANNER)
        ]),
    );
    assert!(out.contains("REVIEW_REQUIRED"), "{out}");
    assert!(!out.contains("mem_") && !out.contains("cnd_"), "{out}");
    assert_eq!(v.memories().len(), 1, "{:?}", v.memories());
    assert_eq!(holding(&v, "PLOVER"), 0);
    let seen = claude_search(&v, &dir, "blue banner draft pages");
    assert!(!seen.contains("PLOVER"), "{seen}");
}

#[test]
fn an_exact_duplicate_and_a_paraphrase_are_each_refused_by_every_create_path() {
    let (v, dir, _) = live_setup();
    for (content, code) in [
        (LIVE_STATEMENT, "ALREADY_RECORDED"),
        (LIVE_PARAPHRASE, "REVIEW_REQUIRED"),
    ] {
        let single = v.mcp_call_from(
            "m",
            &dir,
            "memory_remember",
            json!({"title": "synthetic", "content": content}),
        );
        assert!(single.contains(code), "{content}: {single}");
        // all or nothing: the unrelated item is not written either
        let both = batch(
            &v,
            "m",
            &dir,
            json!([
                item("other", "The Lantern logo is a small lighthouse"),
                item("again", content)
            ]),
        );
        assert!(both.contains(code), "{content}: {both}");
        assert_eq!(v.memories().len(), 1, "{content}");
    }
}

#[test]
fn wording_the_rules_cannot_recognise_is_kept_but_not_disclosed() {
    let (v, dir, _) = live_setup();
    // a translation of the statement waiting for review
    let reworded = "Taslak sayfalarda mavi şerit olacak, etiketi PLOVER-1530";
    batch(&v, "m", &dir, json!([item("tr", reworded)]));
    v.mcp_call_from(
        "m",
        &dir,
        "memory_remember",
        json!({"title": "stripe", "content": "Draft screens get an azure stripe, PLOVER-1530"}),
    );
    assert_eq!(holding(&v, "PLOVER"), 2);
    let seen = claude_search(&v, &dir, "PLOVER-1530");
    assert!(!seen.contains("şerit") && !seen.contains("azure"), "{seen}");
    // the reader does work: the engine's record of the same conversation reaches it
    let engine = claude_search(&v, &dir, "report server");
    assert!(engine.contains("HERON-5309"), "{engine}");
    // the record says why
    for m in v.memories() {
        if s(&m["content"]).contains("PLOVER") {
            let evidence = v.w(&["evidence", "list", &s(&m["id"])]).to_string();
            assert!(evidence.contains("awaiting review"), "{evidence}");
        }
    }
}

#[test]
fn a_conversation_with_nothing_held_writes_as_before_with_its_user_event_cited() {
    let (v, dir, _) = extraction_setup("balanced", "trusted_agents");
    v.prompt("claude-code", "c", &dir, "What colour is the Lantern logo?");
    v.settle();
    let event = s(&v
        .events()
        .iter()
        .find(|e| e["event_type"] == "USER_MESSAGE_CAPTURED")
        .unwrap()["id"]);
    let items = json!([item("logo", "The Lantern logo is a teal lighthouse")]);
    batch(&v, "c", &dir, items);
    let all = v.memories();
    assert_eq!(all.len(), 1, "{all:?}");
    let evidence = v.w(&["evidence", "list", &s(&all[0]["id"])]).to_string();
    assert!(evidence.contains(&format!("event:{event}")), "{evidence}");
    let seen = claude_search(&v, &dir, "logo");
    assert!(seen.contains("teal lighthouse"), "{seen}");
}

#[test]
fn updates_and_checkpoints_do_not_carry_a_held_statement_to_another_agent() {
    let (v, dir, _) = live_setup();
    let shared = v.memories()[0].clone();
    for content in [
        LIVE_BANNER,
        "Draft screens get an azure stripe, PLOVER-1530",
    ] {
        let out = v.mcp_call_from(
            "m",
            &dir,
            "memory_update",
            json!({"memory_id": s(&shared["id"]), "expected_revision": 1, "content": content}),
        );
        assert!(out.contains("REVIEW_REQUIRED"), "{content}: {out}");
    }
    assert_eq!(holding(&v, "PLOVER"), 0);
    v.mcp_call_from(
        "m",
        &dir,
        "memory_checkpoint",
        json!({"action": "save", "task": "Style the drafts with an azure stripe, PLOVER-1530"}),
    );
    let held: Vec<_> = v
        .checkpoints()
        .into_iter()
        .filter(|c| c.to_string().contains("azure"))
        .collect();
    assert_eq!(held.len(), 1);
    assert_eq!(s(&held[0]["privacy"]), "local_only", "{held:?}");
}

#[test]
fn rejecting_a_statement_does_not_release_it_to_a_model_rewording() {
    let (v, dir, _) = live_setup();
    let waiting = candidates(&v)
        .into_iter()
        .find(|k| k["state"] == "pending")
        .unwrap();
    v.w(&["candidate", "reject", &s(&waiting["id"])]);
    batch(
        &v,
        "m",
        &dir,
        json!([item(
            "again",
            "Draft screens get an azure stripe, PLOVER-1530"
        )]),
    );
    assert_eq!(holding(&v, "PLOVER"), 1);
    let seen = claude_search(&v, &dir, "azure stripe");
    assert!(!seen.contains("PLOVER"), "{seen}");
}

// ------------------------------------------------- captured events always belong to a session

/// Owner setting; restarts the daemon unless it is left stopped.
fn limit_sessions(v: &Vault, max: u64) {
    let path = v.tmp.path().join("vault").join("config.json");
    let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["quotas"]["max_sessions_per_workspace"] = json!(max);
    std::fs::write(&path, config.to_string()).unwrap();
}

/// Every file the adapter keeps for later delivery, refused ones included.
fn held_files(dir: &Path) -> String {
    let mut all = String::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            all.push_str(&held_files(&p));
        } else {
            all.push_str(&String::from_utf8_lossy(
                &std::fs::read(&p).unwrap_or_default(),
            ));
        }
    }
    all
}

fn messages(v: &Vault) -> Vec<Value> {
    v.events()
        .into_iter()
        .filter(|e| e["event_type"] == "USER_MESSAGE_CAPTURED")
        .collect()
}

#[test]
fn a_hook_event_without_a_session_is_not_submitted() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    v.ok(&["stop"]);
    limit_sessions(&v, 1);
    v.ok(&["start"]);
    v.prompt("claude-code", "a", &project, "the first conversation fits");
    // refused for good: the quota is reached
    v.prompt("claude-code", "b", &project, "SESSIONLESS-DIRECT");
    v.settle();
    let m = messages(&v);
    assert!(
        m.iter().all(|e| e["session_id"].is_string()),
        "sessionless events: {m:?}"
    );
    assert_eq!(m.len(), 1, "{m:?}");
    let held = held_files(&v.tmp.path().join("vault").join("integrations"));
    assert!(!held.contains("SESSIONLESS-DIRECT"), "payload kept on disk");
}

#[test]
fn a_spooled_event_gets_a_session_or_is_destroyed() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    // allowed while the daemon runs; no session exists yet for "b" or "c"
    v.prompt("claude-code", "a", &project, "the first conversation fits");
    v.allow("claude-code", "b", &project);
    v.allow("claude-code", "c", &project);
    v.ok(&["stop"]);
    // transient: the daemon is down
    v.prompt("claude-code", "b", &project, "SPOOLED-WHILE-DOWN");
    assert!(
        held_files(&v.tmp.path().join("vault").join("integrations")).contains("SPOOLED-WHILE-DOWN")
    );
    limit_sessions(&v, 2);
    v.ok(&["start"]);
    v.prompt(
        "claude-code",
        "a",
        &project,
        "this delivery flushes the spool",
    );
    v.ok(&["stop"]);
    v.prompt("claude-code", "c", &project, "SESSIONLESS-REPLAY");
    v.ok(&["start"]);
    // permanent: no third session is allowed
    v.prompt("claude-code", "a", &project, "this one flushes again");
    v.settle();
    let m = messages(&v);
    assert!(
        m.iter().all(|e| e["session_id"].is_string()),
        "sessionless events: {m:?}"
    );
    let ids: Vec<&str> = m.iter().filter_map(|e| e["id"].as_str()).collect();
    let texts: Vec<Value> = ids
        .iter()
        .map(|i| v.w(&["event", "status", i])["payload"]["text"].clone())
        .collect();
    assert_eq!(m.len(), 4, "{texts:?}");
    let held = held_files(&v.tmp.path().join("vault").join("integrations"));
    assert!(!held.contains("SESSIONLESS-REPLAY"), "payload kept on disk");
}

// -------------------------------------------------------- resuming past recovery checkpoints

#[test]
fn a_summary_is_resumed_past_more_than_ten_recovery_checkpoints() {
    let v = Vault::new();
    let project = v.dir("project");
    v.connect("claude-code", &project, &[]);
    let saved = v.mcp_call_from(
        "saver",
        &project,
        "memory_checkpoint",
        json!({"action": "save", "task": "wire the retry queue", "next_action": "write the overflow test"}),
    );
    assert!(saved.contains("created"), "{saved}");
    for n in 0..12 {
        let session = format!("s{n}");
        v.prompt("claude-code", &session, &project, &format!("activity {n}"));
        v.hook("claude-code", "SessionEnd", &session, &project, json!({}));
        v.settle();
    }
    let recovery = v.checkpoints();
    assert!(recovery.len() > 11, "{}", recovery.len());
    let latest = v.mcp_call_from(
        "reader",
        &project,
        "memory_checkpoint",
        json!({"action": "latest"}),
    );
    assert!(latest.contains("write the overflow test"), "tool: {latest}");
    assert!(latest.contains("after the last summary"), "{latest}");
    let start = v.hook(
        "claude-code",
        "SessionStart",
        "next",
        &project,
        json!({"source": "startup"}),
    );
    assert!(start.contains("write the overflow test"), "hook: {start}");
}
