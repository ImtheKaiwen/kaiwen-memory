//! Backup/restore at 10k records with concurrent writes (100k is run by `bench backup`).

use kaiwen_storage_spike::synth::{memory_id, populate, workspace_for};
use kaiwen_storage_spike::verify::{probe_idempotency, verify_backup};
use kaiwen_storage_spike::{Change, Store, StoreConfig, WriteRequest};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tempfile::TempDir;

const T: Duration = Duration::from_secs(60);

#[test]
fn backup_of_10k_records_under_concurrent_writes_restores_exactly_to_its_boundary() {
    let dir = TempDir::new().unwrap();
    let live = dir.path().join("live.db");
    let store = Arc::new(Store::open(&live, StoreConfig::default()).unwrap());
    populate(&store, 10_000, 21, 1000).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let writers: Vec<_> = (0..4u64)
        .map(|w| {
            let (store, stop) = (store.clone(), stop.clone());
            std::thread::spawn(move || {
                let reader = store.reader().unwrap();
                let mut i = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    let id = (w * 2500 + (i * 7) % 2500) % 10_000;
                    let cur = reader
                        .get(workspace_for(id), &memory_id(id))
                        .unwrap()
                        .unwrap();
                    let req = WriteRequest {
                        principal: format!("w{w}"),
                        idempotency_key: format!("bk-{w}-{i}"),
                        workspace: workspace_for(id).into(),
                        author: "writer".into(),
                        message: "update during backup".into(),
                        changes: vec![Change {
                            memory_id: memory_id(id),
                            expected_rev: Some(cur.rev),
                            content: format!("update {w}/{i}"),
                        }],
                    };
                    // another writer may own the same id range slice: conflicts are fine
                    let _ = store.write(req, T);
                    i += 1;
                }
                i
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));

    let bdir = TempDir::new().unwrap();
    let backup = bdir.path().join("backup.db");
    store.backup_to(&backup).unwrap();
    std::thread::sleep(Duration::from_millis(300)); // keep writing after the boundary
    stop.store(true, Ordering::Relaxed);
    let attempted: u64 = writers.into_iter().map(|h| h.join().unwrap()).sum();
    assert!(attempted > 0);

    // restore into an isolated directory, verify against the live database
    let rdir = TempDir::new().unwrap();
    let restored = rdir.path().join("restored.db");
    std::fs::copy(&backup, &restored).unwrap();
    let mut v = verify_backup(&live, &restored).unwrap();
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    assert_eq!(v.backup.memories, 10_000);
    assert_eq!(
        v.backup, v.live_prefix,
        "backup must equal live restricted to its boundary"
    );
    assert!(
        v.commits_after_boundary > 0,
        "test must exercise post-boundary writes"
    );
    assert!(v.revisions_after_boundary > 0);
    probe_idempotency(&restored, 50, &mut v).unwrap();
    assert_eq!(v.idempotency_probed, 50);
    assert_eq!(v.idempotency_enforced, 50);
    assert!(v.ok());
}

#[test]
fn verification_detects_a_tampered_backup() {
    let dir = TempDir::new().unwrap();
    let live = dir.path().join("live.db");
    let store = Store::open(&live, StoreConfig::default()).unwrap();
    populate(&store, 200, 3, 100).unwrap();
    let backup = dir.path().join("b.db");
    store.backup_to(&backup).unwrap();
    // corrupt logically: change a revision's content behind the immutability trigger
    let c = rusqlite::Connection::open(&backup).unwrap();
    c.execute_batch("DROP TRIGGER revisions_no_update; UPDATE memory_revisions SET content = 'tampered' WHERE memory_id = 'mem-00000005'").unwrap();
    drop(c);
    let v = verify_backup(&live, &backup).unwrap();
    assert!(!v.problems.is_empty(), "tampering must be detected");
}
