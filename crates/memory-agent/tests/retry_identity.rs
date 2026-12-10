//! The first four tests CHARACTERISE the behaviour WITHOUT an `operation_id` (finding B; still the
//! behaviour when none is given: no implicit retry or deduplication). The tests after them cover the
//! caller-chosen `operation_id` contract (ADR-0052 B). Design evidence for the atomic write and retry contract: what idempotency key the
//! MCP adapter gives a write, and what a retry of the same logical write looks like to the daemon.
//! A fake loopback daemon records `Idempotency-Key` and the body of every request, so the scenarios
//! are deterministic. Synthetic data only. These tests CHARACTERISE the current behaviour; they do
//! not assert the proposed contract (docs/adr/0052-atomic-write-and-retry-contract.md).

use memory_agent::binding::{Scope, claim};
use memory_agent::{Api, ClientKind, Layout, Root, consent, mcp};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

#[derive(Clone, Debug)]
struct Seen {
    request: String,
    key: Option<String>,
    body: Value,
}

/// Answers every request with `status`; records what it was sent.
fn fake_daemon(dir: &std::path::Path, status: u16) -> Arc<Mutex<Vec<Seen>>> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(
        dir.join("runtime.json"),
        json!({"address": listener.local_addr().unwrap().to_string()}).to_string(),
    )
    .unwrap();
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let request = line.split(' ').take(2).collect::<Vec<_>>().join(" ");
            let (mut length, mut key) = (0, None);
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = header.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        length = v.trim().parse().unwrap();
                    }
                    if k.eq_ignore_ascii_case("idempotency-key") {
                        key = Some(v.trim().to_string());
                    }
                }
            }
            let mut raw = vec![0; length];
            reader.read_exact(&mut raw).unwrap();
            log.lock().unwrap().push(Seen {
                request,
                key,
                body: serde_json::from_slice(&raw).unwrap_or(Value::Null),
            });
            let body = if status < 400 {
                json!({"id": "mem_synthetic", "results": []})
            } else {
                json!({"error": {"code": "TIMEOUT", "message": "synthetic unknown outcome"}})
            }
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    seen
}

struct Case {
    _tmp: TempDir,
    layout: Layout,
    root: Root,
    token: String,
    code: String,
}

fn case() -> Case {
    let tmp = TempDir::new().unwrap();
    let layout = Layout::new(tmp.path(), ClientKind::ClaudeCode);
    std::fs::create_dir_all(layout.token().parent().unwrap()).unwrap();
    std::fs::write(layout.token(), "synthetic-token").unwrap();
    let root = Root {
        dir: tmp.path().to_path_buf(),
        workspace_id: "ws_synthetic".into(),
        project_id: None,
        transcripts_since: None,
    };
    let code = consent::note_pending(&layout, "ws_synthetic", "conversation");
    let token = consent::allow(&layout, &code, true, true).unwrap().token();
    Case {
        _tmp: tmp,
        layout,
        root,
        token,
        code,
    }
}

impl Case {
    fn announce(&self, tool: &str, args: &Value, call_id: &str) {
        let scope = Scope {
            workspace_id: "ws_synthetic",
            project_id: None,
            principal_id: "pr_synthetic",
        };
        claim(
            &self.layout,
            scope,
            "ses_synthetic",
            &self.token,
            tool,
            args,
            Some(call_id),
        )
        .unwrap();
    }

    fn announce_as(&self, tool: &str, args: &Value, call_id: &str, token: &str, session: &str) {
        let scope = Scope {
            workspace_id: "ws_synthetic",
            project_id: None,
            principal_id: "pr_synthetic",
        };
        claim(
            &self.layout,
            scope,
            session,
            token,
            tool,
            args,
            Some(call_id),
        )
        .unwrap();
    }

    fn generation(&self) -> String {
        self.token.split_once(':').unwrap().1.to_string()
    }

    fn journal_scope<'a>(&'a self, generation: &'a str) -> memory_agent::journal::Scope<'a> {
        memory_agent::journal::Scope {
            workspace_id: "ws_synthetic",
            principal_id: "pr_synthetic",
            session_id: "ses_synthetic",
            generation,
        }
    }

    /// One `tools/call` in a fresh server process (a restart between calls changes nothing the
    /// adapter could remember, so every call here is also a "new process").
    fn call(&self, tool: &str, args: &Value, call_id: &str) -> Value {
        let api = Api {
            layout: self.layout.clone(),
            timeout: Duration::from_secs(10),
            daemon_alive: |_| true,
        };
        let server = mcp::Server::new(api, self.root.clone(), "pr_synthetic".into());
        let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": args, "_meta": {"claudecode/toolUseId": call_id}}});
        let mut out = Vec::new();
        mcp::serve(
            server,
            Cursor::new(format!("{msg}\n").into_bytes()),
            &mut out,
        )
        .unwrap();
        serde_json::from_str(String::from_utf8(out).unwrap().lines().next().unwrap()).unwrap()
    }
}

fn writes(seen: &Arc<Mutex<Vec<Seen>>>, path: &str) -> Vec<Seen> {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|s| s.request.ends_with(path))
        .cloned()
        .collect()
}

#[test]
fn a_retry_with_a_new_native_call_id_reaches_the_daemon_under_a_different_key() {
    // the daemon answers 503 TIMEOUT: to the model this is an unknown outcome. The model calls
    // the same tool again with identical arguments, which the client gives a NEW call id.
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let args = json!({"title": "decision", "content": "use codec X"});
    for id in ["toolu_first0001", "toolu_second002"] {
        c.announce("memory_remember", &args, id);
        let _ = c.call("memory_remember", &args, id);
    }
    let sent = writes(&seen, "/memories");
    assert_eq!(sent.len(), 2, "both attempts reached the daemon");
    let (a, b) = (sent[0].key.clone().unwrap(), sent[1].key.clone().unwrap());
    assert_ne!(
        a, b,
        "the keys differ, so the daemon cannot tell it is one logical write"
    );
    // the bodies are what makes it the same write; the adapter does not use them
    assert_eq!(sent[0].body["content"], sent[1].body["content"]);
}

#[test]
fn redelivery_of_the_same_native_call_id_is_refused_before_the_daemon() {
    // the transport (or a client reconnect) delivers the SAME call twice: the claim for that call
    // id is consumed by the first delivery, so the second never reaches the daemon.
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let args = json!({"title": "decision", "content": "use codec X"});
    c.announce("memory_remember", &args, "toolu_only00001");
    let first = c.call("memory_remember", &args, "toolu_only00001");
    let second = c.call("memory_remember", &args, "toolu_only00001");
    assert_eq!(writes(&seen, "/memories").len(), 1);
    assert!(first.to_string().contains("conversation"));
    assert!(
        second.to_string().contains("CAPTURE_NOT_AUTHORIZED"),
        "the redelivery is refused as unbound, not replayed: {second}"
    );
}

#[test]
fn a_batch_gets_a_fresh_event_key_on_every_call() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let args = json!({"items": [{"title": "t", "content": "c"}]});
    for id in ["toolu_batch0001", "toolu_batch0002"] {
        c.announce("memory_batch", &args, id);
        let _ = c.call("memory_batch", &args, id);
    }
    let sent = writes(&seen, "/events");
    assert_eq!(sent.len(), 2);
    let key = |s: &Seen| s.body["events"][0]["idempotency_key"].clone();
    assert_ne!(
        key(&sent[0]),
        key(&sent[1]),
        "an event is deduplicated by its key, so both are accepted"
    );
}

#[test]
fn the_key_is_neither_scoped_nor_derived_from_anything_the_caller_can_repeat() {
    // two separate processes, same arguments, same call id: keys still differ (time, pid, counter)
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let args = json!({"title": "t", "content": "c"});
    c.announce("memory_remember", &args, "toolu_scope0001");
    let _ = c.call("memory_remember", &args, "toolu_scope0001");
    c.announce("memory_remember", &args, "toolu_scope0002");
    let _ = c.call("memory_remember", &args, "toolu_scope0002");
    let sent = writes(&seen, "/memories");
    assert!(
        sent.iter()
            .all(|s| s.key.as_deref().is_some_and(|k| k.starts_with("mcp-")))
    );
    assert_ne!(sent[0].key, sent[1].key);
}

// ---------------------------------------------------------------------------------------------
// ADR-0052 B: a caller-chosen operation_id is the identity of one logical write.

#[test]
fn the_same_operation_id_gives_the_same_key_across_call_ids_and_processes() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503); // unknown outcome
    let args = json!({"title": "decision", "content": "use codec X", "operation_id": "op-1"});
    for id in ["toolu_first0001", "toolu_second002"] {
        c.announce("memory_remember", &args, id);
        let _ = c.call("memory_remember", &args, id); // a fresh server each time
    }
    let sent = writes(&seen, "/memories");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].key, sent[1].key, "one logical write, one key");
    assert_eq!(sent[0].body, sent[1].body, "and the same payload");
    assert!(
        sent[0].key.as_deref().unwrap().starts_with("mcpop-"),
        "{:?}",
        sent[0].key
    );
    // the operation id is a header-level identity, never stored content
    assert!(!sent[0].body.to_string().contains("op-1"));
    assert_eq!(
        sent[0].key,
        Some(mcp::operation_key(
            "memory_remember",
            "ses_synthetic",
            "op-1"
        ))
    );
}

#[test]
fn another_operation_id_or_another_tool_is_another_write() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let one = json!({"title": "t", "content": "c", "operation_id": "op-a"});
    let two = json!({"title": "t", "content": "c", "operation_id": "op-b"});
    let none = json!({"title": "t", "content": "c"});
    for (i, a) in [&one, &two, &none, &none].into_iter().enumerate() {
        let id = format!("toolu_distinct{i:02}");
        c.announce("memory_remember", a, &id);
        let _ = c.call("memory_remember", a, &id);
    }
    let keys: Vec<_> = writes(&seen, "/memories")
        .iter()
        .map(|s| s.key.clone().unwrap())
        .collect();
    assert_eq!(keys.len(), 4);
    let unique: std::collections::BTreeSet<_> = keys.iter().collect();
    assert_eq!(
        unique.len(),
        4,
        "no silent deduplication without a named identity: {keys:?}"
    );
    assert_ne!(
        mcp::operation_key("memory_remember", "ses_synthetic", "op-a"),
        mcp::operation_key("memory_link", "ses_synthetic", "op-a")
    );
    assert_ne!(
        mcp::operation_key("memory_remember", "ses_synthetic", "op-a"),
        mcp::operation_key("memory_remember", "ses_other", "op-a"),
        "the same id in another conversation is another write"
    );
}

#[test]
fn an_invalid_operation_id_is_refused_before_anything_is_sent() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let bad = [
        json!(""),
        json!("x".repeat(65)),
        json!("has space"),
        json!("slash/../x"),
        json!(
            "new
line"
        ),
        json!(7),
        json!(null),
    ];
    for (i, op) in bad.into_iter().enumerate() {
        let args = json!({"title": "t", "content": "c", "operation_id": op});
        let id = format!("toolu_invalid{i:02}");
        c.announce("memory_remember", &args, &id);
        let out = c.call("memory_remember", &args, &id);
        assert!(
            out.to_string().contains("INVALID_ARGUMENT") || out["error"].is_object(),
            "{op:?}: {out}"
        );
    }
    assert!(writes(&seen, "/memories").is_empty());
}

#[test]
fn operation_id_is_accepted_only_where_something_is_written() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    // a read tool does not take it (unknown argument)
    let read = json!({"query": "x", "operation_id": "op-r"});
    c.announce("memory_recall", &read, "toolu_read00001");
    let out = c.call("memory_recall", &read, "toolu_read00001");
    assert!(out["error"].is_object(), "{out}");
    // checkpoints have no daemon-side idempotency, so they do not take one at all
    for (action, id) in [("latest", "toolu_latest0001"), ("save", "toolu_save000001")] {
        let a = json!({"action": action, "operation_id": "op-l"});
        c.announce("memory_checkpoint", &a, id);
        let out = c.call("memory_checkpoint", &a, id);
        assert!(out["error"].is_object(), "{action}: {out}");
    }
    assert!(
        seen.lock().unwrap().is_empty(),
        "nothing reached the daemon"
    );
}

#[test]
fn a_batch_uses_the_operation_identity_for_its_event() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let args =
        json!({"items": [{"key": "a", "title": "t", "content": "c"}], "operation_id": "batch-1"});
    for id in ["toolu_batch1001", "toolu_batch1002"] {
        c.announce("memory_batch", &args, id);
        let _ = c.call("memory_batch", &args, id);
    }
    let sent = writes(&seen, "/events");
    assert_eq!(sent.len(), 2);
    let key = |s: &Seen| s.body["events"][0]["idempotency_key"].clone();
    assert_eq!(
        key(&sent[0]),
        key(&sent[1]),
        "the event is deduplicated by the daemon"
    );
    assert_eq!(sent[0].key, sent[1].key);
    assert!(!sent[0].body.to_string().contains("batch-1"));
}

#[test]
fn a_retry_never_bypasses_authorization() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let args = json!({"title": "t", "content": "c", "operation_id": "op-auth"});
    c.announce("memory_remember", &args, "toolu_auth000001");
    let _ = c.call("memory_remember", &args, "toolu_auth000001");
    assert_eq!(writes(&seen, "/memories").len(), 1);
    // redelivery of the consumed call id: refused, not replayed
    let again = c.call("memory_remember", &args, "toolu_auth000001");
    assert!(
        again.to_string().contains("CAPTURE_NOT_AUTHORIZED"),
        "{again}"
    );
    // a retry with a fresh call id is bound again, then the conversation is revoked
    c.announce("memory_remember", &args, "toolu_auth000002");
    memory_agent::consent::revoke(&c.layout, &c.code).unwrap();
    let after = c.call("memory_remember", &args, "toolu_auth000002");
    assert!(
        after.to_string().contains("CAPTURE_NOT_AUTHORIZED"),
        "{after}"
    );
    assert_eq!(
        writes(&seen, "/memories").len(),
        1,
        "a revoked conversation never reaches the daemon again, whatever the identity"
    );
}

// ---------------------------------------------------------------------------------------------
// ADR-0052 B, journal: durable identity records, scope, generation, corruption, expiry.

fn remember(op: &str) -> Value {
    json!({"title": "decision", "content": "zzsecretcontent", "operation_id": op})
}

fn send(c: &Case, args: &Value, id: &str) -> Value {
    c.announce("memory_remember", args, id);
    c.call("memory_remember", args, id)
}

#[test]
fn the_journal_records_the_identity_and_the_outcome_without_content() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503); // unknown outcome
    let _ = send(&c, &remember("op-j1"), "toolu_journal001");
    let gen_ = c.generation();
    let p = memory_agent::journal::pending(&c.layout, c.journal_scope(&gen_)).unwrap();
    assert_eq!(p.len(), 1, "an unknown outcome stays pending");
    assert_eq!(p[0].tool, "memory_remember");
    // a retry of the same request is allowed and reaches the daemon again under the same key
    let _ = send(&c, &remember("op-j1"), "toolu_journal002");
    let sent = writes(&seen, "/memories");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].key, sent[1].key);
    // the file holds identities and digests only
    let file = std::fs::read_dir(c.layout.data_dir.join("integrations/journal"))
        .unwrap()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten())
        .find(|f| f.file_name() == "operations.json")
        .unwrap();
    let text = std::fs::read_to_string(file.path()).unwrap();
    for forbidden in ["op-j1", "zzsecretcontent", "decision", "synthetic-token"] {
        assert!(
            !text.contains(forbidden),
            "journal leaks {forbidden}: {text}"
        );
    }
}

#[test]
fn a_finished_operation_is_no_longer_pending() {
    let c = case();
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-j2"), "toolu_journal003");
    let gen_ = c.generation();
    assert!(
        memory_agent::journal::pending(&c.layout, c.journal_scope(&gen_))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_same_id_with_another_request_is_refused_before_sending() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-j3"), "toolu_journal004");
    let other = json!({"title": "other", "content": "zzother", "operation_id": "op-j3"});
    let out = send(&c, &other, "toolu_journal005");
    assert!(out.to_string().contains("OPERATION_ID_CONFLICT"), "{out}");
    assert_eq!(writes(&seen, "/memories").len(), 1);
    // the order of keys in the arguments does not change the request
    let reordered =
        json!({"operation_id": "op-j3", "content": "zzsecretcontent", "title": "decision"});
    let _ = send(&c, &reordered, "toolu_journal006");
    assert_eq!(
        writes(&seen, "/memories").len(),
        2,
        "same request, reordered keys"
    );
}

#[test]
fn an_id_from_an_earlier_authorization_never_becomes_a_new_write() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-j4"), "toolu_journal007");
    memory_agent::consent::revoke(&c.layout, &c.code).unwrap();
    let code = memory_agent::consent::note_pending(&c.layout, "ws_synthetic", "conversation");
    let again = memory_agent::consent::allow(&c.layout, &code, true, true).unwrap();
    assert_ne!(again.token().split_once(':').unwrap().1, c.generation());
    let args = remember("op-j4");
    c.announce_as(
        "memory_remember",
        &args,
        "toolu_journal008",
        &again.token(),
        "ses_synthetic",
    );
    let out = c.call("memory_remember", &args, "toolu_journal008");
    assert!(
        out.to_string()
            .contains("OPERATION_ID_EARLIER_AUTHORIZATION"),
        "{out}"
    );
    assert_eq!(
        writes(&seen, "/memories").len(),
        1,
        "nothing was sent under the new generation"
    );
    // the old pending operation is not listed under the new authorization
    let new_gen = again.token().split_once(':').unwrap().1.to_string();
    assert!(
        memory_agent::journal::pending(&c.layout, c.journal_scope(&new_gen))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_id_used_in_another_conversation_is_refused() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-j5"), "toolu_journal009");
    let args = remember("op-j5");
    c.announce_as(
        "memory_remember",
        &args,
        "toolu_journal010",
        &c.token,
        "ses_other",
    );
    let out = c.call("memory_remember", &args, "toolu_journal010");
    assert!(
        out.to_string().contains("OPERATION_ID_OTHER_CONVERSATION"),
        "{out}"
    );
    assert_eq!(writes(&seen, "/memories").len(), 1);
}

#[test]
fn a_corrupt_journal_refuses_named_operations_and_nothing_else() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-j6"), "toolu_journal011");
    let dir = c.layout.data_dir.join("integrations/journal");
    let file = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten())
        .find(|f| f.file_name() == "operations.json")
        .unwrap()
        .path();
    std::fs::write(&file, b"{ not json").unwrap();
    let out = send(&c, &remember("op-j6"), "toolu_journal012");
    assert!(
        out.to_string().contains("OPERATION_JOURNAL_UNAVAILABLE"),
        "{out}"
    );
    assert_eq!(writes(&seen, "/memories").len(), 1, "nothing was sent");
    // the file is not repaired or replaced behind the user's back
    assert_eq!(std::fs::read(&file).unwrap(), b"{ not json");
    // a write that names no operation id does not depend on the journal
    let plain = json!({"title": "t", "content": "c"});
    let _ = send(&c, &plain, "toolu_journal013");
    assert_eq!(writes(&seen, "/memories").len(), 2);
}

#[test]
fn an_expired_record_keeps_refusing_the_id() {
    use memory_agent::journal::{Refusal, Scope, begin};
    let c = case();
    let gen_ = c.generation();
    let key = mcp::operation_key("memory_remember", "ses_synthetic", "op-j7");
    let fam = memory_agent::journal::family("memory_remember", "op-j7");
    let scope = |session: &'static str| Scope {
        workspace_id: "ws_synthetic",
        principal_id: "pr_synthetic",
        session_id: session,
        generation: &gen_,
    };
    let day = 86_400_000_000i64;
    let t0 = 1_000 * day;
    begin(
        &c.layout,
        scope("ses_synthetic"),
        &key,
        &fam,
        "memory_remember",
        "d",
        t0,
        30,
    )
    .unwrap();
    // a retry inside the retention is still the same identity
    assert!(
        begin(
            &c.layout,
            scope("ses_synthetic"),
            &key,
            &fam,
            "memory_remember",
            "d",
            t0 + 29 * day,
            30
        )
        .is_ok()
    );
    // past the retention it is a tombstone: never a fresh write, in any conversation
    for (session, at) in [
        ("ses_synthetic", t0 + 31 * day),
        ("ses_other", t0 + 32 * day),
        ("ses_synthetic", t0 + 400 * day),
    ] {
        let r = begin(
            &c.layout,
            scope(session),
            &key,
            &fam,
            "memory_remember",
            "d",
            at,
            30,
        );
        assert_eq!(r, Err(Refusal::Expired), "{session}");
    }
    // a retention of 0 is raised to the floor: an entry is not expired a moment after it is made
    let key2 = mcp::operation_key("memory_remember", "ses_synthetic", "op-j7b");
    let fam2 = memory_agent::journal::family("memory_remember", "op-j7b");
    begin(
        &c.layout,
        scope("ses_synthetic"),
        &key2,
        &fam2,
        "memory_remember",
        "d",
        t0,
        0,
    )
    .unwrap();
    assert!(
        begin(
            &c.layout,
            scope("ses_synthetic"),
            &key2,
            &fam2,
            "memory_remember",
            "d",
            t0 + 1_000_000,
            0
        )
        .is_ok()
    );
}

#[test]
fn a_vanished_journal_is_not_an_empty_one_and_done_is_never_downgraded() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-j11"), "toolu_journal019");
    let dir = c.layout.data_dir.join("integrations/journal");
    let file = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten())
        .find(|f| f.file_name() == "operations.json")
        .unwrap()
        .path();
    std::fs::remove_file(&file).unwrap();
    let out = send(&c, &remember("op-j11"), "toolu_journal020");
    assert!(
        out.to_string().contains("OPERATION_JOURNAL_UNAVAILABLE"),
        "{out}"
    );
    assert_eq!(
        writes(&seen, "/memories").len(),
        1,
        "nothing was sent after the journal vanished"
    );
}

#[test]
fn concurrent_attempts_leave_one_consistent_record() {
    let c = case();
    let key = mcp::operation_key("memory_remember", "ses_synthetic", "op-j8");
    let fam = memory_agent::journal::family("memory_remember", "op-j8");
    let gen_ = c.generation();
    let layout = c.layout.clone();
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (layout, key, fam, gen_) = (layout.clone(), key.clone(), fam.clone(), gen_.clone());
            std::thread::spawn(move || {
                memory_agent::journal::begin(
                    &layout,
                    memory_agent::journal::Scope {
                        workspace_id: "ws_synthetic",
                        principal_id: "pr_synthetic",
                        session_id: "ses_synthetic",
                        generation: &gen_,
                    },
                    &key,
                    &fam,
                    "memory_remember",
                    "digest",
                    memory_core::time::now_us(),
                    30,
                )
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|h| h.join().unwrap().unwrap())
        .collect();
    use memory_agent::journal::Began;
    assert_eq!(
        results.iter().filter(|r| **r == Began::Fresh).count(),
        1,
        "{results:?}"
    );
    assert_eq!(
        memory_agent::journal::pending(&c.layout, c.journal_scope(&gen_))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_pending_view_is_limited_to_the_asking_scope() {
    let c = case();
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-j9"), "toolu_journal017");
    let gen_ = c.generation();
    let mine = c.journal_scope(&gen_);
    assert_eq!(
        memory_agent::journal::pending(&c.layout, mine)
            .unwrap()
            .len(),
        1
    );
    for other in [
        memory_agent::journal::Scope {
            workspace_id: "ws_other",
            ..mine
        },
        memory_agent::journal::Scope {
            principal_id: "pr_other",
            ..mine
        },
        memory_agent::journal::Scope {
            session_id: "ses_other",
            ..mine
        },
        memory_agent::journal::Scope {
            generation: "other-generation",
            ..mine
        },
    ] {
        assert!(
            memory_agent::journal::pending(&c.layout, other)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn the_owner_can_inspect_operations_read_only() {
    let c = case();
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-j10"), "toolu_journal018");
    let v = memory_agent::journal::inspect(&c.layout).unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].state, memory_agent::journal::State::Pending);
    let text = serde_json::to_string(&v).unwrap();
    assert!(!text.contains("op-j10") && !text.contains("zzsecretcontent"));
    // inspecting changes nothing
    assert_eq!(memory_agent::journal::inspect(&c.layout).unwrap(), v);
}
