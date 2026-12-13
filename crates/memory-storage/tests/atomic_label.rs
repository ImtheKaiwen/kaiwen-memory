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
        initial_label: Some(InitialLabel {
            cap,
            gate,
            needs_read: false,
        }),
        operation: None,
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

// ---------------------------------------------------------------------------------------------
// Authorization at the write boundary (ADR-0052 A.3). The interleaving is deterministic: an
// external connection holds the SQLite write lock, so the writer cannot start the admitted
// commit. A caller that returns `Timeout` has therefore passed every service-side check and been
// admitted; the test then changes the state inside the lock-holding transaction and releases it.
// ---------------------------------------------------------------------------------------------

fn agent_sql(v: &Vault, template: &str) -> String {
    template
        .replace("{agent}", &v.agent.id)
        .replace("{ws}", &v.ws)
}

fn narrow_default() -> &'static str {
    "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
     SELECT '{ws}', COALESCE(MAX(rev), 0) + 1, 'label', 'default:{agent}', 'local_only', '{agent}', 1
     FROM sharing_policy WHERE workspace_id = '{ws}'"
}

/// The creation is admitted, `change` happens before the writer can run it, and the writer must
/// refuse it: nothing of it (record, label row) exists afterwards.
fn refused_after_admission(v: &Vault, change: &str) {
    let held = lock(v);
    let r = v
        .svc
        .create_memory(&v.agent, &v.ws, note("racing"), Some("race-key-0001"));
    assert_eq!(
        r.map(drop),
        Err(ServiceError::Timeout),
        "admitted after every service-side check"
    );
    held.execute_batch(&agent_sql(v, change)).unwrap();
    held.execute_batch("COMMIT").unwrap();
    // the queue is ordered: once this later write exists, the admitted one has been handled
    let owner = v.owner.clone();
    let (svc, ws) = (&v.svc, v.ws.clone());
    let _ = svc.create_project(&owner, &ws, "after-the-race");
    let until = Instant::now() + Duration::from_secs(60);
    while count(
        v,
        "SELECT COUNT(*) FROM projects WHERE name = 'after-the-race'",
    ) == 0
    {
        assert!(Instant::now() < until, "the queue never advanced");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(count(v, "SELECT COUNT(*) FROM memories"), 0, "no record");
    assert_eq!(
        count(
            v,
            "SELECT COUNT(*) FROM sharing_policy WHERE subject_kind = 'label' AND subject LIKE 'mem%'"
        ),
        0,
        "no label row"
    );
}

#[test]
fn a_principal_revoked_after_service_authorization_cannot_commit() {
    let v = vault(&short_ack);
    refused_after_admission(
        &v,
        "UPDATE principals SET disabled_at_us = 1 WHERE id = '{agent}'",
    );
}

#[test]
fn a_write_grant_withdrawn_after_service_authorization_cannot_commit() {
    let v = vault(&short_ack);
    refused_after_admission(
        &v,
        "UPDATE grants SET can_write = 0 WHERE principal_id = '{agent}' AND workspace_id = '{ws}'",
    );
}

#[test]
fn a_read_grant_withdrawn_before_the_record_is_returned_cannot_commit() {
    // create_memory returns the record to its creator, so the read grant is part of the boundary
    let v = vault(&short_ack);
    refused_after_admission(
        &v,
        "UPDATE grants SET can_read = 0 WHERE principal_id = '{agent}' AND workspace_id = '{ws}'",
    );
}

#[test]
fn a_default_binding_or_provider_changed_after_service_authorization_cannot_commit() {
    for change in [
        narrow_default(),
        "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
         SELECT '{ws}', COALESCE(MAX(rev), 0) + 1, 'binding', '{agent}', 'none', '{agent}', 1
         FROM sharing_policy WHERE workspace_id = '{ws}'",
        "INSERT INTO sharing_policy(workspace_id, rev, subject_kind, subject, value, changed_by, changed_at_us)
         SELECT '{ws}', COALESCE(MAX(rev), 0) + 1, 'provider', 'external', 'trusted', '{agent}', 1
         FROM sharing_policy WHERE workspace_id = '{ws}'",
    ] {
        let v = vault(&short_ack);
        refused_after_admission(&v, change);
    }
}

#[test]
fn the_same_interleaving_without_a_change_commits_with_its_label() {
    // positive control: the harness itself does not make every creation fail
    let v = vault(&short_ack);
    let held = lock(&v);
    let r = v
        .svc
        .create_memory(&v.agent, &v.ws, note("racing"), Some("race-key-0001"));
    assert_eq!(r.map(drop), Err(ServiceError::Timeout));
    drop(held);
    let until = Instant::now() + Duration::from_secs(60);
    while count(&v, "SELECT COUNT(*) FROM memories") == 0 {
        assert!(Instant::now() < until, "the admitted write never committed");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM current_state WHERE privacy = 2"),
        1
    );
}

fn direct_read(v: &Vault, gate: u64, key: &str) -> Result<(), memory_core::StoreError> {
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
        initial_label: Some(InitialLabel {
            cap: Privacy::Shareable,
            gate,
            needs_read: true,
        }),
        operation: None,
    };
    v.store.submit(WriteCommand::Commit(req)).map(|_| ())
}

#[test]
fn the_commit_names_why_it_refused() {
    let v = vault(&|_| {});
    // revoked principal (grant rows stay, as `DisablePrincipal` leaves them)
    raw(&v)
        .execute(
            "UPDATE principals SET disabled_at_us = 1 WHERE id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    assert_eq!(
        blocked_code(direct(&v, Privacy::Shareable, gate(&v), "k-revoked")),
        "PRINCIPAL_REVOKED"
    );
    raw(&v)
        .execute(
            "UPDATE principals SET disabled_at_us = NULL WHERE id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    // read grant: required only where the operation returns the record
    raw(&v)
        .execute(
            "UPDATE grants SET can_read = 0 WHERE principal_id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    assert_eq!(
        blocked_code(direct_read(&v, gate(&v), "k-read")),
        "AUTHORIZATION_CHANGED"
    );
    direct(&v, Privacy::Shareable, gate(&v), "k-event-like").unwrap();
    // an unbound destination: required only where the operation returns the record
    raw(&v)
        .execute(
            "UPDATE grants SET can_read = 1 WHERE principal_id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "none")
        .unwrap();
    assert_eq!(
        blocked_code(direct_read(&v, gate(&v), "k-unbound")),
        "SHARING_POLICY_UNKNOWN"
    );
}

#[test]
fn an_unbound_agent_cannot_create_and_nothing_is_written() {
    let v = vault(&|_| {});
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "none")
        .unwrap();
    let r = v.svc.create_memory(&v.agent, &v.ws, note("a"), None);
    assert!(
        matches!(
            &r,
            Err(ServiceError::Blocked {
                code: "SHARING_POLICY_UNKNOWN",
                ..
            })
        ),
        "{r:?}"
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0);
}

// Durable events keep their admission semantics: they are processed under the authority the
// submitter has NOW (not revoked, grant held), never under the expiry of the transport
// credential that carried them.

#[test]
fn an_accepted_event_is_processed_after_its_credential_expired() {
    let v = vault(&|_| {});
    v.svc
        .submit_events(&v.agent, &v.ws, vec![batch(3)])
        .unwrap();
    raw(&v)
        .execute(
            "UPDATE principals SET token_expires_at_us = 1 WHERE id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    let r = v.svc.process_pending(Some(&v.ws), 10).unwrap();
    assert_eq!(r.committed, 1, "{r:?}");
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM current_state WHERE privacy = 2"),
        3
    );
}

#[test]
fn an_accepted_event_of_a_revoked_principal_is_quarantined_and_writes_nothing() {
    let v = vault(&|_| {});
    v.svc
        .submit_events(&v.agent, &v.ws, vec![batch(2)])
        .unwrap();
    raw(&v)
        .execute(
            "UPDATE principals SET disabled_at_us = 1 WHERE id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    let r = v.svc.process_pending(Some(&v.ws), 10).unwrap();
    assert_eq!((r.quarantined, r.committed), (1, 0), "{r:?}");
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 0);
}

#[test]
fn a_dependency_the_submitter_can_no_longer_see_quarantines_the_event() {
    use memory_core::event::*;
    let v = vault(&|_| {});
    let support = v
        .svc
        .create_memory(&v.agent, &v.ws, note("support"), None)
        .unwrap()
        .value
        .id;
    // the owner narrows it before the event is processed
    v.svc
        .set_sharing(&v.owner, &v.ws, &support, Privacy::LocalOnly)
        .unwrap();
    let mut e = batch(1);
    e.idempotency_key = "dep-0001".into();
    e.payload = serde_json::json!({"candidates": [
        {"key": "d", "title": "dependent", "content": "synthetic", "depends_on": [support]}]});
    let _: EventType = e.event_type;
    v.svc.submit_events(&v.agent, &v.ws, vec![e]).unwrap();
    let r = v.svc.process_pending(Some(&v.ws), 10).unwrap();
    assert_eq!((r.quarantined, r.committed), (1, 0), "{r:?}");
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM memories"),
        1,
        "only the support"
    );
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM relations"),
        0,
        "no dependency edge"
    );
}

// ---------------------------------------------------------------------------------------------
// ADR-0052 A, closure: dependencies on existing records, unknown destinations, keyed replay.
// ---------------------------------------------------------------------------------------------

fn dependent_batch(
    v: &Vault,
    support: &str,
    gate: u64,
    key: &str,
) -> memory_core::store::CommitRequest {
    use memory_core::store::{CommitOp, CommitRequest, InitialLabel, MemoryChange, NewRelation};
    use memory_core::validity::RelationKind;
    let body = |title: &str| RevisionBody {
        project_id: None,
        kind: MemoryKind::Observation,
        title: title.into(),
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
    let (a, b) = (
        memory_core::ids::new_id("mem"),
        memory_core::ids::new_id("mem"),
    );
    CommitRequest {
        workspace_id: v.ws.clone(),
        principal_id: v.agent.id.clone(),
        idempotency_key: Some(key.into()),
        request_digest: format!("digest-{key}"),
        message: "batch".into(),
        now_us: memory_core::time::now_us(),
        ops: vec![
            CommitOp::Memory(MemoryChange::Create {
                memory_id: a.clone(),
                body: body("first"),
            }),
            CommitOp::Memory(MemoryChange::Create {
                memory_id: b.clone(),
                body: body("second"),
            }),
            CommitOp::AddRelation(NewRelation {
                id: memory_core::ids::new_id("rel"),
                kind: RelationKind::DependsOn,
                src: b,
                dst: support.into(),
                src_rev: 1,
                dst_rev: 1,
                bind_revision: true,
            }),
        ],
        expect_impact: None,
        limits: Default::default(),
        initial_label: Some(InitialLabel {
            cap: Privacy::Shareable,
            gate,
            needs_read: false,
        }),
        operation: None,
    }
}

fn shared_support(v: &Vault) -> String {
    let id = v
        .svc
        .create_memory(&v.owner, &v.ws, note("support"), None)
        .unwrap()
        .value
        .id;
    v.svc
        .set_sharing(&v.owner, &v.ws, &id, Privacy::Shareable)
        .unwrap();
    id
}

#[test]
fn a_support_narrowed_between_the_check_and_the_commit_rolls_back_the_whole_batch() {
    use memory_core::store::WriteCommand;
    let v = vault(&|_| {});
    let support = shared_support(&v);
    // the service has checked the support and read the gate; THEN the owner narrows its label,
    // which the policy gate (provider, binding, default) does not cover
    let req = dependent_batch(&v, &support, gate(&v), "dep-race-1");
    v.svc
        .set_sharing(&v.owner, &v.ws, &support, Privacy::LocalOnly)
        .unwrap();
    let err = v.store.submit(WriteCommand::Commit(req)).map(|_| ());
    let e = format!("{err:?}");
    assert_eq!(blocked_code(err), "DEPENDENCY_CHANGED");
    assert!(!e.contains(&support), "no hidden identifier is named: {e}");
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM memories"),
        1,
        "only the support"
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM relations"), 0);
    assert_eq!(
        count(
            &v,
            "SELECT COUNT(*) FROM operations WHERE idempotency_key = 'dep-race-1'"
        ),
        0,
        "the key is not consumed"
    );
}

#[test]
fn the_same_batch_with_a_disclosable_support_commits_with_its_labels() {
    use memory_core::store::WriteCommand;
    let v = vault(&|_| {});
    let support = shared_support(&v);
    let req = dependent_batch(&v, &support, gate(&v), "dep-ok-1");
    v.store.submit(WriteCommand::Commit(req)).unwrap();
    assert_eq!(count(&v, "SELECT COUNT(*) FROM relations"), 1);
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM current_state WHERE privacy = 2"),
        3
    );
}

#[test]
fn a_dependency_only_a_wider_destination_may_not_see_is_refused_at_the_commit() {
    // a trusted-agents label is enough for a trusted destination, not for an external one
    use memory_core::store::WriteCommand;
    let v = vault(&|_| {});
    let support = shared_support(&v);
    v.svc
        .set_sharing(&v.owner, &v.ws, &support, Privacy::TrustedAgents)
        .unwrap();
    let req = dependent_batch(&v, &support, gate(&v), "dep-wide-1");
    assert_eq!(
        blocked_code(v.store.submit(WriteCommand::Commit(req)).map(|_| ())),
        "DEPENDENCY_CHANGED"
    );
}

#[test]
fn an_unbound_agents_durable_event_is_processed_but_only_local() {
    let v = vault(&|_| {});
    v.svc
        .submit_events(&v.agent, &v.ws, vec![batch(2)])
        .unwrap();
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "none")
        .unwrap();
    let r = v.svc.process_pending(Some(&v.ws), 10).unwrap();
    assert_eq!((r.committed, r.quarantined), (1, 0), "{r:?}");
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM current_state WHERE privacy = 0"),
        2
    );
    assert_eq!(
        count(&v, "SELECT COUNT(*) FROM current_state WHERE privacy > 0"),
        0,
        "a permissive default is not honoured without a destination"
    );
}

#[test]
fn a_keyed_replay_is_not_a_way_around_a_revocation() {
    let v = vault(&|_| {});
    direct_read(&v, gate(&v), "replay-1").unwrap();
    // the same request again: a replay without mutation
    direct_read(&v, gate(&v), "replay-1").unwrap();
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 1);
    // unrelated policy revisions do not make an authorized replay fail
    let old_gate = gate(&v);
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::TrustedAgents)
        .unwrap();
    assert_ne!(gate(&v), old_gate);
    direct_read(&v, old_gate, "replay-1").unwrap();
    // revoked: no protected result through the replay
    raw(&v)
        .execute(
            "UPDATE principals SET disabled_at_us = 1 WHERE id = ?1",
            [&v.agent.id],
        )
        .unwrap();
    assert_eq!(
        blocked_code(direct_read(&v, old_gate, "replay-1")),
        "PRINCIPAL_REVOKED"
    );
    assert_eq!(count(&v, "SELECT COUNT(*) FROM memories"), 1);
}
