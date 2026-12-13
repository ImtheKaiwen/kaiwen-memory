//! M4 offline end-to-end: the real binary, a real daemon, a temporary SYNTHETIC vault and
//! temporary project directories. Hooks are fed hand-written payloads that follow the documented
//! stdin fields, and the MCP server is driven by the official Rust SDK client. No real client is
//! started and no real configuration or conversation is read: this proves the adapter side only.

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_kaiwen-memory");
const SECRET: &str = "LOCALONLYMARKER";

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    run_stdin(dir, args, stdin, false)
}

/// `may_exit_unread`: only for a command that is expected to finish without reading its input,
/// so that writing to it can find the pipe already closed. Everything else must consume it.
fn run_stdin(dir: &Path, args: &[&str], stdin: Option<&str>, may_exit_unread: bool) -> Out {
    let mut child = Command::new(BIN)
        .args(args)
        .arg("--dir")
        .arg(dir)
        .env_remove("KAIWEN_MEMORY_TOKEN")
        .env_remove("CLAUDE_PROJECT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    if let Err(e) = pipe.write_all(stdin.unwrap_or("").as_bytes()) {
        assert!(
            may_exit_unread && e.kind() == std::io::ErrorKind::BrokenPipe,
            "{args:?} did not take its input: {e}"
        );
    }
    drop(pipe);
    let o = child.wait_with_output().unwrap();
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

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = run(&self.dir(), &["stop"], None);
    }
}

impl Vault {
    fn new() -> Self {
        let mut v = Vault {
            tmp: TempDir::new().unwrap(),
            ws: String::new(),
        };
        v.ok(&["init"]);
        v.start();
        v.ws = s(&v.ok(&["workspace", "create", "synthetic"])["id"]);
        v
    }
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("vault dir")
    }
    fn project(&self, name: &str) -> PathBuf {
        let p = self.tmp.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn ok(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.push("--json");
        let o = run(&self.dir(), &a, None);
        assert_eq!(o.code, 0, "{args:?}\n{}\n{}", o.stdout, o.stderr);
        serde_json::from_str(o.stdout.trim()).unwrap_or(Value::Null)
    }
    fn w(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.extend(["--workspace", &self.ws]);
        self.ok(&a)
    }
    fn start(&self) {
        let o = run(&self.dir(), &["start"], None);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    }
    fn remember(&self, title: &str, content: &str, kind: &str) -> String {
        let r = self.w(&[
            "remember",
            "--title",
            title,
            "--content",
            content,
            "--kind",
            kind,
        ]);
        s(&r["memory"]["id"])
    }
    fn connect(&self, client: &str, project: &Path, extra: &[&str]) -> Out {
        let mut a = vec![
            "connect",
            client,
            "--workspace",
            &self.ws,
            "--project-dir",
            project.to_str().unwrap(),
        ];
        a.extend_from_slice(extra);
        a.push("--json");
        run(&self.dir(), &a, None)
    }
    fn hook(&self, client: &str, payload: Value) -> Out {
        let o = run(
            &self.dir(),
            &["agent-hook", client],
            Some(&payload.to_string()),
        );
        assert_eq!(o.code, 0, "a hook must never fail the client: {}", o.stderr);
        o
    }
    /// A hook of a client that was never connected: it has nothing to do and may exit without
    /// reading the payload. It must still succeed.
    fn unconnected_hook(&self, client: &str, payload: Value) {
        let o = run_stdin(
            &self.dir(),
            &["agent-hook", client],
            Some(&payload.to_string()),
            true,
        );
        assert_eq!(o.code, 0, "a hook must never fail the client: {}", o.stderr);
    }
    /// What the owner does once per conversation: see it, then allow it.
    fn allow(&self, client: &str, native: &str, project: &Path) {
        let first = payload(
            "UserPromptSubmit",
            native,
            project,
            json!({"prompt": "unseen"}),
        );
        let o = self.hook(client, first);
        assert!(
            o.stdout.contains("not capturing"),
            "{} {}",
            o.stdout,
            o.stderr
        );
        self.ok(&["consent", "allow", client, native]);
    }
    /// The decision alone, for a conversation already known here.
    fn allow_again(&self, client: &str, native: &str) {
        self.ok(&["consent", "allow", client, native]);
    }
    fn events(&self) -> Vec<Value> {
        self.w(&["event", "list", "--limit", "200"])["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn count(&self, event_type: &str) -> usize {
        self.events()
            .iter()
            .filter(|e| e["event_type"] == event_type)
            .count()
    }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn json_file(p: &Path) -> Value {
    serde_json::from_str(&read(p)).unwrap()
}

fn injected(o: &Out) -> String {
    if o.stdout.trim().is_empty() {
        return String::new();
    }
    let v: Value = serde_json::from_str(o.stdout.trim()).expect("one JSON object on stdout");
    s(&v["hookSpecificOutput"]["additionalContext"])
}

fn payload(event: &str, session: &str, cwd: &Path, extra: Value) -> Value {
    let mut p = json!({"hook_event_name": event, "session_id": session, "cwd": cwd,
        "transcript_path": "unused-and-never-opened", "permission_mode": "default"});
    p.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    p
}

type Mcp = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn mcp(v: &Vault, client: &str, project: &Path) -> Mcp {
    let mut cmd = tokio::process::Command::new(BIN);
    cmd.args(["mcp-serve", client, "--dir"])
        .arg(v.dir())
        .env_remove("CLAUDE_PROJECT_DIR")
        .current_dir(project);
    ().serve(TokioChildProcess::new(cmd).unwrap())
        .await
        .expect("MCP initialization")
}

/// The `PreToolUse` hook of one conversation announcing a call.
fn announce(
    v: &Vault,
    client: &str,
    project: &Path,
    native: &str,
    name: &str,
    args: &Value,
    id: &str,
) {
    let extra = json!({"tool_name": format!("mcp__kaiwen-memory__{name}"), "tool_input": args,
        "tool_use_id": id});
    let o = v.hook(client, payload("PreToolUse", native, project, extra));
    assert!(
        o.stdout.is_empty(),
        "never a permission decision: {}",
        o.stdout
    );
}

/// `(is_error, result as text)`.
async fn tool(m: &Mcp, name: &'static str, args: Value) -> (bool, String) {
    tool_as(m, name, args, None).await
}

/// A call carrying the client's call id in `_meta`, as Claude Code sends it.
async fn tool_as(m: &Mcp, name: &'static str, args: Value, id: Option<&str>) -> (bool, String) {
    let mut params =
        CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    if let Some(id) = id {
        params.meta = serde_json::from_value(json!({"claudecode/toolUseId": id})).unwrap();
    }
    let r = m.call_tool(params).await.expect("protocol-level success");
    let v = serde_json::to_value(&r).unwrap();
    (v["isError"] == json!(true), s(&v["content"][0]["text"]))
}

fn parsed(r: &(bool, String)) -> Value {
    assert!(!r.0, "{}", r.1);
    serde_json::from_str(&r.1).unwrap()
}

#[test]
fn install_capture_recall_handoff_and_uninstall() {
    let v = Vault::new();
    let project = v.project("proj ü");
    let decision = v.remember("Codec decision", "codec ALPHA is chosen", "decision");
    let hidden = v.remember(
        "Codec private",
        &format!("codec {SECRET} stays here"),
        "decision",
    );
    v.w(&["sharing", "label", &decision, "shareable"]);

    // existing client configuration that must survive
    let settings = project.join(".claude").join("settings.local.json");
    let mcp_json = project.join(".mcp.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let settings_before = json!({"permissions": {"allow": ["Read"]}, "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "echo mine"}]}]}});
    let mcp_before = json!({"mcpServers": {"other": {"command": "other-server"}}});
    std::fs::write(&settings, settings_before.to_string()).unwrap();
    std::fs::write(&mcp_json, mcp_before.to_string()).unwrap();

    let dry = v.connect("claude-code", &project, &["--dry-run"]);
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    assert_eq!(read(&settings), settings_before.to_string());
    assert!(!v.dir().join("integrations").exists());

    let flags = ["--share-new", "shareable"];
    let first = v.connect("claude-code", &project, &flags);
    assert_eq!(first.code, 0, "{}{}", first.stdout, first.stderr);
    let token = read(&v.dir().join("credentials").join("claude-code.token"));
    for text in [
        &first.stdout,
        &read(&settings),
        &read(&mcp_json),
        &read(&v.dir().join("integrations").join("claude-code.json")),
    ] {
        assert!(!text.contains(token.trim()), "token leaked: {text}");
    }
    let installed = json_file(&settings);
    assert_eq!(installed["permissions"], settings_before["permissions"]);
    assert_eq!(installed["hooks"]["Stop"].as_array().unwrap().len(), 2);
    assert_eq!(
        json_file(&mcp_json)["mcpServers"]["other"],
        mcp_before["mcpServers"]["other"]
    );
    let again = v.connect("claude-code", &project, &flags);
    assert_eq!(again.code, 0, "{}", again.stderr);
    let again: Value = serde_json::from_str(again.stdout.trim()).unwrap();
    assert_eq!(
        again["changes"],
        json!([]),
        "repeat install changes nothing"
    );

    let doctor = v.ok(&["integration", "doctor", "claude-code"]);
    for c in doctor["checks"].as_array().unwrap() {
        assert!(c["status"] == "ok" || c["check"] == "client runtime", "{c}");
    }

    // ---- lifecycle hooks
    v.allow("claude-code", "native-1", &project);
    let hook = |event: &str, extra: Value| {
        v.hook("claude-code", payload(event, "native-1", &project, extra))
    };
    let start = hook("SessionStart", json!({"source": "startup"}));
    let text = injected(&start);
    assert!(text.contains("codec ALPHA"), "{text} / {}", start.stderr);
    assert!(!text.contains(SECRET) && !text.contains(&hidden));
    let prompt = hook(
        "UserPromptSubmit",
        json!({"prompt": "which codec did we choose? api_key=sk-synthetic0123456789abcdefghij"}),
    );
    assert!(injected(&prompt).contains("codec ALPHA"));
    assert!(!prompt.stdout.contains(SECRET));
    hook(
        "PostToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test"}, "tool_response": {"stdout": "ok"}}),
    );
    hook(
        "Stop",
        json!({"stop_hook_active": false, "last_assistant_message": "We use codec ALPHA."}),
    );
    hook("PreCompact", json!({"trigger": "manual"}));
    assert!(injected(&hook("SessionStart", json!({"source": "compact"}))).contains("codec ALPHA"));
    hook("SessionEnd", json!({"reason": "other"}));
    for (kind, n) in [
        ("SESSION_STARTED", 1),
        ("USER_MESSAGE_CAPTURED", 1),
        ("TOOL_RESULT_CAPTURED", 1),
        ("ASSISTANT_MESSAGE_CAPTURED", 1),
        ("CONTEXT_COMPACTION_STARTED", 1),
        ("CONTEXT_COMPACTION_COMPLETED", 1),
        ("SESSION_ENDED", 1),
    ] {
        assert_eq!(v.count(kind), n, "{kind}");
    }
    assert!(
        !format!("{:?}", v.events()).contains("sk-synthetic0123456789"),
        "secrets are redacted"
    );
    // outside a connected directory nothing happens at all
    let before = v.events().len();
    let elsewhere = v.project("elsewhere");
    let o = v.hook(
        "claude-code",
        payload(
            "UserPromptSubmit",
            "n2",
            &elsewhere,
            json!({"prompt": "codec"}),
        ),
    );
    assert!(o.stdout.is_empty());
    assert_eq!(v.events().len(), before);
    v.hook("claude-code", json!("not an object"));

    // ---- MCP, both clients
    let codex = v.connect(
        "codex",
        &project,
        &["--trust", "trusted", "--share-new", "shareable"],
    );
    assert_eq!(codex.code, 0, "{}{}", codex.stdout, codex.stderr);
    assert!(
        read(&project.join(".codex").join("config.toml")).contains("[mcp_servers.kaiwen-memory]")
    );
    assert!(
        project
            .join(".agents/skills/kaiwen-memory/SKILL.md")
            .is_file()
    );

    v.allow("claude-code", "native-2", &project);
    v.allow("codex", "codex-1", &project);
    let say = |name: &str, args: &Value, id: &str| {
        announce(&v, "claude-code", &project, "native-2", name, args, id)
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let made = rt.block_on(async {
        let claude = mcp(&v, "claude-code", &project).await;
        let tools = claude.list_all_tools().await.unwrap();
        let mut names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "memory_batch", "memory_checkpoint", "memory_context", "memory_get",
                "memory_history", "memory_link", "memory_recall", "memory_remember",
                "memory_status", "memory_update"
            ]
        );
        // every read surface with the withheld record, from an allowed conversation
        for (n, (name, args)) in [
            ("memory_recall", json!({"query": "codec", "include_non_current": true})),
            ("memory_recall", json!({"query": SECRET})),
            ("memory_get", json!({"memory_id": hidden})),
            ("memory_history", json!({"memory_id": hidden})),
            ("memory_context", json!({"query": "codec", "profile": "detailed"})),
            ("memory_checkpoint", json!({"action": "latest"})),
            ("memory_status", json!({})),
            ("memory_link", json!({"kind": "related_to", "src": decision, "dst": hidden})),
            ("memory_update", json!({"memory_id": hidden, "expected_revision": 1, "content": "x"})),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("call-surface-{n}");
            say(name, &args, &id);
            let r = tool_as(&claude, name, args.clone(), Some(&id)).await;
            assert!(!r.1.contains(SECRET), "{name} {args}: {}", r.1);
        }
        // path injection and unknown arguments are refused
        let args = json!({"memory_id": "../../principals"});
        say("memory_get", &args, "call-path");
        let r = tool_as(&claude, "memory_get", args, Some("call-path")).await;
        assert!(r.0 && r.1.contains("INVALID_ARGUMENT"), "{}", r.1);
        let bad = CallToolRequestParams::new("memory_status").with_arguments(
            json!({"destination": "local"}).as_object().unwrap().clone(),
        );
        assert!(claude.call_tool(bad).await.is_err());
        assert!(claude.call_tool(CallToolRequestParams::new("shell")).await.is_err());
        // an agent cannot author a user decision
        let args = json!({"title": "t", "content": "c", "kind": "decision"});
        say("memory_remember", &args, "call-decision");
        let r = tool_as(&claude, "memory_remember", args, Some("call-decision")).await;
        assert!(r.0 && !r.1.contains("CAPTURE_NOT_AUTHORIZED"), "{}", r.1);

        let args = json!({"title": "Codec follow-up", "content": "codec ALPHA needs a fuzz test", "kind": "proposal"});
        // without a proven conversation nothing is written
        let r = tool(&claude, "memory_remember", args.clone()).await;
        assert!(r.0 && r.1.contains("CAPTURE_NOT_AUTHORIZED"), "{}", r.1);
        say("memory_remember", &args, "call-made");
        let made = parsed(&tool_as(&claude, "memory_remember", args, Some("call-made")).await);
        let made = s(&made["memory"]["id"]);
        let args = json!({"items": [
            {"key": "a", "title": "Batch base", "content": "batch base"},
            {"key": "b", "title": "Batch dependent", "content": "batch dependent", "depends_on": ["a"]}
        ]});
        say("memory_batch", &args, "call-batch");
        let batch = parsed(&tool_as(&claude, "memory_batch", args, Some("call-batch")).await);
        assert_eq!(batch["events"][0]["state"], "accepted");
        let args = json!({"action": "save",
            "task": "wire the codec", "remaining": ["fuzz test"], "next_action": "write the fuzz test",
            "decisions": [{"memory_id": decision, "revision": 1}]});
        say("memory_checkpoint", &args, "call-save");
        let saved = parsed(&tool_as(&claude, "memory_checkpoint", args, Some("call-save")).await);
        assert_eq!(saved["created"], true);
        let args = json!({"memory_id": made, "expected_revision": 9, "content": "x"});
        say("memory_update", &args, "call-stale");
        let stale = tool_as(&claude, "memory_update", args, Some("call-stale")).await;
        assert!(stale.0 && stale.1.contains("CONFLICT"), "{}", stale.1);
        claude.cancel().await.unwrap();

        let codex = mcp(&v, "codex", &project).await;
        let as_codex = |name: &'static str, args: Value, id: &'static str| {
            announce(&v, "codex", &project, "codex-1", name, &args, id);
            let codex = &codex;
            async move {
                let mut params = CallToolRequestParams::new(name)
                    .with_arguments(args.as_object().unwrap().clone());
                params.meta = serde_json::from_value(json!({"callId": id})).unwrap();
                let r = codex.call_tool(params).await.expect("protocol-level success");
                let r = serde_json::to_value(&r).unwrap();
                (r["isError"] == json!(true), s(&r["content"][0]["text"]))
            }
        };
        let found = as_codex("memory_recall", json!({"query": "codec"}), "call-codex-recall").await;
        assert!(found.1.contains(&decision) && found.1.contains(&made), "{}", found.1);
        assert!(!found.1.contains(SECRET));
        // checkpoints written by an agent are for trusted providers only
        let handoff = as_codex(
            "memory_checkpoint",
            json!({"action": "latest"}),
            "call-codex-latest",
        )
        .await;
        assert!(
            !handoff.0 && handoff.1.contains("wire the codec") && handoff.1.contains(&decision),
            "{}",
            handoff.1
        );
        assert!(!handoff.1.contains(SECRET));
        codex.cancel().await.unwrap();
        made
    });

    // ---- a changed decision reaches the next context of the other client
    v.w(&[
        "update",
        &decision,
        "--expected-revision",
        "1",
        "--content",
        "codec BETA is chosen",
    ]);
    let next = injected(&v.hook(
        "codex",
        payload(
            "UserPromptSubmit",
            "codex-1",
            &project,
            json!({"prompt": "codec"}),
        ),
    ));
    assert!(
        next.contains("codec BETA") && !next.contains("codec ALPHA is chosen"),
        "{next}"
    );
    assert!(next.contains(&made) && !next.contains(SECRET));

    // ---- daemon down: nothing is claimed as stored; events arrive after recovery
    v.allow("claude-code", "native-3", &project);
    let before = v.count("USER_MESSAGE_CAPTURED");
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    let started = Instant::now();
    let down = v.hook(
        "claude-code",
        payload(
            "UserPromptSubmit",
            "native-3",
            &project,
            json!({"prompt": "offline prompt"}),
        ),
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "hooks stay bounded"
    );
    assert!(down.stdout.is_empty());
    assert!(down.stderr.contains("not yet accepted"), "{}", down.stderr);
    let spool = v
        .dir()
        .join("integrations")
        .join("spool")
        .join("claude-code");
    assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 1);
    v.start();
    v.hook(
        "claude-code",
        payload(
            "Stop",
            "native-3",
            &project,
            json!({"last_assistant_message": "back"}),
        ),
    );
    assert_eq!(v.count("USER_MESSAGE_CAPTURED"), before + 1);
    assert_eq!(
        std::fs::read_dir(&spool)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().is_file())
            .count(),
        0
    );

    // ---- uninstall: only our entries, memory kept, credential dead
    let path = project.to_str().unwrap();
    v.ok(&["disconnect", "codex", "--project-dir", path]);
    v.ok(&["disconnect", "claude-code", "--project-dir", path]);
    assert_eq!(json_file(&settings), settings_before);
    assert_eq!(json_file(&mcp_json), mcp_before);
    assert!(!project.join(".codex/config.toml").exists());
    assert!(
        !project
            .join(".claude/skills/kaiwen-memory/SKILL.md")
            .exists()
    );
    assert!(!v.dir().join("credentials/claude-code.token").exists());
    let list = v.w(&["list"]);
    assert!(list.to_string().contains(&decision));
}

#[test]
fn unsafe_or_conflicting_configuration_stops_the_installer_without_changes() {
    let v = Vault::new();
    let project = v.project("p");
    let claude = project.join(".claude");
    std::fs::create_dir_all(&claude).unwrap();
    let settings = claude.join("settings.local.json");
    for bad in ["{ not json", "[1]", r#"{"hooks": []}"#] {
        std::fs::write(&settings, bad).unwrap();
        let o = v.connect("claude-code", &project, &[]);
        assert_ne!(o.code, 0, "{bad}");
        assert_eq!(read(&settings), bad);
        assert!(!project.join(".mcp.json").exists());
        assert!(
            !v.dir().join("integrations").exists(),
            "no principal, no profile"
        );
    }
    std::fs::remove_file(&settings).unwrap();
    let mine = json!({"mcpServers": {"kaiwen-memory": {"command": "mine"}}}).to_string();
    std::fs::write(project.join(".mcp.json"), &mine).unwrap();
    assert_ne!(v.connect("claude-code", &project, &[]).code, 0);
    assert_eq!(read(&project.join(".mcp.json")), mine);
    assert!(!settings.exists());

    // user scope writes only under the given home, and leaves the client's state file alone
    let home = v.project("home");
    let project2 = v.project("p2");
    let o = v.connect(
        "claude-code",
        &project2,
        &["--scope", "user", "--home", home.to_str().unwrap()],
    );
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(home.join(".claude/settings.json").is_file());
    assert!(!home.join(".claude.json").exists());
    assert!(!project2.join(".claude").exists());
    assert!(o.stdout.contains("claude mcp add --scope user"));

    // shared user configuration survives until the last directory is disconnected
    let project3 = v.project("p3");
    let user = ["--scope", "user", "--home", home.to_str().unwrap()];
    assert_eq!(v.connect("claude-code", &project3, &user).code, 0);
    let installed = read(&home.join(".claude/settings.json"));
    let disconnect = |project: &Path| {
        let mut a = vec!["disconnect", "claude-code", "--project-dir"];
        a.push(project.to_str().unwrap());
        a.extend(user);
        v.ok(&a)
    };
    disconnect(&project2);
    assert_eq!(read(&home.join(".claude/settings.json")), installed);
    disconnect(&project3);
    assert!(!home.join(".claude/settings.json").exists());

    // a local plugin package is generated from the same sources
    let out = v.tmp.path().join("plugin");
    v.ok(&[
        "integration",
        "package",
        "claude-code",
        "--out",
        out.to_str().unwrap(),
    ]);
    for f in [
        ".claude-plugin/plugin.json",
        "hooks/hooks.json",
        ".mcp.json",
        "skills/kaiwen-memory/SKILL.md",
    ] {
        assert!(out.join(f).is_file(), "{f}");
    }
}

#[test]
fn expired_credentials_stop_working() {
    let v = Vault::new();
    let project = v.project("p");
    let o = v.connect("claude-code", &project, &[]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let profile = json_file(&v.dir().join("integrations/claude-code.json"));
    let id = s(&profile["principal_id"]);
    let owner = read(&v.dir().join("credentials/owner.token"));
    let addr = s(&json_file(&v.dir().join("runtime.json"))["address"]);
    let c = memory_daemon::client::Client::new(addr.parse().unwrap(), Some(owner.trim().into()));
    let r = c
        .send(
            "POST",
            &format!("/v1/principals/{id}/expiry"),
            Some(&json!({"expires_in_seconds": 0})),
            &[],
        )
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.json());
    let doctor = v.ok(&["integration", "doctor", "claude-code"]);
    assert!(
        doctor["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["check"] == "credential" && c["status"] == "failed"),
        "{doctor}"
    );
    // rotation by the owner issues a working, newly limited credential
    v.ok(&["integration", "rotate", "claude-code"]);
    let doctor = v.ok(&["integration", "doctor", "claude-code"]);
    assert!(
        doctor["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["check"] == "credential" && c["status"] == "ok"),
        "{doctor}"
    );
}

#[test]
fn a_codex_plugin_needs_no_client_files_and_failed_tools_are_captured() {
    let v = Vault::new();
    let project = v.project("proj");
    let c = v.connect("codex", &project, &["--plugin"]);
    assert_eq!(c.code, 0, "{}{}", c.stdout, c.stderr);
    assert_eq!(std::fs::read_dir(&project).unwrap().count(), 0);

    let out = v.project("market");
    v.ok(&[
        "integration",
        "package",
        "codex",
        "--out",
        out.to_str().unwrap(),
    ]);
    let market = json_file(&out.join(".agents/plugins/marketplace.json"));
    assert_eq!(
        market["plugins"][0]["source"]["path"],
        "./plugins/kaiwen-memory"
    );
    let root = out.join("plugins").join("kaiwen-memory");
    let manifest = json_file(&root.join(".codex-plugin/plugin.json"));
    assert_eq!(manifest["hooks"], "./hooks/hooks.json");
    assert!(root.join("skills/kaiwen-memory/SKILL.md").is_file());
    let token = read(&v.dir().join("credentials").join("codex.token"));
    for f in [".mcp.json", "hooks/hooks.json"] {
        let text = read(&root.join(f));
        assert!(text.contains("--managed-by=kaiwen-memory") && !text.contains(token.trim()));
    }

    v.unconnected_hook(
        "claude-code",
        payload("PostToolUseFailure", "n", &project, json!({})),
    );
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    v.allow("claude-code", "n", &project);
    v.hook(
        "claude-code",
        payload(
            "PostToolUseFailure",
            "n",
            &project,
            json!({"tool_name": "Bash", "tool_input": {"command": "false"}, "error": "exit 1"}),
        ),
    );
    assert_eq!(v.count("TOOL_RESULT_CAPTURED"), 1);
}

/// The live-run defects: MCP calls made their own session, memories had no origin, a lookup
/// produced a checkpoint, and a stale summary was injected after the decision changed.
#[test]
fn concurrent_conversations_keep_their_identity_origin_and_current_handoff() {
    let v = Vault::new();
    let project = v.project("shared");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    let o = v.connect("claude-code", &project, &flags);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let settings = json_file(&project.join(".claude").join("settings.local.json"));
    // unrestricted: external tools are marked before they run
    assert!(settings["hooks"]["PreToolUse"][0]["matcher"].is_null());

    let hook = |native: &str, event: &str, extra: Value| {
        v.hook("claude-code", payload(event, native, &project, extra))
    };
    let say = |native: &str, name: &str, args: &Value, id: &str| {
        announce(&v, "claude-code", &project, native, name, args, id)
    };
    for native in ["conv-a", "conv-b", "conv-c"] {
        v.allow("claude-code", native, &project);
    }
    for (native, prompt) in [("conv-a", "prompt of A"), ("conv-b", "prompt of B")] {
        hook(native, "SessionStart", json!({"source": "startup"}));
        hook(native, "UserPromptSubmit", json!({"prompt": prompt}));
    }
    let prompted = |text: &str| {
        let e = v
            .events()
            .into_iter()
            .find(|e| e["payload"]["text"] == text)
            .unwrap_or_else(|| panic!("no event for {text}"));
        (s(&e["session_id"]), s(&e["id"]))
    };
    let (session_a, event_a) = prompted("prompt of A");
    let (session_b, event_b) = prompted("prompt of B");
    assert_ne!(session_a, session_b);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let decision = rt.block_on(async {
        let m = mcp(&v, "claude-code", &project).await;
        let remember =
            |t: &str| json!({"title": t, "content": format!("{t}: ring ALPHA"), "kind": "note"});
        let (from_a, from_b) = (remember("Queue of A"), remember("Queue of B"));
        // announced in one order, called in the other
        say("conv-a", "memory_remember", &from_a, "call-id-a");
        say("conv-b", "memory_remember", &from_b, "call-id-b");
        let mut ids = Vec::new();
        for (args, event, id) in [
            (from_b, &event_b, "call-id-b"),
            (from_a, &event_a, "call-id-a"),
        ] {
            let r = parsed(&tool_as(&m, "memory_remember", args, Some(id)).await);
            assert_eq!(r["binding"], "conversation", "{r}");
            assert_eq!(r["memory"]["verification"], "unverified");
            let evidence = &r["memory"]["evidence"][0];
            assert_eq!(evidence["kind"], "transcript", "{r}");
            assert_eq!(evidence["reference"], format!("event:{event}"), "{r}");
            ids.push(s(&r["memory"]["id"]));
        }
        let decision = ids.pop().unwrap();

        // a leftover claim of one conversation is not inherited by an identical call
        let same = json!({"action": "save", "task": "same words", "remaining": ["x"]});
        say("conv-b", "memory_checkpoint", &same, "call-leftover");
        for id in [None, Some("call-other")] {
            let r = tool_as(&m, "memory_checkpoint", same.clone(), id).await;
            assert!(r.0 && r.1.contains("CAPTURE_NOT_AUTHORIZED"), "{}", r.1);
        }
        // identical calls of two conversations are told apart by their ids only
        say("conv-a", "memory_checkpoint", &same, "call-same-a");
        let r = parsed(&tool_as(&m, "memory_checkpoint", same, Some("call-same-a")).await);
        assert_eq!(r["checkpoint"]["session_id"], session_a, "{r}");

        let save = json!({"action": "save", "task": "retry queue",
            "completed": [format!("ring ALPHA recorded in {decision}@1")],
            "next_action": "write the overflow test"});
        say("conv-a", "memory_checkpoint", &save, "call-retry");
        let r = parsed(&tool_as(&m, "memory_checkpoint", save, Some("call-retry")).await);
        assert_eq!(r["checkpoint"]["session_id"], session_a, "{r}");
        assert_eq!(r["checkpoint"]["trigger"], "agent", "{r}");
        assert_eq!(
            r["checkpoint"]["references"][0]["memory_id"], decision,
            "{r}"
        );

        let lookup =
            json!({"action": "save", "task": "answered a question", "completed": ["looked it up"]});
        say("conv-a", "memory_checkpoint", &lookup, "call-lookup");
        let r = tool_as(&m, "memory_checkpoint", lookup, Some("call-lookup")).await;
        assert!(r.0 && r.1.contains("CHECKPOINT_NOT_WARRANTED"), "{}", r.1);

        let latest = json!({"action": "latest"});
        say("conv-b", "memory_checkpoint", &latest, "call-latest");
        let r = parsed(&tool_as(&m, "memory_checkpoint", latest, Some("call-latest")).await);
        assert_eq!(r["freshness"], "current", "{r}");
        let receipt = v.w(&["context", "receipt", &s(&r["context_id"])]);
        assert_eq!(receipt["session_id"], session_b, "{receipt}");
        assert_eq!(receipt["profile"], "handoff", "{receipt}");
        assert!(!receipt.to_string().contains("ALPHA"), "{receipt}");
        m.cancel().await.unwrap();
        decision
    });

    v.w(&[
        "update",
        &decision,
        "--expected-revision",
        "1",
        "--content",
        "linked list BETA",
    ]);
    let start = injected(&hook(
        "conv-c",
        "SessionStart",
        json!({"source": "startup"}),
    ));
    assert!(start.contains("linked list BETA"), "{start}");
    assert!(!start.contains("ring ALPHA recorded"), "{start}");
    assert!(!start.contains("write the overflow test"), "{start}");
}

/// The incident: a background session of a trusted directory had its connector results stored.
#[test]
fn a_session_the_owner_did_not_allow_leaves_no_content_anywhere() {
    const PRIVATE: &str = "SYNTHETICPRIVATEMARKER";
    let v = Vault::new();
    let project = v.project("p");
    let o = v.connect(
        "codex",
        &project,
        &[
            "--experimental-transcripts",
            "--transcript-root",
            project.to_str().unwrap(),
        ],
    );
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let connector = json!({"tool_name": "mcp__codex_apps__mail_search",
        "tool_input": {"q": PRIVATE}, "tool_use_id": "call-mail",
        "tool_response": {"nested": [{"body": PRIVATE.repeat(5000)}]}});
    let background =
        |event: &str, extra: Value| v.hook("codex", payload(event, "background", &project, extra));
    let files = |v: &Vault| {
        let mut stack = vec![v.dir()];
        while let Some(d) = stack.pop() {
            for p in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(bytes) = std::fs::read(&p) {
                    assert!(
                        !bytes
                            .windows(PRIVATE.len())
                            .any(|w| w == PRIVATE.as_bytes()),
                        "content in {}",
                        p.display()
                    );
                }
            }
        }
    };
    let drive = || {
        background("PostToolUse", connector.clone());
        background(
            "PreToolUse",
            json!({"tool_name": "mcp__kaiwen-memory__memory_recall",
            "tool_input": {"query": PRIVATE}, "tool_use_id": "call-recall"}),
        );
        background("Stop", json!({"last_assistant_message": PRIVATE}));
        background("PreCompact", json!({"trigger": "auto"}));
        background("SessionEnd", json!({"reason": "other"}));
    };
    // daemon up, then down (nothing may wait in the spool either)
    drive();
    assert_eq!(v.events().len(), 0);
    files(&v);
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    drive();
    files(&v);
    v.start();
    assert_eq!(v.events().len(), 0);

    // an allowed conversation: connector and shell results are metadata only by default,
    // and a subagent's events are not the allowed conversation
    v.allow("codex", "chat", &project);
    let mut own = connector.clone();
    own["tool_use_id"] = json!("call-own");
    v.hook(
        "codex",
        payload("PostToolUse", "chat", &project, own.clone()),
    );
    own["agent_id"] = json!("sub-1");
    v.hook("codex", payload("PostToolUse", "chat", &project, own));
    assert_eq!(v.count("TOOL_RESULT_CAPTURED"), 1);
    let event = v.events().pop().unwrap();
    assert_eq!(event["payload"]["content"], "not captured", "{event}");
    files(&v);

    // content only for a tool named exactly
    let allow_one = ["--capture-tool-content", "mcp__synthetic__read"];
    assert_eq!(v.connect("codex", &project, &allow_one).code, 0);
    for (tool, text) in [
        ("mcp__synthetic__read", "KEPT"),
        ("mcp__synthetic__read2", PRIVATE),
    ] {
        let extra = json!({"tool_name": tool, "tool_input": {}, "tool_response": text});
        v.hook("codex", payload("PostToolUse", "chat", &project, extra));
    }
    assert!(format!("{:?}", v.events()).contains("KEPT"));
    files(&v);
}

/// Independent review C1: sharing the client credential and the trusted directory is not access.
#[test]
fn memory_is_read_only_by_conversations_the_owner_allowed_to_read() {
    let v = Vault::new();
    let project = v.project("p");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    assert_eq!(v.connect("claude-code", &project, &flags).code, 0);
    let record = v.remember("Codec", "codec MARKER-READ is chosen", "decision");
    v.w(&["sharing", "label", &record, "shareable"]);
    let reads = [
        ("memory_recall", json!({"query": "codec"})),
        ("memory_get", json!({"memory_id": record})),
        ("memory_history", json!({"memory_id": record})),
        ("memory_checkpoint", json!({"action": "latest"})),
        ("memory_context", json!({"query": "codec"})),
        ("memory_status", json!({})),
    ];
    let rt = tokio::runtime::Runtime::new().unwrap();
    let attempt = |native: &str, tag: &str| {
        rt.block_on(async {
            let m = mcp(&v, "claude-code", &project).await;
            let mut out = Vec::new();
            for (n, (name, args)) in reads.iter().enumerate() {
                let id = format!("call-{tag}-{n}");
                announce(&v, "claude-code", &project, native, name, args, &id);
                out.push((*name, tool_as(&m, name, args.clone(), Some(&id)).await));
            }
            m.cancel().await.unwrap();
            out
        })
    };
    // a background conversation nobody allowed
    for (name, (error, text)) in attempt("background", "bg") {
        assert!(
            !text.contains("MARKER-READ") && !text.contains(&v.ws),
            "{name}: {text}"
        );
        assert_eq!(error, name != "memory_status", "{name}: {text}");
    }
    let start = v.hook(
        "claude-code",
        payload(
            "SessionStart",
            "background",
            &project,
            json!({"source": "startup"}),
        ),
    );
    assert!(injected(&start).is_empty(), "{}", start.stdout);

    // read-only: memory is returned, nothing is stored or written
    v.hook(
        "claude-code",
        payload(
            "UserPromptSubmit",
            "reader",
            &project,
            json!({"prompt": "x"}),
        ),
    );
    v.ok(&["consent", "allow", "claude-code", "reader", "--read-only"]);
    let got = attempt("reader", "ro");
    assert!(got[0].1.1.contains("MARKER-READ"), "{}", got[0].1.1);
    assert!(
        got[4].1.1.contains("CAPTURE_NOT_AUTHORIZED"),
        "{}",
        got[4].1.1
    );
    v.hook(
        "claude-code",
        payload(
            "UserPromptSubmit",
            "reader",
            &project,
            json!({"prompt": "keep me out"}),
        ),
    );
    v.hook(
        "claude-code",
        payload(
            "Stop",
            "reader",
            &project,
            json!({"last_assistant_message": "me too"}),
        ),
    );
    assert_eq!(v.events().len(), 0);

    // capture-only: nothing is given out
    v.ok(&[
        "consent",
        "allow",
        "claude-code",
        "reader",
        "--capture-only",
    ]);
    for (name, (error, text)) in attempt("reader", "co") {
        assert!(!text.contains("MARKER-READ"), "{name}: {text}");
        assert!(error || name == "memory_status", "{name}: {text}");
    }
    // revoked: nothing
    v.ok(&["consent", "revoke", "claude-code", "reader"]);
    for (name, (error, text)) in attempt("reader", "gone") {
        assert_eq!(error, name != "memory_status", "{name}: {text}");
    }
}

/// Independent review C4: a new authorization does not revive what an earlier one queued.
#[test]
fn events_queued_before_a_revoke_are_not_delivered_after_a_new_allow() {
    let v = Vault::new();
    let project = v.project("p");
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    v.allow("claude-code", "c", &project);
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    let say = |text: &str| {
        v.hook(
            "claude-code",
            payload("UserPromptSubmit", "c", &project, json!({"prompt": text})),
        )
    };
    say("QUEUED-OLD");
    let spool = v.dir().join("integrations/spool/claude-code");
    let queued: Vec<_> = std::fs::read_dir(&spool)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(queued.len(), 1);
    let kept = std::fs::read(&queued[0]).unwrap();
    // without the daemon the vault cannot confirm it, but here it counts at once
    let r = run(&v.dir(), &["consent", "revoke", "claude-code", "c"], None);
    assert!(
        r.code != 0 && r.stderr.contains("did not confirm"),
        "{}",
        r.stderr
    );
    assert!(!queued[0].exists());
    say("while revoked");
    // and nothing is allowed that the vault did not record
    assert_ne!(
        run(&v.dir(), &["consent", "allow", "claude-code", "c"], None).code,
        0
    );
    v.start();
    v.ok(&["consent", "allow", "claude-code", "c"]);
    // even if the file survived the revoke (or was written by a hook racing it)
    std::fs::write(&queued[0], kept).unwrap();
    say("fresh");
    let all = format!("{:?}", v.events());
    assert!(all.contains("fresh"), "{all}");
    assert!(
        !all.contains("QUEUED-OLD") && !all.contains("while revoked"),
        "{all}"
    );
}

/// Independent review C5: a reply that repeats a connector result must not be stored.
#[test]
fn replies_and_writes_after_external_content_are_not_stored() {
    const PLANTED: &str = "SYNTHETIC-CONNECTOR-VALUE-7731";
    let v = Vault::new();
    let project = v.project("p");
    assert_eq!(
        v.connect("claude-code", &project, &["--trust", "trusted"])
            .code,
        0
    );
    let hook = |native: &str, event: &str, extra: Value| {
        v.hook("claude-code", payload(event, native, &project, extra))
    };
    let result =
        json!({"tool_name": "mcp__mail__search", "tool_input": {}, "tool_response": PLANTED});
    // `early` used the connector before it was allowed; `sub` through a subagent
    hook("early", "PostToolUse", result.clone());
    for native in ["early", "main", "sub", "clean"] {
        v.allow("claude-code", native, &project);
    }
    hook("main", "PostToolUse", result.clone());
    let mut by_subagent = result.clone();
    by_subagent["agent_id"] = json!("a-1");
    hook("sub", "PostToolUse", by_subagent);
    let rt = tokio::runtime::Runtime::new().unwrap();
    for native in ["early", "main", "sub"] {
        hook(
            native,
            "Stop",
            json!({"last_assistant_message": format!("it says {PLANTED}")}),
        );
        rt.block_on(async {
            let m = mcp(&v, "claude-code", &project).await;
            let args = json!({"title": "note", "content": PLANTED});
            let id = format!("call-ext-{native}");
            announce(
                &v,
                "claude-code",
                &project,
                native,
                "memory_remember",
                &args,
                &id,
            );
            let r = tool_as(&m, "memory_remember", args, Some(&id)).await;
            assert!(r.0 && r.1.contains("CAPTURE_NOT_AUTHORIZED"), "{}", r.1);
            m.cancel().await.unwrap();
        });
    }
    hook(
        "clean",
        "Stop",
        json!({"last_assistant_message": "an ordinary reply"}),
    );
    let events = format!("{:?}", v.events());
    assert!(!events.contains(PLANTED), "{events}");
    assert!(events.contains("an ordinary reply"), "{events}");
    let listed = v.w(&["list"]).to_string();
    assert!(!listed.contains(PLANTED), "{listed}");
}

/// ADR-0033, partial: a purged conversation cannot be allowed or captured again.
#[test]
fn a_purged_conversation_cannot_be_re_ingested() {
    let v = Vault::new();
    let project = v.project("p");
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    v.allow("claude-code", "doomed", &project);
    let prompt = |text: &str| {
        v.hook(
            "claude-code",
            payload(
                "UserPromptSubmit",
                "doomed",
                &project,
                json!({"prompt": text}),
            ),
        )
    };
    prompt("PURGE-ME");
    let session = s(&v.events()[0]["session_id"]);
    let plan = v.w(&["session", "purge", &session, "--dry-run"]);
    v.w(&[
        "session",
        "purge",
        &session,
        "--confirm",
        &s(&plan["token"]),
    ]);
    let o = prompt("PURGE-ME");
    // a purged conversation is ignored outright: not even the hint to allow it
    assert!(!o.stdout.contains("consent allow"), "{}", o.stdout);
    let again = run(
        &v.dir(),
        &["consent", "allow", "claude-code", "doomed"],
        None,
    );
    assert_ne!(again.code, 0, "{}", again.stdout);
    assert!(!format!("{:?}", v.events()).contains("PURGE-ME"));
}

/// M4-R4 B3: a purge made straight against the API, with no client-side step, still prevents the
/// conversation from coming back: queued events, a lost client state and a daemon restart included.
#[test]
fn a_purge_through_the_api_alone_blocks_the_conversation_for_good() {
    let v = Vault::new();
    let project = v.project("p");
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    v.allow("claude-code", "api", &project);
    let say = |text: &str| {
        v.hook(
            "claude-code",
            payload("UserPromptSubmit", "api", &project, json!({"prompt": text})),
        )
    };
    say("APIPURGE-first");
    let session = s(&v.events()[0]["session_id"]);
    // an event waiting in the spool while the daemon is down
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    say("APIPURGE-queued");
    v.start();
    let owner = read(&v.dir().join("credentials/owner.token"));
    let addr = s(&json_file(&v.dir().join("runtime.json"))["address"]);
    let c = memory_daemon::client::Client::new(addr.parse().unwrap(), Some(owner.trim().into()));
    let path = format!("/v1/workspaces/{}/sessions/{session}/purge", v.ws);
    let post = |body: Value| {
        c.send("POST", &path, Some(&body), &[])
            .map(|r| serde_json::from_slice::<Value>(&r.body).unwrap())
    };
    // neither a plan-less purge nor an invented token is accepted
    for body in [json!({}), json!({"confirm": "0123"})] {
        let refused = format!("{:?}", post(body));
        assert!(
            refused.contains("confirm") || refused.contains("STALE_PLAN"),
            "{refused}"
        );
    }
    let plan = post(json!({"dry_run": true})).unwrap();
    post(json!({"confirm": plan["token"]})).unwrap();

    // the queued event is refused and destroyed, not kept for inspection
    say("APIPURGE-after");
    let spool = v.dir().join("integrations/spool/claude-code");
    let left: String = walk(&spool).iter().map(|p| read(p)).collect();
    assert!(!left.contains("APIPURGE"), "{left}");
    // even with the client state gone and the conversation allowed again locally
    let sessions = v.dir().join("integrations/sessions/claude-code");
    for p in walk(&sessions) {
        if p.extension().is_some_and(|x| x == "json") {
            let _ = std::fs::remove_file(p);
        }
    }
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    v.start();
    say("APIPURGE-reallow");
    let _ = run(&v.dir(), &["consent", "allow", "claude-code", "api"], None);
    say("APIPURGE-again");
    let payloads: Vec<Value> = v.events().iter().map(|e| e["payload"].clone()).collect();
    assert!(
        !format!("{payloads:?}").contains("APIPURGE"),
        "{payloads:?}"
    );
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = p.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// M4 preflight: after a purge and compaction nothing under the vault directory, which holds the
/// database, the adapter state, the spool and the logs, still contains the captured text.
#[test]
fn after_purge_and_compaction_no_managed_file_holds_the_text() {
    let v = Vault::new();
    let project = v.project("p");
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    v.allow("claude-code", "swept", &project);
    let say = |text: &str| {
        v.hook(
            "claude-code",
            payload(
                "UserPromptSubmit",
                "swept",
                &project,
                json!({"prompt": text}),
            ),
        )
    };
    say("ZZRESIDUE-stored");
    let session = s(&v.events()[0]["session_id"]);
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    say("ZZRESIDUE-queued");
    // as a writer killed between writing and renaming leaves it
    let leftover = v
        .dir()
        .join("integrations/spool/claude-code/.kaiwen-tmp-killed");
    std::fs::write(&leftover, "ZZRESIDUE-temporary").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&leftover)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    v.start();
    let plan = v.w(&["session", "purge", &session, "--dry-run"]);
    v.w(&[
        "session",
        "purge",
        &session,
        "--confirm",
        &s(&plan["token"]),
    ]);
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    assert_eq!(run(&v.dir(), &["compact"], None).code, 0);
    let (mut scanned, mut holding) = (0, Vec::new());
    for path in walk(&v.dir()) {
        if path.extension().is_some_and(|x| x == "lock") {
            continue;
        }
        let bytes =
            std::fs::read(&path).unwrap_or_else(|e| panic!("not scanned: {}: {e}", path.display()));
        scanned += 1;
        if bytes.windows(9).any(|w| w == b"ZZRESIDUE") {
            holding.push(path);
        }
    }
    assert!(scanned > 3 && holding.is_empty(), "{scanned} {holding:?}");
}

/// M4 preflight: a session that recorded no conversation (as before migration 7). The command
/// line takes the identity from the adapter's own state, so it stays blocked when that is lost.
#[test]
fn purging_a_session_without_a_recorded_conversation_still_blocks_it_through_the_cli() {
    let v = Vault::new();
    let project = v.project("p");
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    v.allow("claude-code", "legacy", &project);
    // created by the adapter's own principal, without a conversation, as older versions did
    let layout = memory_agent::Layout::new(v.dir(), memory_agent::ClientKind::ClaudeCode);
    let token = read(&layout.token());
    let addr = s(&json_file(&v.dir().join("runtime.json"))["address"]);
    let api = memory_daemon::client::Client::new(addr.parse().unwrap(), Some(token.trim().into()));
    let body = json!({"client_type": "claude-code"});
    let path = format!("/v1/workspaces/{}/sessions", v.ws);
    let created = api.send("POST", &path, Some(&body), &[]).unwrap();
    let session = s(&serde_json::from_slice::<Value>(&created.body).unwrap()["id"]);
    let code = memory_agent::consent::key(&v.ws, "legacy");
    let sessions = v.dir().join("integrations/sessions/claude-code");
    let state = sessions.join(format!("{code}.json"));
    std::fs::write(&state, json!({"session_id": session}).to_string()).unwrap();
    let say = |text: &str| {
        v.hook(
            "claude-code",
            payload(
                "UserPromptSubmit",
                "legacy",
                &project,
                json!({"prompt": text}),
            ),
        )
    };
    say("LEGACY-before");
    assert_eq!(s(&v.events()[0]["session_id"]), session);
    let plan = v.w(&["session", "purge", &session, "--dry-run"]);
    assert_eq!(plan["unidentified_sessions"], json!([]), "{plan}");
    v.w(&[
        "session",
        "purge",
        &session,
        "--confirm",
        &s(&plan["token"]),
    ]);
    // the adapter loses everything it knew about the conversation, including the local block
    for p in walk(&sessions) {
        if p.extension().is_some_and(|x| x == "json") {
            std::fs::remove_file(p).unwrap();
        }
    }
    say("LEGACY-again");
    let _ = run(
        &v.dir(),
        &["consent", "allow", "claude-code", "legacy"],
        None,
    );
    say("LEGACY-after");
    let payloads: Vec<Value> = v.events().iter().map(|e| e["payload"].clone()).collect();
    assert!(!format!("{payloads:?}").contains("LEGACY"), "{payloads:?}");
}

/// K6 (adapter level): a conversation that may only read, or was never allowed, cannot write
/// through any MCP write tool, and nothing reaches the vault. The read side also carries the
/// dependency review status of ADR-0038 to the client.
#[test]
fn write_tools_are_refused_without_write_permission_and_store_nothing() {
    let v = Vault::new();
    let project = v.project("proj");
    assert_eq!(v.connect("claude-code", &project, &[]).code, 0);
    let record = v.remember("codec decision", "codec MARKER-ONE", "note");
    let dependent = v.remember("codec plan", "rests on the codec", "note");
    v.w(&[
        "relation",
        "add",
        "--kind",
        "depends_on",
        "--from",
        &dependent,
        "--to",
        &record,
    ]);
    v.w(&["sharing", "label", &record, "shareable"]);
    v.w(&["sharing", "label", &dependent, "shareable"]);
    v.hook(
        "claude-code",
        payload(
            "UserPromptSubmit",
            "reader",
            &project,
            json!({"prompt": "x"}),
        ),
    );
    v.ok(&["consent", "allow", "claude-code", "reader", "--read-only"]);
    let writes = [
        (
            "memory_remember",
            json!({"title": "t", "content": "UNAUTHORIZED"}),
        ),
        (
            "memory_update",
            json!({"memory_id": record, "expected_revision": 1, "content": "UNAUTHORIZED"}),
        ),
        (
            "memory_link",
            json!({"kind": "depends_on", "src": record, "dst": dependent}),
        ),
        (
            "memory_batch",
            json!({"items": [{"key": "a", "title": "t", "content": "UNAUTHORIZED"}]}),
        ),
        (
            "memory_checkpoint",
            json!({"action": "save", "task": "UNAUTHORIZED"}),
        ),
    ];
    let before = v.w(&["list"]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let m = mcp(&v, "claude-code", &project).await;
        for (native, tag) in [("reader", "ro"), ("never-allowed", "no")] {
            for (n, (name, args)) in writes.iter().enumerate() {
                let id = format!("call-{tag}-{n}");
                announce(&v, "claude-code", &project, native, name, args, &id);
                let (error, text) = tool_as(&m, name, args.clone(), Some(&id)).await;
                assert!(
                    error && text.contains("CAPTURE_NOT_AUTHORIZED"),
                    "{native} {name}: {text}"
                );
            }
        }
        // a call that no hook announced is refused as well
        let (error, text) = tool(&m, "memory_remember", writes[0].1.clone()).await;
        assert!(error && text.contains("CAPTURE_NOT_AUTHORIZED"), "{text}");
        m.cancel().await.unwrap();
    });
    assert_eq!(v.w(&["list"]), before);
    assert_eq!(v.events().len(), 0);

    // the owner changes the decision; the read-only conversation is told what awaits review
    v.w(&[
        "update",
        &record,
        "--expected-revision",
        "1",
        "--content",
        "codec MARKER-TWO",
    ]);
    rt.block_on(async {
        let m = mcp(&v, "claude-code", &project).await;
        let args = json!({"memory_id": record});
        announce(
            &v,
            "claude-code",
            &project,
            "reader",
            "memory_get",
            &args,
            "call-get",
        );
        let got = parsed(&tool_as(&m, "memory_get", args, Some("call-get")).await);
        assert_eq!(got["dependency_review"]["needs_review_count"], 1, "{got}");
        assert_eq!(
            got["dependency_review"]["dependents"][0]["memory_id"],
            json!(dependent)
        );
        m.cancel().await.unwrap();
    });
}

#[test]
fn the_resources_command_is_advice_only_and_reports_unknowns_as_unknown() {
    let tmp = TempDir::new().unwrap();
    let o = run(
        tmp.path(),
        &["resources", "--json", "--model-package-mb", "700"],
        None,
    );
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let v: Value = serde_json::from_str(o.stdout.trim()).unwrap();
    assert_eq!(v["advice_only"], json!(true));
    assert_eq!(v["recommendation"]["applied"], json!(false));
    // what no probe measures is never guessed; power is reported only where the platform
    // measures it (WP-02 platform probes: a bool or unknown, never a default)
    assert!(v["probes"]["gpu_vram_mb"].is_null() && v["probes"]["simd"].is_null());
    assert!(v["probes"]["on_battery"].is_null() || v["probes"]["on_battery"].is_boolean());
    // an unmeasured runtime memory is never "fits"
    assert_eq!(v["model_fit"]["fits"], json!(false));
    assert!(o.stdout.contains("MODEL_RAM_NOT_MEASURED"), "{}", o.stdout);
    let bad = run(tmp.path(), &["resources", "--model-ram-mb", "x"], None);
    assert_ne!(bad.code, 0);
    // no vault was created or touched
    assert!(std::fs::read_dir(tmp.path()).unwrap().next().is_none());
}

/// ADR-0052 Part B: a synthetic adapter (the real MCP server through the official client), the
/// real binary and a real local daemon. No live model. Covers a repeated request, a restart of
/// the daemon between attempts, the same id with another payload, identical content under
/// different ids, a new authorization, another conversation, a damaged journal and a vanished one.
#[test]
fn operation_ids_hold_end_to_end_against_the_real_daemon() {
    let v = Vault::new();
    let project = v.project("p");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    assert_eq!(v.connect("claude-code", &project, &flags).code, 0);
    v.allow("claude-code", "c", &project);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let stored = |marker: &str| {
        v.w(&["list", "--limit", "200"])["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["content"].as_str().is_some_and(|c| c.contains(marker)))
            .count()
    };
    let attempt = |native: &str, args: Value, id: &str| {
        rt.block_on(async {
            let m = mcp(&v, "claude-code", &project).await;
            announce(
                &v,
                "claude-code",
                &project,
                native,
                "memory_remember",
                &args,
                id,
            );
            let r = tool_as(&m, "memory_remember", args, Some(id)).await;
            m.cancel().await.unwrap();
            r
        })
    };
    let req = |marker: &str, op: &str| json!({"title": "synthetic decision", "content": format!("content {marker}"), "operation_id": op});

    // 1. a request and its identical retry: one stored event, both answered
    let a = attempt("c", req("MARK-A", "op-e2e-1"), "toolu-e2e-call-1");
    assert!(!a.0, "{}", a.1);
    let a2 = attempt("c", req("MARK-A", "op-e2e-1"), "toolu-e2e-call-2");
    assert!(!a2.0, "{}", a2.1);
    assert_eq!(
        stored("MARK-A"),
        1,
        "the retry must not store a second time"
    );

    // 2. the daemon restarts between attempts: still one
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    v.start();
    let a3 = attempt("c", req("MARK-A", "op-e2e-1"), "toolu-e2e-call-3");
    assert!(!a3.0, "{}", a3.1);
    assert_eq!(
        stored("MARK-A"),
        1,
        "a restart must not make the retry a new write"
    );

    // 3. the same id with another payload is refused before anything is sent
    let b = attempt("c", req("MARK-B", "op-e2e-1"), "toolu-e2e-call-4");
    assert!(b.0 && b.1.contains("OPERATION_ID_CONFLICT"), "{}", b.1);
    assert_eq!(stored("MARK-B"), 0);

    // 4. identical content under two different ids is two logical writes
    let c1 = attempt("c", req("MARK-C", "op-e2e-c1"), "toolu-e2e-call-5");
    let c2 = attempt("c", req("MARK-C", "op-e2e-c2"), "toolu-e2e-call-6");
    assert!(!c1.0 && !c2.0, "{} {}", c1.1, c2.1);
    assert_eq!(stored("MARK-C"), 2, "different ids are different writes");

    // 5. another conversation may not reuse the id
    v.allow("claude-code", "d", &project);
    let d = attempt("d", req("MARK-A", "op-e2e-1"), "toolu-e2e-call-7");
    assert!(
        d.0 && d.1.contains("OPERATION_ID_OTHER_CONVERSATION"),
        "{}",
        d.1
    );
    assert_eq!(stored("MARK-A"), 1);

    // 6. revoke and allow again: the old id never becomes a new write
    v.ok(&["consent", "revoke", "claude-code", "c"]);
    v.allow("claude-code", "c", &project);
    let e = attempt("c", req("MARK-A", "op-e2e-1"), "toolu-e2e-call-8");
    assert!(
        e.0 && e.1.contains("OPERATION_ID_EARLIER_AUTHORIZATION"),
        "{}",
        e.1
    );
    assert_eq!(stored("MARK-A"), 1);

    // 7. the owner can see the operations, without content or ids
    let listed = v.ok(&["consent", "operations", "claude-code"]);
    let text = listed.to_string();
    assert!(
        !text.contains("op-e2e-1") && !text.contains("MARK-"),
        "{text}"
    );
    assert!(
        listed["operations"].as_array().unwrap().len() >= 3,
        "{text}"
    );

    // 8. a damaged journal stops every write; it is not repaired
    let journal = v
        .dir()
        .join("integrations/journal/claude-code/operations.json");
    let good = std::fs::read(&journal).unwrap();
    std::fs::write(&journal, b"{ damaged").unwrap();
    let f = attempt("c", req("MARK-F", "op-e2e-f"), "toolu-e2e-call-9");
    assert!(
        f.0 && f.1.contains("OPERATION_JOURNAL_UNAVAILABLE"),
        "{}",
        f.1
    );
    assert_eq!(stored("MARK-F"), 0);
    assert_eq!(std::fs::read(&journal).unwrap(), b"{ damaged");
    let plain = attempt(
        "c",
        json!({"title": "synthetic", "content": "content MARK-G"}),
        "toolu-e2e-call-10",
    );
    assert!(
        plain.0 && plain.1.contains("OPERATION_JOURNAL_UNAVAILABLE"),
        "a write without an id needs its record too: {}",
        plain.1
    );
    assert_eq!(stored("MARK-G"), 0);

    // 9. a vanished journal is not an empty one
    std::fs::remove_file(&journal).unwrap();
    let g = attempt("c", req("MARK-H", "op-e2e-h"), "toolu-e2e-call-11");
    assert!(
        g.0 && g.1.contains("OPERATION_JOURNAL_UNAVAILABLE"),
        "{}",
        g.1
    );
    assert_eq!(stored("MARK-H"), 0);
    // restoring the journal restores the identities
    std::fs::write(&journal, good).unwrap();
    let h = attempt("c", req("MARK-I", "op-e2e-i"), "toolu-e2e-call-12");
    assert!(!h.0, "{}", h.1);
    assert_eq!(stored("MARK-I"), 1);
}

/// A forwarding proxy in front of the real daemon that can drop the RESPONSE of a request after the
/// daemon has handled it: the core of the unknown-outcome case. Loopback only, test only.
struct LossyProxy {
    address: String,
    target: std::sync::Arc<std::sync::Mutex<String>>,
    drop_next: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Only a request whose first line contains this text loses its response.
    drop_when: std::sync::Arc<std::sync::Mutex<String>>,
}

fn read_http(s: &mut std::net::TcpStream) -> Vec<u8> {
    use std::io::Read;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| {
                    l.strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            if buf.len() >= end + 4 + len {
                return buf;
            }
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return buf,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

impl LossyProxy {
    fn start(real: &str) -> LossyProxy {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let target = std::sync::Arc::new(std::sync::Mutex::new(real.to_string()));
        let drop_next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let drop_when = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let (t, d, w) = (target.clone(), drop_next.clone(), drop_when.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut client) = stream else { continue };
                let (t, d, w) = (t.clone(), d.clone(), w.clone());
                // one thread per connection, and no read waits forever: a probe that connects and
                // says nothing must not stall everything behind it
                std::thread::spawn(move || {
                    let timeout = Some(std::time::Duration::from_secs(5));
                    let _ = client.set_read_timeout(timeout);
                    let request = read_http(&mut client);
                    if request.is_empty() {
                        return;
                    }
                    let upstream = t.lock().unwrap().clone();
                    let Ok(mut daemon) = std::net::TcpStream::connect(&upstream) else {
                        return; // the client sees a closed connection: nothing was handled
                    };
                    let _ = daemon.set_read_timeout(timeout);
                    // the daemon refuses a Host header that is not its own address
                    let request = {
                        let text = String::from_utf8_lossy(&request).to_string();
                        let rewritten: Vec<String> = text
                            .split("\r\n")
                            .map(|l| {
                                if l.to_ascii_lowercase().starts_with("host:") {
                                    format!("Host: {upstream}")
                                } else {
                                    l.to_string()
                                }
                            })
                            .collect();
                        rewritten.join("\r\n").into_bytes()
                    };
                    if daemon.write_all(&request).is_err() {
                        return;
                    }
                    let response = read_http(&mut daemon);
                    let first_line = String::from_utf8_lossy(&request)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    let wanted = w.lock().unwrap().clone();
                    let lose = first_line.contains(&wanted)
                        && d.try_update(
                            std::sync::atomic::Ordering::SeqCst,
                            std::sync::atomic::Ordering::SeqCst,
                            |n| n.checked_sub(1),
                        )
                        .is_ok();
                    if !lose {
                        let _ = client.write_all(&response);
                    }
                });
            }
        });
        LossyProxy {
            address,
            target,
            drop_next,
            drop_when,
        }
    }
    fn lose_next_response(&self, path_contains: &str) {
        *self.drop_when.lock().unwrap() = path_contains.to_string();
        self.drop_next.store(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The unknown-outcome and interrupted-dispatch cases of ADR-0052 B, against the real daemon:
/// the daemon handles a request and the answer is lost; a batch is retried; the daemon is down
/// when the first attempt is made and up for the retry. The retry is never a second write.
#[test]
fn a_lost_response_a_retried_batch_and_a_down_daemon_never_double_write() {
    let v = Vault::new();
    let project = v.project("p");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    assert_eq!(v.connect("claude-code", &project, &flags).code, 0);
    v.allow("claude-code", "c", &project);
    let runtime = v.dir().join("runtime.json");
    let real_address = |p: &std::path::Path| {
        serde_json::from_str::<Value>(&std::fs::read_to_string(p).unwrap()).unwrap()["address"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let proxy = LossyProxy::start(&real_address(&runtime));
    let point_at_proxy = |proxy: &LossyProxy| {
        let mut r: Value =
            serde_json::from_str(&std::fs::read_to_string(&runtime).unwrap()).unwrap();
        *proxy.target.lock().unwrap() = real_address(&runtime);
        r["address"] = json!(proxy.address);
        std::fs::write(&runtime, r.to_string()).unwrap();
    };
    point_at_proxy(&proxy);
    // whatever happens, the daemon must stay reachable at its own address for the clean-up
    struct Restore(std::path::PathBuf, std::sync::Arc<std::sync::Mutex<String>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Ok(t) = std::fs::read_to_string(&self.0)
                && let Ok(mut r) = serde_json::from_str::<Value>(&t)
            {
                r["address"] = json!(self.1.lock().unwrap().clone());
                let _ = std::fs::write(&self.0, r.to_string());
            }
        }
    }
    let _restore = Restore(runtime.clone(), proxy.target.clone());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let attempt = |name: &'static str, args: Value, id: &str| {
        rt.block_on(async {
            let m = mcp(&v, "claude-code", &project).await;
            announce(&v, "claude-code", &project, "c", name, &args, id);
            let r = tool_as(&m, name, args, Some(id)).await;
            m.cancel().await.unwrap();
            r
        })
    };
    let stored = |marker: &str| {
        v.w(&["list", "--limit", "200"])["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["content"].as_str().is_some_and(|c| c.contains(marker)))
            .count()
    };
    let pending = || {
        v.ok(&["consent", "operations", "claude-code"])["operations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["state"] == json!("pending"))
            .count()
    };
    let one = |marker: &str, op: &str| json!({"title": "synthetic decision", "content": format!("content {marker}"), "operation_id": op});

    // 1. the daemon stores the memory and the answer is lost: an unknown outcome, journaled
    proxy.lose_next_response("/memories");
    let lost = attempt(
        "memory_remember",
        one("MARK-LOST", "op-lost"),
        "toolu-e2e-lost-01",
    );
    assert!(
        lost.0,
        "the lost response must be an error to the caller: {}",
        lost.1
    );
    assert_eq!(stored("MARK-LOST"), 1, "the daemon did store it");
    assert_eq!(pending(), 1, "and the journal knows the outcome is unknown");
    // the authorized caller repeats the same request: answered, not stored again
    let again = attempt(
        "memory_remember",
        one("MARK-LOST", "op-lost"),
        "toolu-e2e-lost-02",
    );
    assert!(!again.0, "{}", again.1);
    assert_eq!(
        stored("MARK-LOST"),
        1,
        "a retry after a lost answer is not a second write"
    );
    assert_eq!(pending(), 0);

    // 2. a batch whose answer is lost, then retried
    let events_before = v.count("ASSISTANT_MESSAGE_CAPTURED");
    let batch = json!({"items": [{"key": "a", "title": "t1", "content": "BATCH-A"},
        {"key": "b", "title": "t2", "content": "BATCH-B"}], "operation_id": "op-batch"});
    proxy.lose_next_response("/events");
    let first = attempt("memory_batch", batch.clone(), "toolu-e2e-batch-01");
    assert!(first.0, "{}", first.1);
    assert_eq!(v.count("ASSISTANT_MESSAGE_CAPTURED"), events_before + 1);
    let second = attempt("memory_batch", batch.clone(), "toolu-e2e-batch-02");
    assert!(!second.0, "{}", second.1);
    assert_eq!(
        v.count("ASSISTANT_MESSAGE_CAPTURED"),
        events_before + 1,
        "a retried batch is one event"
    );
    // the same id with a different batch is refused before sending
    let other = json!({"items": [{"key": "a", "title": "t1", "content": "BATCH-OTHER"}], "operation_id": "op-batch"});
    let refused = attempt("memory_batch", other, "toolu-e2e-batch-03");
    assert!(
        refused.0 && refused.1.contains("OPERATION_ID_CONFLICT"),
        "{}",
        refused.1
    );
    assert_eq!(v.count("ASSISTANT_MESSAGE_CAPTURED"), events_before + 1);

    // 3. the daemon is down at the first attempt (interrupted dispatch), up for the retry
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    let down = attempt(
        "memory_remember",
        one("MARK-DOWN", "op-down"),
        "toolu-e2e-down-01",
    );
    assert!(down.0, "{}", down.1);
    // nothing left this process: not in doubt, and the caller is told so
    assert!(down.1.contains("not_sent"), "{}", down.1);
    assert_eq!(pending(), 0);
    v.start();
    point_at_proxy(&proxy);
    assert_eq!(stored("MARK-DOWN"), 0, "nothing reached the daemon");
    let up = attempt(
        "memory_remember",
        one("MARK-DOWN", "op-down"),
        "toolu-e2e-down-02",
    );
    assert!(!up.0, "{}", up.1);
    assert_eq!(stored("MARK-DOWN"), 1);
    assert_eq!(pending(), 0);

    // 4. a checkpoint saved and the answer lost: the retry is the same checkpoint, not a second,
    // even after a newer one was saved meanwhile (content alone would not recognise it)
    let cp = json!({"action": "save", "task": "wire the codec", "remaining": ["fuzz test"],
        "next_action": "write the fuzz test", "operation_id": "op-cp"});
    proxy.lose_next_response("/checkpoints");
    let lost = attempt("memory_checkpoint", cp.clone(), "toolu-e2e-cp-01");
    assert!(lost.0, "{}", lost.1);
    let newer = json!({"action": "save", "task": "something newer", "remaining": ["else"]});
    let n = attempt("memory_checkpoint", newer, "toolu-e2e-cp-03");
    assert!(!n.0, "{}", n.1);
    let other =
        json!({"action": "save", "task": "other", "remaining": ["x"], "operation_id": "op-cp"});
    let refused = attempt("memory_checkpoint", other, "toolu-e2e-cp-04");
    assert!(
        refused.0 && refused.1.contains("OPERATION_ID_CONFLICT"),
        "{}",
        refused.1
    );
    let retry = attempt("memory_checkpoint", cp, "toolu-e2e-cp-02");
    assert!(!retry.0, "{}", retry.1);
    let answer: Value = serde_json::from_str(&retry.1).unwrap();
    assert_eq!(
        answer["created"], false,
        "the first attempt had stored it: {answer}"
    );
    let all = v.w(&["checkpoint", "list"]);
    assert_eq!(all["items"].as_array().unwrap().len(), 2, "{all}");
}

// ------------------------------------------------------------- WP-05A: interrupted processes

/// A gate in front of the real daemon, for one request: it says when the request has fully
/// arrived (so the adapter has recorded and sent it), and then waits to be told what to do.
struct Gate {
    address: String,
    /// Armed with a part of the request line; consumed by the first match.
    armed: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    arrived: std::sync::mpsc::Receiver<Vec<u8>>,
    /// `true`: hand the request to the daemon, then report that it answered.
    decide: std::sync::mpsc::Sender<bool>,
    handled: std::sync::mpsc::Receiver<()>,
}

impl Gate {
    fn start(real: String) -> Gate {
        use std::sync::mpsc::channel;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let armed = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let (arrive, arrived) = channel();
        let (decide, decision) = channel::<bool>();
        let (done, handled) = channel();
        let want = armed.clone();
        let decision = std::sync::Arc::new(std::sync::Mutex::new(decision));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (want, arrive, decision, done, real) = (
                    want.clone(),
                    arrive.clone(),
                    decision.clone(),
                    done.clone(),
                    real.clone(),
                );
                std::thread::spawn(move || {
                    let mut client = stream;
                    let request = read_http(&mut client);
                    if request.is_empty() {
                        return;
                    }
                    let head = String::from_utf8_lossy(&request).to_string();
                    let line = head.lines().next().unwrap_or_default();
                    let held = {
                        let mut w = want.lock().unwrap();
                        let hit = w.as_ref().is_some_and(|w| line.contains(w.as_str()));
                        if hit {
                            *w = None;
                        }
                        hit
                    };
                    if held {
                        arrive.send(request.clone()).unwrap();
                        if !decision.lock().unwrap().recv().unwrap_or(false) {
                            return; // never reaches the daemon
                        }
                    }
                    let request: Vec<String> = head
                        .split("\r\n")
                        .map(|l| match l.to_ascii_lowercase().starts_with("host:") {
                            true => format!("Host: {real}"),
                            false => l.to_string(),
                        })
                        .collect();
                    let mut daemon = std::net::TcpStream::connect(&real).unwrap();
                    daemon.write_all(request.join("\r\n").as_bytes()).unwrap();
                    let response = read_http(&mut daemon);
                    if held {
                        done.send(()).unwrap();
                    }
                    let _ = client.write_all(&response);
                });
            }
        });
        Gate {
            address,
            armed,
            arrived,
            decide,
            handled,
        }
    }
}

/// The MCP server as a plain child process that a test can kill.
fn mcp_child(v: &Vault, project: &Path, args: &Value, name: &str, id: &str) -> std::process::Child {
    let mut child = Command::new(BIN)
        .args(["mcp-serve", "claude-code", "--dir"])
        .arg(v.dir())
        .env_remove("CLAUDE_PROJECT_DIR")
        .current_dir(project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params":
        {"name": name, "arguments": args, "_meta": {"claudecode/toolUseId": id}}});
    writeln!(child.stdin.as_mut().unwrap(), "{call}").unwrap();
    child
}

/// The adapter PROCESS is terminated after its record is on disk: once before the daemon has the
/// request, once after the daemon committed it. Ordinary process termination, not power loss. The
/// owner then recovers each operation with the original arguments, and the daemon is restarted in
/// between.
#[test]
fn a_killed_adapter_leaves_an_operation_the_owner_can_recover_exactly_once() {
    let v = Vault::new();
    let project = v.project("p");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    assert_eq!(v.connect("claude-code", &project, &flags).code, 0);
    v.allow("claude-code", "c", &project);
    let runtime = v.dir().join("runtime.json");
    let direct = read(&runtime);
    let address = s(&json_file(&runtime)["address"]);
    let gate = Gate::start(address);
    let through_gate = || {
        let mut r: Value = serde_json::from_str(&direct).unwrap();
        r["address"] = json!(gate.address);
        std::fs::write(&runtime, r.to_string()).unwrap();
    };
    let wait = std::time::Duration::from_secs(20);
    let stored = |marker: &str| {
        v.w(&["list", "--limit", "200"])["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| s(&m["content"]).contains(marker))
            .count()
    };
    let pending = || {
        v.ok(&["consent", "operations", "claude-code", "--pending"])["operations"]
            .as_array()
            .unwrap()
            .clone()
    };
    // `committed`: whether the daemon gets to handle the request before the adapter is killed
    let interrupted = |args: &Value, name: &str, path: &str, id: &str, committed: bool| -> String {
        announce(&v, "claude-code", &project, "c", name, args, id);
        through_gate();
        *gate.armed.lock().unwrap() = Some(path.to_string());
        let mut child = mcp_child(&v, &project, args, name, id);
        let request = gate
            .arrived
            .recv_timeout(wait)
            .expect("the request was sent");
        // the record was on disk before the request left
        let text = String::from_utf8_lossy(&request).to_string();
        let claim = text
            .lines()
            .find_map(|l| l.strip_prefix("Kaiwen-Operation: "))
            .unwrap();
        let operation = s(&serde_json::from_str::<Value>(claim).unwrap()["id"]);
        let journal = read(
            &v.dir()
                .join("integrations/journal/claude-code/operations.json"),
        );
        assert!(journal.contains(&operation));
        if committed {
            gate.decide.send(true).unwrap();
            gate.handled
                .recv_timeout(wait)
                .expect("the daemon answered");
        }
        child.kill().unwrap();
        child.wait().unwrap();
        if !committed {
            gate.decide.send(false).unwrap();
        }
        std::fs::write(&runtime, &direct).unwrap();
        operation
    };
    let recover = |operation: &str, args: &Value| {
        run(
            &v.dir(),
            &[
                "consent",
                "recover",
                "claude-code",
                operation,
                "--stdin",
                "--json",
            ],
            Some(&args.to_string()),
        )
    };
    let inspect = |operation: &str| v.ok(&["consent", "operations", "claude-code", operation]);

    for (committed, marker) in [(false, "MARK-BEFORE"), (true, "MARK-AFTER")] {
        // no operation_id: the adapter generated and recorded the identity
        let args = json!({"title": "synthetic", "content": format!("content {marker}")});
        let id = format!("toolu-kill-{marker}");
        let op = interrupted(&args, "memory_remember", "/memories", &id, committed);
        assert_eq!(stored(marker), usize::from(committed));
        assert_eq!(pending().len(), 1);
        // the owner sees what is in doubt, and what the vault knows about it
        let seen = inspect(&op[..12]);
        assert_eq!(seen["state"], "pending", "{seen}");
        assert_eq!(seen["vault"]["recorded"], committed, "{seen}");
        if committed {
            assert_eq!(seen["vault"]["state"], "committed", "{seen}");
        }
        assert_eq!(seen["authorization"], "current");
        assert!(!seen.to_string().contains(marker));
        // other arguments are refused before anything is sent
        let wrong = recover(
            &op,
            &json!({"title": "synthetic", "content": "content MARK-WRONG"}),
        );
        assert!(
            wrong.code != 0 && wrong.stderr.contains("OPERATION_ID_CONFLICT"),
            "{}",
            wrong.stderr
        );
        // the original ones: written once, whether or not it had been
        for _ in 0..2 {
            let r = recover(&op, &args);
            assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
            assert_eq!(stored(marker), 1, "{marker}");
        }
        assert!(pending().is_empty());
        assert_eq!(inspect(&op)["state"], "done");
    }
    assert_eq!(stored("MARK-WRONG"), 0);

    // a checkpoint whose answer never arrived, across a restart of the daemon
    let cp = json!({"action": "save", "task": "synthetic task", "remaining": ["more"]});
    let op = interrupted(
        &cp,
        "memory_checkpoint",
        "/checkpoints",
        "toolu-kill-cp-1",
        true,
    );
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    v.start();
    let r = recover(&op, &cp);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let answer: Value = serde_json::from_str(r.stdout.trim()).unwrap();
    assert_eq!(answer["already_recorded"], true);
    assert_eq!(answer["result"]["created"], false);
    assert_eq!(
        v.w(&["checkpoint", "list"])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// The vault, not the adapter's files, decides: a forged local authorization writes nothing, an
/// agent token cannot advance the registry, and a revocation counts even if the local copy is put
/// back. Recovery is refused with the authorization.
#[test]
fn consent_is_decided_by_the_vault_whatever_the_local_files_say() {
    let v = Vault::new();
    let project = v.project("p");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    assert_eq!(v.connect("claude-code", &project, &flags).code, 0);
    v.allow("claude-code", "c", &project);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let write = |marker: &str, op: &str, id: &str| {
        let args =
            json!({"title": "t", "content": format!("content {marker}"), "operation_id": op});
        rt.block_on(async {
            let m = mcp(&v, "claude-code", &project).await;
            announce(
                &v,
                "claude-code",
                &project,
                "c",
                "memory_remember",
                &args,
                id,
            );
            let r = tool_as(&m, "memory_remember", args, Some(id)).await;
            m.cancel().await.unwrap();
            r
        })
    };
    let stored = |marker: &str| {
        v.w(&["list", "--limit", "200"])["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| s(&m["content"]).contains(marker))
            .count()
    };
    let a = write("MARK-A", "op-a", "toolu-vault-0001");
    assert!(!a.0, "{}", a.1);

    // the agent's own credential against the registry
    let profile = json_file(&v.dir().join("integrations/claude-code.json"));
    let token = read(&v.dir().join("credentials/claude-code.token"));
    let sessions = v.dir().join("integrations/sessions/claude-code/authorized");
    let file = std::fs::read_dir(&sessions)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let good = read(&file);
    let entry: Value = serde_json::from_str(&good).unwrap();
    let addr = s(&json_file(&v.dir().join("runtime.json"))["address"])
        .parse()
        .unwrap();
    let agent = memory_daemon::client::Client::new(addr, Some(token.trim().to_string()));
    let scope = json!({"principal_id": profile["principal_id"], "client": "claude-code", "conversation": entry["code"]});
    let mut grant = scope.clone();
    grant["capture"] = json!(true);
    grant["read"] = json!(true);
    let base = format!("/v1/workspaces/{}", v.ws);
    for (path, body) in [("consents", &grant), ("consents/revoke", &scope)] {
        let r = agent
            .send("POST", &format!("{base}/{path}"), Some(body), &[])
            .unwrap();
        assert_eq!(r.status, 403, "{path}");
    }
    assert_eq!(
        agent
            .send("GET", &format!("{base}/consents"), None, &[])
            .unwrap()
            .status,
        403
    );

    // the operation header is a strict contract, and its keys are not open to other requests
    let body = json!({"title": "t", "content": "content MARK-RAW"});
    let claim = json!({"id": "0123456789abcdef0123456789abcdef", "tool": "memory_remember", "client": "claude-code",
        "conversation": entry["code"], "session_id": "ses_unknown", "generation": entry["generation"]}).to_string();
    let memories = format!("{base}/memories");
    let op = ("Kaiwen-Operation", claim.as_str());
    let reserved = ("Idempotency-Key", "mcpop-0123456789abcdef0123456789abcdef");
    for (method, path, headers, status) in [
        (
            "POST",
            memories.clone(),
            vec![("Kaiwen-Operation", "{}")],
            400,
        ),
        (
            "POST",
            memories.clone(),
            vec![op, ("Idempotency-Key", "another")],
            400,
        ),
        ("POST", memories.clone(), vec![reserved], 400),
        ("POST", format!("{base}/search"), vec![op], 400),
        ("POST", memories.clone(), vec![op, reserved], 403),
    ] {
        let r = agent.send(method, &path, Some(&body), &headers).unwrap();
        assert_eq!(r.status, status, "{path} {headers:?} {:?}", r.json());
    }
    assert_eq!(stored("MARK-RAW"), 0);

    // a local file that names a generation of its own
    let mut forged = entry.clone();
    forged["generation"] = json!("forged-generation");
    std::fs::write(&file, forged.to_string()).unwrap();
    let f = write("MARK-FORGED", "op-forged", "toolu-vault-0002");
    assert!(f.0 && f.1.contains("CONSENT_NOT_CURRENT"), "{}", f.1);
    std::fs::write(&file, &good).unwrap();
    let b = write("MARK-B", "op-b", "toolu-vault-0003");
    assert!(!b.0, "{}", b.1);

    // revoked, and the old local file put back: neither a write nor an old result nor a recovery
    v.ok(&["consent", "revoke", "claude-code", "c"]);
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(&file, &good).unwrap();
    for (marker, op, id) in [
        ("MARK-C", "op-c", "toolu-vault-0004"),
        ("MARK-A", "op-a", "toolu-vault-0005"),
    ] {
        let r = write(marker, op, id);
        assert!(r.0 && r.1.contains("CONSENT_NOT_CURRENT"), "{}", r.1);
        assert!(!r.1.contains("mem_"), "{}", r.1);
    }
    assert_eq!(
        (stored("MARK-FORGED"), stored("MARK-C"), stored("MARK-A")),
        (0, 0, 1)
    );
    let ops = v.ok(&["consent", "operations", "claude-code"])["operations"].clone();
    let op = s(&ops[0]["operation"]);
    assert_eq!(
        v.ok(&["consent", "operations", "claude-code", &op])["authorization"],
        "ended"
    );
    let args = json!({"title": "t", "content": "content MARK-A"}).to_string();
    let r = run(
        &v.dir(),
        &["consent", "recover", "claude-code", &op, "--stdin"],
        Some(&args),
    );
    assert!(
        r.code != 0 && r.stderr.contains("has ended"),
        "{}",
        r.stderr
    );

    // without the daemon a decision is not recorded, and a revocation is finished later
    v.allow_again("claude-code", "c");
    assert_eq!(run(&v.dir(), &["stop"], None).code, 0);
    let r = run(&v.dir(), &["consent", "revoke", "claude-code", "c"], None);
    assert!(
        r.code != 0 && r.stderr.contains("did not confirm"),
        "{}",
        r.stderr
    );
    assert!(!file.exists());
    v.start();
    let list = v.ok(&["consent", "list", "claude-code"]);
    assert_eq!(
        list["revocation_unconfirmed"].as_array().unwrap().len(),
        1,
        "{list}"
    );
    v.ok(&["consent", "revoke", "claude-code", "c"]);
    let list = v.ok(&["consent", "list", "claude-code"]);
    assert!(
        list["revocation_unconfirmed"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{list}"
    );
}

/// F01 over the real daemon: a direct HTTP repeat of a completed operation whose result the agent
/// may no longer read. The same canonical request is told it was recorded; another one is a
/// conflict; nothing is written either way.
#[test]
fn a_direct_repeat_with_another_payload_is_a_conflict_even_when_the_result_is_hidden() {
    let v = Vault::new();
    let project = v.project("p");
    let flags = ["--trust", "trusted", "--share-new", "shareable"];
    assert_eq!(v.connect("claude-code", &project, &flags).code, 0);
    v.allow("claude-code", "c", &project);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let call = |name: &'static str, args: Value, id: &str| {
        rt.block_on(async {
            let m = mcp(&v, "claude-code", &project).await;
            announce(&v, "claude-code", &project, "c", name, &args, id);
            let r = tool_as(&m, name, args, Some(id)).await;
            m.cancel().await.unwrap();
            r
        })
    };
    let made = call(
        "memory_remember",
        json!({"title": "t", "content": "content MARK-F01", "operation_id": "op-f01-a"}),
        "toolu-f01-0001",
    );
    let memory = s(&parsed(&made)["memory"]["id"]);
    let edit = json!({"memory_id": memory, "expected_revision": 1, "content": "content MARK-F01 edited", "operation_id": "op-f01-u"});
    assert!(!call("memory_update", edit, "toolu-f01-0002").0);
    // the owner hides the record from the agent
    v.w(&["sharing", "label", &memory, "local_only"]);
    // the agent repeats the update directly, under the recorded claim
    let journal = json_file(
        &v.dir()
            .join("integrations/journal/claude-code/operations.json"),
    );
    let e = journal["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tool"] == "memory_update")
        .unwrap()
        .clone();
    let claim = json!({"id": e["id"], "tool": "memory_update", "client": "claude-code",
        "conversation": e["conversation"], "session_id": e["session_id"], "generation": e["generation"]})
    .to_string();
    let key = format!("mcpop-{}", s(&e["id"]));
    let token = read(&v.dir().join("credentials/claude-code.token"));
    let addr = s(&json_file(&v.dir().join("runtime.json"))["address"])
        .parse()
        .unwrap();
    let agent = memory_daemon::client::Client::new(addr, Some(token.trim().to_string()));
    let path = format!("/v1/workspaces/{}/memories/{memory}", v.ws);
    let headers = [
        ("Kaiwen-Operation", claim.as_str()),
        ("Idempotency-Key", key.as_str()),
    ];
    let revisions = || {
        v.w(&["history", &memory])["items"]
            .as_array()
            .map_or(0, Vec::len)
    };
    let before = revisions();
    assert_eq!(before, 2);
    for (content, code) in [
        ("content MARK-F01 edited", "OPERATION_ALREADY_COMMITTED"),
        ("content MARK-F01 other", "OPERATION_ID_CONFLICT"),
    ] {
        let body = json!({"expected_revision": 1, "content": content, "origin_session_id": e["session_id"]});
        let r = agent.send("PATCH", &path, Some(&body), &headers).unwrap();
        let j = r.json();
        assert_eq!(
            (r.status, s(&j["error"]["code"])),
            (409, code.to_string()),
            "{j}"
        );
        assert!(!j.to_string().contains("MARK-F01"), "{j}");
    }
    assert_eq!(revisions(), before, "nothing was written");
}
