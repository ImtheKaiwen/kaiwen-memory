//! Helper process for crash-recovery tests. Only ever terminated by the test that spawned it.
//!
//! ```text
//! crash-child crash-before-commit DB   exits 86 with all writes made but uncommitted
//! crash-child crash-after-commit  DB   exits 87 right after the durable COMMIT, pre-ack
//! crash-child load DB N_IDS [START]    endless updates; prints `ACK ...` after each ack
//! ```

use kaiwen_storage_spike::synth::{memory_id, workspace_for};
use kaiwen_storage_spike::{Change, FaultPoint, Store, StoreConfig, WriteRequest};
use std::io::Write;
use std::time::Duration;

pub fn crash_request(key: &str, id: &str) -> WriteRequest {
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(mode), Some(db)) = (args.get(1), args.get(2)) else {
        eprintln!("usage: crash-child <mode> <db> [n]");
        std::process::exit(2);
    };
    let cfg = StoreConfig {
        group_max: 1,
        ..StoreConfig::default()
    };
    let store = Store::open(db, cfg).expect("open store");
    match mode.as_str() {
        "crash-before-commit" | "crash-after-commit" => {
            let (fault, key, id) = if mode == "crash-before-commit" {
                (FaultPoint::CrashBeforeCommit, "k-before", "mem-crash-1")
            } else {
                (FaultPoint::CrashAfterCommit, "k-after", "mem-crash-2")
            };
            store.faults().set(Some(fault));
            let r = store.write(crash_request(key, id), Duration::from_secs(30));
            // Reaching this line means the injected crash did not fire.
            eprintln!("UNEXPECTED: write returned {r:?}");
            std::process::exit(1);
        }
        "load" => {
            let n: u64 = args.get(3).and_then(|s| s.parse().ok()).expect("n_ids");
            let reader = store.reader().expect("reader");
            let mut out = std::io::stdout();
            let mut i: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
            loop {
                let idx = i % n;
                let id = memory_id(idx);
                let Some(cur) = reader.get(workspace_for(idx), &id).expect("read") else {
                    eprintln!("missing {id}");
                    std::process::exit(3);
                };
                let req = WriteRequest {
                    principal: "child".into(),
                    idempotency_key: format!("load-{i}"),
                    workspace: workspace_for(idx).into(),
                    author: "crash-child".into(),
                    message: "load".into(),
                    changes: vec![Change {
                        memory_id: id.clone(),
                        expected_rev: Some(cur.rev),
                        content: format!("load content {i}"),
                    }],
                };
                match store.write(req, Duration::from_secs(30)) {
                    Ok(rc) => {
                        let _ = writeln!(
                            out,
                            "ACK load-{i} {id} {} {}",
                            rc.revisions[0].1, rc.commit_seq
                        );
                        let _ = out.flush();
                    }
                    Err(e) => {
                        eprintln!("write error: {e}");
                        std::process::exit(4);
                    }
                }
                i += 1;
            }
        }
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(2);
        }
    }
}
