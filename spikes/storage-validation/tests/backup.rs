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
    // The backup must hold enough recorded operations for the 50-key idempotency probe below.
    // A fixed sleep does not guarantee that on a loaded machine (the writers may have committed
    // few updates), so wait for the condition itself, bounded.
    let reader = store.reader().unwrap();
    let waited = std::time::Instant::now();
    loop {
        let ops: i64 = reader
            .connection()
            .query_row("SELECT COUNT(*) FROM operations", [], |r| r.get(0))
            .unwrap();
        if ops >= 80 {
            break;
        }
        assert!(
            waited.elapsed() < Duration::from_secs(120),
            "writers made no progress: {ops} operations"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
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
    assert_eq!(
        v.idempotency_enforced, 50,
        "probes that were not rejected as a mismatch: {:?}",
        v.idempotency_unexpected
    );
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

/// Final-schema regression (M0-B closure): the same ids exist in several workspaces and the
/// same idempotency key is used in several workspaces; after an online backup taken while
/// writes continue, the restored vault must keep every workspace's records, revisions,
/// history, projections and idempotency records separate and exactly equal to live-at-boundary.
#[test]
fn backup_restore_preserves_workspace_isolation_on_the_final_schema() {
    use kaiwen_storage_spike::Reader;
    let dir = TempDir::new().unwrap();
    let live = dir.path().join("live.db");
    let store = Arc::new(Store::open(&live, StoreConfig::default()).unwrap());
    let wss = ["ws-a", "ws-b", "ws-c", "ws-d"];
    let mk = |ws: &str, key: &str, id: &str, expected: Option<u64>, content: String| WriteRequest {
        principal: "p".into(),
        idempotency_key: key.into(),
        workspace: ws.into(),
        author: "regression".into(),
        message: "isolation regression".into(),
        changes: vec![Change {
            memory_id: id.into(),
            expected_rev: expected,
            content,
        }],
    };
    // 300 shared ids x 4 workspaces; workspace k gets k extra revisions
    for i in 0..300 {
        for (k, ws) in wss.iter().enumerate() {
            let id = format!("shared-{i:04}");
            store
                .write(
                    mk(ws, &format!("c-{i}"), &id, None, format!("{ws} rev1 {i}")),
                    T,
                )
                .unwrap();
            for r in 0..k as u64 {
                store
                    .write(
                        mk(
                            ws,
                            &format!("u-{i}-{r}"),
                            &id,
                            Some(r + 1),
                            format!("{ws} rev{} {i}", r + 2),
                        ),
                        T,
                    )
                    .unwrap();
            }
        }
    }
    // plus some unique records and ongoing writes after the boundary
    populate(&store, 400, 5, 100).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let w = {
        let (store, stop) = (store.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut i = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let ws = wss[(i % 4) as usize];
                let id = format!("shared-{:04}", i % 300);
                let cur = store.reader().unwrap().get(ws, &id).unwrap().unwrap();
                let _ = store.write(
                    mk(
                        ws,
                        &format!("post-{i}"),
                        &id,
                        Some(cur.rev),
                        format!("{ws} later {i}"),
                    ),
                    T,
                );
                i += 1;
            }
        })
    };
    std::thread::sleep(Duration::from_millis(150));
    let bdir = TempDir::new().unwrap();
    let backup = bdir.path().join("b.db");
    store.backup_to(&backup).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    stop.store(true, Ordering::Relaxed);
    w.join().unwrap();

    let rdir = TempDir::new().unwrap();
    let restored = rdir.path().join("restored.db");
    std::fs::copy(&backup, &restored).unwrap();
    let mut v = verify_backup(&live, &restored).unwrap();
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    assert_eq!(v.backup, v.live_prefix);
    assert!(
        v.commits_after_boundary > 0,
        "post-boundary writes must exist"
    );
    probe_idempotency(&restored, 80, &mut v).unwrap();
    assert!(v.ok());

    // workspace separation inside the restored vault
    let r = Reader::open(&restored, &StoreConfig::default()).unwrap();
    for i in [0usize, 149, 299] {
        let id = format!("shared-{i:04}");
        let boundary_revs: Vec<u64> = wss
            .iter()
            .map(|ws| {
                r.get(ws, &id)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{ws}/{id} missing after restore"))
                    .rev
            })
            .collect();
        for (k, ws) in wss.iter().enumerate() {
            let m = r.get(ws, &id).unwrap().unwrap();
            assert!(
                m.content.starts_with(ws),
                "{ws}/{id} contains another workspace's content: {}",
                m.content
            );
            assert!(m.rev as usize > k, "{ws}/{id} lost revisions");
            assert_eq!(
                r.history(ws, &id).unwrap().len() as u64,
                boundary_revs[k],
                "history length equals revision count"
            );
        }
        assert!(r.get("ws-none", &id).unwrap().is_none());
    }
    // idempotency scoping survives the restore
    let rs = Store::open(&restored, StoreConfig::default()).unwrap();
    let same = mk("ws-a", "c-0", "shared-0000", None, "ws-a rev1 0".into());
    assert!(
        rs.write(same, T).unwrap().replayed,
        "exact replay of a restored operation"
    );
    let changed = mk("ws-a", "c-0", "shared-0000", None, "different".into());
    assert_eq!(
        rs.write(changed, T),
        Err(kaiwen_storage_spike::StoreError::IdempotencyMismatch)
    );
    let fresh_ws = mk("ws-new", "c-0", "shared-0000", None, "independent".into());
    assert!(
        !rs.write(fresh_ws, T).unwrap().replayed,
        "same key in a new workspace is independent"
    );
}
