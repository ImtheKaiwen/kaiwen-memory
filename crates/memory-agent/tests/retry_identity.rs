//! ADR-0052 part B on the adapter's side: which identity each write gets, when it is recorded, and
//! which attempts never leave this machine. A fake loopback daemon records the headers and body of
//! every request, so the scenarios are deterministic. What the vault does with an identity is
//! tested in `memory-storage/tests/wp05_operations.rs` and, end to end, in
//! `memory-cli/tests/m4_e2e.rs`. Synthetic data only.

use memory_agent::binding::{self, claim};
use memory_agent::journal::{Attempt, Began, Origin, Refusal, Scope, State, begin, logical_id};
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
    operation: Value,
    body: Value,
    /// The journal as it was on disk when the request arrived.
    journal: String,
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
    let journal = dir.join("integrations/journal/claude-code/operations.json");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let request = line.split(' ').take(2).collect::<Vec<_>>().join(" ");
            let (mut length, mut key, mut operation) = (0, None, Value::Null);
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
                    if k.eq_ignore_ascii_case("kaiwen-operation") {
                        operation = serde_json::from_str(v.trim()).unwrap();
                    }
                }
            }
            let mut raw = vec![0; length];
            reader.read_exact(&mut raw).unwrap();
            log.lock().unwrap().push(Seen {
                request,
                key,
                operation,
                body: serde_json::from_slice(&raw).unwrap_or(Value::Null),
                journal: std::fs::read_to_string(&journal).unwrap_or_default(),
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
        let scope = binding::Scope {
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
        let scope = binding::Scope {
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

    fn journal_scope<'a>(&'a self, generation: &'a str) -> Scope<'a> {
        Scope {
            workspace_id: "ws_synthetic",
            principal_id: "pr_synthetic",
            session_id: "ses_synthetic",
            conversation: &self.code,
            generation,
        }
    }

    /// The recorded operations that still wait for an outcome.
    fn pending(&self) -> Vec<memory_agent::journal::InspectView> {
        let (all, _) = memory_agent::journal::inspect(&self.layout).unwrap();
        all.into_iter()
            .filter(|o| o.state == memory_agent::journal::State::Pending)
            .collect()
    }

    fn journal_file(&self) -> std::path::PathBuf {
        let dir = self.layout.data_dir.join("integrations/journal");
        dir.join("claude-code/operations.json")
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
            .all(|s| s.key.as_deref().is_some_and(|k| k.starts_with("mcpop-")))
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
    let id = logical_id("memory_remember", "op-1");
    assert_eq!(sent[0].key, Some(format!("mcpop-{id}")));
    // the claim the vault checks: the whole scope, the same for every attempt
    assert_eq!(
        sent[0].operation,
        json!({"id": id, "tool": "memory_remember", "client": "claude-code",
            "conversation": c.code, "session_id": "ses_synthetic", "generation": c.generation()})
    );
    assert_eq!(sent[0].operation, sent[1].operation);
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
        logical_id("memory_remember", "op-a"),
        logical_id("memory_link", "op-a")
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
    // reading the latest checkpoint is not a write; saving one is
    let a = json!({"action": "latest", "operation_id": "op-l"});
    c.announce("memory_checkpoint", &a, "toolu_latest0001");
    let out = c.call("memory_checkpoint", &a, "toolu_latest0001");
    assert!(out.to_string().contains("INVALID_ARGUMENT"), "{out}");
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
    let p = c.pending();
    assert_eq!(p.len(), 1, "an unknown outcome stays pending");
    assert_eq!(p[0].tool, "memory_remember");
    // a retry of the same request is allowed and reaches the daemon again under the same key
    let _ = send(&c, &remember("op-j1"), "toolu_journal002");
    let sent = writes(&seen, "/memories");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].key, sent[1].key);
    // the file holds identities and digests only
    let text = std::fs::read_to_string(c.journal_file()).unwrap();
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
    assert!(c.pending().is_empty());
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
fn a_corrupt_or_vanished_journal_stops_every_write_and_is_not_repaired() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-j6"), "toolu_journal011");
    let file = c.journal_file();
    let good = std::fs::read(&file).unwrap();
    let plain = json!({"title": "t", "content": "c"});
    let mut n = 0;
    let mut refused = |why: &str| {
        for args in [&remember("op-j6"), &plain] {
            n += 1;
            let out = send(&c, args, &format!("toolu_broken{n:04}"));
            assert!(
                out.to_string().contains("OPERATION_JOURNAL_UNAVAILABLE"),
                "{why}: {out}"
            );
        }
        assert_eq!(
            writes(&seen, "/memories").len(),
            1,
            "{why}: nothing was sent"
        );
    };
    std::fs::write(&file, b"{ not json").unwrap();
    refused("corrupt");
    assert_eq!(std::fs::read(&file).unwrap(), b"{ not json");
    std::fs::write(&file, b"{\"format\":\"kaiwen.operation-journal/9\"}").unwrap();
    refused("a newer format");
    std::fs::remove_file(&file).unwrap();
    refused("vanished");
    // reading memory does not depend on it
    let read = json!({"query": "x"});
    c.announce("memory_recall", &read, "toolu_read00002");
    assert!(
        !c.call("memory_recall", &read, "toolu_read00002")
            .to_string()
            .contains("JOURNAL")
    );
    // the original file restores the identities
    std::fs::write(&file, good).unwrap();
    let out = send(&c, &remember("op-j6"), "toolu_journal012");
    assert!(out["result"]["isError"] == json!(false), "{out}");
    let sent = writes(&seen, "/memories");
    assert_eq!(sent[0].key, sent[1].key);
}

const DAY: i64 = 86_400_000_000;

fn attempt<'a>(id: &'a str, origin: Origin) -> Attempt<'a> {
    Attempt {
        id,
        origin,
        tool: "memory_remember",
        payload_digest: "d",
    }
}

#[test]
fn an_expired_record_keeps_refusing_the_id() {
    let c = case();
    let gen_ = c.generation();
    let here = c.journal_scope(&gen_);
    let other = Scope {
        session_id: "ses_other",
        ..here
    };
    let id = logical_id("memory_remember", "op-j7");
    let go =
        |s: Scope, at: i64, days: u64| begin(&c.layout, s, attempt(&id, Origin::Caller), at, days);
    let t0 = 1_000 * DAY;
    go(here, t0, 30).unwrap();
    // a retry inside the retention is still the same identity
    assert!(matches!(
        go(here, t0 + 29 * DAY, 30),
        Ok(Began::Retry(State::Pending))
    ));
    // past it, only the identity remains: never a fresh write, in any conversation, ever
    for (s, at) in [(here, 31), (other, 32), (here, 400), (here, 4_000)] {
        assert_eq!(go(s, t0 + at * DAY, 30), Err(Refusal::Expired));
    }
    let (live, usage) = memory_agent::journal::inspect(&c.layout).unwrap();
    assert_eq!(
        (live.len(), usage.tombstones),
        (0, 1),
        "recovery metadata went"
    );
    // a retention of 0 is raised to the floor: an entry is not expired a moment after it is made
    let id2 = logical_id("memory_remember", "op-j7b");
    let a = attempt(&id2, Origin::Caller);
    begin(&c.layout, here, a, t0, 0).unwrap();
    assert!(begin(&c.layout, here, a, t0 + 1_000_000, 0).is_ok());
}

#[test]
fn concurrent_attempts_leave_one_consistent_record() {
    let c = case();
    let id = logical_id("memory_remember", "op-j8");
    let gen_ = c.generation();
    let results: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    let a = attempt(&id, Origin::Caller);
                    let now = memory_core::time::now_us();
                    begin(&c.layout, c.journal_scope(&gen_), a, now, 30).unwrap()
                })
            })
            .collect();
        all.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(
        results.iter().filter(|r| **r == Began::Fresh).count(),
        1,
        "{results:?}"
    );
    assert_eq!(c.pending().len(), 1);
}

#[test]
fn the_owner_can_inspect_operations_read_only() {
    let c = case();
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-j10"), "toolu_journal018");
    let v = memory_agent::journal::inspect(&c.layout).unwrap();
    assert_eq!((v.0.len(), v.0[0].state), (1, State::Pending));
    let text = serde_json::to_string(&v.0).unwrap();
    assert!(!text.contains("op-j10") && !text.contains("zzsecretcontent"));
    // inspecting changes nothing
    assert_eq!(memory_agent::journal::inspect(&c.layout).unwrap(), v);
}

// ---------------------------------------------------------------------------------------------
// WP-05A: generated identities, outcomes, capacity, recovery.

fn detail(out: &Value) -> Value {
    out["result"]["structuredContent"]["error"].clone()
}

#[test]
fn a_write_without_an_id_is_recorded_under_a_generated_one_before_it_is_sent() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let plain = json!({"title": "decision", "content": "zzsecretcontent"});
    let out = send(&c, &plain, "toolu_auto000001");
    let sent = writes(&seen, "/memories");
    let id = sent[0].operation["id"].as_str().unwrap();
    assert!(
        sent[0].journal.contains(id),
        "on disk BEFORE the request arrived"
    );
    assert!(sent[0].journal.contains("pending"));
    // the caller is told which operation is in doubt, and can repeat exactly that one
    let e = detail(&out);
    assert_eq!(e["outcome"], "unknown", "{out}");
    let name = e["operation_id"].as_str().unwrap().to_string();
    assert!(name.starts_with("auto-") && !sent[0].journal.contains(&name));
    let mut again = plain.clone();
    again["operation_id"] = json!(name);
    let _ = send(&c, &again, "toolu_auto000002");
    let sent = writes(&seen, "/memories");
    assert_eq!((sent.len(), &sent[0].key), (2, &sent[1].key));
    // with other arguments it is refused, and an id nobody was given starts nothing
    let mut other = again.clone();
    other["content"] = json!("something else");
    let out = send(&c, &other, "toolu_auto000003");
    assert_eq!(detail(&out)["code"], "OPERATION_ID_CONFLICT");
    other["operation_id"] = json!("auto-op_00000000000000000000000000000000");
    let out = send(&c, &other, "toolu_auto000004");
    assert_eq!(detail(&out)["code"], "OPERATION_ID_UNKNOWN");
    assert_eq!(writes(&seen, "/memories").len(), 2);
    // the same payload without an id is a separate write, never inferred to be a retry
    let _ = send(&c, &plain, "toolu_auto000005");
    let sent = writes(&seen, "/memories");
    assert_ne!(sent[0].key, sent[2].key);
}

#[test]
fn a_refusal_settles_only_an_operation_whose_every_attempt_is_known() {
    let c = case();
    // refused at the first attempt: nothing was written
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 400);
    let out = send(&c, &remember("op-r1"), "toolu_settle0001");
    assert!(detail(&out)["outcome"].is_null(), "{out}");
    assert!(c.pending().is_empty());
    // tried again after the refusal, with an unknown outcome: in doubt, not "refused"
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-r1"), "toolu_settle0006");
    assert_eq!(c.pending().len(), 1);
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-r1"), "toolu_settle0007");
    assert!(c.pending().is_empty());
    // unknown first, refused later: the first attempt may still have written
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-r2"), "toolu_settle0002");
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 400);
    let _ = send(&c, &remember("op-r2"), "toolu_settle0003");
    assert_eq!(c.pending().len(), 1);
    // and answered: done, whatever a later attempt meets
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-r2"), "toolu_settle0004");
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let _ = send(&c, &remember("op-r2"), "toolu_settle0005");
    assert!(c.pending().is_empty());
}

#[test]
fn a_checkpoint_save_is_an_operation() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let args = json!({"action": "save", "task": "t", "remaining": ["r"], "operation_id": "cp-1"});
    for id in ["toolu_cp00000001", "toolu_cp00000002"] {
        c.announce("memory_checkpoint", &args, id);
        let _ = c.call("memory_checkpoint", &args, id);
    }
    let sent = writes(&seen, "/checkpoints");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].operation, sent[1].operation);
    assert_eq!(sent[0].operation["tool"], "memory_checkpoint");
    assert_eq!(sent[0].operation["session_id"], sent[0].body["session_id"]);
}

/// Fills the journal file directly: entries in one state, some of them generated.
fn fill(c: &Case, entries: usize, state: &str, generated: bool, tombstones: usize) {
    let gen_ = c.generation();
    let list: Vec<Value> = (0..entries)
        .map(|i| {
            json!({"id": format!("{i:032x}"), "tool": "memory_remember", "workspace_id": "ws_synthetic",
                "principal_id": "pr_synthetic", "conversation": c.code, "session_id": "ses_synthetic",
                "generation": gen_, "payload_digest": "d", "state": state, "generated": generated,
                "created_us": i, "updated_us": memory_core::time::now_us()})
        })
        .collect();
    let dead: Vec<String> = (0..tombstones)
        .map(|i| format!("{:032x}", 1 << 40 | i))
        .collect();
    std::fs::create_dir_all(c.journal_file().parent().unwrap()).unwrap();
    let file = json!({"format": "kaiwen.operation-journal/2", "entries": list, "tombstones": dead});
    std::fs::write(c.journal_file(), file.to_string()).unwrap();
}

#[test]
fn a_full_journal_drops_finished_metadata_never_an_identity() {
    use memory_agent::journal::{MAX_ENTRIES, MAX_TOMBSTONES};
    let c = case();
    let gen_ = c.generation();
    let now = memory_core::time::now_us();
    let go =
        |id: &str, o: Origin| begin(&c.layout, c.journal_scope(&gen_), attempt(id, o), now, 30);
    let new = |n: usize| logical_id("memory_remember", &format!("new-{n}"));
    let usage = || memory_agent::journal::inspect(&c.layout).unwrap().1;
    let first = format!("{:032x}", 0);

    // every outcome unknown: nothing may go, so nothing new starts
    fill(&c, MAX_ENTRIES, "pending", false, 0);
    for o in [Origin::Caller, Origin::Generated] {
        assert!(
            matches!(go(&new(1), o), Err(Refusal::Unavailable(_))),
            "{o:?}"
        );
    }
    assert!(
        matches!(go(&first, Origin::Caller), Ok(Began::Retry(_))),
        "a recorded one goes on"
    );

    // finished, caller-chosen: the oldest becomes a tombstone and stays refused
    fill(&c, MAX_ENTRIES, "done", false, 0);
    assert_eq!(go(&new(2), Origin::Caller), Ok(Began::Fresh));
    assert_eq!((usage().entries, usage().tombstones), (MAX_ENTRIES, 1));
    assert_eq!(go(&first, Origin::Caller), Err(Refusal::Expired));

    // finished, generated: no tombstone is needed, the id cannot come back as a new write
    fill(&c, MAX_ENTRIES, "done", true, 0);
    assert_eq!(go(&new(3), Origin::Generated), Ok(Began::Fresh));
    assert_eq!(usage().tombstones, 0);
    assert_eq!(go(&first, Origin::Recorded), Err(Refusal::Unknown));

    // no room for another tombstone: caller-chosen ids stop, nothing is forgotten
    fill(&c, MAX_ENTRIES, "done", false, MAX_TOMBSTONES);
    assert!(matches!(
        go(&new(4), Origin::Caller),
        Err(Refusal::Unavailable(_))
    ));
    assert!(matches!(
        go(&new(4), Origin::Generated),
        Err(Refusal::Unavailable(_))
    ));
    assert!(matches!(
        go(&first, Origin::Caller),
        Ok(Began::Retry(State::Done))
    ));
    fill(&c, 1, "done", true, MAX_TOMBSTONES);
    assert!(matches!(
        go(&new(5), Origin::Caller),
        Err(Refusal::Unavailable(_))
    ));
    assert_eq!(
        go(&new(5), Origin::Generated),
        Ok(Began::Fresh),
        "generated ids need no tombstone"
    );
    assert_eq!(usage().tombstones, MAX_TOMBSTONES);
}

#[test]
fn a_journal_of_the_first_format_keeps_its_identities() {
    let c = case();
    let gen_ = c.generation();
    let now = memory_core::time::now_us();
    let (live, dead, doubt) = (
        logical_id("memory_remember", "old-live"),
        logical_id("memory_remember", "old-dead"),
        logical_id("memory_remember", "old-doubt"),
    );
    let entry = |family: &str, state: &str| {
        json!({"key": "mcpop-x", "family": family, "tool": "memory_remember", "workspace_id": "ws_synthetic",
            "principal_id": "pr_synthetic", "session_id": "ses_synthetic", "generation": gen_,
            "payload_digest": "d", "state": state, "created_us": now, "updated_us": now})
    };
    std::fs::create_dir_all(c.journal_file().parent().unwrap()).unwrap();
    let file = json!({"format": "kaiwen.operation-journal/1", "entries": [entry(&live, "done"), entry(&dead, "expired"), entry(&doubt, "pending")]});
    std::fs::write(c.journal_file(), file.to_string()).unwrap();
    let go = |id: &str| {
        let s = c.journal_scope(&gen_);
        begin(&c.layout, s, attempt(id, Origin::Caller), now, 30)
    };
    assert_eq!(go(&live), Ok(Began::Retry(State::Done)));
    assert_eq!(go(&dead), Err(Refusal::Expired));
    // still in doubt: the same authorization may repeat it, a later one may not
    assert_eq!(go(&doubt), Ok(Began::Retry(State::Pending)));
    let later = Scope {
        generation: "a-later-generation",
        ..c.journal_scope(&gen_)
    };
    for id in [&live, &doubt] {
        let a = attempt(id, Origin::Caller);
        assert_eq!(
            begin(&c.layout, later, a, now, 30),
            Err(Refusal::EarlierAuthorization)
        );
    }
    assert!(
        std::fs::read_to_string(c.journal_file())
            .unwrap()
            .contains("operation-journal/2")
    );
}

#[test]
#[allow(clippy::result_large_err)]
fn recovery_repeats_the_recorded_request_and_bypasses_nothing() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let args = json!({"title": "decision", "content": "zzsecretcontent"});
    let _ = send(&c, &args, "toolu_recover001");
    let id = c.pending()[0].operation.clone();
    let api = || Api {
        layout: c.layout.clone(),
        timeout: Duration::from_secs(10),
        daemon_alive: |_| true,
    };
    let recover = |a: &Value| {
        let entry = memory_agent::journal::recorded(&c.layout, &id[..12], None).unwrap();
        mcp::recover(api(), c.root.clone(), &entry, a.as_object().unwrap())
    };
    let seen = {
        drop(seen);
        fake_daemon(c.layout.data_dir.as_path(), 200)
    };
    let sent = || writes(&seen, "/memories").len();
    // another payload, another tool's payload, another operation's id
    for (bad, code) in [
        (
            json!({"title": "decision", "content": "other"}),
            "OPERATION_ID_CONFLICT",
        ),
        (json!({"query": "x"}), "INVALID_ARGUMENT"),
        (
            json!({"title": "decision", "content": "zzsecretcontent", "operation_id": "mine"}),
            "INVALID_ARGUMENT",
        ),
    ] {
        assert_eq!(recover(&bad).unwrap_err().code(), code);
    }
    assert_eq!(sent(), 0);
    recover(&args).unwrap();
    assert_eq!(writes(&seen, "/memories")[0].operation["id"], json!(id));
    assert!(c.pending().is_empty());
    // a completed operation may be repeated (the vault replays it) and stays what it is
    recover(&args).unwrap();
    assert_eq!(sent(), 2);
    // no consent, no recovery; a new consent does not adopt it either
    consent::revoke(&c.layout, &c.code).unwrap();
    assert_eq!(recover(&args).unwrap_err().code(), "CAPTURE_NOT_AUTHORIZED");
    let code = consent::note_pending(&c.layout, "ws_synthetic", "conversation");
    consent::allow(&c.layout, &code, true, true).unwrap();
    assert_eq!(recover(&args).unwrap_err().code(), "CAPTURE_NOT_AUTHORIZED");
    assert_eq!(sent(), 2);
}

/// The vault decides first, the local copy follows; neither side alone authorizes.
#[test]
fn consent_is_local_only_after_the_vault_recorded_it_and_gone_even_if_it_cannot_be_told() {
    let c = case();
    let before = consent::current(&c.layout, &c.code).unwrap();
    let e = consent::allow_as(&c.layout, &c.code, true, true, |_| Err("down".into()));
    assert!(e.is_err());
    assert_eq!(consent::current(&c.layout, &c.code), Some(before));
    let new = consent::allow_as(&c.layout, &c.code, true, false, |_| Ok("cg_1".into())).unwrap();
    assert_eq!(new.token(), format!("{}:cg_1", c.code));
    // the vault cannot be reached: gone here at once, noted, and finished by repeating
    assert!(consent::revoke_as(&c.layout, &c.code, |_| Err("down".into())).is_err());
    assert_eq!(consent::current(&c.layout, &c.code), None);
    assert_eq!(consent::unconfirmed(&c.layout).len(), 1);
    consent::revoke_as(&c.layout, &c.code, |_| Ok(())).unwrap();
    assert!(consent::unconfirmed(&c.layout).is_empty());
}

/// A call that never leaves this process leaves nothing in doubt.
#[test]
fn a_call_that_is_never_sent_is_not_left_pending() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    // fails its own validation: not even recorded, so the id stays free for the corrected call
    let bad = json!({"memory_id": "not/an id", "expected_revision": 1, "content": "x", "operation_id": "op-v"});
    c.announce("memory_update", &bad, "toolu_never0001");
    let out = c.call("memory_update", &bad, "toolu_never0001");
    assert_eq!(detail(&out)["code"], "INVALID_ARGUMENT", "{out}");
    let (all, _) = memory_agent::journal::inspect(&c.layout).unwrap();
    assert!(all.is_empty());
    let good = json!({"memory_id": "mem_1", "expected_revision": 1, "content": "x", "operation_id": "op-v"});
    c.announce("memory_update", &good, "toolu_never0002");
    let out = c.call("memory_update", &good, "toolu_never0002");
    assert!(detail(&out).is_null(), "{out}");
    assert_eq!(writes(&seen, "/memories/mem_1").len(), 1);
    // no daemon at all: recorded, refused at once, and the caller may try the same id again
    std::fs::remove_file(c.layout.data_dir.join("runtime.json")).unwrap();
    let out = send(&c, &remember("op-down"), "toolu_never0003");
    assert_eq!(detail(&out)["outcome"], "not_sent", "{out}");
    assert_eq!(detail(&out)["operation_id"], "op-down");
    assert!(c.pending().is_empty());
}

#[test]
fn a_committed_write_whose_answer_does_not_fit_is_not_reported_as_failed() {
    let c = case();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(
        c.layout.data_dir.join("runtime.json"),
        json!({"address": listener.local_addr().unwrap().to_string()}).to_string(),
    )
    .unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            // the whole request, then the answer
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let body = json!({"id": "mem_1", "content": "x".repeat(70_000)}).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 201 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let out = send(&c, &remember("op-big"), "toolu_big0000001");
    let e = detail(&out);
    assert_eq!(
        (e["code"].as_str(), e["outcome"].as_str()),
        (Some("RESULT_TOO_LARGE"), Some("committed")),
        "{out}"
    );
    assert_eq!(e["operation_id"], "op-big");
    assert!(c.pending().is_empty());
}

#[test]
#[allow(clippy::result_large_err)]
fn recovery_is_a_write_and_respects_the_external_source_mark() {
    let c = case();
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 503);
    let cp = json!({"action": "save", "task": "t", "remaining": ["r"]});
    c.announce("memory_checkpoint", &cp, "toolu_cprecov001");
    let _ = c.call("memory_checkpoint", &cp, "toolu_cprecov001");
    let id = c.pending()[0].operation.clone();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let api = Api {
        layout: c.layout.clone(),
        timeout: Duration::from_secs(10),
        daemon_alive: |_| true,
    };
    let entry = memory_agent::journal::recorded(&c.layout, &id, None).unwrap();
    let go = |a: &Value| mcp::recover(api.clone(), c.root.clone(), &entry, a.as_object().unwrap());
    // a read through the same tool is not the recorded write
    assert_eq!(
        go(&json!({"action": "latest"})).unwrap_err().code(),
        "INVALID_ARGUMENT"
    );
    // after external content entered the conversation nothing of it is written, recovered or not
    let mark = c.layout.sessions().join("external").join(&c.code);
    std::fs::create_dir_all(mark.parent().unwrap()).unwrap();
    std::fs::write(&mark, b"").unwrap();
    assert_eq!(go(&cp).unwrap_err().code(), "CAPTURE_NOT_AUTHORIZED");
    assert!(seen.lock().unwrap().is_empty());
    std::fs::remove_file(&mark).unwrap();
    go(&cp).unwrap();
    assert_eq!(writes(&seen, "/checkpoints").len(), 1);
}

#[test]
fn digests_can_be_scrubbed_and_one_id_in_two_workspaces_is_named_by_workspace() {
    let c = case();
    let gen_ = c.generation();
    let now = memory_core::time::now_us();
    let id = logical_id("memory_remember", "op-two");
    let here = c.journal_scope(&gen_);
    let there = Scope {
        workspace_id: "ws_other",
        ..here
    };
    for s in [here, there] {
        begin(&c.layout, s, attempt(&id, Origin::Caller), now, 30).unwrap();
    }
    let e = memory_agent::journal::recorded(&c.layout, &id, None).unwrap_err();
    assert!(e.contains("--workspace"), "{e}");
    let one = memory_agent::journal::recorded(&c.layout, &id, Some("ws_other")).unwrap();
    assert_eq!(one.workspace_id, "ws_other");
    // a scrubbed entry keeps its identity; no request matches it any more
    let n = memory_agent::journal::scrub(&c.layout, "ws_synthetic", |_| true).unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        begin(&c.layout, here, attempt(&id, Origin::Caller), now, 30),
        Err(Refusal::Conflict)
    );
    assert!(matches!(
        begin(&c.layout, there, attempt(&id, Origin::Caller), now, 30),
        Ok(Began::Retry(_))
    ));
}

/// F02: the tool is part of the identity the adapter derives.
#[test]
fn one_caller_id_under_two_tools_is_two_operations() {
    let c = case();
    let seen = fake_daemon(c.layout.data_dir.as_path(), 200);
    let _ = send(&c, &remember("op-shared"), "toolu_tools00001");
    let link =
        json!({"kind": "related_to", "src": "mem_a", "dst": "mem_b", "operation_id": "op-shared"});
    c.announce("memory_link", &link, "toolu_tools00002");
    let out = c.call("memory_link", &link, "toolu_tools00002");
    assert!(detail(&out).is_null(), "{out}");
    let (a, b) = (
        &writes(&seen, "/memories")[0],
        &writes(&seen, "/relations")[0],
    );
    assert_ne!(a.operation["id"], b.operation["id"]);
    assert_eq!(
        a.operation["id"],
        json!(logical_id("memory_remember", "op-shared"))
    );
    assert_eq!(
        b.operation["id"],
        json!(logical_id("memory_link", "op-shared"))
    );
}

/// Expiry of an operation whose outcome is unknown: after the retention its recovery metadata goes
/// like any other's, and its identity stays refused.
#[test]
fn an_operation_in_doubt_expires_into_a_refused_identity() {
    let c = case();
    let gen_ = c.generation();
    let s = c.journal_scope(&gen_);
    let t0 = 2_000 * DAY;
    let (mine, made) = (
        logical_id("memory_remember", "doubt"),
        logical_id("memory_remember", "auto-x"),
    );
    begin(&c.layout, s, attempt(&mine, Origin::Caller), t0, 30).unwrap();
    begin(&c.layout, s, attempt(&made, Origin::Generated), t0, 30).unwrap();
    assert_eq!(c.pending().len(), 2);
    let later = t0 + 31 * DAY;
    assert_eq!(
        begin(&c.layout, s, attempt(&mine, Origin::Caller), later, 30),
        Err(Refusal::Expired)
    );
    assert_eq!(
        begin(&c.layout, s, attempt(&made, Origin::Recorded), later, 30),
        Err(Refusal::Unknown)
    );
    let (all, usage) = memory_agent::journal::inspect(&c.layout).unwrap();
    assert!(all.is_empty());
    assert_eq!(usage.tombstones, 1, "only the caller-chosen id needs one");
}

/// A write refused at its first attempt is known not to have happened: if it is tried again and
/// that attempt never leaves the process either, it is still not in doubt.
#[test]
fn a_refused_write_tried_again_without_reaching_the_daemon_is_not_in_doubt() {
    let c = case();
    let _seen = fake_daemon(c.layout.data_dir.as_path(), 400);
    let _ = send(&c, &remember("op-again"), "toolu_again00001");
    std::fs::remove_file(c.layout.data_dir.join("runtime.json")).unwrap();
    let out = send(&c, &remember("op-again"), "toolu_again00002");
    assert_eq!(detail(&out)["outcome"], "not_sent", "{out}");
    assert!(c.pending().is_empty());
}
