//! M4-R4 B1: revocation concurrent with hook-based context compilation, handoff and dispatch.
//! A fake loopback daemon makes the interleaving deterministic. Synthetic data only.

use memory_agent::{Api, ClientKind, Layout, Profile, Root, consent, hooks};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

type Handler = Box<dyn Fn(&str) + Send>;

/// Records `METHOD path` of every request and calls `on` before answering it.
fn fake_daemon(dir: &std::path::Path, on: Handler) -> Arc<Mutex<Vec<String>>> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::fs::write(
        dir.join("runtime.json"),
        json!({"address": address}).to_string(),
    )
    .unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let request: Vec<&str> = line.split(' ').take(2).collect();
            let request = request.join(" ");
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = header.split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    length = v.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            log.lock().unwrap().push(request.clone());
            on(&request);
            let body: Value = if request.ends_with("/sessions") {
                json!({"id": "ses_synthetic"})
            } else if request.ends_with("/context") {
                json!({"context_id": "ctx_synthetic", "text": "SYNTHETIC-MEMORY\n", "receipt": {"complete": true}})
            } else if request.contains("/events") {
                json!({"results": []})
            } else {
                json!({"items": []})
            };
            let body = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    seen
}

struct Case {
    tmp: TempDir,
    layout: Layout,
    profile: Profile,
    input: Vec<u8>,
    code: String,
}

fn case(event: &str) -> Case {
    let tmp = TempDir::new().unwrap();
    let layout = Layout::new(tmp.path(), ClientKind::ClaudeCode);
    std::fs::create_dir_all(layout.token().parent().unwrap()).unwrap();
    std::fs::write(layout.token(), "synthetic-token").unwrap();
    let project = tmp.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let profile = Profile {
        principal_id: "pr_synthetic".into(),
        roots: vec![Root {
            dir: project.clone(),
            workspace_id: "ws_synthetic".into(),
            project_id: None,
            transcripts_since: None,
        }],
        capture_prompts: true,
        capture_assistant: true,
        capture_tools: true,
        tool_content: Vec::new(),
        external_tools: Vec::new(),
        context_budget_tokens: 800,
        transcript_root: None,
    };
    let code = consent::note_pending(&layout, "ws_synthetic", "conversation");
    consent::allow(&layout, &code, true, true).unwrap();
    let input = json!({"hook_event_name": event, "cwd": project, "session_id": "conversation",
        "source": "startup", "prompt": "what was decided about the codec"});
    Case {
        tmp,
        layout,
        profile,
        input: input.to_string().into_bytes(),
        code,
    }
}

fn api(c: &Case) -> Api {
    Api {
        layout: c.layout.clone(),
        timeout: Duration::from_secs(10),
        daemon_alive: |_| true,
    }
}

#[test]
fn a_revoke_before_compilation_stops_compilation_and_handoff() {
    for event in ["SessionStart", "UserPromptSubmit"] {
        let c = case(event);
        let (layout, code) = (c.layout.clone(), c.code.clone());
        // revoked while the hook is still storing its own events
        let seen = fake_daemon(
            c.tmp.path(),
            Box::new(move |r| {
                if r.ends_with("/sessions") {
                    consent::revoke(&layout, &code).unwrap();
                }
            }),
        );
        let out = hooks::run(&api(&c), &c.profile, &c.input);
        let seen = seen.lock().unwrap().clone();
        assert!(
            !seen
                .iter()
                .any(|r| r.ends_with("/context") || r.contains("/checkpoints")),
            "{event}: {seen:?}"
        );
        assert!(
            !out.stdout.unwrap_or_default().contains("SYNTHETIC-MEMORY"),
            "{event}"
        );
        assert!(out.dispatched.is_empty());
    }
}

#[test]
fn a_revoke_during_compilation_waits_until_the_context_was_handed_over() {
    for event in ["SessionStart", "UserPromptSubmit"] {
        let c = case(event);
        let (layout, code) = (c.layout.clone(), c.code.clone());
        let revoked = Arc::new(AtomicBool::new(false));
        let done = revoked.clone();
        let revoker = Arc::new(Mutex::new(None));
        let slot = revoker.clone();
        fake_daemon(
            c.tmp.path(),
            Box::new(move |r| {
                if r.ends_with("/context") {
                    let (layout, code, done) = (layout.clone(), code.clone(), done.clone());
                    *slot.lock().unwrap() = Some(std::thread::spawn(move || {
                        consent::revoke(&layout, &code).unwrap();
                        done.store(true, Ordering::SeqCst);
                    }));
                    std::thread::sleep(Duration::from_millis(300));
                }
            }),
        );
        let out = hooks::run(&api(&c), &c.profile, &c.input);
        // the caller has not written stdout yet: the revoke must not have returned
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !revoked.load(Ordering::SeqCst),
            "{event}: revoke overtook the hook"
        );
        assert!(out.stdout.as_deref().unwrap().contains("SYNTHETIC-MEMORY"));
        drop(out);
        revoker.lock().unwrap().take().unwrap().join().unwrap();
        assert!(revoked.load(Ordering::SeqCst));
        // and nothing later is authorized
        let later = hooks::run(&api(&c), &c.profile, &c.input);
        assert!(
            !later
                .stdout
                .unwrap_or_default()
                .contains("SYNTHETIC-MEMORY")
        );
    }
}

/// B2: when the external-content mark cannot be written, nothing further may be stored.
#[test]
fn a_failing_external_content_mark_closes_the_conversation() {
    let c = case("PostToolUse");
    fake_daemon(c.tmp.path(), Box::new(|_| {}));
    // a file where the directory of marks belongs
    std::fs::write(c.layout.sessions().join("external"), b"").unwrap();
    let hook = |event: &str| {
        let mut v: Value = serde_json::from_slice(&c.input).unwrap();
        v["hook_event_name"] = json!(event);
        v["tool_name"] = json!("mcp__mail__search");
        hooks::run(&api(&c), &c.profile, v.to_string().as_bytes())
    };
    hook("PostToolUse");
    assert!(
        consent::current(&c.layout, &c.code).is_none(),
        "still authorized"
    );
    let before = hook("PreToolUse").stdout.unwrap_or_default();
    assert!(before.contains("\"deny\""), "{before}");
}
