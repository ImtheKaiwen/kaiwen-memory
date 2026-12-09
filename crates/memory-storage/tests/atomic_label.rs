//! Regression tests for finding A of ADR-0052: the initial sharing label of an agent's record is
//! decided and written INSIDE the creation commit. The historical characterisation of the defect
//! (a second, unconditional commit that could be lost or could overwrite an owner narrowing) is in
//! docs/reports/M5-ATOMIC-WRITE-FINDINGS.md. Synthetic data only.

use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::store::Store;
use memory_core::{Limits, MemoryService, NewMemory, ServiceError};
use memory_storage::{Fault, InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Vault {
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    _dir: TempDir,
}

fn open(dir: &TempDir, tune: &dyn Fn(&mut StoreOptions)) -> Arc<SqliteStore> {
    let cfg = VaultConfig::default();
    let mut options = StoreOptions::new(dir.path(), &cfg).unwrap();
    tune(&mut options);
    Arc::new(SqliteStore::open(options).unwrap())
}

fn service(store: &Arc<SqliteStore>) -> MemoryService<SqliteStore> {
    let cfg = VaultConfig::default();
    MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    )
}

/// Set up with normal limits, then reopen with the limits of the case.
fn vault(tune: &dyn Fn(&mut StoreOptions)) -> Vault {
    let dir = TempDir::new().unwrap();
    let init = init_vault(dir.path(), &InitOptions::default()).unwrap();
    let store = open(&dir, &|_| {});
    let svc = service(&store);
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let made = svc
        .create_principal(&owner, "agent", PrincipalKind::Agent, false)
        .unwrap();
    let grant = Grant {
        read: true,
        write: true,
        verify: false,
        admin: false,
    };
    svc.set_grant(&owner, &ws, &made.principal.id, grant)
        .unwrap();
    svc.set_provider(&owner, &ws, "external", "external")
        .unwrap();
    svc.set_binding(&owner, &ws, &made.principal.id, "external")
        .unwrap();
    svc.set_default_sharing(&owner, &ws, &made.principal.id, Privacy::Shareable)
        .unwrap();
    let agent = svc.authenticate(&made.token).unwrap();
    drop(svc);
    store.close();
    let store = open(&dir, tune);
    Vault {
        svc: service(&store),
        store,
        owner,
        agent,
        ws,
        _dir: dir,
    }
}

/// Holds the SQLite write lock until dropped.
fn lock(v: &Vault) -> rusqlite::Connection {
    let c = rusqlite::Connection::open(v.store.paths().db()).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    c
}

/// The writer waits long for the lock; the caller gives up first.
fn short_ack(o: &mut StoreOptions) {
    o.ack_timeout = Duration::from_millis(200);
    o.busy_timeout = Duration::from_secs(60);
}

fn label(v: &Vault, id: &str) -> Privacy {
    v.svc.sharing_policy(&v.owner, &v.ws).unwrap().label(id)
}

fn note(title: &str) -> NewMemory {
    NewMemory {
        title: title.into(),
        content: "synthetic".into(),
        ..Default::default()
    }
}

fn raw(v: &Vault) -> rusqlite::Connection {
    rusqlite::Connection::open(v.store.paths().db()).unwrap()
}

fn count(v: &Vault, sql: &str) -> i64 {
    raw(v).query_row(sql, [], |r| r.get(0)).unwrap()
}

/// `current_state.privacy` of a record (0 local_only, 1 trusted_agents, 2 shareable).
fn effective(v: &Vault, id: &str) -> i64 {
    raw(v)
        .query_row(
            "SELECT privacy FROM current_state WHERE memory_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

fn integrity_ok(v: &Vault) {
    let checks = memory_storage::diagnose(v.store.paths().dir.as_path());
    let c = checks
        .iter()
        .find(|c| c.name == "ranking metadata")
        .expect("the ranking metadata check ran");
    assert!(
        format!("{:?}", c.status).contains("Pass"),
        "ranking metadata disagrees with the ledger: {c:?}"
    );
}

#[test]
fn every_default_is_applied_inside_the_commit_and_the_metadata_agrees() {
    for (default, rank) in [
        (Privacy::LocalOnly, 0),
        (Privacy::TrustedAgents, 1),
        (Privacy::Shareable, 2),
    ] {
        let v = vault(&|_| {});
        v.svc
            .set_default_sharing(&v.owner, &v.ws, &v.agent.id, default)
            .unwrap();
        let id = v
            .svc
            .create_memory(&v.agent, &v.ws, note("a"), None)
            .unwrap()
            .value
            .id;
        assert_eq!(label(&v, &id), default);
        assert_eq!(effective(&v, &id), rank, "effective privacy metadata");
        // the label row and the record are one commit: the row's revision follows nothing else
        assert_eq!(
            count(
                &v,
                "SELECT COUNT(*) FROM sharing_policy WHERE subject_kind = 'label' AND subject LIKE 'mem%'"
            ),
            i64::from(rank > 0)
        );
        integrity_ok(&v);
    }
}

#[test]
fn the_label_and_the_record_roll_back_together() {
    let v = vault(&|_| {});
    let rows = count(&v, "SELECT COUNT(*) FROM sharing_policy");
    // after the label row is written, before the commit completes
    v.store.faults().set(Some(Fault::AfterDependency));
    assert!(
        v.svc
            .create_memory(&v.agent, &v.ws, note("a"), None)
            .is_err()
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0, "no record");
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM sharing_policy"),
        rows,
        "no label row either"
    );
    // and the same request, repeated, succeeds with its label
    let id = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), None)
        .unwrap()
        .value
        .id;
    assert_eq!(label(&v, &id), Privacy::Shareable);
    integrity_ok(&v);
}

#[test]
fn an_unknown_outcome_followed_by_a_keyed_retry_never_loses_the_label() {
    let v = vault(&short_ack);
    let held = lock(&v);
    let err = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), Some("key-unknown-01"))
        .unwrap_err();
    assert_eq!(err.code(), "TIMEOUT");
    drop(held); // rolled back: the writer may now commit the admitted write
    let until = Instant::now() + Duration::from_secs(60);
    while count(&v, "SELECT COUNT(*) FROM memories") == 0 {
        assert!(Instant::now() < until, "the admitted write never committed");
        std::thread::sleep(Duration::from_millis(5));
    }
    let id: String = raw(&v)
        .query_row("SELECT id FROM memories", [], |r| r.get(0))
        .unwrap();
    // the label was part of that commit, so it exists whether or not anyone saw the answer
    assert_eq!(label(&v, &id), Privacy::Shareable);
    let again = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), Some("key-unknown-01"))
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.value.id, id);
    assert_eq!(label(&v, &id), Privacy::Shareable);
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM memories"),
        1,
        "no duplicate"
    );
}

#[test]
fn a_keyed_replay_never_restores_a_more_permissive_label() {
    let v = vault(&|_| {});
    let first = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), Some("key-label-0001"))
        .unwrap();
    let id = first.value.id.clone();
    assert!(!first.replayed);
    assert_eq!(label(&v, &id), Privacy::Shareable);
    v.svc
        .set_sharing(&v.owner, &v.ws, &id, Privacy::LocalOnly)
        .unwrap();
    // the narrowed record is no longer visible to the agent: its own replay is answered NotFound
    // (nothing leaks, nothing is written). The response contract is deliberately unchanged.
    let again = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), Some("key-label-0001"));
    assert!(matches!(again, Err(ServiceError::NotFound)), "{again:?}");
    assert_eq!(label(&v, &id), Privacy::LocalOnly);
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM memories"),
        1,
        "no second record"
    );
    assert_eq!(effective(&v, &id), 0);
}

#[test]
fn an_owner_narrowing_committed_after_the_creation_always_wins() {
    // with the label inside the creation commit there is no later agent write to overwrite it
    let v = vault(&|o| o.writer_delay = Duration::from_millis(10));
    let done = std::sync::atomic::AtomicBool::new(false);
    let mut widened = 0;
    std::thread::scope(|s| {
        let narrower = s.spawn(|| {
            let mut handled = std::collections::HashSet::new();
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                let page = v
                    .svc
                    .list_memories(&v.owner, &v.ws, None, None, Some(200), None)
                    .unwrap()
                    .items;
                for m in page {
                    if handled.insert(m.id.clone()) {
                        v.svc
                            .set_sharing(&v.owner, &v.ws, &m.id, Privacy::LocalOnly)
                            .unwrap();
                    }
                }
            }
            handled
        });
        for i in 0..40 {
            v.svc
                .create_memory(&v.agent, &v.ws, note(&format!("r{i}")), None)
                .unwrap();
        }
        std::thread::sleep(Duration::from_millis(500));
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        for id in narrower.join().unwrap() {
            if label(&v, &id) != Privacy::LocalOnly || effective(&v, &id) != 0 {
                widened += 1;
            }
        }
    });
    assert_eq!(widened, 0, "a narrowing was overwritten");
    integrity_ok(&v);
}

/// A creation exactly as the service issues it, with a `gate` read at a moment the test chooses.
fn direct(v: &Vault, cap: Privacy, gate: u64, key: &str) -> Result<(), memory_core::StoreError> {
    use memory_core::event::Privacy as _P;
    use memory_core::store::{CommitOp, CommitRequest, InitialLabel, MemoryChange, WriteCommand};
    let body = RevisionBody {
        project_id: None,
        kind: MemoryKind::Observation,
        title: "direct".into(),
        content: "synthetic".into(),
        status: Status::Active,
        importance: 50,
        pinned: false,
        verification: Verification::Unverified,
        source_kind: SourceKind::Agent,
        evidence: Vec::new(),
        valid_from: None,
        valid_to: None,
    };
    let _ = _P::LocalOnly;
    let req = CommitRequest {
        workspace_id: v.ws.clone(),
        principal_id: v.agent.id.clone(),
        idempotency_key: Some(key.into()),
        request_digest: format!("digest-{key}"),
        message: "direct".into(),
        now_us: memory_core::time::now_us(),
        ops: vec![CommitOp::Memory(MemoryChange::Create {
            memory_id: memory_core::ids::new_id("mem"),
            body,
        })],
        expect_impact: None,
        limits: Default::default(),
        initial_label: Some(InitialLabel { cap, gate }),
    };
    v.store.submit(WriteCommand::Commit(req)).map(|_| ())
}

fn gate(v: &Vault) -> u64 {
    use memory_core::inbox::InboxReads;
    v.store.policy_gate(&v.ws, &v.agent.id).unwrap()
}

fn blocked_code(r: Result<(), memory_core::StoreError>) -> String {
    match r {
        Err(memory_core::StoreError::Blocked { code, .. }) => code.to_string(),
        other => format!("not blocked: {other:?}"),
    }
}

#[test]
fn a_default_changed_after_the_decision_fails_closed_and_writes_nothing() {
    let v = vault(&|_| {});
    let stale = gate(&v);
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::LocalOnly)
        .unwrap();
    assert_eq!(
        blocked_code(direct(&v, Privacy::Shareable, stale, "k-default")),
        "POLICY_CHANGED"
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0);
    // with the gate read after the change the creation proceeds under the new default
    direct(&v, Privacy::Shareable, gate(&v), "k-default").unwrap();
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 1);
}

#[test]
fn a_binding_or_provider_change_after_the_decision_fails_closed() {
    let v = vault(&|_| {});
    let stale = gate(&v);
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "local")
        .unwrap();
    assert_eq!(
        blocked_code(direct(&v, Privacy::Shareable, stale, "k-binding")),
        "POLICY_CHANGED"
    );
    let stale = gate(&v);
    v.svc
        .set_provider(&v.owner, &v.ws, "external", "trusted")
        .unwrap();
    assert_eq!(
        blocked_code(direct(&v, Privacy::Shareable, stale, "k-provider")),
        "POLICY_CHANGED"
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0);
}

#[test]
fn a_revoked_write_grant_fails_closed_even_with_a_fresh_gate() {
    let v = vault(&|_| {});
    let read_only = Grant {
        read: true,
        write: false,
        verify: false,
        admin: false,
    };
    v.svc
        .set_grant(&v.owner, &v.ws, &v.agent.id, read_only)
        .unwrap();
    assert_eq!(
        blocked_code(direct(&v, Privacy::Shareable, gate(&v), "k-grant")),
        "AUTHORIZATION_CHANGED"
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0);
}

#[test]
fn the_label_never_exceeds_the_cap_or_the_default() {
    let v = vault(&|_| {});
    // a restriction of the originating operation (held, restricted, extracted) beats the default
    direct(&v, Privacy::LocalOnly, gate(&v), "k-cap-local").unwrap();
    // the default beats a wider cap
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::TrustedAgents)
        .unwrap();
    direct(&v, Privacy::Shareable, gate(&v), "k-cap-wide").unwrap();
    // the cap beats a wider default
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::Shareable)
        .unwrap();
    direct(&v, Privacy::TrustedAgents, gate(&v), "k-cap-mid").unwrap();
    let mut got: Vec<i64> = raw(&v)
        .prepare("SELECT privacy FROM current_state ORDER BY rid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(got.len(), 3);
    got.truncate(3);
    assert_eq!(got, vec![0, 1, 1]);
    integrity_ok(&v);
}

fn batch(n: usize) -> memory_core::EventInput {
    use memory_core::EventInput;
    use memory_core::event::*;
    let items: Vec<serde_json::Value> = (0..n)
        .map(|i| {
            serde_json::json!({"key": format!("k{i}"), "title": format!("batch {i}"), "content": "synthetic batch item"})
        })
        .collect();
    EventInput {
        protocol: PROTOCOL.into(),
        idempotency_key: "batch-0001".into(),
        event_type: EventType::UserMessageCaptured,
        session_id: None,
        project_id: None,
        client_type: "synthetic-client".into(),
        client_version: None,
        event_ts: Some("2026-12-03T10:00:00Z".into()),
        source_kind: "test".into(),
        source_ref: "synthetic".into(),
        source_offset: None,
        privacy: None,
        payload: serde_json::json!({ "candidates": items }),
    }
}

#[test]
fn an_event_batch_is_created_and_labelled_in_one_commit_or_not_at_all() {
    let v = vault(&|_| {});
    v.svc
        .submit_events(&v.agent, &v.ws, vec![batch(3)])
        .unwrap();
    let rows = count(&v, "SELECT COUNT(*) FROM sharing_policy");
    v.store.faults().set(Some(Fault::AfterDependency));
    let first = v.svc.process_pending(Some(&v.ws), 10).unwrap();
    assert_eq!(first.committed, 0, "{first:?}");
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0, "no record");
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM sharing_policy"),
        rows,
        "no label"
    );
    // the retry creates all three, each with the default
    let second = v.svc.process_pending(Some(&v.ws), 10).unwrap();
    assert_eq!(second.committed, 1, "{second:?}");
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 3);
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM current_state WHERE privacy = 2"),
        3
    );
    integrity_ok(&v);
}

#[test]
fn a_record_is_visible_to_another_agent_only_with_a_label_that_allows_it() {
    let v = vault(&|_| {});
    let made = v
        .svc
        .create_principal(&v.owner, "reader", PrincipalKind::Agent, false)
        .unwrap();
    let read = Grant {
        read: true,
        write: false,
        verify: false,
        admin: false,
    };
    v.svc
        .set_grant(&v.owner, &v.ws, &made.principal.id, read)
        .unwrap();
    v.svc
        .set_binding(&v.owner, &v.ws, &made.principal.id, "external")
        .unwrap();
    let reader = v.svc.authenticate(&made.token).unwrap();
    let seen = |label: &str| -> usize {
        v.svc
            .search(&reader, &v.ws, label, None, Some(20), None)
            .unwrap()
            .items
            .len()
    };
    let wide = v
        .svc
        .create_memory(&v.agent, &v.ws, note("alphawide"), None)
        .unwrap()
        .value
        .id;
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::LocalOnly)
        .unwrap();
    v.svc
        .create_memory(&v.agent, &v.ws, note("alphalocal"), None)
        .unwrap();
    assert_eq!(seen("alphawide"), 1, "a shareable record is found");
    assert_eq!(seen("alphalocal"), 0, "a local_only record is not");
    v.svc
        .set_sharing(&v.owner, &v.ws, &wide, Privacy::LocalOnly)
        .unwrap();
    assert_eq!(seen("alphawide"), 0, "and a narrowing hides it again");
}
