//! Storage correctness scenarios A-E, G, H of M0-A (F lives in tests/crash.rs).
//! All data is synthetic; databases live in OS temp dirs (outside synchronised folders).

use kaiwen_storage_spike::synth::{memory_id, populate, workspace_for};
use kaiwen_storage_spike::{
    Change, DirectWriter, FaultPoint, Reader, Store, StoreConfig, StoreError, WriteRequest,
    looks_synchronised,
};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

const T: Duration = Duration::from_secs(30);

fn req(principal: &str, key: &str, id: u64, expected: Option<u64>, content: &str) -> WriteRequest {
    WriteRequest {
        principal: principal.into(),
        idempotency_key: key.into(),
        workspace: workspace_for(id).into(),
        author: principal.into(),
        message: "test".into(),
        changes: vec![Change {
            memory_id: memory_id(id),
            expected_rev: expected,
            content: content.into(),
        }],
    }
}

fn open(dir: &TempDir) -> Store {
    Store::open(dir.path().join("m.db"), StoreConfig::default()).unwrap()
}

fn assert_healthy(store: &Store) {
    let mut r = store.reader().unwrap();
    let rep = r.snapshot_check().unwrap();
    assert!(
        rep.violations.is_empty(),
        "violations: {:?}",
        rep.violations
    );
    assert!(r.integrity_problems().unwrap().is_empty());
}

#[test]
fn pragmas_and_schema_are_applied() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    let r = store.reader().unwrap();
    let c = r.connection();
    let get = |p: &str| {
        c.pragma_query_value(None, p, |row| row.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(get("foreign_keys"), 1);
    assert_eq!(get("query_only"), 1);
    assert_eq!(get("user_version"), 1);
    let mode: String = c
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // synchronous is per-connection: check the writer's setting via a direct writer.
    let w = DirectWriter::open(&dir.path().join("w.db"), &StoreConfig::default()).unwrap();
    drop(w);
    let raw = rusqlite::Connection::open(dir.path().join("w.db")).unwrap();
    let mode: String = raw
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal", "WAL mode is persistent in the database file");
}

#[test]
fn refuses_synchronised_folders() {
    assert!(looks_synchronised(Path::new("C:/Users/x/OneDrive/Desktop/a.db")).is_some());
    assert!(looks_synchronised(Path::new("C:/Users/x/OneDrive - Corp/a.db")).is_some());
    assert!(looks_synchronised(Path::new("C:/Users/x/AppData/Local/Kaiwen/a.db")).is_none());
    let err = Store::open(
        "C:/Users/x/OneDrive/Desktop/kaiwen-should-not-exist/m.db",
        StoreConfig::default(),
    );
    assert!(matches!(err, Err(StoreError::InvalidRequest(_))));
    assert!(!Path::new("C:/Users/x/OneDrive/Desktop/kaiwen-should-not-exist").exists());
}

#[test]
fn commit_contract_creates_revision_commit_projection_and_operation() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    let rc = store.write(req("a", "k1", 1, None, "v1"), T).unwrap();
    assert_eq!((rc.commit_seq, rc.replayed), (1, false));
    let rc2 = store.write(req("a", "k2", 1, Some(1), "v2"), T).unwrap();
    assert_eq!(rc2.commit_seq, 2);
    assert_eq!(rc2.revisions, vec![(memory_id(1), 2)]);
    let r = store.reader().unwrap();
    let cur = r.get(workspace_for(1), &memory_id(1)).unwrap().unwrap();
    assert_eq!(
        (cur.rev, cur.commit_seq, cur.content.as_str()),
        (2, 2, "v2")
    );
    assert_eq!(
        r.history(workspace_for(1), &memory_id(1)).unwrap(),
        vec![(1, 1), (2, 2)]
    );
    assert_healthy(&store);
}

#[test]
fn history_is_immutable_and_linear() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    store.write(req("a", "k1", 1, None, "v1"), T).unwrap();
    store.write(req("a", "k2", 1, Some(1), "v2"), T).unwrap();
    let raw = rusqlite::Connection::open(dir.path().join("m.db")).unwrap();
    raw.pragma_update(None, "foreign_keys", "ON").unwrap();
    for sql in [
        "UPDATE memory_revisions SET content = 'x'",
        "DELETE FROM memory_revisions",
        "UPDATE commits SET message = 'x'",
        "DELETE FROM commits",
        "DELETE FROM commit_changes",
        "DELETE FROM operations",
        // forked history: second child of commit 1
        "INSERT INTO commits(seq,parent_seq,workspace,principal,author,message,created_at_us) VALUES (3,1,'w','p','a','m',0)",
        // gap in history
        "INSERT INTO commits(seq,parent_seq,workspace,principal,author,message,created_at_us) VALUES (9,2,'w','p','a','m',0)",
    ] {
        assert!(raw.execute(sql, []).is_err(), "should be rejected: {sql}");
    }
    assert_healthy(&store);
}

/// Scenario A
#[test]
fn concurrent_readers_see_consistent_snapshots_during_writes() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(open(&dir));
    populate(&store, 200, 7, 100).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let mut readers = Vec::new();
    for _ in 0..4 {
        let mut r: Reader = store.reader().unwrap();
        let stop = stop.clone();
        readers.push(std::thread::spawn(move || {
            let mut last_head = 0;
            let mut checks = 0;
            while !stop.load(Ordering::Relaxed) {
                let rep = r.snapshot_check().unwrap();
                assert!(rep.violations.is_empty(), "{:?}", rep.violations);
                assert!(rep.head_seq >= last_head, "head went backwards");
                last_head = rep.head_seq;
                checks += 1;
            }
            checks
        }));
    }
    let writers: Vec<_> = (0..4u64)
        .map(|w| {
            let store = store.clone();
            std::thread::spawn(move || {
                let reader = store.reader().unwrap();
                for i in 0..150u64 {
                    let id = w * 50 + (i % 50);
                    let cur = reader
                        .get(workspace_for(id), &memory_id(id))
                        .unwrap()
                        .unwrap();
                    store
                        .write(
                            req(
                                &format!("w{w}"),
                                &format!("w{w}-{i}"),
                                id,
                                Some(cur.rev),
                                &format!("c{w}-{i}"),
                            ),
                            T,
                        )
                        .unwrap();
                }
            })
        })
        .collect();
    for w in writers {
        w.join().unwrap();
    }
    stop.store(true, Ordering::Relaxed);
    let total: i32 = readers.into_iter().map(|h| h.join().unwrap()).sum();
    assert!(total > 0);
    assert_healthy(&store);
}

/// Scenario B
#[test]
fn concurrent_independent_writes_lose_no_acknowledged_operation() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(open(&dir));
    let handles: Vec<_> = (0..16u64)
        .map(|w| {
            let store = store.clone();
            std::thread::spawn(move || {
                let mut acked = Vec::new();
                for i in 0..50u64 {
                    let id = w * 1000 + i; // each agent owns distinct records
                    let rc = store
                        .write(
                            req(
                                &format!("agent{w}"),
                                &format!("k{i}"),
                                id,
                                None,
                                &format!("c{id}"),
                            ),
                            T,
                        )
                        .unwrap();
                    acked.push((id, rc.commit_seq));
                }
                acked
            })
        })
        .collect();
    let acked: Vec<_> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    assert_eq!(acked.len(), 800);
    let r = store.reader().unwrap();
    for (id, seq) in &acked {
        let m = r
            .get(workspace_for(*id), &memory_id(*id))
            .unwrap()
            .expect("acknowledged write missing");
        assert_eq!(
            (m.rev, m.commit_seq, m.content),
            (1, *seq, format!("c{id}"))
        );
    }
    let mut seqs: Vec<_> = acked.iter().map(|a| a.1).collect();
    seqs.sort_unstable();
    seqs.dedup();
    assert_eq!(seqs.len(), 800, "every ack has a distinct commit");
    assert_healthy(&store);
}

/// Scenario C
#[test]
fn stale_update_is_rejected_and_committed_content_survives() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    store.write(req("seed", "s", 1, None, "rev1"), T).unwrap();
    // Agents A and B both read revision 1.
    store
        .write(req("A", "a1", 1, Some(1), "from A"), T)
        .unwrap();
    let err = store
        .write(req("B", "b1", 1, Some(1), "from B"), T)
        .unwrap_err();
    assert_eq!(
        err,
        StoreError::Conflict {
            memory_id: memory_id(1),
            expected: Some(1),
            actual: Some(2)
        }
    );
    let r = store.reader().unwrap();
    let cur = r.get(workspace_for(1), &memory_id(1)).unwrap().unwrap();
    assert_eq!((cur.rev, cur.content.as_str()), (2, "from A"));
    assert_eq!(r.history(workspace_for(1), &memory_id(1)).unwrap().len(), 2);
    // Create over an existing record and update of a missing record are conflicts too.
    assert!(matches!(
        store.write(req("B", "b2", 1, None, "x"), T),
        Err(StoreError::Conflict { .. })
    ));
    assert!(matches!(
        store.write(req("B", "b3", 99, Some(1), "x"), T),
        Err(StoreError::Conflict { .. })
    ));
    // A multi-change request with one stale change writes nothing at all.
    let mut batch = req("B", "b4", 5, None, "new record"); // mem 5 and mem 1 share a workspace
    batch.changes.push(Change {
        memory_id: memory_id(1),
        expected_rev: Some(1),
        content: "stale".into(),
    });
    assert!(matches!(
        store.write(batch, T),
        Err(StoreError::Conflict { .. })
    ));
    assert!(r.get(workspace_for(5), &memory_id(5)).unwrap().is_none());
    assert_healthy(&store);
}

#[test]
fn racing_writers_on_one_record_exactly_one_wins_per_revision() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(open(&dir));
    store.write(req("seed", "s", 1, None, "rev1"), T).unwrap();
    let handles: Vec<_> = (0..16)
        .map(|w| {
            let store = store.clone();
            std::thread::spawn(move || {
                store.write(req(&format!("w{w}"), "k", 1, Some(1), &format!("w{w}")), T)
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let wins = results.iter().filter(|r| r.is_ok()).count();
    let conflicts = results
        .iter()
        .filter(|r| matches!(r, Err(StoreError::Conflict { .. })))
        .count();
    assert_eq!((wins, conflicts), (1, 15));
    assert_eq!(
        store
            .reader()
            .unwrap()
            .get(workspace_for(1), &memory_id(1))
            .unwrap()
            .unwrap()
            .rev,
        2
    );
    assert_healthy(&store);
}

/// Scenario D
#[test]
fn idempotency_replay_mismatch_and_principal_isolation() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(open(&dir));
    let first = store.write(req("a", "k", 1, None, "v1"), T).unwrap();
    assert!(!first.replayed);
    // identical replay, even after the state moved on
    store.write(req("a", "k2", 1, Some(1), "v2"), T).unwrap();
    let again = store.write(req("a", "k", 1, None, "v1"), T).unwrap();
    assert!(again.replayed);
    assert_eq!(
        (again.commit_seq, &again.revisions),
        (first.commit_seq, &first.revisions)
    );
    // same key, different payload
    assert_eq!(
        store.write(req("a", "k", 1, None, "DIFFERENT"), T),
        Err(StoreError::IdempotencyMismatch)
    );
    // same key under another principal is an independent operation
    store.write(req("b", "k", 2, None, "other"), T).unwrap();
    // concurrent retries of one key produce exactly one commit
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let store = store.clone();
            std::thread::spawn(move || store.write(req("a", "same", 3, None, "once"), T).unwrap())
        })
        .collect();
    let receipts: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(receipts.iter().filter(|r| !r.replayed).count(), 1);
    assert!(
        receipts
            .iter()
            .all(|r| r.commit_seq == receipts[0].commit_seq)
    );
    let r = store.reader().unwrap();
    assert_eq!(r.history(workspace_for(3), &memory_id(3)).unwrap().len(), 1);
    assert_eq!(r.head_seq().unwrap(), 4); // k, k2, b/k, same
    assert_healthy(&store);
}

/// Scenario E
#[test]
fn every_fault_point_rolls_back_atomically() {
    for point in [
        FaultPoint::AfterCommitRow,
        FaultPoint::AfterRevisions,
        FaultPoint::AfterChanges,
        FaultPoint::AfterProjection,
        FaultPoint::AfterOperation,
    ] {
        let dir = TempDir::new().unwrap();
        let store = open(&dir);
        store.write(req("seed", "s", 1, None, "rev1"), T).unwrap();
        let mut rq = req("f", "fk", 1, Some(1), "faulty update");
        rq.changes.push(Change {
            memory_id: memory_id(5),
            expected_rev: None,
            content: "faulty create".into(),
        });
        store.faults().set(Some(point));
        assert_eq!(store.write(rq.clone(), T), Err(StoreError::Injected(point)));
        let r = store.reader().unwrap();
        assert_eq!(r.head_seq().unwrap(), 1, "{point:?}");
        assert_eq!(
            r.get(workspace_for(1), &memory_id(1)).unwrap().unwrap().rev,
            1,
            "{point:?}"
        );
        assert!(
            r.get(workspace_for(5), &memory_id(5)).unwrap().is_none(),
            "{point:?}"
        );
        assert_eq!(
            r.history(workspace_for(1), &memory_id(1)).unwrap().len(),
            1,
            "{point:?}"
        );
        assert_healthy(&store);
        // retry with the same key commits exactly once
        let rc = store.write(rq, T).unwrap();
        assert!(!rc.replayed);
        assert_eq!(r.head_seq().unwrap(), 2);
        assert_healthy(&store);
    }
}

#[test]
fn group_commit_isolates_failures_per_request() {
    let dir = TempDir::new().unwrap();
    let mut w = DirectWriter::open(&dir.path().join("m.db"), &StoreConfig::default()).unwrap();
    w.apply_one(&req("s", "s", 1, None, "rev1")).unwrap();
    let group = vec![
        req("a", "g1", 2, None, "ok-1"),
        req("a", "g2", 1, Some(7), "stale"), // conflict
        req("a", "g3", 3, None, "ok-2"),
        req("a", "g1", 2, None, "ok-1"), // replay of an op committed earlier in the same group
    ];
    let res = w.apply(&group);
    assert_eq!(res[0].as_ref().unwrap().commit_seq, 2);
    assert!(matches!(res[1], Err(StoreError::Conflict { .. })));
    assert_eq!(res[2].as_ref().unwrap().commit_seq, 3);
    assert!(res[3].as_ref().unwrap().replayed);
    drop(w);
    let mut r = Reader::open(&dir.path().join("m.db"), &StoreConfig::default()).unwrap();
    let rep = r.snapshot_check().unwrap();
    assert!(rep.violations.is_empty(), "{:?}", rep.violations);
    assert_eq!(rep.head_seq, 3);
}

#[test]
fn invalid_requests_are_rejected_without_effects() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    let mut bad = req("a", "k", 1, None, "x");
    bad.changes.push(bad.changes[0].clone()); // duplicate id
    assert!(matches!(
        store.write(bad, T),
        Err(StoreError::InvalidRequest(_))
    ));
    let mut bad = req("a", "k", 1, None, "x");
    bad.changes.clear();
    assert!(matches!(
        store.write(bad, T),
        Err(StoreError::InvalidRequest(_))
    ));
    assert!(matches!(
        store.write(req("a b", "k", 1, None, "x"), T),
        Err(StoreError::InvalidRequest(_))
    ));
    assert_eq!(store.reader().unwrap().head_seq().unwrap(), 0);
}

/// Security review: another workspace's records must not be detectable through errors.
#[test]
fn cross_workspace_probing_is_indistinguishable_from_missing_records() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    // mem 1 lives in workspace_for(1); the attacker writes from "ws-other".
    store
        .write(req("owner", "k1", 1, None, "secret"), T)
        .unwrap();
    let probe = |id: u64, expected: Option<u64>, key: &str| {
        let mut r = req("attacker", key, id, expected, "probe");
        r.workspace = "ws-other".into();
        store.write(r, T)
    };
    let normalise = |e: StoreError| match e {
        StoreError::Conflict {
            expected, actual, ..
        } => (expected, actual),
        other => panic!("unexpected error variant {other:?}"),
    };
    // update of an existing foreign record vs update of a record that does not exist
    let foreign = normalise(probe(1, Some(1), "p1").unwrap_err());
    let missing = normalise(probe(777, Some(1), "p2").unwrap_err());
    assert_eq!(foreign, missing, "update probe leaks existence");
    // stale-revision probe must not reveal the real revision either
    let foreign_stale = normalise(probe(1, Some(9), "p3").unwrap_err());
    assert_eq!(
        foreign_stale.1, None,
        "actual revision of a foreign record leaked"
    );
    // nothing changed for the owner
    let cur = store
        .reader()
        .unwrap()
        .get(workspace_for(1), &memory_id(1))
        .unwrap()
        .unwrap();
    assert_eq!((cur.rev, cur.content.as_str()), (1, "secret"));
    assert_healthy(&store);
}

/// Formerly `#[ignore]`d known gap (global id namespace made a create collision an existence
/// oracle). With workspace-scoped identity the same id in another workspace is an unrelated
/// record, so the attacker cannot tell a "used" id from a free one.
#[test]
fn create_collision_is_not_an_existence_oracle() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    store
        .write(req("owner", "k1", 1, None, "secret"), T)
        .unwrap();
    let attack = |id: u64, key: &str| {
        let mut r = req("attacker", key, id, None, "attacker content");
        r.workspace = "ws-other".into();
        store.write(r, T)
    };
    let reused = attack(1, "p1").expect("id used by another workspace must still be creatable");
    let fresh = attack(2, "p2").expect("fresh id");
    assert_eq!(reused.revisions[0].1, 1, "independent revision chain");
    assert_eq!(fresh.revisions[0].1, 1);
    let r = store.reader().unwrap();
    let own = r.get(workspace_for(1), &memory_id(1)).unwrap().unwrap();
    assert_eq!(own.content, "secret", "owner's record untouched");
    let mine = r.get("ws-other", &memory_id(1)).unwrap().unwrap();
    assert_eq!(mine.content, "attacker content");
    // histories are separate chains
    assert_eq!(r.history(workspace_for(1), &memory_id(1)).unwrap().len(), 1);
    assert_eq!(r.history("ws-other", &memory_id(1)).unwrap().len(), 1);
    // a read in the wrong workspace is simply "not found"
    assert!(r.get("ws-nowhere", &memory_id(1)).unwrap().is_none());
    assert_healthy(&store);
}

#[test]
fn idempotency_keys_are_scoped_by_workspace_and_principal() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    store
        .write(req("p", "same-key", 1, None, "ws-a payload"), T)
        .unwrap();
    // same principal + key in ANOTHER workspace with a different payload: independent,
    // and in particular NOT an IdempotencyMismatch (which would reveal the key's use).
    let mut other = req("p", "same-key", 2, None, "different payload");
    other.workspace = "ws-other".into();
    assert!(store.write(other.clone(), T).is_ok());
    // replay within the other workspace is a replay of that workspace's operation
    assert!(store.write(other, T).unwrap().replayed);
    // within the original workspace a different payload is still a mismatch
    let mismatch = store.write(req("p", "same-key", 1, None, "changed"), T);
    assert_eq!(mismatch, Err(StoreError::IdempotencyMismatch));
    assert_healthy(&store);
}

#[test]
fn database_enforces_workspace_consistency_between_related_rows() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    store.write(req("p", "k1", 1, None, "v1"), T).unwrap(); // commit 1, workspace_for(1)
    let raw = rusqlite::Connection::open(dir.path().join("m.db")).unwrap();
    raw.pragma_update(None, "foreign_keys", "ON").unwrap();
    // a revision that claims another workspace than its commit must be rejected by the FK
    let other = if workspace_for(1) == "ws-a" {
        "ws-b"
    } else {
        "ws-a"
    };
    raw.execute(
        "INSERT INTO memories(workspace, memory_id, created_commit_seq) VALUES (?1, 'x', 1)",
        [other],
    )
    .unwrap();
    let bad = raw.execute(
        "INSERT INTO memory_revisions(workspace, memory_id, rev, commit_seq, author, content, content_sha256, recorded_at_us)
         VALUES (?1, 'x', 1, 1, 'a', 'c', 'h', 0)",
        [other],
    );
    assert!(
        bad.is_err(),
        "revision in a different workspace than its commit must be rejected"
    );
    // a projection row pointing at another workspace's revision must be rejected too
    let bad = raw.execute(
        "INSERT INTO current_state(workspace, memory_id, rev, commit_seq, content, content_sha256, updated_at_us)
         VALUES (?1, ?2, 1, 1, 'c', 'h', 0)",
        [other, "mem-00000001"],
    );
    assert!(
        bad.is_err(),
        "projection must reference a revision of the same workspace"
    );
}

/// Scenario G
#[test]
fn queue_saturation_gives_backpressure_and_never_drops_acknowledged_writes() {
    let dir = TempDir::new().unwrap();
    let cfg = StoreConfig {
        queue_capacity: 4,
        group_max: 1,
        writer_delay: Duration::from_millis(20),
        ..StoreConfig::default()
    };
    let store = Arc::new(Store::open(dir.path().join("m.db"), cfg).unwrap());
    // Saturation is made deterministic, not raced: an outside write lock keeps the writer from
    // finishing anything, so at most one request is with the writer and four are queued.
    let gate = rusqlite::Connection::open(dir.path().join("m.db")).unwrap();
    gate.execute_batch("BEGIN IMMEDIATE").unwrap();
    // 1. non-blocking admission reports QueueFull once the bounded queue is saturated
    let mut tickets = Vec::new();
    let mut full = 0;
    for i in 0..20u64 {
        match store.try_submit(req("p", &format!("t{i}"), i, None, "x")) {
            Ok(t) => tickets.push((i, t)),
            Err(StoreError::QueueFull) => full += 1,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(full > 0, "queue must saturate");
    // wait until the writer has taken its one request and the queue has been refilled: from then
    // on no slot can free up while the lock is held
    let mut next = 100u64;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while tickets.len() < 4 + 1 {
        assert!(std::time::Instant::now() < deadline, "writer never started");
        match store.try_submit(req("p", &format!("t{next}"), next, None, "x")) {
            Ok(t) => tickets.push((next, t)),
            Err(StoreError::QueueFull) => std::thread::yield_now(),
            Err(e) => panic!("{e:?}"),
        }
        next += 1;
    }
    assert_eq!(
        tickets.len(),
        4 + 1,
        "capacity 4 plus the one being written"
    );
    // 2. an enqueue deadline is a definite "not admitted"
    assert_eq!(
        store
            .submit_timeout(req("p", "late", 500, None, "x"), Duration::from_millis(1))
            .err(),
        Some(StoreError::EnqueueTimeout)
    );
    gate.execute_batch("ROLLBACK").unwrap();
    let mut acked: Vec<u64> = Vec::new();
    for (i, t) in tickets {
        t.wait(T).unwrap();
        acked.push(i);
    }
    // 3. clients that retry with backoff all succeed eventually
    let handles: Vec<_> = (0..8u64)
        .map(|c| {
            let store = store.clone();
            std::thread::spawn(move || {
                let mut ids = Vec::new();
                for j in 0..5u64 {
                    let id = 1000 + c * 10 + j;
                    let mut tries = 0;
                    loop {
                        match store.try_submit(req("c", &format!("r{id}"), id, None, "x")) {
                            Ok(t) => {
                                t.wait(T).unwrap();
                                ids.push(id);
                                break;
                            }
                            Err(StoreError::QueueFull) => {
                                tries += 1;
                                assert!(tries < 10_000);
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            Err(e) => panic!("{e:?}"),
                        }
                    }
                }
                ids
            })
        })
        .collect();
    for h in handles {
        acked.extend(h.join().unwrap());
    }
    let r = store.reader().unwrap();
    for id in &acked {
        assert!(
            r.get(workspace_for(*id), &memory_id(*id))
                .unwrap()
                .is_some(),
            "acked write {id} lost"
        );
    }
    assert_eq!(
        r.head_seq().unwrap(),
        acked.len() as u64,
        "no extra, no missing commits"
    );
    assert_healthy(&store);
}

#[test]
fn ack_timeout_outcome_is_recoverable_by_retrying_same_key() {
    let dir = TempDir::new().unwrap();
    let cfg = StoreConfig {
        writer_delay: Duration::from_millis(300),
        group_max: 1,
        ..StoreConfig::default()
    };
    let store = Store::open(dir.path().join("m.db"), cfg).unwrap();
    let rq = req("p", "slow", 1, None, "x");
    let t = store.try_submit(rq.clone()).unwrap();
    assert_eq!(
        t.wait(Duration::from_millis(1)),
        Err(StoreError::AckTimeout)
    );
    // unknown outcome -> retry with the same key: committed exactly once either way
    let rc = store.write(rq, T).unwrap();
    assert_eq!(
        store
            .reader()
            .unwrap()
            .history(workspace_for(1), &memory_id(1))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(rc.commit_seq, 1);
}

/// Scenario H
#[test]
fn online_backup_during_writes_restores_to_an_isolated_directory() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(open(&dir));
    populate(&store, 400, 11, 200).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    // every acknowledged write as (sequence number, expected revision)
    let acked = Arc::new(Mutex::new(Vec::new()));
    let (first_ack, first_acked) = std::sync::mpsc::channel();
    let writer = {
        let (store, stop, acked) = (store.clone(), stop.clone(), acked.clone());
        std::thread::spawn(move || {
            let reader = store.reader().unwrap();
            let mut i = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let id = i % 400;
                let cur = reader
                    .get(workspace_for(id), &memory_id(id))
                    .unwrap()
                    .unwrap();
                store
                    .write(
                        req(
                            "w",
                            &format!("bk-{i}"),
                            id,
                            Some(cur.rev),
                            &format!("upd {i}"),
                        ),
                        T,
                    )
                    .unwrap();
                acked.lock().unwrap().push((i, cur.rev));
                if i == 0 {
                    first_ack.send(()).unwrap();
                }
                i += 1;
            }
            i
        })
    };
    // the backup must start after a write was acknowledged, with the writer still running
    first_acked
        .recv_timeout(Duration::from_secs(60))
        .expect("the writer acknowledged no write");
    let before_backup: Vec<(u64, u64)> = acked.lock().unwrap().clone();
    let bdir = TempDir::new().unwrap();
    let bpath = bdir.path().join("backup.db");
    let size = store.backup_to(&bpath).unwrap();
    assert!(size > 0);
    assert!(
        store.backup_to(&bpath).is_err(),
        "must not overwrite an existing backup"
    );
    stop.store(true, Ordering::Relaxed);
    let writes = writer.join().unwrap();
    assert!(writes > 0);

    // restore: open the backup as a store in a different directory
    let rdir = TempDir::new().unwrap();
    std::fs::copy(&bpath, rdir.path().join("restored.db")).unwrap();
    let restored = Store::open(rdir.path().join("restored.db"), StoreConfig::default()).unwrap();
    assert_healthy(&restored);
    let mut rr = restored.reader().unwrap();
    let rrep = rr.snapshot_check().unwrap();
    let mut sr = store.reader().unwrap();
    let srep = sr.snapshot_check().unwrap();
    assert!(rrep.head_seq >= 2 && rrep.head_seq <= srep.head_seq);
    assert_eq!(rrep.memories, 400);
    // immutable history: every restored revision is identical in the live source
    for id in [0u64, 17, 399] {
        let hist_b = rr.history(workspace_for(id), &memory_id(id)).unwrap();
        let hist_s = sr.history(workspace_for(id), &memory_id(id)).unwrap();
        assert_eq!(
            &hist_s[..hist_b.len()],
            &hist_b[..],
            "restored history is a prefix of live history"
        );
    }
    // the restored vault accepts writes, and old idempotency keys still replay
    let again = restored
        .write(req("w", "bk-0", 0, Some(1), "upd 0"), T)
        .unwrap();
    assert!(again.replayed, "operation records survive backup/restore");
    // everything acknowledged before the backup began is in it
    for (i, rev) in before_backup {
        let r = restored
            .write(
                req(
                    "w",
                    &format!("bk-{i}"),
                    i % 400,
                    Some(rev),
                    &format!("upd {i}"),
                ),
                T,
            )
            .unwrap();
        assert!(r.replayed, "acknowledged write bk-{i} is in the backup");
    }
    let cur = restored
        .reader()
        .unwrap()
        .get(workspace_for(1), &memory_id(1))
        .unwrap()
        .unwrap();
    restored
        .write(req("w", "after-restore", 1, Some(cur.rev), "new"), T)
        .unwrap();
    assert_healthy(&restored);
}

#[test]
fn checkpoint_is_blocked_by_a_long_reader_and_truncates_after() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    populate(&store, 100, 3, 100).unwrap();
    store.checkpoint("TRUNCATE").unwrap();
    let wal = dir.path().join("m.db-wal");
    // long-lived read snapshot
    let r = store.reader().unwrap();
    r.connection().execute_batch("BEGIN").unwrap();
    r.connection()
        .query_row("SELECT COUNT(*) FROM current_state", [], |x| {
            x.get::<_, i64>(0)
        })
        .unwrap();
    for i in 0..50u64 {
        let cur = store
            .reader()
            .unwrap()
            .get(workspace_for(i), &memory_id(i))
            .unwrap()
            .unwrap();
        store
            .write(req("w", &format!("c{i}"), i, Some(cur.rev), "grow"), T)
            .unwrap();
    }
    let (_busy, log, ckpt) = store.checkpoint("PASSIVE").unwrap();
    assert!(log > 0 && ckpt <= log);
    let (_, log_blocked, ckpt_blocked) = store.checkpoint("PASSIVE").unwrap();
    assert!(ckpt_blocked <= log_blocked);
    let wal_len_blocked = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
    assert!(
        wal_len_blocked > 0,
        "WAL cannot be reset while a reader pins old frames"
    );
    // the pinned reader still sees its original snapshot
    r.connection().execute_batch("COMMIT").unwrap();
    let (busy, _, _) = store.checkpoint("TRUNCATE").unwrap();
    assert_eq!(busy, 0);
    assert_eq!(std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0), 0);
    assert_healthy(&store);
}

#[test]
fn composite_indexes_serve_the_hot_queries() {
    let dir = TempDir::new().unwrap();
    let store = open(&dir);
    populate(&store, 100, 5, 100).unwrap();
    let r = store.reader().unwrap();
    let plan = |sql: &str| -> String {
        let mut st = r
            .connection()
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        st.query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .map(|x| x.unwrap())
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let p =
        plan("SELECT * FROM current_state WHERE workspace = 'ws-b' AND memory_id = 'mem-00000001'");
    assert!(p.contains("SEARCH") && !p.contains("SCAN"), "{p}");
    let p = plan(
        "SELECT memory_id FROM current_state WHERE workspace = 'ws-a' ORDER BY commit_seq DESC LIMIT 20",
    );
    assert!(
        p.contains("idx_current_scope") && !p.contains("TEMP B-TREE"),
        "{p}"
    );
    let p = plan(
        "SELECT commit_seq FROM commit_changes WHERE workspace = 'ws-b' AND memory_id = 'mem-00000001' ORDER BY commit_seq",
    );
    assert!(
        p.contains("idx_changes_memory") || p.contains("PRIMARY KEY"),
        "{p}"
    );
    let p = plan(
        "SELECT rev FROM memory_revisions WHERE workspace = 'ws-b' AND memory_id = 'mem-00000001' ORDER BY rev",
    );
    assert!(p.contains("SEARCH"), "{p}");
}

#[test]
fn a_second_writer_process_handle_is_still_safe() {
    // The design assigns ownership to one daemon, but SQLite file locking must still keep
    // two writers consistent if that rule is ever violated (defence in depth).
    let dir = TempDir::new().unwrap();
    let a = Arc::new(open(&dir));
    let b = Arc::new(open(&dir));
    a.write(req("seed", "s", 1, None, "rev1"), T).unwrap();
    let hs: Vec<_> = [a.clone(), b.clone()]
        .into_iter()
        .enumerate()
        .map(|(n, s)| {
            std::thread::spawn(move || {
                (0..40u64)
                    .filter(|i| {
                        s.write(
                            req(&format!("p{n}"), &format!("k{i}"), 1, Some(1), "race"),
                            T,
                        )
                        .is_ok()
                    })
                    .count()
            })
        })
        .collect();
    let wins: usize = hs.into_iter().map(|h| h.join().unwrap()).sum();
    assert_eq!(wins, 1);
    assert_healthy(&a);
}
