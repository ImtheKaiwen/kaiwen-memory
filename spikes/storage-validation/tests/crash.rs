//! Scenario F: crash recovery using an isolated child process that this test spawns and
//! (for the kill test) terminates. Process crashes only; power loss is NOT simulated.

use kaiwen_storage_spike::synth::{memory_id, populate};
use kaiwen_storage_spike::{Change, Store, StoreConfig, WriteRequest};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;
use tempfile::TempDir;

const CHILD: &str = env!("CARGO_BIN_EXE_crash-child");
const T: Duration = Duration::from_secs(30);

fn crash_req(key: &str, id: &str) -> WriteRequest {
    WriteRequest {
        principal: "child".into(),
        idempotency_key: key.into(),
        workspace: "ws-a".into(),
        author: "crash-child".into(),
        message: "crash test".into(),
        changes: vec![Change {
            memory_id: id.into(),
            expected_rev: None,
            content: "crash payload".into(),
        }],
    }
}

fn healthy(store: &Store) -> u64 {
    let mut r = store.reader().unwrap();
    let rep = r.snapshot_check().unwrap();
    assert!(rep.violations.is_empty(), "{:?}", rep.violations);
    assert!(r.integrity_problems().unwrap().is_empty());
    rep.head_seq
}

fn run_child(mode: &str, db: &std::path::Path) -> std::process::Output {
    Command::new(CHILD).arg(mode).arg(db).output().unwrap()
}

#[test]
fn crash_before_commit_loses_nothing_acknowledged_and_retry_commits_once() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("m.db");
    drop(Store::open(&db, StoreConfig::default()).unwrap());
    let out = run_child("crash-before-commit", &db);
    assert_eq!(
        out.status.code(),
        Some(86),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "nothing may have been acknowledged");

    let store = Store::open(&db, StoreConfig::default()).unwrap();
    assert_eq!(healthy(&store), 0, "uncommitted work must not be visible");
    assert!(
        store
            .reader()
            .unwrap()
            .get("ws-a", "mem-crash-1")
            .unwrap()
            .is_none()
    );
    // client retries with the same key: commits exactly once, not as a replay
    let rc = store
        .write(crash_req("k-before", "mem-crash-1"), T)
        .unwrap();
    assert!(!rc.replayed);
    assert_eq!(healthy(&store), 1);
}

#[test]
fn crash_after_commit_keeps_the_commit_and_retry_is_a_replay() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("m.db");
    drop(Store::open(&db, StoreConfig::default()).unwrap());
    let out = run_child("crash-after-commit", &db);
    assert_eq!(out.status.code(), Some(87));
    assert!(out.stdout.is_empty(), "the client never received an ack");

    let store = Store::open(&db, StoreConfig::default()).unwrap();
    assert_eq!(healthy(&store), 1, "durably committed before the crash");
    assert!(
        store
            .reader()
            .unwrap()
            .get("ws-a", "mem-crash-2")
            .unwrap()
            .is_some()
    );
    let rc = store.write(crash_req("k-after", "mem-crash-2"), T).unwrap();
    assert!(rc.replayed, "retry must not create a duplicate");
    assert_eq!(healthy(&store), 1);
    assert_eq!(
        store
            .reader()
            .unwrap()
            .history("ws-a", "mem-crash-2")
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn killed_mid_stream_every_acknowledged_write_is_present() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("m.db");
    {
        let store = Store::open(&db, StoreConfig::default()).unwrap();
        populate(&store, 40, 5, 40).unwrap();
    }
    let mut total_acked = 0usize;
    for round in 0..3 {
        let mut child = Command::new(CHILD)
            .args([
                "load",
                db.to_str().unwrap(),
                "40",
                &(round * 1_000_000).to_string(),
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut acked = Vec::new();
        while acked.len() < 30 + round * 10 {
            let line = lines.next().expect("child ended early").unwrap();
            let p: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(p[0], "ACK", "{line}");
            acked.push((
                p[1].to_string(),
                p[2].to_string(),
                p[3].parse::<u64>().unwrap(),
                p[4].parse::<u64>().unwrap(),
            ));
        }
        child.kill().unwrap(); // our own child only
        child.wait().unwrap();
        // drain acks that were already in the pipe when the kill landed
        for line in lines.map_while(Result::ok) {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() == 5 && p[0] == "ACK" {
                acked.push((
                    p[1].to_string(),
                    p[2].to_string(),
                    p[3].parse().unwrap(),
                    p[4].parse().unwrap(),
                ));
            }
        }

        total_acked += acked.len();
        let store = Store::open(&db, StoreConfig::default()).unwrap();
        let head = healthy(&store);
        let r = store.reader().unwrap();
        for (key, id, rev, seq) in &acked {
            let n: String = key.trim_start_matches("load-").to_string();
            let content: String = r
                .connection()
                .query_row(
                    "SELECT content FROM memory_revisions WHERE memory_id = ?1 AND rev = ?2 AND commit_seq = ?3",
                    rusqlite::params![id, *rev as i64, *seq as i64],
                    |x| x.get(0),
                )
                .unwrap_or_else(|_| panic!("acknowledged write {key} lost after kill"));
            assert_eq!(content, format!("load content {n}"));
        }
        assert!(
            head as usize >= acked.len(),
            "head {head} < acked {}",
            acked.len()
        );
        // at most one unacknowledged commit may exist beyond the acks (the in-flight one)
        let ops: i64 = r
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM operations WHERE principal = 'child'",
                [],
                |x| x.get(0),
            )
            .unwrap();
        assert!(
            ops as usize <= total_acked + (round + 1),
            "more commits than acks + in-flight: {ops} vs {total_acked}"
        );
        let _ = memory_id(0);
    }
}
