//! WP-03 corrections: content covered by a DURABLE `prepared` redaction obligation (ADR-0052 C-2)
//! that has not been applied to SQLite is not disclosed by any read surface, before recovery or
//! after it. The obligation is real: the owner's confirmed redaction passes its point of no
//! return (the ledger) and then fails before its database commit. Synthetic data only.

mod dense_common;
use dense_common::*;

use memory_core::context::Profile;
use memory_core::event::{CheckpointTrigger, EventType, PROTOCOL, Privacy};
use memory_core::history::HistoryLimits;
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::{
    CompileInput, DenseFallback, EventInput, HistoricalQuery, Limits, MemoryPatch, MemoryService,
    NewMemory, Proposal, ServiceError,
};
use memory_storage::ledger::{LedgerFault, inject_ledger_fault, read_file};
use memory_storage::{Fault, SqliteStore, StoreOptions, VaultConfig, VaultPaths, backup_database};
use std::sync::Arc;
use std::time::Duration;

const MARKER: &str = "zebra";

fn request(id: &str) -> RedactionRequest {
    RedactionRequest {
        memory_ids: vec![id.into()],
        ..Default::default()
    }
}

fn code(e: &ServiceError) -> &'static str {
    match e {
        ServiceError::Blocked { code, .. } => code,
        _ => "",
    }
}

/// Ids in the ledger that no `applied`/`finalized` record settles.
fn unsettled(v: &Vault) -> usize {
    let c = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
    let id: String = c
        .query_row("SELECT value FROM meta WHERE key = 'vault_id'", [], |r| {
            r.get(0)
        })
        .unwrap();
    read_file(&memory_storage::purge_ledger_path(v.dir.path()), &id)
        .unwrap()
        .map_or(0, |l| l.unfinalized().len())
}

/// Confirms a redaction of `id` that becomes durable in the ledger and then fails. Returns the
/// confirmation token.
fn prepare_only(v: &Vault, id: &str) -> String {
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, request(id), None).unwrap();
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    let e = v
        .svc
        .redact(&v.owner, &v.ws, request(id), Some(&plan.token))
        .unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING", "{e:?}");
    // the obligation is in the ledger and NOT in SQLite, where the text still is
    assert_eq!(unsettled(v), 1);
    assert_eq!(v.sql_scalar("SELECT COUNT(*) FROM redactions"), 0);
    assert_eq!(v.sql_scalar("SELECT COUNT(*) FROM redaction_targets"), 0);
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM current_state WHERE content LIKE '%zebra%'"),
        1
    );
    plan.token
}

fn session(v: &Vault, p: &Principal) -> String {
    v.svc
        .create_session(p, &v.ws, Some(&v.project), "synthetic-client")
        .unwrap()
        .id
}

fn input(session: &str) -> CompileInput {
    CompileInput {
        session_id: session.into(),
        query: Some("lantern".into()),
        project_id: None,
        profile: Profile::Task,
        budget_tokens: None,
        max_bytes: None,
        destination: None,
        include_historical: false,
        base_context_id: None,
    }
}

fn as_of(text: &str) -> HistoricalQuery {
    HistoricalQuery {
        query: text.into(),
        as_of: "head".into(),
        project_id: None,
        limit: 10,
        include_historical: true,
        limits: HistoryLimits::default(),
    }
}

struct Made {
    id: String,
    other: String,
    session: String,
    context: String,
    checkpoint: String,
    event: String,
}

type Answer = Result<String, ServiceError>;

fn shown<T: std::fmt::Debug>(r: Result<T, ServiceError>) -> Answer {
    r.map(|x| format!("{x:?}"))
}

/// Every content read of the service, as `p`.
fn reads(v: &Vault, p: &Principal, m: &Made) -> Vec<(&'static str, Answer)> {
    let (s, ws) = (&v.svc, v.ws.as_str());
    let mut out = vec![
        ("get", shown(s.get_memory(p, ws, &m.id))),
        (
            "list",
            shown(s.list_memories(p, ws, None, None, None, None)),
        ),
        ("history", shown(s.history(p, ws, &m.id, false))),
        (
            "search",
            shown(s.search(p, ws, "lantern", None, None, None)),
        ),
        (
            "dense",
            shown(v.try_dense(p, ws, QUERY, None, 10, None, &v.query, DenseFallback::None)),
        ),
        (
            "dense with a lexical fallback",
            shown(v.try_dense(
                p,
                ws,
                QUERY,
                None,
                10,
                None,
                &v.query,
                DenseFallback::Lexical,
            )),
        ),
        (
            "search as of",
            shown(s.search_as_of(p, ws, &as_of("lantern"))),
        ),
        (
            "compile",
            shown(s.compile_context(p, ws, input(&m.session))),
        ),
        (
            "compile as of",
            shown(s.compile_context_as_of(
                p,
                ws,
                input(&m.session),
                "head",
                None,
                &HistoryLimits::default(),
            )),
        ),
        ("replay", shown(s.replay_context(p, ws, &m.context))),
        ("receipt", shown(s.inspect_receipt(p, ws, &m.context))),
        ("log", shown(s.log(p, ws, None, None, None))),
        ("show commit", shown(s.show_commit(p, ws, "head"))),
        (
            "diff",
            shown(s.diff_revisions(p, ws, &m.id, Some(1), Some(1))),
        ),
        ("diff commit", shown(s.diff_commit(p, ws, "head"))),
        ("blame", shown(s.blame(p, ws, &m.id))),
        ("tags", shown(s.list_tags(p, ws))),
        ("evidence", shown(s.list_evidence(p, ws, &m.id, None))),
        ("checkpoint", shown(s.get_checkpoint(p, ws, &m.checkpoint))),
        (
            "checkpoints",
            shown(s.list_checkpoints(p, ws, None, None, None)),
        ),
        (
            "impact",
            shown(s.impact(
                p,
                ws,
                &m.id,
                Proposal::Update(MemoryPatch {
                    expected_revision: 1,
                    content: Some("x".into()),
                    ..Default::default()
                }),
            )),
        ),
        ("event", shown(s.get_event(p, ws, &m.event))),
        ("events", shown(s.list_events(p, ws, None, None))),
        (
            "graph",
            shown(s.graph_as_of(p, ws, &m.id, "head", &Default::default())),
        ),
        (
            "fused",
            shown(s.search_fused(p, ws, QUERY, None, None, &v.query, Default::default())),
        ),
    ];
    if p.kind == PrincipalKind::User {
        // (an agent's own checkpoint is local_only: no handoff to its external destination)
        out.push(("handoff", shown(s.handoff(p, ws, &m.checkpoint, None))));
        out.push(("candidates", shown(s.list_candidates(p, ws, None, None))));
    }
    out
}

fn made(v: &Vault, p: &Principal) -> Made {
    let id = v.add("secret", "lantern zebra-marker");
    let other = v.add("other", "lantern plain");
    v.index();
    let sid = session(v, p);
    let context = v
        .svc
        .compile_context(p, &v.ws, input(&sid))
        .unwrap()
        .receipt
        .id;
    let mut body = memory_core::event::CheckpointBody {
        task: "synthetic task".into(),
        remaining: vec!["one thing".into()],
        ..Default::default()
    };
    body.decisions.push(memory_core::event::MemoryRef {
        memory_id: id.clone(),
        rev: 1,
    });
    let (c, _) = v
        .svc
        .create_checkpoint(
            p,
            &v.ws,
            &sid,
            memory_core::CheckpointInput {
                trigger: CheckpointTrigger::Manual,
                // an agent may not widen a checkpoint's sharing
                privacy: (p.kind == PrincipalKind::User).then_some(Privacy::Shareable),
                body,
            },
        )
        .unwrap();
    let acks = v
        .svc
        .submit_events(
            p,
            &v.ws,
            vec![EventInput {
                protocol: PROTOCOL.into(),
                idempotency_key: format!("k-{sid}"),
                event_type: EventType::UserMessageCaptured,
                session_id: Some(sid.clone()),
                project_id: None,
                client_type: "synthetic-client".into(),
                client_version: None,
                event_ts: None,
                source_kind: "test".into(),
                source_ref: "synthetic".into(),
                source_offset: None,
                privacy: None,
                payload: serde_json::json!({"text": "plain synthetic message"}),
            }],
        )
        .unwrap();
    Made {
        id,
        other,
        session: sid,
        context,
        checkpoint: c.id,
        event: acks[0].event_id.clone(),
    }
}

fn reopen(v: &Vault) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
    v.store.close();
    let cfg = VaultConfig::default();
    let store =
        Arc::new(SqliteStore::open(StoreOptions::new(v.dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    (store, svc)
}

#[test]
fn nothing_of_the_workspace_is_read_between_the_ledger_and_the_database() {
    for owner in [true, false] {
        let v = &Vault::new();
        let p = if owner { &v.owner } else { &v.agent };
        let m = made(v, p);
        // the surface is real: before the redaction every read answers, and several show the text
        let before = reads(v, p, &m);
        for (name, r) in &before {
            assert!(r.is_ok(), "{name}: {r:?}");
        }
        assert!(
            before
                .iter()
                .filter(|(_, r)| r.as_ref().unwrap().contains(MARKER))
                .count()
                >= 9
        );
        let token = prepare_only(v, &m.id);
        for (name, r) in reads(v, p, &m) {
            let e = r.expect_err(name);
            assert_eq!(code(&e), "REDACTION_PENDING", "{name}: {e:?}");
            assert!(!format!("{e:?}").contains(MARKER), "{name}");
        }
        // another workspace is not affected
        v.svc
            .list_memories(&v.owner, &v.other_ws, None, None, None, None)
            .unwrap();
        // recovery: the same confirmation completes the obligation, and the text stays away
        v.svc
            .redact(&v.owner, &v.ws, request(&m.id), Some(&token))
            .unwrap();
        for (name, r) in reads(v, p, &m) {
            match r {
                Ok(text) => assert!(!text.contains(MARKER), "{name}: {text}"),
                Err(e) => assert_ne!(code(&e), "REDACTION_PENDING", "{name}"),
            }
        }
        assert!(v.svc.get_memory(p, &v.ws, &m.other).is_ok());
    }
}

#[test]
fn a_restart_completes_the_obligation_and_never_serves_the_text() {
    let v = Vault::new();
    let m = made(&v, &v.agent);
    prepare_only(&v, &m.id);
    let (store, svc) = reopen(&v);
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM redactions WHERE state = 'applied'"),
        1
    );
    assert_eq!(unsettled(&v), 0);
    for p in [&v.owner, &v.agent] {
        let got = format!(
            "{:?} {:?} {:?}",
            svc.get_memory(p, &v.ws, &m.id),
            svc.search_as_of(p, &v.ws, &as_of("lantern")).unwrap(),
            svc.replay_context(&v.agent, &v.ws, &m.context).unwrap(),
        );
        assert!(!got.contains(MARKER), "{got}");
    }
    store.close();
}

#[test]
fn an_owed_redaction_lets_administration_through_and_stores_or_claims_no_content() {
    let v = Vault::new();
    let m = made(&v, &v.owner);
    let commits = v.sql_scalar("SELECT COUNT(*) FROM commits");
    let receipts = v.sql_scalar("SELECT COUNT(*) FROM context_receipts");
    prepare_only(&v, &m.id);
    // content writes are refused as a whole: nothing is written and then reported as failed
    let e = v
        .svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                title: "late".into(),
                content: "lantern late".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING", "{e:?}");
    assert_eq!(v.sql_scalar("SELECT COUNT(*) FROM commits"), commits);
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM context_receipts"),
        receipts
    );
    // a checkpoint that names a record is told the truth, not that the record is unknown
    let mut body = memory_core::event::CheckpointBody {
        task: "synthetic".into(),
        ..Default::default()
    };
    body.decisions.push(memory_core::event::MemoryRef {
        memory_id: m.other.clone(),
        rev: 1,
    });
    let e = v
        .svc
        .create_checkpoint(
            &v.owner,
            &v.ws,
            &m.session,
            memory_core::CheckpointInput {
                trigger: CheckpointTrigger::Manual,
                privacy: None,
                body,
            },
        )
        .unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING", "{e:?}");
    // the accepted event is neither claimed nor quarantined: it waits
    let r = v.svc.process_pending(None, 10).unwrap();
    assert_eq!(r.claimed, 0);
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM events WHERE state = 'accepted' AND attempts = 0"),
        1
    );
    // administration: plans, policy, grants, sessions
    v.svc.redact(&v.owner, &v.ws, request(&m.id), None).unwrap();
    v.svc
        .set_provider(&v.owner, &v.ws, "another", "external")
        .unwrap();
    v.svc
        .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::default())
        .unwrap();
    v.svc
        .end_session(&v.owner, &v.ws, &m.session, false)
        .unwrap();
    // another redaction of the workspace is possible and does not lift the barrier of the first
    let (plan, _) = v
        .svc
        .redact(&v.owner, &v.ws, request(&m.other), None)
        .unwrap();
    v.svc
        .redact(&v.owner, &v.ws, request(&m.other), Some(&plan.token))
        .unwrap();
    let e = v.svc.get_memory(&v.owner, &v.ws, &m.other).unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING");
    // nothing discarded or finalized the open obligation
    assert_eq!(unsettled(&v), 1);
}

#[test]
fn no_backup_is_made_while_a_redaction_is_owed() {
    let v = Vault::new();
    let m = made(&v, &v.owner);
    let backups = VaultPaths::new(v.dir.path()).backups();
    std::fs::create_dir_all(&backups).unwrap();
    let token = prepare_only(&v, &m.id);
    let online = backups.join("online.kwbackup");
    let e = v.svc.backup(&v.owner, &online).unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING", "{e:?}");
    let offline = backups.join("offline.kwbackup");
    let db = VaultPaths::new(v.dir.path()).db();
    assert!(backup_database(&db, &offline, Duration::from_secs(5)).is_err());
    assert!(!online.exists() && !offline.exists());
    v.svc
        .redact(&v.owner, &v.ws, request(&m.id), Some(&token))
        .unwrap();
    v.svc.backup(&v.owner, &online).unwrap();
    assert!(
        !std::fs::read(&online)
            .unwrap()
            .windows(MARKER.len())
            .any(|w| w == MARKER.as_bytes())
    );
}

#[test]
fn a_ledger_that_cannot_be_trusted_keeps_the_workspace_withheld() {
    let v = Vault::new();
    let m = made(&v, &v.owner);
    // a first redaction, so that a ledger exists
    v.redact(&m.other);
    let ledger = memory_storage::purge_ledger_path(v.dir.path());
    let good = std::fs::read(&ledger).unwrap();
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, request(&m.id), None).unwrap();
    std::fs::write(&ledger, b"not a ledger").unwrap();
    // the redaction cannot be recorded, and whether anything is owed cannot be proven
    let e = v
        .svc
        .redact(&v.owner, &v.ws, request(&m.id), Some(&plan.token))
        .unwrap_err();
    assert_ne!(
        code(&e),
        "REDACTION_PENDING",
        "nothing became durable: {e:?}"
    );
    let e = v.svc.get_memory(&v.owner, &v.ws, &m.id).unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING");
    // neither does a restart open the vault
    v.store.close();
    assert!(
        SqliteStore::open(StoreOptions::new(v.dir.path(), &VaultConfig::default()).unwrap())
            .is_err()
    );
    // the maintainer puts the true ledger back: nothing is owed, the content is there again
    std::fs::write(&ledger, good).unwrap();
    let (store, svc) = reopen(&v);
    assert!(
        svc.get_memory(&v.owner, &v.ws, &m.id)
            .unwrap()
            .body
            .content
            .contains(MARKER)
    );
    store.close();
}

#[test]
fn a_redaction_that_never_became_durable_withholds_nothing() {
    let v = Vault::new();
    let m = made(&v, &v.owner);
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, request(&m.id), None).unwrap();
    for fault in [LedgerFault::BeforeTemp, LedgerFault::AfterTemp] {
        inject_ledger_fault(v.dir.path(), Some(fault));
        v.svc
            .redact(&v.owner, &v.ws, request(&m.id), Some(&plan.token))
            .unwrap_err();
        v.svc.get_memory(&v.owner, &v.ws, &m.id).unwrap();
    }
    // a stale confirmation neither
    v.svc
        .redact(&v.owner, &v.ws, request(&m.id), Some("00000000"))
        .unwrap_err();
    v.svc.get_memory(&v.owner, &v.ws, &m.id).unwrap();
}

#[test]
fn readers_of_a_running_redaction_wait_and_never_see_the_text_after_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let v = Vault::new();
    for i in 0..5 {
        let id = v.add(&format!("s{i}"), "lantern zebra-marker");
        let (plan, _) = v.svc.redact(&v.owner, &v.ws, request(&id), None).unwrap();
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    loop {
                        let after = done.load(Ordering::SeqCst);
                        // an ordinary redaction is waited for: no reader fails because of it
                        let got = v.svc.get_memory(&v.agent, &v.ws, &id).unwrap();
                        let hist = v
                            .svc
                            .search_as_of(&v.agent, &v.ws, &as_of("zebra"))
                            .unwrap();
                        if after {
                            assert!(!format!("{got:?}{hist:?}").contains(MARKER));
                            break;
                        }
                    }
                });
            }
            v.svc
                .redact(&v.owner, &v.ws, request(&id), Some(&plan.token))
                .unwrap();
            done.store(true, Ordering::SeqCst);
        });
    }
}

/// Runs `act` before the `nth` read of the redaction count (1: the final check of an answer).
fn at_check(v: &Vault, nth: usize, act: impl Fn(&MemoryService<SqliteStore>) + Send + 'static) {
    let svc = MemoryService::new(
        v.store.clone(),
        Limits::default(),
        VaultConfig::default().search_config().unwrap(),
    );
    let mut calls = 0;
    v.store.basis_hook().set(Some(Box::new(move || {
        if calls == nth {
            act(&svc);
        }
        calls += 1;
    })));
}

#[test]
fn an_answer_made_of_several_reads_is_made_again_when_a_redaction_lands_inside_it() {
    for (what, owed) in [
        ("replay", false),
        ("replay", true),
        ("checkpoint", false),
        ("handoff", false),
        ("handoff", true),
        ("diff commit", false),
        ("log", false),
    ] {
        let v = Vault::new();
        let m = made(&v, &v.owner);
        let sid = session(&v, &v.owner);
        // a checkpoint that names no record, so its freshness cannot give the redaction away
        let (c, _) = v
            .svc
            .create_checkpoint(
                &v.owner,
                &v.ws,
                &sid,
                memory_core::CheckpointInput {
                    trigger: CheckpointTrigger::Manual,
                    privacy: None,
                    body: memory_core::event::CheckpointBody {
                        task: "zebra task".into(),
                        ..Default::default()
                    },
                },
            )
            .unwrap();
        v.svc
            .create_memory(
                &v.owner,
                &v.ws,
                NewMemory {
                    title: "commit".into(),
                    content: "zebra-commit".into(),
                    message: Some("zebra message".into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let last: Vec<String> = v
            .svc
            .list_memories(&v.owner, &v.ws, None, None, None, None)
            .unwrap()
            .items
            .iter()
            .filter(|r| r.body.content.contains(MARKER))
            .map(|r| r.id.clone())
            .collect();
        let all = RedactionRequest {
            memory_ids: last,
            checkpoint_ids: vec![c.id.clone()],
            ..Default::default()
        };
        let (owner, ws) = (v.owner.clone(), v.ws.clone());
        let faults = v.store.faults().clone();
        at_check(&v, 1, move |s| {
            let (plan, _) = s.redact(&owner, &ws, all.clone(), None).unwrap();
            if owed {
                faults.set(Some(Fault::BeforeRedactionCommit));
            }
            let r = s.redact(&owner, &ws, all.clone(), Some(&plan.token));
            assert_eq!(r.is_err(), owed);
        });
        let (s, p) = (&v.svc, &v.owner);
        let got = match what {
            "replay" => shown(s.replay_context(p, &v.ws, &m.context)),
            "checkpoint" => shown(s.get_checkpoint(p, &v.ws, &c.id)),
            "handoff" => shown(s.handoff(p, &v.ws, &c.id, None)),
            "diff commit" => shown(s.diff_commit(p, &v.ws, "head")),
            _ => shown(s.log(p, &v.ws, None, None, None)),
        };
        v.store.basis_hook().set(None);
        match got {
            Ok(x) => assert!(!owed && !x.contains(MARKER), "{what}: {x}"),
            Err(e) => assert_eq!(
                (owed, code(&e)),
                (true, "REDACTION_PENDING"),
                "{what}: {e:?}"
            ),
        }
        assert!(v.sql_scalar("SELECT COUNT(*) FROM redactions") == i64::from(!owed));
    }
}

#[test]
fn a_redaction_owed_in_the_middle_of_a_batch_quarantines_no_event() {
    let v = Vault::new();
    let m = made(&v, &v.owner);
    let event = |key: &str, kind, payload| EventInput {
        protocol: PROTOCOL.into(),
        idempotency_key: key.into(),
        event_type: kind,
        session_id: Some(m.session.clone()),
        project_id: None,
        client_type: "synthetic-client".into(),
        client_version: None,
        event_ts: None,
        source_kind: "test".into(),
        source_ref: "synthetic".into(),
        source_offset: None,
        privacy: None,
        payload,
    };
    v.svc
        .submit_events(
            &v.owner,
            &v.ws,
            vec![
                event(
                    "names-a-decision",
                    EventType::CheckpointRequested,
                    serde_json::json!({"task": "t", "decisions": [{"memory_id": m.id, "rev": 1}]}),
                ),
                event(
                    "proposes",
                    EventType::UserMessageCaptured,
                    serde_json::json!({"candidates": [{"key": "a", "title": "t", "content": "c"}]}),
                ),
            ],
        )
        .unwrap();
    // every attempt but the last is used up
    v.sql(&format!(
        "UPDATE events SET attempts = {}",
        Limits::default().events.max_attempts - 1
    ));
    let faults = v.store.faults().clone();
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, request(&m.id), None).unwrap();
    let svc = MemoryService::new(
        v.store.clone(),
        Limits::default(),
        VaultConfig::default().search_config().unwrap(),
    );
    let (owner, ws, id) = (v.owner.clone(), v.ws.clone(), m.id.clone());
    let token = plan.token.clone();
    // after the batch was claimed, before its first event is decided
    v.store.claim_hook().set(Some(Box::new(move || {
        faults.set(Some(Fault::BeforeRedactionCommit));
        svc.redact(&owner, &ws, request(&id), Some(&token))
            .unwrap_err();
    })));
    let r = v.svc.process_pending(None, 10).unwrap();
    v.store.claim_hook().set(None);
    assert_eq!((r.claimed, r.quarantined, r.processed), (3, 0, 0), "{r:?}");
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM events WHERE state = 'accepted'"),
        3
    );
    // once the redaction is complete the events are processed
    v.svc
        .redact(&v.owner, &v.ws, request(&m.id), Some(&plan.token))
        .unwrap();
    assert!(v.svc.process_pending(None, 10).unwrap().processed >= 2);
}

#[test]
fn a_restored_vault_is_not_kept_from_backups_by_a_workspace_it_does_not_have() {
    let v = Vault::new();
    let paths = VaultPaths::new(v.dir.path());
    std::fs::create_dir_all(paths.backups()).unwrap();
    let old = paths.backups().join("old.kwbackup");
    v.svc.backup(&v.owner, &old).unwrap();
    // a workspace the backup does not have, with an owed redaction
    let late = v.svc.create_workspace(&v.owner, "late").unwrap().id;
    let id = v.add_to(&late, None, "secret", "zebra", false);
    let (plan, _) = v.svc.redact(&v.owner, &late, request(&id), None).unwrap();
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    v.svc
        .redact(&v.owner, &late, request(&id), Some(&plan.token))
        .unwrap_err();
    v.store.close();
    let target = tempfile::TempDir::new().unwrap();
    let target = target.path().join("restored");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &old,
            target: &target,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .unwrap();
    let store =
        SqliteStore::open(StoreOptions::new(&target, &VaultConfig::default()).unwrap()).unwrap();
    let to = VaultPaths::new(&target).backups();
    std::fs::create_dir_all(&to).unwrap();
    use memory_core::store::Store;
    store.backup_to(&to.join("new.kwbackup")).unwrap();
    store.close();
}
