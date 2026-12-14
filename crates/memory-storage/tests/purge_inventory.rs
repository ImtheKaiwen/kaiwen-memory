//! ADR-0033: where written content persists, what each operation removes, and what owner redaction
//! guarantees. SYNTHETIC markers in disposable vaults only.

use memory_core::context::Profile;
use memory_core::event::*;
use memory_core::inbox::{RedactionReport, RedactionRequest};
use memory_core::model::*;
use memory_core::validity::*;
use memory_core::{
    CheckpointInput, CompileInput, EventInput, Limits, MemoryPatch, MemoryService, NewMemory,
    Principal, RelationInput, ServiceError, Track,
};
use memory_storage::{
    Fault, InitOptions, RestoreRequest, SqliteStore, StoreOptions, VaultConfig, VaultPaths,
    backup_database, compact, delete_managed_backup, init_vault, managed_backups,
    purge_ledger_path, restore_protected,
};
use rusqlite::types::Value as Sql;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

const MARKERS: [&str; 8] = [
    "zzevent",
    "zztitle",
    "zzcontent",
    "zzmessage",
    "zznote",
    "zzcheckpoint",
    "zzquery",
    "zztag",
];

struct Fx {
    dir: TempDir,
    cfg: VaultConfig,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
    session: String,
    event: String,
    memory: String,
    dependent: String,
    context: String,
    new_memory: NewMemory,
}

fn open(dir: &Path, cfg: &VaultConfig) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir, cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    (store, svc)
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let (store, svc) = open(dir.path(), &cfg);
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let session = svc
        .create_session_for(
            &owner,
            &ws,
            None,
            "synthetic-client",
            Some("c0ffee00c0ffee00"),
        )
        .unwrap()
        .id;
    let event = svc
        .submit_events(
            &owner,
            &ws,
            vec![event_input("k1", &session, "zzevent text")],
        )
        .unwrap()[0]
        .event_id
        .clone();
    svc.process_pending(Some(&ws), 10).unwrap();
    // a memory derived from the session, with an idempotency key so its result is stored
    let new_memory = NewMemory {
        title: "zztitle".into(),
        content: "zzcontent body".into(),
        message: Some("zzmessage".into()),
        evidence: vec![Evidence {
            kind: "transcript".into(),
            reference: format!("event:{event}"),
            note: Some("zznote".into()),
        }],
        ..Default::default()
    };
    let memory = svc
        .create_memory_from(
            &owner,
            &ws,
            new_memory.clone(),
            Some("op-1"),
            Some(&session),
        )
        .unwrap()
        .value
        .id;
    svc.update_memory(
        &owner,
        &ws,
        &memory,
        MemoryPatch {
            expected_revision: 1,
            content: Some("zzcontent second".into()),
            ..Default::default()
        },
        Some("op-2"),
    )
    .unwrap();
    let dependent = svc
        .create_memory(
            &owner,
            &ws,
            NewMemory {
                title: "dependent".into(),
                content: "rests on another record".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    svc.add_relation(
        &owner,
        &ws,
        RelationInput {
            kind: RelationKind::DependsOn,
            src: dependent.clone(),
            dst: memory.clone(),
            track: Track::Identity,
        },
        None,
    )
    .unwrap();
    svc.create_checkpoint(
        &owner,
        &ws,
        &session,
        CheckpointInput {
            body: CheckpointBody {
                task: "zzcheckpoint".into(),
                next_action: Some("continue".into()),
                ..Default::default()
            },
            trigger: CheckpointTrigger::Manual,
            privacy: None,
        },
    )
    .unwrap();
    let context = svc
        .compile_context(
            &owner,
            &ws,
            CompileInput {
                session_id: session.clone(),
                query: Some("zzquery zzcontent".into()),
                project_id: None,
                profile: Profile::Task,
                budget_tokens: None,
                max_bytes: None,
                destination: None,
                include_historical: false,
                base_context_id: None,
            },
        )
        .unwrap()
        .receipt
        .id;
    svc.create_tag(&owner, &ws, "zztag", None, Some("zztag message".into()))
        .unwrap();
    Fx {
        dir,
        cfg,
        store,
        svc,
        owner,
        ws,
        session,
        event,
        memory,
        dependent,
        context,
        new_memory,
    }
}

fn event_input(key: &str, session: &str, text: &str) -> EventInput {
    EventInput {
        protocol: PROTOCOL.into(),
        idempotency_key: key.into(),
        event_type: EventType::UserMessageCaptured,
        session_id: Some(session.into()),
        project_id: None,
        client_type: "synthetic-client".into(),
        client_version: None,
        event_ts: None,
        source_kind: "test".into(),
        source_ref: "synthetic".into(),
        source_offset: None,
        privacy: None,
        payload: json!({"text": text}),
    }
}

impl Fx {
    fn everything(&self) -> RedactionRequest {
        RedactionRequest {
            session_id: Some(self.session.clone()),
            memory_ids: vec![self.memory.clone()],
            tags: vec!["zztag".into()],
            ..Default::default()
        }
    }

    fn plan(&self, r: RedactionRequest) -> RedactionReport {
        self.svc.redact(&self.owner, &self.ws, r, None).unwrap().0
    }

    fn redact(&self) {
        let token = self.plan(self.everything()).token;
        let (_, cleaned) = self
            .svc
            .redact(&self.owner, &self.ws, self.everything(), Some(&token))
            .unwrap();
        assert!(cleaned);
    }
}

/// `marker table.column` for every column whose value contains a marker.
fn inventory(db: &Path) -> BTreeSet<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut found = BTreeSet::new();
    for table in tables {
        let Ok(mut st) = c.prepare(&format!("SELECT * FROM \"{table}\"")) else {
            continue;
        };
        let columns: Vec<String> = st.column_names().map(str::to_string).collect();
        let mut rows = st.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for (i, column) in columns.iter().enumerate() {
                let bytes = match row.get::<_, Sql>(i).unwrap() {
                    Sql::Text(t) => t.into_bytes(),
                    Sql::Blob(b) => b,
                    _ => continue,
                };
                let bytes = bytes.to_ascii_lowercase();
                for m in MARKERS {
                    if has(&bytes, m) {
                        // one name per full-text index family
                        found.insert(if table.contains("fts") {
                            format!("{m} <search index>.*")
                        } else {
                            format!("{m} {table}.{column}")
                        });
                    }
                }
            }
        }
    }
    found
}

fn has(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// Markers found in the raw bytes of the files under `dir`. Lock files hold nothing and cannot
/// be read while held on Windows: they are excluded by name and must be empty. Any other file
/// that cannot be read fails the check, because an incomplete scan proves nothing.
fn residue(dir: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut scanned = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for p in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
            if p.is_dir() {
                todo.push(p);
                continue;
            }
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".lock") {
                assert_eq!(p.metadata().unwrap().len(), 0, "{name}");
                continue;
            }
            let bytes = std::fs::read(&p)
                .unwrap_or_else(|e| panic!("not scanned: {}: {e}", p.display()))
                .to_ascii_lowercase();
            scanned += 1;
            for m in MARKERS {
                if has(&bytes, m) {
                    found.insert(format!("{m} {name}"));
                }
            }
        }
    }
    assert!(scanned > 0, "nothing was scanned");
    found
}

#[test]
fn inventory_of_persistent_copies_and_what_each_operation_removes() {
    let f = fx();
    let db = f.dir.path().join("vault.db");
    let before = inventory(&db);
    // the compile query is stored nowhere
    assert!(!before.iter().any(|m| m.starts_with("zzquery")));
    // "delete" is archiving: it removes nothing
    f.svc
        .archive_memory(&f.owner, &f.ws, &f.dependent, 1, None, None)
        .unwrap();
    assert_eq!(inventory(&db), before);

    // a session purge alone leaves what was derived, and says so
    let r = RedactionRequest {
        session_id: Some(f.session.clone()),
        ..Default::default()
    };
    let plan = f.plan(r);
    assert!(plan.dry_run);
    assert_eq!(plan.derived_memories, std::slice::from_ref(&f.memory));
    assert_eq!(inventory(&db), before, "a plan changes nothing");
    f.svc
        .purge_session(&f.owner, &f.ws, &f.session, Some(&plan.token))
        .unwrap();
    let removed: Vec<String> = before.difference(&inventory(&db)).cloned().collect();
    assert_eq!(
        removed,
        [
            "zzcheckpoint checkpoints.body_json",
            "zzevent events.payload_json"
        ]
    );
}

#[test]
fn redaction_removes_every_known_copy_and_keeps_history_structure() {
    let f = fx();
    let db = f.dir.path().join("vault.db");
    let history = f.svc.history(&f.owner, &f.ws, &f.memory, true).unwrap();
    let plan = f.plan(f.everything());
    assert_eq!(plan.dependents, std::slice::from_ref(&f.dependent));
    assert_eq!((plan.events, plan.checkpoints, plan.tags), (1, 1, 1));
    f.redact();
    assert_eq!(inventory(&db), BTreeSet::new());

    // identities and structure stay, text does not
    let after = f.svc.history(&f.owner, &f.ws, &f.memory, true).unwrap();
    assert_eq!(after.len(), history.len());
    assert!(!format!("{after:?}").contains("zz"));
    let dependent = f.svc.get_memory(&f.owner, &f.ws, &f.dependent).unwrap();
    assert_eq!(dependent.body.content, "rests on another record");
    assert!(
        format!("{dependent:?}").contains("NeedsReview"),
        "{dependent:?}"
    );
    // context replay gives no redacted text
    let replay = f.svc.replay_context(&f.owner, &f.ws, &f.context).unwrap();
    assert!(!replay.text.contains("zz"), "{}", replay.text);

    // operation replay is refused rather than writing the text again
    let again = f.svc.create_memory_from(
        &f.owner,
        &f.ws,
        f.new_memory.clone(),
        Some("op-1"),
        Some(&f.session),
    );
    assert!(again.is_err(), "{again:?}");
    // neither revert nor a new revision
    assert!(
        f.svc
            .revert_memory(&f.owner, &f.ws, &f.memory, 1, 2, true, None, None, None)
            .is_err()
    );
    // the event key is still recognised and stores nothing; new events are refused
    let known = f
        .svc
        .submit_events(
            &f.owner,
            &f.ws,
            vec![event_input("k1", &f.session, "zzevent text")],
        )
        .unwrap();
    assert!(known[0].duplicate && known[0].event_id == f.event);
    let late = vec![event_input("k2", &f.session, "zzevent")];
    assert!(f.svc.submit_events(&f.owner, &f.ws, late).is_err());
    assert!(
        f.svc
            .create_session_for(&f.owner, &f.ws, None, "x", Some("c0ffee00c0ffee00"))
            .is_err()
    );
    assert_eq!(inventory(&db), BTreeSet::new());

    // history stays immutable outside a redaction
    let c = rusqlite::Connection::open(&db).unwrap();
    for sql in [
        "UPDATE memory_revisions SET content = '[redacted]', title = '[redacted]'",
        "UPDATE commits SET message = '[redacted]'",
        "UPDATE operations SET request_digest = 'redacted'",
        "UPDATE redactions SET spec_json = '{}'",
        "DELETE FROM redactions",
        "DELETE FROM blocked_conversations",
    ] {
        assert!(c.execute(sql, []).is_err(), "{sql}");
    }
}

#[test]
fn only_the_owner_redacts_only_a_current_plan_within_one_workspace() {
    let f = fx();
    let issued = f
        .svc
        .create_principal(&f.owner, "agent", PrincipalKind::Agent, false)
        .unwrap();
    f.svc
        .set_grant(&f.owner, &f.ws, &issued.principal.id, Grant::FULL)
        .unwrap();
    let agent = f.svc.authenticate(&issued.token).unwrap();
    assert!(matches!(
        f.svc.redact(&agent, &f.ws, f.everything(), None),
        Err(ServiceError::Forbidden(_))
    ));
    let other = f.svc.create_workspace(&f.owner, "other").unwrap().id;
    let memory_only = RedactionRequest {
        memory_ids: vec![f.memory.clone()],
        ..Default::default()
    };
    for r in [f.everything(), memory_only] {
        assert!(matches!(
            f.svc.redact(&f.owner, &other, r, None),
            Err(ServiceError::NotFound)
        ));
    }
    // a write between plan and confirmation makes the plan stale
    let token = f.plan(f.everything()).token;
    let late = vec![event_input("late", &f.session, "zzevent late")];
    f.svc.submit_events(&f.owner, &f.ws, late).unwrap();
    let stale = f.svc.redact(&f.owner, &f.ws, f.everything(), Some(&token));
    assert!(
        matches!(
            &stale,
            Err(ServiceError::Blocked {
                code: "STALE_PLAN",
                ..
            })
        ),
        "{stale:?}"
    );
    assert!(!inventory(&f.dir.path().join("vault.db")).is_empty());
}

#[test]
fn an_interrupted_redaction_changes_nothing_and_a_finished_one_survives_restart() {
    let f = fx();
    let db = f.dir.path().join("vault.db");
    let before = inventory(&db);
    for fault in [Fault::DuringRedaction, Fault::BeforeRedactionCommit] {
        let token = f.plan(f.everything()).token;
        f.store.faults().set(Some(fault));
        assert!(
            f.svc
                .redact(&f.owner, &f.ws, f.everything(), Some(&token))
                .is_err()
        );
        assert_eq!(inventory(&db), before, "{fault:?}");
    }
    f.redact();
    // the restart keeps it; the ledger holds identifiers only (a deleted ledger is no longer
    // rebuilt silently: its anchor refuses the start, ADR-0053)
    let ledger = purge_ledger_path(f.dir.path());
    f.store.close();
    let (store, _svc) = open(f.dir.path(), &f.cfg);
    let text = std::fs::read_to_string(&ledger).unwrap();
    assert!(!text.contains("zz"), "{text}");
    assert_eq!(inventory(&db), BTreeSet::new());
    store.close();
}

#[test]
fn a_restore_applies_later_redactions_and_compaction_leaves_no_bytes() {
    let f = fx();
    let paths = VaultPaths::new(f.dir.path());
    let backup = paths.backups().join("before.db");
    backup_database(&paths.db(), &backup, Duration::from_secs(5)).unwrap();
    f.redact();
    let listed = managed_backups(&paths).unwrap();
    assert!(listed.len() == 1 && listed[0].predates_redaction);

    // without the ledger an older backup does bring the text back; with it, it does not
    // (the unprotected restore no longer exists: the backup itself still holds the text)
    assert!(!inventory(&backup).is_empty());
    let safe = TempDir::new().unwrap();
    let ledger = purge_ledger_path(f.dir.path());
    restore_protected(
        &RestoreRequest {
            backup: &backup,
            target: safe.path(),
            live_vault: f.dir.path(),
            ledger: Some(&ledger),
        },
        &InitOptions::default(),
    )
    .unwrap();
    assert_eq!(inventory(&safe.path().join("vault.db")), BTreeSet::new());
    assert!(purge_ledger_path(safe.path()).is_file());
    let search = f.cfg.search_config().unwrap();
    compact(&VaultPaths::new(safe.path()), search).unwrap();
    assert_eq!(residue(safe.path()), BTreeSet::new(), "restored copy");

    // the live vault: the managed backup still holds the text until the owner deletes it
    f.store.close();
    compact(&paths, f.cfg.search_config().unwrap()).unwrap();
    let left = residue(f.dir.path());
    assert!(left.iter().all(|r| r.ends_with("before.db")), "{left:?}");
    for name in ["../vault.db", "nope"] {
        assert!(delete_managed_backup(&paths, name).is_err(), "{name}");
    }
    delete_managed_backup(&paths, "before.db").unwrap();
    assert_eq!(residue(f.dir.path()), BTreeSet::new());
}

#[test]
fn redaction_under_concurrent_reads_and_writes_leaves_nothing_behind() {
    let f = fx();
    std::thread::scope(|scope| {
        for worker in 0..3 {
            let f = &f;
            // writes until the session is refused, which only a completed redaction causes
            scope.spawn(move || {
                for i in 0..10_000 {
                    let key = format!("w{worker}-{i}");
                    let one = vec![event_input(&key, &f.session, "zzevent concurrent")];
                    if f.svc.submit_events(&f.owner, &f.ws, one).is_err() {
                        return;
                    }
                    f.svc.history(&f.owner, &f.ws, &f.memory, true).unwrap();
                    std::thread::sleep(Duration::from_millis(5));
                }
                panic!("the session was never refused");
            });
        }
        // writers make plans stale; confirmation must either apply completely or not at all
        let mut applied = false;
        for _ in 0..500 {
            let token = f.plan(f.everything()).token;
            match f.svc.redact(&f.owner, &f.ws, f.everything(), Some(&token)) {
                Ok(_) => {
                    applied = true;
                    break;
                }
                Err(ServiceError::Blocked {
                    code: "STALE_PLAN", ..
                }) => {}
                Err(e) => {
                    // stop the writers before failing
                    f.store.close();
                    panic!("{e:?}");
                }
            }
        }
        if !applied {
            f.store.close();
            panic!("no plan stayed current long enough");
        }
    });
    assert_eq!(inventory(&f.dir.path().join("vault.db")), BTreeSet::new());
}

#[test]
fn redaction_while_the_event_processor_runs_creates_nothing_afterwards() {
    let f = fx();
    let proposals: Vec<EventInput> = (0..60)
        .map(|i| {
            let mut e = event_input(&format!("c{i}"), &f.session, "");
            e.payload = json!({"candidates": [
                {"key": "a", "title": format!("zztitle {i}"), "content": "zzcontent queued"}
            ]});
            e
        })
        .collect();
    f.svc.submit_events(&f.owner, &f.ws, proposals).unwrap();
    std::thread::scope(|scope| {
        let processor = scope.spawn(|| {
            for _ in 0..200 {
                // a lost race with the redaction is reported per event, never fatal
                f.svc.process_pending(Some(&f.ws), 1).unwrap();
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        std::thread::sleep(Duration::from_millis(20));
        // the owner names what the plan reports until the plan lists nothing more and stays
        // current
        let mut request = f.everything();
        let mut applied = false;
        for _ in 0..500 {
            let plan = f.plan(request.clone());
            if !plan.derived_memories.is_empty() {
                request.memory_ids.extend(plan.derived_memories);
                continue;
            }
            if f.svc
                .redact(&f.owner, &f.ws, request.clone(), Some(&plan.token))
                .is_ok()
            {
                applied = true;
                break;
            }
        }
        processor.join().unwrap();
        assert!(applied, "no plan stayed current long enough");
    });
    // anything processed between the last plan and now would show up here
    assert_eq!(inventory(&f.dir.path().join("vault.db")), BTreeSet::new());
}

// ---------------------------------------------------------------------------------------------
// ADR-0052 C-2 review: an obligation that was authorized is applied with exactly the confirmed
// scope; re-expanding it (new events of a purged session) must never make the row differ from the
// ledger, which would stop the vault from opening for good.

fn row_and_ledger_specs(dir: &Path) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let c = rusqlite::Connection::open(dir.join("vault.db")).unwrap();
    let rows = c
        .prepare("SELECT spec_json FROM redactions ORDER BY at_us")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
        .collect();
    let id = memory_storage::ledger_status(dir).unwrap().vault_id;
    let ledger = memory_storage::ledger::read_file(&purge_ledger_path(dir), &id)
        .unwrap()
        .unwrap();
    let mut specs: Vec<_> = ledger
        .obligations()
        .unwrap()
        .into_values()
        .map(|r| (r.at_us, serde_json::to_value(&r.spec).unwrap()))
        .collect();
    specs.sort_by_key(|s| s.0);
    (rows, specs.into_iter().map(|s| s.1).collect())
}

#[test]
fn a_pending_redaction_completes_exactly_the_confirmed_scope() {
    let f = fx();
    let token = f.plan(f.everything()).token;
    f.store.faults().set(Some(Fault::BeforeRedactionCommit));
    let e = f
        .svc
        .redact(&f.owner, &f.ws, f.everything(), Some(&token))
        .unwrap_err();
    assert!(
        matches!(
            &e,
            ServiceError::Blocked {
                code: "REDACTION_PENDING",
                ..
            }
        ),
        "{e:?}"
    );
    f.store.faults().set(None);
    // between the authorization and its completion the session gains an event
    f.svc
        .submit_events(
            &f.owner,
            &f.ws,
            vec![event_input(
                "k-late",
                &f.session,
                "zzafter the confirmation",
            )],
        )
        .unwrap();
    f.svc
        .redact(&f.owner, &f.ws, f.everything(), Some(&token))
        .unwrap();
    let (rows, ledger) = row_and_ledger_specs(f.dir.path());
    assert_eq!(
        rows, ledger,
        "the row carries what the ledger recorded, nothing more"
    );
    // the ledger and the vault still agree: refresh, status, restart all work
    memory_storage::ledger_upgrade(f.dir.path()).unwrap();
    f.store.close();
    let (store, _svc) = open(f.dir.path(), &f.cfg);
    store.close();
}

#[test]
fn a_restore_replays_exactly_the_recorded_scope_so_the_restored_vault_opens() {
    let f = fx();
    let paths = VaultPaths::new(f.dir.path());
    let backup = paths.backups().join("older.db");
    backup_database(&paths.db(), &backup, Duration::from_secs(5)).unwrap();
    // an event the backup does not contain, in the session that is then redacted
    f.svc
        .submit_events(
            &f.owner,
            &f.ws,
            vec![event_input("k-new", &f.session, "zzlater event")],
        )
        .unwrap();
    f.redact();
    let target = TempDir::new().unwrap();
    restore_protected(
        &RestoreRequest {
            backup: &backup,
            target: target.path(),
            live_vault: f.dir.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .unwrap();
    // the restored vault's rows and ledger agree, it opens, and it can be the reference of a
    // later restore
    memory_storage::ledger_upgrade(target.path()).unwrap();
    let (store, _svc) = open(target.path(), &f.cfg);
    store.close();
}
