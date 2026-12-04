//! Adapter behaviour that needs no daemon: MCP wire handling, bounded spool, installer rollback and
//! directory containment. Synthetic temporary directories only.

use memory_agent::install::{Change, apply, config_path};
use memory_agent::spool::{self, Delivery};
use memory_agent::{Api, ClientKind, Layout, Profile, Root, consent, mcp, resolve_root};
use serde_json::{Value, json};
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

fn down_api(dir: &Path) -> Api {
    Api {
        layout: Layout::new(dir, ClientKind::ClaudeCode),
        timeout: Duration::from_millis(100),
        daemon_alive: |_| false,
    }
}

fn root(dir: &Path) -> Root {
    Root {
        dir: dir.to_path_buf(),
        workspace_id: "ws_synthetic".into(),
        project_id: None,
        transcripts_since: None,
    }
}

fn exchange(input: String) -> Vec<Value> {
    let tmp = TempDir::new().unwrap();
    let server = mcp::Server::new(down_api(tmp.path()), root(tmp.path()), "pr_test".into());
    let mut out = Vec::new();
    mcp::serve(server, Cursor::new(input.into_bytes()), &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("only protocol messages on stdout"))
        .collect()
}

#[test]
fn mcp_negotiates_bounds_input_cancels_and_reports_structured_errors() {
    let init = |id: u64, v: &str| {
        json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": {"protocolVersion": v}}).to_string()
    };
    let lines = [
        init(1, "2025-06-18"),
        init(2, "1999-01-01"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        "{broken".to_string(),
        "x".repeat(mcp::MAX_LINE_BYTES as usize * 2),
        "[]".to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 7}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 7, "method": "ping"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 8, "method": "resources/list"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "memory_status"}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": {"name": "memory_get", "arguments": {}}}).to_string(),
        json!({"jsonrpc": "2.0", "id": "p", "method": "ping"}).to_string(),
    ];
    let r = exchange(lines.join("\n") + "\n");
    assert_eq!(r[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r[1]["result"]["protocolVersion"], mcp::PROTOCOL_VERSIONS[0]);
    assert_eq!(r[2]["error"]["code"], -32700);
    assert_eq!(r[3]["error"]["code"], -32600, "oversized");
    assert_eq!(r[4]["error"]["code"], -32600, "batch");
    // id 7 was cancelled: no answer
    assert_eq!(r[5]["id"], 8);
    assert_eq!(r[5]["error"]["code"], -32601);
    // an unbound status call says only whether the daemon answers
    assert_eq!(r[6]["result"]["structuredContent"]["reachable"], false);
    assert!(r[6]["result"]["structuredContent"]["workspace_id"].is_null());
    assert_eq!(r[7]["error"]["code"], -32602);
    assert_eq!(r[8]["id"], "p");
    assert_eq!(r.len(), 9);
}

#[test]
fn a_full_spool_refuses_new_events_and_keeps_old_ones() {
    let tmp = TempDir::new().unwrap();
    let api = down_api(tmp.path());
    let event = |i: usize| json!({"idempotency_key": format!("k{i}"), "payload": {"text": "t"}});
    // nothing waits on disk for a session the owner did not allow
    assert!(matches!(
        spool::deliver(&api, "ws", "unknown", event(0)),
        Delivery::Lost(_)
    ));
    assert_eq!(spool::len(&api.layout.spool()), 0);
    consent::note_pending(&api.layout, "ws", "native");
    let key = consent::allow(&api.layout, "native", true, true)
        .unwrap()
        .token();
    for i in 0..spool::MAX_ENTRIES {
        assert_eq!(
            spool::deliver(&api, "ws", &key, event(i)),
            Delivery::Spooled
        );
    }
    assert!(matches!(
        spool::deliver(&api, "ws", &key, event(9999)),
        Delivery::Lost(_)
    ));
    assert_eq!(spool::len(&api.layout.spool()), spool::MAX_ENTRIES);
    // withdrawn authorization: waiting events are destroyed, not delivered later
    consent::revoke(&api.layout, "native").unwrap();
    let _ = spool::flush(&api);
    assert_eq!(spool::len(&api.layout.spool()), 0);
}

#[test]
fn a_failed_write_rolls_back_every_earlier_change() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("a.json");
    let created = tmp.path().join("new.json");
    std::fs::write(&a, "before").unwrap();
    let blocker = tmp.path().join("blocker");
    std::fs::write(&blocker, "a file, not a directory").unwrap();
    let change = |path: &Path, before: Option<&str>| Change {
        path: path.to_path_buf(),
        before: before.map(str::to_string),
        after: Some("after".into()),
    };
    let changes = [
        change(&a, Some("before")),
        change(&created, None),
        change(&blocker.join("x"), None),
    ];
    let backups = tmp.path().join("backups");
    assert!(apply(&changes, &backups).is_err());
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "before");
    assert!(!created.exists());
    // a file changed after planning stops everything
    std::fs::write(&a, "edited meanwhile").unwrap();
    assert!(apply(&changes[..2], &backups).is_err());
    assert!(!created.exists());
}

#[test]
fn commands_refuse_paths_a_shell_could_interpret() {
    assert_eq!(
        config_path(Path::new(r"C:\Program Files\k.exe")).unwrap(),
        "C:/Program Files/k.exe"
    );
    for bad in ["a$(x)", "a`x`", "a\"b", "a'b", "%TEMP%", "a!b", "a\nb"] {
        assert!(config_path(Path::new(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn only_directories_really_inside_a_connected_root_resolve() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("project");
    let outside = tmp.path().join("outside");
    for d in [&project, &outside, &project.join("sub")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let profile = Profile {
        principal_id: "pr".into(),
        roots: vec![root(&project)],
        capture_prompts: true,
        capture_assistant: true,
        capture_tools: true,
        tool_content: Vec::new(),
        external_tools: Vec::new(),
        context_budget_tokens: 800,
        transcript_root: None,
    };
    assert!(resolve_root(&profile, &project.join("sub")).is_some());
    assert!(resolve_root(&profile, &outside).is_none());
    assert!(resolve_root(&profile, &project.join("..").join("outside")).is_none());
    assert!(resolve_root(&profile, &tmp.path().join("project-2")).is_none());
    let link = project.join("link");
    #[cfg(windows)]
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&outside, &link).is_ok();
    assert!(made, "cannot create the test link");
    assert!(
        resolve_root(&profile, &link).is_none(),
        "a link must not extend a root"
    );
}
