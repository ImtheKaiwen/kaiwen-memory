//! Incremental transcript capture on SYNTHETIC files only (temporary directories).

use kaiwen_integration_spike::adapters::Client;
use kaiwen_integration_spike::event::EventType;
use kaiwen_integration_spike::transcript::{
    Denied, Fault, IngestError, Ingestor, MAX_LINE_BYTES, PathPolicy, SourceSpec,
};
use rusqlite::Connection;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const NOW: &str = "2026-12-03T10:00:00Z";

struct Env {
    dir: TempDir,
}

impl Env {
    fn new() -> Self {
        Env {
            dir: TempDir::new().unwrap(),
        }
    }
    fn db(&self) -> PathBuf {
        self.dir.path().join("events.db")
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn ingestor(&self, chunk: usize) -> Ingestor {
        Ingestor::open(
            &self.db(),
            PathPolicy::new(vec![self.dir.path().to_path_buf()]),
            chunk,
        )
        .unwrap()
    }
    fn spec(&self, ws: &str, file: &str) -> SourceSpec {
        SourceSpec {
            workspace: ws.into(),
            principal: "local-user".into(),
            project: "demo".into(),
            client: Client::ClaudeCode,
            client_version: None,
            default_session: "sess-1".into(),
            path: self.file(file),
        }
    }
}

fn line(kind: &str, text: &str) -> String {
    serde_json::json!({"kind": kind, "text": text, "session": "sess-1", "ts": "2026-12-03T09:00:00Z"}).to_string() + "\n"
}

fn append(p: &Path, s: &[u8]) {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .unwrap()
        .write_all(s)
        .unwrap();
}

#[test]
fn incremental_reads_use_persisted_offsets() {
    let e = Env::new();
    let f = e.file("t.jsonl");
    append(
        &f,
        format!(
            "{}{}{}",
            line("user", "bir"),
            line("assistant", "iki"),
            line("tool_result", "üç")
        )
        .as_bytes(),
    );
    let spec = e.spec("ws1", "t.jsonl");
    let mut ing = e.ingestor(64);
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.rejected, r.duplicates), (3, 0, 0));
    assert_eq!(r.offset, std::fs::metadata(&f).unwrap().len());
    append(
        &f,
        format!("{}{}", line("user", "dört"), line("assistant", "beş")).as_bytes(),
    );
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!(r.accepted, 2, "only the new records are read");
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.duplicates), (0, 0), "no new data, no work");
    assert_eq!(ing.event_count("ws1", "local-user"), 5);
    // a fresh process (new Ingestor on the same database) continues from the persisted offset
    let mut ing2 = e.ingestor(64);
    append(&f, line("user", "altı").as_bytes());
    let r = ing2.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.duplicates), (1, 0));
    assert_eq!(ing2.event_count("ws1", "local-user"), 6);
}

#[test]
fn a_partial_trailing_line_is_never_consumed_early() {
    let e = Env::new();
    let f = e.file("t.jsonl");
    let full = line("user", "tamamlanmamış satır");
    let (a, b) = full.as_bytes().split_at(full.len() / 2);
    append(&f, line("assistant", "complete").as_bytes());
    append(&f, a);
    let mut ing = e.ingestor(32);
    let spec = e.spec("ws1", "t.jsonl");
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!(r.accepted, 1);
    assert_eq!(
        r.partial_tail_bytes as usize,
        a.len(),
        "the partial record stays unread"
    );
    assert_eq!(
        ing.rejection_count("ws1", "local-user"),
        0,
        "a partial record is not malformed"
    );
    append(&f, b);
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.partial_tail_bytes), (1, 0));
    assert_eq!(ing.event_count("ws1", "local-user"), 2);
}

#[test]
fn utf8_and_turkish_text_survive_every_chunk_boundary() {
    let text = "İstanbul'da şirketin ığdır çalışması: ÖĞRENCİ ışık üzümlü yağmurlu 日本語 😀";
    let mut baseline: Option<Vec<String>> = None;
    for chunk in 16..=80usize {
        let e = Env::new();
        append(
            &e.file("t.jsonl"),
            format!("{}{}", line("user", text), line("assistant", text)).as_bytes(),
        );
        let mut ing = e.ingestor(chunk);
        let r = ing.ingest(&e.spec("ws1", "t.jsonl"), NOW).unwrap();
        assert_eq!((r.accepted, r.rejected), (2, 0), "chunk {chunk}");
        let texts: Vec<String> = ing
            .events("ws1", "local-user")
            .iter()
            .map(|ev| ev.payload["text"].as_str().unwrap().to_string())
            .collect();
        assert!(
            texts.iter().all(|t| t == text),
            "chunk {chunk}: text altered"
        );
        match &baseline {
            None => baseline = Some(texts),
            Some(b) => assert_eq!(&texts, b),
        }
    }
}

#[test]
fn crlf_line_endings_are_handled() {
    let e = Env::new();
    append(
        &e.file("t.jsonl"),
        format!(
            "{}\r\n{}\r\n",
            line("user", "bir").trim_end(),
            line("assistant", "iki").trim_end()
        )
        .as_bytes(),
    );
    let mut ing = e.ingestor(64);
    let r = ing.ingest(&e.spec("ws1", "t.jsonl"), NOW).unwrap();
    assert_eq!((r.accepted, r.rejected), (2, 0));
}

#[test]
fn lost_offsets_cause_duplicates_to_be_detected_not_stored() {
    let e = Env::new();
    append(
        &e.file("t.jsonl"),
        format!(
            "{}{}{}",
            line("user", "a"),
            line("user", "a"),
            line("assistant", "b")
        )
        .as_bytes(),
    );
    let mut ing = e.ingestor(64);
    let spec = e.spec("ws1", "t.jsonl");
    ing.ingest(&spec, NOW).unwrap();
    // two identical lines at different offsets are two distinct records
    assert_eq!(ing.event_count("ws1", "local-user"), 3);
    // simulate losing the offset (crash of a naive implementation): everything is re-read
    Connection::open(e.db())
        .unwrap()
        .execute(
            "UPDATE sources SET byte_offset = 0, head_fp = '', fp_len = 0",
            [],
        )
        .unwrap();
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.duplicates), (0, 3), "idempotent re-read");
    assert_eq!(ing.event_count("ws1", "local-user"), 3);
}

#[test]
fn failure_before_commit_loses_nothing_and_advances_no_offset() {
    let e = Env::new();
    append(
        &e.file("t.jsonl"),
        format!("{}{}", line("user", "x"), line("assistant", "y")).as_bytes(),
    );
    let spec = e.spec("ws1", "t.jsonl");
    let mut ing = e.ingestor(64);
    ing.fault = Fault::BeforeCommit;
    assert_eq!(
        ing.ingest(&spec, NOW),
        Err(IngestError::Injected("before commit"))
    );
    let key = Ingestor::source_key(&std::fs::canonicalize(e.file("t.jsonl")).unwrap());
    assert_eq!(
        ing.event_count("ws1", "local-user"),
        0,
        "nothing became visible"
    );
    assert_eq!(
        ing.offset("ws1", "local-user", &key),
        Some(0),
        "offset must NOT advance without durable acceptance"
    );
    // restart and retry: accepted exactly once
    let mut ing2 = e.ingestor(64);
    let r = ing2.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.duplicates), (2, 0));
}

#[test]
fn failure_after_commit_keeps_records_and_the_retry_does_not_duplicate() {
    // The durability boundary is the chunk: with a large chunk both records commit together; with
    // a tiny chunk the crash happens after the first record only. Either way: no loss, no duplicate.
    for (chunk, durable_at_crash) in [(4096usize, 2u64), (64, 1)] {
        let e = Env::new();
        append(
            &e.file("t.jsonl"),
            format!("{}{}", line("user", "x"), line("assistant", "y")).as_bytes(),
        );
        let spec = e.spec("ws1", "t.jsonl");
        let mut ing = e.ingestor(chunk);
        ing.fault = Fault::AfterCommit; // the process "dies" after durability, before reporting
        assert!(matches!(
            ing.ingest(&spec, NOW),
            Err(IngestError::Injected(_))
        ));
        drop(ing);
        let mut ing2 = e.ingestor(chunk);
        assert_eq!(
            ing2.event_count("ws1", "local-user"),
            durable_at_crash,
            "chunk {chunk}: accepted data survived the crash"
        );
        let r = ing2.ingest(&spec, NOW).unwrap();
        assert_eq!(
            (r.accepted, r.duplicates),
            (2 - durable_at_crash, 0),
            "chunk {chunk}: offset persisted with the records"
        );
        assert_eq!(ing2.event_count("ws1", "local-user"), 2);
    }
}

#[test]
fn truncation_resets_the_offset_and_keeps_history() {
    let e = Env::new();
    let f = e.file("t.jsonl");
    append(
        &f,
        format!(
            "{}{}{}",
            line("user", "one"),
            line("user", "two"),
            line("user", "three")
        )
        .as_bytes(),
    );
    let spec = e.spec("ws1", "t.jsonl");
    let mut ing = e.ingestor(64);
    ing.ingest(&spec, NOW).unwrap();
    std::fs::write(&f, line("assistant", "fresh start")).unwrap(); // truncated and rewritten, shorter
    let r = ing.ingest(&spec, NOW).unwrap();
    assert!(r.truncated || r.rotated_or_replaced);
    assert_eq!(r.accepted, 1);
    assert_eq!(
        ing.event_count("ws1", "local-user"),
        4,
        "old events are history and are not deleted"
    );
}

#[test]
fn replacement_by_a_longer_file_is_detected_and_identical_prefixes_dedupe() {
    let e = Env::new();
    let f = e.file("t.jsonl");
    let first = line("user", "same first record");
    append(&f, first.as_bytes());
    let spec = e.spec("ws1", "t.jsonl");
    let mut ing = e.ingestor(64);
    ing.ingest(&spec, NOW).unwrap();
    // replaced: same first record, then new content, strictly longer than before
    std::fs::write(
        &f,
        format!("{first}{}", line("assistant", "new second record")),
    )
    .unwrap();
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!(
        (r.accepted, r.duplicates),
        (1, 0),
        "the shared prefix was already consumed (offset kept)"
    );
    // replaced by DIFFERENT content of larger size: fingerprint mismatch
    std::fs::write(
        &f,
        format!(
            "{}{}{}",
            line("user", "completely different"),
            line("user", "x"),
            line("user", "y")
        ),
    )
    .unwrap();
    let r = ing.ingest(&spec, NOW).unwrap();
    assert!(r.rotated_or_replaced, "head fingerprint changed");
    assert_eq!(r.accepted, 3);
}

#[test]
fn missing_transcripts_are_reported_and_resume_when_they_appear() {
    let e = Env::new();
    let spec = e.spec("ws1", "later.jsonl");
    let mut ing = e.ingestor(64);
    let r = ing.ingest(&spec, NOW).unwrap();
    assert!(r.missing && r.accepted == 0);
    append(&e.file("later.jsonl"), line("user", "arrived").as_bytes());
    let r = ing.ingest(&spec, NOW).unwrap();
    assert!(!r.missing);
    assert_eq!(r.accepted, 1);
}

#[test]
fn malformed_records_are_quarantined_durably_and_never_block_progress() {
    let e = Env::new();
    let mut data: Vec<u8> = Vec::new();
    data.extend(line("user", "good 1").as_bytes());
    data.extend(b"{not json at all\n");
    data.extend(b"[1,2,3]\n");
    data.extend(br#"{"kind":"mystery","text":"?"}"#);
    data.push(b'\n');
    data.extend([0xff, 0xfe, 0x41, b'\n']); // invalid UTF-8
    data.extend(line("assistant", "good 2").as_bytes());
    append(&e.file("t.jsonl"), &data);
    let spec = e.spec("ws1", "t.jsonl");
    let mut ing = e.ingestor(64);
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!((r.accepted, r.rejected), (2, 4));
    assert_eq!(
        ing.rejection_reasons("ws1", "local-user"),
        [
            "malformed_json",
            "not_an_object",
            "unknown_kind",
            "invalid_utf8"
        ]
    );
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!(
        (r.accepted, r.rejected),
        (0, 0),
        "rejections are not re-recorded"
    );
    assert_eq!(ing.rejection_count("ws1", "local-user"), 4);
}

#[test]
fn oversize_lines_are_rejected_with_bounded_memory_and_ingestion_continues() {
    let e = Env::new();
    let f = e.file("t.jsonl");
    append(&f, line("user", "before").as_bytes());
    append(&f, "x".repeat(MAX_LINE_BYTES + 10).as_bytes());
    append(&f, b"\n");
    append(&f, line("assistant", "after").as_bytes());
    let spec = e.spec("ws1", "t.jsonl");
    let mut ing = e.ingestor(4096);
    let r = ing.ingest(&spec, NOW).unwrap();
    assert_eq!(r.accepted, 2);
    assert!(
        ing.rejection_reasons("ws1", "local-user")
            .iter()
            .any(|x| x == "oversize_line")
    );
    assert_eq!(ing.events("ws1", "local-user").len(), 2);
}

#[test]
fn denied_paths_traversal_and_outside_roots_are_never_opened() {
    let e = Env::new();
    let mut ing = e.ingestor(64);
    std::fs::create_dir_all(e.file(".ssh")).unwrap();
    for name in [
        ".env",
        "id_rsa",
        "server.pem",
        "secrets.json",
        ".ssh/anything.jsonl",
    ] {
        append(
            &e.file(name),
            line("user", "should never be read").as_bytes(),
        );
        let mut spec = e.spec("ws1", "t.jsonl");
        spec.path = e.file(name);
        assert!(
            matches!(
                ing.ingest(&spec, NOW),
                Err(IngestError::Denied(Denied::DeniedName(_)))
            ),
            "{name}"
        );
    }
    let mut spec = e.spec("ws1", "t.jsonl");
    spec.path = e.dir.path().join("sub").join("..").join("x.jsonl");
    assert_eq!(
        ing.ingest(&spec, NOW),
        Err(IngestError::Denied(Denied::Traversal))
    );
    let outside = TempDir::new().unwrap();
    append(
        &outside.path().join("o.jsonl"),
        line("user", "outside").as_bytes(),
    );
    spec.path = outside.path().join("o.jsonl");
    assert_eq!(
        ing.ingest(&spec, NOW),
        Err(IngestError::Denied(Denied::OutsideAllowedRoots))
    );
    assert_eq!(ing.event_count("ws1", "local-user"), 0);
    // an allowed file next to the denied ones works
    append(&e.file("ok.jsonl"), line("user", "fine").as_bytes());
    assert_eq!(
        ing.ingest(&e.spec("ws1", "ok.jsonl"), NOW)
            .unwrap()
            .accepted,
        1
    );
}

#[test]
fn secrets_never_reach_the_event_store() {
    let e = Env::new();
    let secret = format!("{}{}", "ghp_", "abcdefghijklmnopqrstuvwxyz0123456789");
    let pw = format!("password: {}", "correct-horse-battery");
    append(
        &e.file("t.jsonl"),
        format!(
            "{}{}",
            line("user", &format!("use {secret} please")),
            line("assistant", &format!("config {pw} ok"))
        )
        .as_bytes(),
    );
    let mut ing = e.ingestor(64);
    ing.ingest(&e.spec("ws1", "t.jsonl"), NOW).unwrap();
    let dump: String = ing
        .events("ws1", "local-user")
        .iter()
        .map(|ev| ev.to_json().to_string())
        .collect();
    assert!(!dump.contains("abcdefghijklmnopqrstuvwxyz") && !dump.contains("correct-horse"));
    assert!(dump.contains("REDACTED"));
    let raw = Connection::open(e.db()).unwrap();
    let all: String = raw
        .prepare("SELECT json FROM events")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(
        !all.contains("abcdefghijklmnopqrstuvwxyz") && !all.contains("correct-horse"),
        "also not at rest in the database"
    );
    // rejections store only a redacted excerpt
    append(
        &e.file("m.jsonl"),
        format!("{{broken {secret}\n").as_bytes(),
    );
    ing.ingest(&e.spec("ws1", "m.jsonl"), NOW).unwrap();
    let ex: String = raw
        .prepare("SELECT excerpt FROM rejections")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(!ex.contains("abcdefghijklmnopqrstuvwxyz"));
}

#[test]
fn workspaces_are_isolated_even_for_the_same_file_and_session() {
    let e = Env::new();
    append(
        &e.file("shared.jsonl"),
        format!(
            "{}{}{}",
            line("user", "a"),
            line("user", "b"),
            line("assistant", "c")
        )
        .as_bytes(),
    );
    let mut ing = e.ingestor(64);
    let (a, b) = (
        e.spec("ws-a", "shared.jsonl"),
        e.spec("ws-b", "shared.jsonl"),
    );
    assert_eq!(ing.ingest(&a, NOW).unwrap().accepted, 3);
    assert_eq!(
        ing.ingest(&b, NOW).unwrap().accepted,
        3,
        "ws-b is independent of ws-a's offsets and events"
    );
    let (ea, eb) = (
        ing.events("ws-a", "local-user"),
        ing.events("ws-b", "local-user"),
    );
    assert_eq!((ea.len(), eb.len()), (3, 3));
    assert!(ea.iter().all(|x| x.workspace == "ws-a") && eb.iter().all(|x| x.workspace == "ws-b"));
    for x in &ea {
        assert!(
            eb.iter().all(|y| y.event_id != x.event_id),
            "ids are workspace-scoped"
        );
    }
    assert_eq!(ing.event_count("ws-c", "local-user"), 0);
    assert_eq!(
        ing.event_count("ws-a", "someone-else"),
        0,
        "principals are isolated too"
    );
}

#[test]
fn session_identity_changes_are_attributed_and_flagged() {
    let e = Env::new();
    let switched =
        serde_json::json!({"kind": "user", "text": "from another session", "session": "sess-2"})
            .to_string()
            + "\n";
    append(
        &e.file("t.jsonl"),
        format!(
            "{}{}{}",
            line("user", "one"),
            switched,
            line("assistant", "back")
        )
        .as_bytes(),
    );
    let mut ing = e.ingestor(64);
    ing.ingest(&e.spec("ws1", "t.jsonl"), NOW).unwrap();
    let evs = ing.events("ws1", "local-user");
    let other = evs
        .iter()
        .find(|x| x.session_id == "sess-2")
        .expect("attributed to its own session");
    assert_eq!(other.payload["session_switch"], true);
    assert_eq!(other.event_type, EventType::UserMessageCaptured);
    assert!(
        evs.iter()
            .filter(|x| x.session_id == "sess-1")
            .all(|x| x.payload.get("session_switch").is_none())
    );
}
