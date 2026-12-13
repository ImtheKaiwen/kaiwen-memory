//! M4 final preflight: purge ledger persistence and restore safety. SYNTHETIC data only.

use memory_core::Store;
use memory_core::inbox::RedactionRequest;
use memory_core::{Limits, MemoryService, NewMemory, Principal, ServiceError};
use memory_storage::{
    InitOptions, RestoreRequest, SqliteStore, StoreOptions, VaultConfig, VaultPaths,
    backup_database, init_vault, purge_ledger_path, restore_protected,
};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct Fx {
    dir: TempDir,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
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
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    let owner = svc.authenticate(&init.owner_token).unwrap();
    Fx {
        dir,
        store,
        svc,
        owner,
    }
}

impl Fx {
    fn memory(&self, ws: &str, text: &str) -> String {
        self.svc
            .create_memory(
                &self.owner,
                ws,
                NewMemory {
                    title: text.into(),
                    content: format!("{text} body"),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id
    }

    /// Plan and confirm, planning again when another write made the plan stale.
    fn redact(&self, ws: &str, memory: &str) -> (String, bool) {
        let request = RedactionRequest {
            memory_ids: vec![memory.into()],
            ..Default::default()
        };
        loop {
            let (plan, _) = self
                .svc
                .redact(&self.owner, ws, request.clone(), None)
                .unwrap();
            match self
                .svc
                .redact(&self.owner, ws, request.clone(), Some(&plan.token))
            {
                Ok((r, cleaned)) => return (r.redaction_id.unwrap(), cleaned),
                Err(ServiceError::Blocked {
                    code: "STALE_PLAN", ..
                }) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
    }

    fn ledger(&self) -> String {
        std::fs::read_to_string(purge_ledger_path(self.dir.path())).unwrap_or_default()
    }
}

/// A protected restore into a scratch directory.
fn protected(
    backup: &std::path::Path,
    live: &std::path::Path,
    explicit: Option<&std::path::Path>,
) -> Result<(), memory_core::StoreError> {
    let target = TempDir::new().unwrap();
    restore_protected(
        &RestoreRequest {
            backup,
            target: target.path(),
            live_vault: live,
            ledger: explicit,
        },
        &InitOptions::default(),
    )
    .map(|_| ())
}

#[test]
fn concurrent_redactions_never_lose_a_ledger_entry() {
    for _ in 0..5 {
        let f = fx();
        let spaces: Vec<String> = ["a", "b"]
            .iter()
            .map(|n| f.svc.create_workspace(&f.owner, n).unwrap().id)
            .collect();
        let work: Vec<(String, String)> = (0..12)
            .map(|i| {
                let ws = spaces[i % 2].clone();
                let m = f.memory(&ws, &format!("synthetic {i}"));
                (ws, m)
            })
            .collect();
        let done: Vec<(String, bool)> = std::thread::scope(|s| {
            let handles: Vec<_> = work
                .iter()
                .map(|(ws, m)| s.spawn(|| f.redact(ws, m)))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let ledger = f.ledger();
        let lost: Vec<_> = done.iter().filter(|(id, _)| !ledger.contains(id)).collect();
        assert!(lost.is_empty(), "lost (id, reported clean): {lost:?}");
    }
}

#[test]
fn a_busy_write_ahead_log_does_not_keep_the_ledger_from_being_written() {
    let f = fx();
    let ws = f.svc.create_workspace(&f.owner, "a").unwrap().id;
    let m = f.memory(&ws, "synthetic");
    let reader = rusqlite::Connection::open(f.dir.path().join("vault.db")).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
        .unwrap();
    let (id, cleaned) = f.redact(&ws, &m);
    assert!(!cleaned, "the log could not be emptied");
    assert!(f.ledger().contains(&id), "{}", f.ledger());
}

#[test]
fn a_restore_with_a_ledger_leaves_no_redacted_bytes_in_the_new_vault() {
    let f = fx();
    let ws = f.svc.create_workspace(&f.owner, "a").unwrap().id;
    let m = f
        .svc
        .create_memory(
            &f.owner,
            &ws,
            NewMemory {
                title: "zzrestored".into(),
                content: "zzrestored ".repeat(2000),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    let paths = VaultPaths::new(f.dir.path());
    let backup = paths.backups().join("before.db");
    backup_database(&paths.db(), &backup, Duration::from_secs(5)).unwrap();
    f.redact(&ws, &m);
    let target = TempDir::new().unwrap();
    restore_protected(
        &RestoreRequest {
            backup: &backup,
            target: target.path(),
            live_vault: f.dir.path(),
            ledger: Some(&purge_ledger_path(f.dir.path())),
        },
        &InitOptions::default(),
    )
    .unwrap();
    for entry in std::fs::read_dir(target.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap().to_ascii_lowercase();
            assert!(
                !bytes.windows(10).any(|w| w == b"zzrestored"),
                "{}",
                path.display()
            );
        }
    }
    f.store.close();
}

#[test]
fn concurrent_ledger_writers_neither_fail_nor_corrupt_the_file() {
    let f = fx();
    let ws = f.svc.create_workspace(&f.owner, "a").unwrap().id;
    let ids: Vec<String> = (0..20)
        .map(|i| {
            let m = f.memory(&ws, &format!("synthetic {i}"));
            f.redact(&ws, &m).0
        })
        .collect();
    let failures: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    (0..50)
                        .filter_map(|_| f.store.write_purge_ledger().err())
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    assert!(
        failures.is_empty(),
        "{} e.g. {}",
        failures.len(),
        failures[0]
    );
    let ledger = f.ledger();
    assert!(ids.iter().all(|id| ledger.contains(id)));
}

#[test]
fn a_session_without_a_conversation_is_reported_and_can_be_named_by_the_owner() {
    let f = fx();
    let ws = f.svc.create_workspace(&f.owner, "a").unwrap().id;
    // as every session created before migration 7: no conversation recorded
    let legacy = f
        .svc
        .create_session(&f.owner, &ws, None, "synthetic")
        .unwrap()
        .id;
    let conversation = "ab12cd34ef56ab78";
    let purge = |conversations: Vec<String>| {
        let r = RedactionRequest {
            session_id: Some(legacy.clone()),
            conversations,
            ..Default::default()
        };
        let plan = f.svc.redact(&f.owner, &ws, r.clone(), None).unwrap().0;
        f.svc.redact(&f.owner, &ws, r, Some(&plan.token)).unwrap().0
    };
    let again = || {
        f.svc
            .create_session_for(&f.owner, &ws, None, "synthetic", Some(conversation))
    };
    assert_eq!(
        purge(Vec::new()).unidentified_sessions,
        std::slice::from_ref(&legacy)
    );
    assert!(
        again().is_ok(),
        "nothing links the session to a conversation"
    );
    // naming it afterwards, on an already purged session, blocks it
    assert!(
        purge(vec![conversation.into()])
            .unidentified_sessions
            .is_empty()
    );
    assert!(again().is_err());
    for bad in ["short", "not-hexadecimal!"] {
        let r = RedactionRequest {
            conversations: vec![bad.into()],
            ..Default::default()
        };
        assert!(f.svc.redact(&f.owner, &ws, r, None).is_err(), "{bad}");
    }
}

#[test]
fn a_stale_missing_truncated_or_foreign_ledger_never_restores_silently() {
    let f = fx();
    let ws = f.svc.create_workspace(&f.owner, "a").unwrap().id;
    let (first, second) = (f.memory(&ws, "first"), f.memory(&ws, "second"));
    let paths = VaultPaths::new(f.dir.path());
    let backup = paths.backups().join("before.db");
    backup_database(&paths.db(), &backup, Duration::from_secs(5)).unwrap();
    let here = f.dir.path();
    let elsewhere = TempDir::new().unwrap();
    let nowhere = elsewhere.path().join("none");
    protected(&backup, here, None).unwrap();
    // without the vault that made the backup, nothing can be established
    assert!(protected(&backup, &nowhere, None).is_err());

    f.redact(&ws, &first);
    let stale = elsewhere.path().join("stale.json");
    std::fs::copy(purge_ledger_path(here), &stale).unwrap();
    f.redact(&ws, &second);
    assert!(protected(&backup, here, Some(&stale)).is_err(), "stale");
    // a lost ledger file is no longer rebuilt from the vault: its anchor (ADR-0053) shows that
    // records are missing, and nothing is restored against it
    let kept = elsewhere.path().join("kept.jsonl");
    std::fs::copy(purge_ledger_path(here), &kept).unwrap();
    std::fs::remove_file(purge_ledger_path(here)).unwrap();
    let e = protected(&backup, here, None).unwrap_err();
    assert!(format!("{e:?}").contains("LEDGER_ROLLED_BACK"), "{e:?}");
    assert!(
        !purge_ledger_path(here).is_file(),
        "never re-created as if empty"
    );
    std::fs::copy(&kept, purge_ledger_path(here)).unwrap();

    let truncated = elsewhere.path().join("truncated.json");
    let text = f.ledger();
    std::fs::write(&truncated, &text[..text.len() / 2]).unwrap();
    let foreign = elsewhere.path().join("foreign.json");
    std::fs::write(
        &foreign,
        text.replace("\"vault_id\":\"", "\"vault_id\":\"x"),
    )
    .unwrap();
    for bad in [&truncated, &foreign, &nowhere] {
        assert!(protected(&backup, here, Some(bad)).is_err(), "{bad:?}");
        let target = TempDir::new().unwrap();
        let r = restore_protected(
            &RestoreRequest {
                backup: &backup,
                target: target.path(),
                live_vault: here,
                ledger: Some(bad),
            },
            &InitOptions::default(),
        );
        assert!(r.is_err());
        assert!(
            !target.path().join("vault.db").exists(),
            "nothing was created"
        );
    }
    // a ledger older than the backup itself is refused even without the live vault
    let later = paths.backups().join("after.db");
    backup_database(&paths.db(), &later, Duration::from_secs(5)).unwrap();
    assert!(protected(&later, here, Some(&stale)).is_err());
}

#[test]
fn a_truncated_ledger_stops_the_vault_from_opening_and_leftovers_are_cleared() {
    let f = fx();
    let ws = f.svc.create_workspace(&f.owner, "a").unwrap().id;
    let m = f.memory(&ws, "synthetic");
    let (id, _) = f.redact(&ws, &m);
    let path = purge_ledger_path(f.dir.path());
    let leftover = f.dir.path().join("purge-ledger.w_interrupted.tmp");
    std::fs::write(&leftover, "{half").unwrap();
    f.store.close();
    let cfg = VaultConfig::default();
    let open = || SqliteStore::open(StoreOptions::new(f.dir.path(), &cfg).unwrap());
    open().unwrap().close();
    assert!(!leftover.exists() && f.ledger().contains(&id));
    std::fs::write(&path, "{half").unwrap();
    assert!(open().is_err());
    // moved aside, it is NOT rebuilt from the database any more: the anchor (ADR-0053) shows
    // that the ledger is missing records, so the start is refused until it is put back
    let aside = f.dir.path().join("purge-ledger.broken");
    std::fs::rename(&path, &aside).unwrap();
    let e = open().err().unwrap();
    assert!(format!("{e:?}").contains("LEDGER_ROLLED_BACK"), "{e:?}");
    assert!(!path.exists());
}
