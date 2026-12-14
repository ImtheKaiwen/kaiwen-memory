//! Migration protection tests: an existing (M1) vault is backed up and verified before any
//! migration, a failed migration is rolled back and recoverable, applied migrations are immutable,
//! and backup/restore carry the M2 state. Small synthetic vaults only.

use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::validity::*;
use memory_core::{Limits, MemoryPatch, MemoryService, NewMemory, RelationInput, Track};
use memory_storage::migrate::{self, MIGRATIONS};
use memory_storage::{
    CheckStatus, Fault, InitOptions, RestoreRequest, SqliteStore, StoreOptions, VaultConfig,
    VaultPaths, diagnose, init_vault, rebuild_index, restore_protected, upgrade_schema,
    verify_backup,
};
use rusqlite::Connection;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m1-vault")
}

/// A copy of the real M1 vault (schema version 1, created by the M1 build with invented data).
fn m1_vault() -> (TempDir, String, serde_json::Value) {
    let d = TempDir::new().unwrap();
    let f = fixture();
    std::fs::copy(f.join("vault.db.fixture"), d.path().join("vault.db")).unwrap();
    std::fs::copy(f.join("config.json"), d.path().join("config.json")).unwrap();
    fresh_vault_id(d.path());
    let token = std::fs::read_to_string(f.join("owner.token"))
        .unwrap()
        .trim()
        .to_string();
    let ids: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(f.join("ids.json")).unwrap()).unwrap();
    (d, token, ids)
}

/// Every copy of a fixture is its own vault (ADR-0053 anchors are kept per `vault_id` outside the
/// directory: copies sharing one would be lineages of one vault, across tests and runs).
fn fresh_vault_id(dir: &Path) {
    Connection::open(dir.join("vault.db"))
        .unwrap()
        .execute(
            "UPDATE meta SET value = 'vault_' || lower(hex(randomblob(16))) WHERE key = 'vault_id'",
            [],
        )
        .unwrap();
}

fn version(dir: &Path) -> u32 {
    migrate::current_version(&Connection::open(dir.join("vault.db")).unwrap()).unwrap()
}

fn open(
    dir: &Path,
) -> Result<(Arc<SqliteStore>, MemoryService<SqliteStore>), memory_core::StoreError> {
    let cfg = VaultConfig::load(&dir.join("config.json")).unwrap();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir, &cfg).unwrap())?);
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    Ok((store, svc))
}

fn backups(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(VaultPaths::new(dir).backups())
        .map(|r| {
            r.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "kwbackup"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn an_m1_vault_is_backed_up_verified_and_migrated_with_all_data_intact() {
    let (d, token, ids) = m1_vault();
    assert_eq!(version(d.path()), 1, "the fixture really is an M1 vault");
    let (ws, decision, archived) = (
        ids["workspace"].as_str().unwrap(),
        ids["decision"].as_str().unwrap(),
        ids["archived"].as_str().unwrap(),
    );
    let (store, svc) = open(d.path()).unwrap();
    assert_eq!(version(d.path()), migrate::latest());
    // a verified pre-migration backup exists
    let b = backups(d.path());
    assert_eq!(b.len(), 1, "{b:?}");
    assert!(
        b[0].file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(&format!("pre-migration-v1-to-v{}-", migrate::latest()))
    );
    let bc = Connection::open(&b[0]).unwrap();
    assert_eq!(
        migrate::current_version(&bc).unwrap(),
        1,
        "the backup holds the OLD schema"
    );
    // all M1 data survives, tokens still work, the new schema is usable
    let owner = svc.authenticate(&token).unwrap();
    let m = svc.get_memory(&owner, ws, decision).unwrap();
    assert_eq!(
        (m.rev, m.body.content.as_str(), m.validity),
        (2, "WAL, FULL sync, one writer", Validity::Current)
    );
    assert_eq!(svc.history(&owner, ws, decision, true).unwrap().len(), 2);
    assert_eq!(
        svc.get_memory(&owner, ws, archived).unwrap().body.status,
        Status::Archived
    );
    assert_eq!(
        svc.search(&owner, ws, "codec", None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        svc.log(&owner, ws, None, None, None).unwrap().items.len(),
        5,
        "M1 commits are visible to the version engine"
    );
    let old_ops = svc.log(&owner, ws, Some(decision), None, None).unwrap();
    assert_eq!(old_ops.items.len(), 2);
    let new = svc
        .create_memory(
            &owner,
            ws,
            NewMemory {
                title: "after upgrade".into(),
                content: "x".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    let rel = svc
        .add_relation(
            &owner,
            ws,
            RelationInput {
                kind: RelationKind::DependsOn,
                src: new.id.clone(),
                dst: decision.into(),
                track: Track::Revision,
            },
            None,
        )
        .unwrap();
    assert_eq!(rel.value.bound_rev, Some(2));
    svc.update_memory(
        &owner,
        ws,
        decision,
        MemoryPatch {
            expected_revision: 2,
            content: Some("changed".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(
        svc.get_memory(&owner, ws, &new.id).unwrap().validity,
        Validity::NeedsReview
    );
    drop(svc);
    store.close();
    drop(store);
    // idempotent: reopening neither migrates nor backs up again
    open(d.path()).unwrap();
    assert_eq!(backups(d.path()).len(), 1);
    // the backup is restorable: a real restore opens, holds the M1 data and works. A vault from
    // before schema 20 is the one in use only once its owner says so (ADR-0053)
    memory_storage::lineage::select(d.path(), None).unwrap();
    let target = TempDir::new().unwrap();
    let restored = restore_protected(
        &RestoreRequest {
            backup: &b[0],
            target: target.path(),
            live_vault: d.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    assert!(restored.owner_token.starts_with("kwn_"));
    let (_s, svc2) = open(target.path()).unwrap();
    let o2 = svc2.authenticate(&restored.owner_token).unwrap();
    assert_eq!(
        svc2.get_memory(&o2, ws, decision).unwrap().body.content,
        "WAL, FULL sync, one writer",
        "the backup predates the post-upgrade edit"
    );
    assert_eq!(svc2.history(&o2, ws, decision, false).unwrap().len(), 2);
}

#[test]
fn a_failed_migration_is_rolled_back_in_full_and_recoverable() {
    let (d, _token, _) = m1_vault();
    let paths = VaultPaths::new(d.path());
    let mut conn = Connection::open(paths.db()).unwrap();
    let mut broken = MIGRATIONS[..2].to_vec();
    broken.push((
        3,
        "broken",
        "CREATE TABLE leftover(x INTEGER); INSERT INTO table_that_does_not_exist VALUES (1);",
    ));
    let err = upgrade_schema(&paths, &mut conn, &broken)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("rolled back") && err.contains("kwbackup") && err.contains("migration 3"),
        "{err}"
    );
    // all-or-nothing: neither the good migration 2 nor the partial migration 3 is visible
    assert_eq!(migrate::current_version(&conn).unwrap(), 1);
    let has = |t: &str| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = ?1)",
            [t],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(!has("leftover") && !has("relations"));
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(principals)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|x| x.unwrap())
        .collect();
    assert!(!cols.contains(&"disabled_at_us".to_string()), "{cols:?}");
    // the backup taken first is intact and verifiable against the untouched vault
    let b = backups(d.path());
    assert_eq!(b.len(), 1);
    let counts: Vec<(String, i64)> = [
        "principals",
        "workspaces",
        "grants",
        "projects",
        "commits",
        "memories",
        "memory_revisions",
        "commit_changes",
        "current_state",
        "operations",
    ]
    .iter()
    .map(|t| {
        (
            t.to_string(),
            conn.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap(),
        )
    })
    .collect();
    verify_backup(&b[0], 1, &counts).unwrap();
    drop(conn);
    // recoverable: the vault still opens with the real migrations
    open(d.path()).unwrap();
    assert_eq!(version(d.path()), migrate::latest());
}

#[test]
fn migration_refuses_to_run_without_a_verified_backup() {
    // the backup directory cannot be created: nothing may be migrated
    let (d, _t, _) = m1_vault();
    std::fs::write(d.path().join("backups"), "not a directory").unwrap();
    let err = open(d.path()).err().expect("must refuse").to_string();
    assert!(
        err.contains("refusing to migrate") && err.contains("unchanged"),
        "{err}"
    );
    assert_eq!(version(d.path()), 1);
    // a backup that does not match the vault is rejected by verification
    let (d2, _t2, _) = m1_vault();
    let paths = VaultPaths::new(d2.path());
    let c = Connection::open(paths.db()).unwrap();
    let wrong_counts = vec![("memories".to_string(), 999i64)];
    let bk = d2.path().join("b.kwbackup");
    memory_storage::backup_database(&paths.db(), &bk, std::time::Duration::from_secs(2)).unwrap();
    assert!(verify_backup(&bk, 1, &wrong_counts).is_err());
    assert!(verify_backup(&bk, 2, &[]).is_err(), "wrong schema version");
    let mut bytes = std::fs::read(&bk).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    std::fs::write(&bk, bytes).unwrap();
    assert!(
        verify_backup(&bk, 1, &[])
            .unwrap_err()
            .to_string()
            .contains("checksum")
    );
    drop(c);
}

#[test]
fn applied_migrations_are_immutable_and_never_silently_rewritten() {
    let (d, _t, _) = m1_vault();
    open(d.path()).unwrap();
    // 1. a recorded checksum that no longer matches the shipped migration is refused
    let c = Connection::open(d.path().join("vault.db")).unwrap();
    let original: String = c
        .query_row(
            "SELECT checksum FROM schema_migrations WHERE version = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    c.execute(
        "UPDATE schema_migrations SET checksum = 'tampered' WHERE version = 1",
        [],
    )
    .unwrap();
    drop(c);
    let err = open(d.path()).err().expect("must refuse").to_string();
    assert!(err.contains("checksum"), "{err}");
    let c = Connection::open(d.path().join("vault.db")).unwrap();
    c.execute(
        "UPDATE schema_migrations SET checksum = ?1 WHERE version = 1",
        [&original],
    )
    .unwrap();
    drop(c);
    open(d.path()).unwrap();
    // 2. a shipped migration whose text was edited after release is refused on an existing vault
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    let mut edited = MIGRATIONS.to_vec();
    edited[0] = (
        1,
        "initial",
        "CREATE TABLE meta(key TEXT PRIMARY KEY); -- edited after release",
    );
    let err = migrate::apply_with(&mut conn, &edited)
        .unwrap_err()
        .to_string();
    assert!(err.contains("checksum"), "{err}");
    // 3. line endings do not change the checksum (Windows checkouts)
    let crlf: Vec<migrate::Migration> = MIGRATIONS
        .iter()
        .map(|m| {
            (
                m.0,
                m.1,
                // normalised first: the checkout may already have converted the file
                Box::leak(
                    m.2.replace("\r\n", "\n")
                        .replace('\n', "\r\n")
                        .into_boxed_str(),
                ) as &'static str,
            )
        })
        .collect();
    assert_eq!(
        migrate::apply_with(&mut conn, &crlf).unwrap(),
        migrate::latest()
    );
    // 4. a vault from a newer build is refused, never downgraded
    conn.execute(
        "INSERT INTO schema_migrations VALUES (99, 'future', 'x', 0)",
        [],
    )
    .unwrap();
    drop(conn);
    let err = open(d.path()).err().expect("must refuse").to_string();
    assert!(err.contains("newer"), "{err}");
}

#[test]
fn backup_and_restore_carry_the_m2_state_and_its_invariants() {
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
    let (store, svc) = open(dir.path()).unwrap();
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "w").unwrap().id;
    let mk = |t: &str, c: &str| {
        svc.create_memory(
            &owner,
            &ws,
            NewMemory {
                title: t.into(),
                content: c.into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
    };
    let (s, d, x) = (
        mk("support", "v1 zebra"),
        mk("dependent", "needs zebra"),
        mk("other", "unrelated zebra"),
    );
    svc.add_relation(
        &owner,
        &ws,
        RelationInput {
            kind: RelationKind::DependsOn,
            src: d.id.clone(),
            dst: s.id.clone(),
            track: Track::Revision,
        },
        None,
    )
    .unwrap();
    svc.add_relation(
        &owner,
        &ws,
        RelationInput {
            kind: RelationKind::Contradicts,
            src: x.id.clone(),
            dst: s.id.clone(),
            track: Track::Revision,
        },
        None,
    )
    .unwrap();
    let e = svc
        .add_evidence(
            &owner,
            &ws,
            &s.id,
            memory_core::EvidenceInput {
                revision: None,
                kind: EvidenceKind::TestResult,
                reference: "run-1".into(),
                digest_sha256: None,
                content: None,
                note: None,
            },
            None,
        )
        .unwrap()
        .value;
    svc.verify_evidence(&owner, &ws, &e.id, EvidenceState::Verified, None, None)
        .unwrap();
    svc.update_memory(
        &owner,
        &ws,
        &s.id,
        MemoryPatch {
            expected_revision: 1,
            content: Some("v2 zebra".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    svc.create_tag(&owner, &ws, "release-1", None, None)
        .unwrap();
    let backup = dir.path().join("snap.kwbackup");
    svc.backup(&owner, &backup).unwrap();
    let live_log = svc.log(&owner, &ws, None, None, None).unwrap().items.len();
    drop(svc);
    store.close();
    drop(store);
    let target = TempDir::new().unwrap();
    let r = restore_protected(
        &RestoreRequest {
            backup: &backup,
            target: target.path(),
            live_vault: dir.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    let (_s2, svc2) = open(target.path()).unwrap();
    let o2 = svc2.authenticate(&r.owner_token).unwrap();
    assert_eq!(
        svc2.log(&o2, &ws, None, None, None).unwrap().items.len(),
        live_log
    );
    assert_eq!(
        svc2.get_memory(&o2, &ws, &d.id).unwrap().validity,
        Validity::NeedsReview
    );
    assert_eq!(
        svc2.get_memory(&o2, &ws, &s.id).unwrap().validity,
        Validity::Disputed
    );
    assert_eq!(
        svc2.list_evidence(&o2, &ws, &s.id, Some(1)).unwrap()[0].state,
        EvidenceState::Verified
    );
    assert_eq!(
        svc2.list_relations(&o2, &ws, Some(&s.id), false)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(svc2.list_tags(&o2, &ws).unwrap().len(), 1);
    // the default recall hides the stale and disputed records after the restore too
    assert!(
        svc2.search(&o2, &ws, "zebra", None, None, None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        svc2.search_filtered(&o2, &ws, "zebra", None, ValidityFilter::Any, None, None)
            .unwrap()
            .items
            .len(),
        3
    );
    let c = Connection::open(target.path().join("vault.db")).unwrap();
    let fk: i64 = c
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(fk, 0);
    let integrity: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

// ----------------------------------------------------------------------------- credential permissions

#[test]
fn credential_files_get_a_restricted_acl_and_doctor_verifies_it() {
    let d = TempDir::new().unwrap();
    let init = init_vault(d.path(), &InitOptions::default()).unwrap();
    let st = memory_storage::acl::check(&init.token_path);
    assert!(st.restricted, "{}", st.detail);
    let dir = memory_storage::acl::check(&VaultPaths::new(d.path()).credentials());
    assert!(dir.restricted, "{}", dir.detail);
    let report = memory_storage::diagnose(d.path());
    let c = report
        .iter()
        .find(|c| c.name == "credential permissions")
        .expect("doctor checks credential permissions");
    assert_eq!(c.status, memory_storage::CheckStatus::Pass, "{}", c.detail);
    assert!(
        c.detail.contains("your own user"),
        "the limit is stated, not hidden: {}",
        c.detail
    );
    assert!(!c.detail.contains(&init.owner_token));
    // a secret replaced by rotation keeps the restriction
    memory_storage::replace_secret(&init.token_path, "kwn_replacement").unwrap();
    assert!(memory_storage::acl::check(&init.token_path).restricted);
    assert_eq!(
        std::fs::read_to_string(&init.token_path).unwrap(),
        "kwn_replacement"
    );
    assert!(!init.token_path.with_extension("token.new").exists());
    // never overwrites with the exclusive writer
    assert!(memory_storage::write_new_secret(&init.token_path, "x").is_err());
    // a deliberately broad ACL is reported (Windows: grant Everyone; Unix: chmod 644)
    #[cfg(windows)]
    {
        let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let o = std::process::Command::new(format!(r"{sys}\System32\icacls.exe"))
            .arg(&init.token_path)
            .args(["/grant", "Everyone:R"])
            .output()
            .unwrap();
        assert!(o.status.success());
        let broad = memory_storage::acl::check(&init.token_path);
        assert!(
            !broad.restricted && broad.detail.contains("Everyone"),
            "{}",
            broad.detail
        );
        let report = memory_storage::diagnose(d.path());
        assert_eq!(
            report
                .iter()
                .find(|c| c.name == "credential permissions")
                .unwrap()
                .status,
            memory_storage::CheckStatus::Warn
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&init.token_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!memory_storage::acl::check(&init.token_path).restricted);
    }
}

/// A copy of a real M2 vault (schema version 3, created by the M2 build with invented data).
fn m2_vault() -> (TempDir, String, serde_json::Value) {
    let d = TempDir::new().unwrap();
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m2-vault");
    std::fs::copy(f.join("vault.db.fixture"), d.path().join("vault.db")).unwrap();
    std::fs::copy(f.join("config.json"), d.path().join("config.json")).unwrap();
    fresh_vault_id(d.path());
    let token = std::fs::read_to_string(f.join("owner.token"))
        .unwrap()
        .trim()
        .to_string();
    let ids = serde_json::from_str(&std::fs::read_to_string(f.join("ids.json")).unwrap()).unwrap();
    (d, token, ids)
}

#[test]
fn an_m2_vault_is_migrated_to_m3_and_backup_restore_carries_events_and_receipts() {
    use memory_core::context::Profile;
    use memory_core::event::{EventState, EventType, PROTOCOL};
    let (d, token, ids) = m2_vault();
    assert_eq!(version(d.path()), 3);
    let ws = ids["workspace"].as_str().unwrap();
    let decision = ids["decision"].as_str().unwrap();
    let dependent = ids["dependent"].as_str().unwrap();

    let (store, svc) = open(d.path()).unwrap();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(backups(d.path()).len(), 1, "verified pre-migration backup");
    let owner = svc.authenticate(&token).unwrap();
    assert_eq!(svc.get_memory(&owner, ws, decision).unwrap().rev, 2);
    assert_eq!(
        svc.get_memory(&owner, ws, dependent).unwrap().validity,
        Validity::NeedsReview
    );
    assert_eq!(svc.list_tags(&owner, ws).unwrap().len(), 1);

    // the new features work on the migrated vault
    let s = svc.create_session(&owner, ws, None, "synthetic").unwrap();
    let ack = svc
        .submit_events(
            &owner,
            ws,
            vec![memory_core::EventInput {
                protocol: PROTOCOL.into(),
                idempotency_key: "after-upgrade".into(),
                event_type: EventType::UserMessageCaptured,
                session_id: Some(s.id.clone()),
                project_id: None,
                client_type: "synthetic".into(),
                client_version: None,
                event_ts: None,
                source_kind: "test".into(),
                source_ref: "synthetic".into(),
                source_offset: None,
                privacy: None,
                payload: serde_json::json!({"text": "hello"}),
            }],
        )
        .unwrap();
    let compiled = svc
        .compile_context(
            &owner,
            ws,
            memory_core::CompileInput {
                session_id: s.id.clone(),
                query: None,
                project_id: None,
                profile: Profile::Detailed,
                budget_tokens: None,
                max_bytes: None,
                destination: None,
                include_historical: false,
                base_context_id: None,
            },
        )
        .unwrap();

    let out = TempDir::new().unwrap();
    let file = out.path().join("m3.kwbackup");
    svc.backup(&owner, &file).unwrap();
    memory_storage::lineage::select(d.path(), None).unwrap();
    let target = TempDir::new().unwrap();
    let restored = restore_protected(
        &RestoreRequest {
            backup: &file,
            target: target.path(),
            live_vault: d.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    let (_s2, svc2) = open(target.path()).unwrap();
    let o2 = svc2.authenticate(&restored.owner_token).unwrap();
    assert_eq!(
        svc2.get_event(&o2, ws, &ack[0].event_id).unwrap().state,
        EventState::Accepted
    );
    assert_eq!(svc2.get_session(&o2, ws, &s.id).unwrap().id, s.id);
    assert_eq!(
        svc2.inspect_receipt(&o2, ws, &compiled.receipt.id)
            .unwrap()
            .receipt
            .context_sha256,
        compiled.receipt.context_sha256
    );
    assert_eq!(svc2.process_pending(Some(ws), 10).unwrap().processed, 1);

    drop(svc);
    store.close();
    drop(store);
    // the pre-migration backup restores the M2 data
    let old = TempDir::new().unwrap();
    let b = backups(d.path());
    restore_protected(
        &RestoreRequest {
            backup: &b[0],
            target: old.path(),
            live_vault: d.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    open(old.path()).unwrap();
}

#[test]
fn a_failed_m3_migration_leaves_the_m2_vault_untouched() {
    let (d, _token, _) = m2_vault();
    let paths = VaultPaths::new(d.path());
    let mut conn = Connection::open(paths.db()).unwrap();
    let mut broken = MIGRATIONS[..3].to_vec();
    broken.push((
        4,
        "broken",
        "CREATE TABLE events(x INTEGER); INSERT INTO table_that_does_not_exist VALUES (1);",
    ));
    let err = upgrade_schema(&paths, &mut conn, &broken)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("rolled back") && err.contains("migration 4"),
        "{err}"
    );
    assert_eq!(migrate::current_version(&conn).unwrap(), 3);
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'events'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
    assert_eq!(backups(d.path()).len(), 1);
}

#[test]
fn a_schema_7_vault_gains_the_candidate_table_and_keeps_its_records() {
    let (d, token, _) = m1_vault();
    upgrade_schema(
        &VaultPaths::new(d.path()),
        &mut Connection::open(d.path().join("vault.db")).unwrap(),
        &MIGRATIONS[..7],
    )
    .unwrap();
    assert_eq!(version(d.path()), 7);
    let count = |sql: &str| -> i64 {
        Connection::open(d.path().join("vault.db"))
            .unwrap()
            .query_row(sql, [], |r| r.get(0))
            .unwrap()
    };
    let memories = count("SELECT COUNT(*) FROM memories");
    upgrade_schema(
        &VaultPaths::new(d.path()),
        &mut Connection::open(d.path().join("vault.db")).unwrap(),
        MIGRATIONS,
    )
    .unwrap();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(count("SELECT COUNT(*) FROM memory_candidates"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM memories"), memories);
    assert_eq!(count("SELECT COUNT(*) FROM pragma_foreign_key_check"), 0);
    let (_, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
}

// ------------------------------------------------------------------ migration 9 (ADR-0041)

/// A schema 8 vault with one labelled record. The label row is written as schema 8 stored it.
fn schema8_vault() -> (TempDir, String) {
    let (d, token, _) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..8]).unwrap();
    for (rev, value) in [(1, "shareable"), (2, "trusted_agents")] {
        conn.execute(
            "INSERT INTO sharing_policy
             SELECT s.workspace_id, ?1, 'label', s.memory_id, ?2,
                    (SELECT id FROM principals LIMIT 1), 0
             FROM current_state s ORDER BY s.rid LIMIT 1",
            rusqlite::params![rev, value],
        )
        .unwrap();
    }
    (d, token)
}

fn number(dir: &std::path::Path, sql: &str) -> i64 {
    Connection::open(dir.join("vault.db"))
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap()
}

const RANK_COLUMNS: &str = "SELECT COUNT(*) FROM pragma_table_info('current_state')
     WHERE name IN ('privacy', 'fts_tokens')";

#[test]
fn migration_9_fills_labels_and_lengths_of_existing_records() {
    let (d, token) = schema8_vault();
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    let active = "SELECT COUNT(*) FROM current_state WHERE status = 'active'";
    assert!(number(d.path(), active) > 0);
    // scope, title and body all have tokens
    assert_eq!(
        number(d.path(), &format!("{active} AND fts_tokens >= 3")),
        number(d.path(), active)
    );
    // the latest label wins; everything unlabelled stays local only
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM current_state WHERE privacy = 1"
        ),
        1
    );
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM current_state WHERE privacy = 2"
        ),
        0
    );
    let report = diagnose(d.path());
    let check = report
        .iter()
        .find(|c| c.name == "ranking metadata")
        .unwrap();
    assert!(
        matches!(check.status, CheckStatus::Pass),
        "{}",
        check.detail
    );
}

#[test]
fn an_interrupted_migration_9_leaves_schema_8_and_can_be_repeated() {
    let (d, token) = schema8_vault();
    let paths = VaultPaths::new(d.path());
    let mut conn = Connection::open(paths.db()).unwrap();
    // fails after migration 9's statements and backfill, inside the same transaction
    let mut broken = MIGRATIONS[..9].to_vec();
    broken.push((
        10,
        "broken",
        "INSERT INTO table_that_does_not_exist VALUES (1);",
    ));
    upgrade_schema(&paths, &mut conn, &broken).unwrap_err();
    drop(conn);
    assert_eq!(version(d.path()), 8);
    assert_eq!(number(d.path(), RANK_COLUMNS), 0);
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(number(d.path(), RANK_COLUMNS), 2);
}

#[test]
fn ranking_metadata_changes_with_the_commit_or_not_at_all() {
    let d = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = init_vault(d.path(), &InitOptions::default()).unwrap();
    let (store, svc) = open(d.path()).unwrap();
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let new = NewMemory {
        title: "one".into(),
        content: "two three".into(),
        ..Default::default()
    };
    let id = svc.create_memory(&owner, &ws, new, None).unwrap().value.id;
    let lengths = "SELECT COALESCE(SUM(fts_tokens), -1) FROM current_state";
    let before = number(d.path(), lengths);
    assert_eq!(before, 4); // scope, "one", "two", "three"

    let longer = |rev| MemoryPatch {
        expected_revision: rev,
        content: Some("two three four five".into()),
        ..Default::default()
    };
    store.faults().set(Some(Fault::AfterIndex));
    svc.update_memory(&owner, &ws, &id, longer(1), None)
        .unwrap_err();
    store.faults().set(None);
    assert_eq!(number(d.path(), lengths), before);
    svc.update_memory(&owner, &ws, &id, longer(1), None)
        .unwrap();
    assert_eq!(number(d.path(), lengths), before + 2);

    // a label row and the column it drives belong to one transaction
    let label = "SELECT SUM(privacy) FROM current_state";
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO sharing_policy
         SELECT workspace_id, 1000, 'label', memory_id, 'shareable',
                (SELECT id FROM principals LIMIT 1), 0 FROM current_state",
        [],
    )
    .unwrap();
    let inside: i64 = tx.query_row(label, [], |r| r.get(0)).unwrap();
    assert_eq!(inside, 2);
    tx.rollback().unwrap();
    assert_eq!(number(d.path(), label), 0);
    svc.set_sharing(&owner, &ws, &id, Privacy::Shareable)
        .unwrap();
    assert_eq!(number(d.path(), label), 2);

    // doctor sees a disagreement, reindex repairs it from the ledger
    conn.execute(
        "UPDATE current_state SET privacy = 0, fts_tokens = NULL",
        [],
    )
    .unwrap();
    drop(conn);
    let status = |d: &Path| {
        let report = diagnose(d);
        report
            .into_iter()
            .find(|c| c.name == "ranking metadata")
            .unwrap()
            .status
    };
    assert!(matches!(status(d.path()), CheckStatus::Fail));
    drop(svc);
    store.close();
    drop(store);
    rebuild_index(&VaultPaths::new(d.path()), cfg.search_config().unwrap()).unwrap();
    assert!(matches!(status(d.path()), CheckStatus::Pass));
    assert_eq!(number(d.path(), label), 2);
}

#[test]
fn redaction_and_rebuild_leave_redacted_records_out_of_ranking() {
    let d = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = init_vault(d.path(), &InitOptions::default()).unwrap();
    let (store, svc) = open(d.path()).unwrap();
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let add = |title: &str| {
        let new = NewMemory {
            title: title.into(),
            content: "synthetic words".into(),
            ..Default::default()
        };
        svc.create_memory(&owner, &ws, new, None).unwrap().value.id
    };
    let (gone, kept) = (add("removed"), add("kept"));
    let request = RedactionRequest {
        memory_ids: vec![gone.clone()],
        ..Default::default()
    };
    let (plan, _) = svc.redact(&owner, &ws, request.clone(), None).unwrap();
    svc.redact(&owner, &ws, request, Some(&plan.token)).unwrap();
    let ranked = "SELECT COUNT(*) FROM current_state WHERE fts_tokens IS NOT NULL";
    assert_eq!(number(d.path(), ranked), 1);
    let found = |svc: &MemoryService<SqliteStore>| {
        let search = |q: &str| svc.search(&owner, &ws, q, None, None, None).unwrap().items;
        // the redaction marker itself finds nothing
        assert!(search("redacted").is_empty());
        let ids: Vec<String> = search("synthetic")
            .into_iter()
            .map(|h| h.record.id)
            .collect();
        assert_eq!(ids, std::slice::from_ref(&kept));
    };
    found(&svc);
    drop(svc);
    store.close();
    drop(store);
    rebuild_index(&VaultPaths::new(d.path()), cfg.search_config().unwrap()).unwrap();
    assert_eq!(number(d.path(), ranked), 1);
    found(&open(d.path()).unwrap().1);
}

// ------------------------------------------------------------------ migration 10 (ADR-0042)

const INDEX_TABLES: &str = "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN
     ('embedding_spaces', 'embedding_space_state', 'index_jobs', 'memory_vectors')";

#[test]
fn a_schema_9_vault_gains_empty_index_tables_and_keeps_its_records() {
    let (d, token, _) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..9]).unwrap();
    drop(conn);
    assert_eq!(version(d.path()), 9);
    assert_eq!(number(d.path(), INDEX_TABLES), 0);
    let memories = number(d.path(), "SELECT COUNT(*) FROM memories");
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(number(d.path(), INDEX_TABLES), 4);
    assert_eq!(number(d.path(), "SELECT COUNT(*) FROM memory_vectors"), 0);
    assert_eq!(number(d.path(), "SELECT COUNT(*) FROM index_jobs"), 0);
    assert_eq!(number(d.path(), "SELECT COUNT(*) FROM memories"), memories);
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
    let report = diagnose(d.path());
    let check = report.iter().find(|c| c.name == "embedding index").unwrap();
    assert!(
        matches!(check.status, CheckStatus::Pass),
        "{}",
        check.detail
    );
}

#[test]
fn an_interrupted_migration_10_leaves_schema_9_and_can_be_repeated() {
    let (d, token, _) = m1_vault();
    let paths = VaultPaths::new(d.path());
    let mut conn = Connection::open(paths.db()).unwrap();
    upgrade_schema(&paths, &mut conn, &MIGRATIONS[..9]).unwrap();
    // the real statements of migration 10, then a failure in the same transaction
    let mut broken = MIGRATIONS[..9].to_vec();
    broken.push((
        10,
        "broken",
        "CREATE TABLE embedding_spaces (id TEXT PRIMARY KEY);
         INSERT INTO table_that_does_not_exist VALUES (1);",
    ));
    upgrade_schema(&paths, &mut conn, &broken).unwrap_err();
    drop(conn);
    assert_eq!(version(d.path()), 9);
    assert_eq!(number(d.path(), INDEX_TABLES), 0);
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(number(d.path(), INDEX_TABLES), 4);
}

#[test]
fn a_schema_13_vault_with_redactions_gains_the_audit_columns_and_is_completed_at_start() {
    let (d, token, ids) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..13]).unwrap();
    // a redaction as migration 7 .. 13 recorded it: five columns, no audit
    let ws = ids["workspace"].as_str().unwrap().to_string();
    let by: String = conn
        .query_row("SELECT id FROM principals LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let memory = ids["decision"].as_str().unwrap().to_string();
    let spec = serde_json::json!({"sessions": [], "conversations": [], "memories": [memory],
        "events": [], "checkpoints": [], "tags": []})
    .to_string();
    conn.execute(
        "INSERT INTO redactions VALUES ('red_00000000000000000000000000000001', ?1, ?2, 5, 'applying', ?3)",
        rusqlite::params![ws, by, spec],
    )
    .unwrap();
    conn.execute(
        "UPDATE redactions SET state = 'applied' WHERE id = 'red_00000000000000000000000000000001'",
        [],
    )
    .unwrap();
    drop(conn);
    assert_eq!(version(d.path()), 13);
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(migrate::latest(), 20);
    // the record itself is untouched; the audit is completed by the start
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM redactions WHERE at_us = 5 AND state = 'applied' AND report_json IS NULL"
        ),
        1
    );
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM redactions WHERE derived_cleaned_at_us IS NOT NULL AND ledger_marked_at_us IS NOT NULL"
        ),
        1
    );
    assert!(d.path().join("purge-ledger.jsonl").is_file());
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
}

#[test]
fn a_schema_14_vault_gains_the_as_of_relation_indexes_and_keeps_its_data() {
    let (d, token, _ids) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..14]).unwrap();
    let relations: i64 = conn
        .query_row("SELECT COUNT(*) FROM relations", [], |r| r.get(0))
        .unwrap();
    drop(conn);
    assert_eq!(version(d.path()), 14);
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'idx_relations_asof_%'"
        ),
        0
    );
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'idx_relations_asof_%'"
        ),
        2
    );
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM relations"),
        relations
    );
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
}

#[test]
fn a_schema_15_vault_gains_the_validity_asof_index_and_keeps_its_data() {
    let (d, token, _ids) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..15]).unwrap();
    let marks: i64 = conn
        .query_row("SELECT COUNT(*) FROM validity_marks", [], |r| r.get(0))
        .unwrap();
    drop(conn);
    assert_eq!(version(d.path()), 15);
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'idx_marks_asof'"
        ),
        0
    );
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(version(d.path()), migrate::latest());
    assert_eq!(
        number(
            d.path(),
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'idx_marks_asof'"
        ),
        1
    );
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM validity_marks"),
        marks
    );
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
}

/// The complete history of the M1 fixture up to schema 18, an ordinary keyed write, then 19.
#[test]
fn a_schema_18_vault_gains_the_consent_registry_and_changes_nothing_else() {
    let (d, token, _ids) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..18]).unwrap();
    let rows = |c: &Connection| -> Vec<(String, i64)> {
        let names: Vec<String> = c
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT IN ('schema_migrations', 'consent_grants', 'logical_operations', 'vault_lineage', 'anchor_events', 'operation_tombstones') AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        names
            .into_iter()
            .map(|n| {
                let q = format!("SELECT COUNT(*) FROM \"{n}\"");
                let count = c.query_row(&q, [], |r| r.get(0)).unwrap_or(-1);
                (n, count)
            })
            .collect()
    };
    let before = rows(&conn);
    assert_eq!(version(d.path()), 18);
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, MIGRATIONS).unwrap();
    assert_eq!(rows(&conn), before);
    drop(conn);
    for t in ["consent_grants", "logical_operations"] {
        // no existing conversation is taken for authorized
        assert_eq!(number(d.path(), &format!("SELECT COUNT(*) FROM {t}")), 0);
    }
    // a binary that knows migrations up to 18 refuses the vault instead of ignoring the registry
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    let e = migrate::apply_with(&mut conn, &MIGRATIONS[..18]).unwrap_err();
    assert!(format!("{e}").contains("newer"), "{e}");
    drop(conn);
    let (store, svc) = open(d.path()).unwrap();
    svc.authenticate(&token).unwrap();
    drop(svc);
    store.close();
    assert_eq!(
        number(d.path(), "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
}

/// WP-05B: a vault made before schema 20 gets a `legacy` lineage and a baseline anchor at its
/// first start, an interrupted establishment is completed (never mistaken for a loss), and the
/// authority stays unresolved until the owner selects it explicitly.
#[test]
fn a_schema_19_vault_gets_a_legacy_lineage_a_baseline_anchor_and_no_authority_by_itself() {
    use memory_storage::anchor::{
        self, AnchorFault, AnchorState, AuthorityState, inject_anchor_fault,
    };
    use memory_storage::ledger::{self, Body};
    let (d, _token, _) = m1_vault();
    let mut conn = Connection::open(d.path().join("vault.db")).unwrap();
    upgrade_schema(&VaultPaths::new(d.path()), &mut conn, &MIGRATIONS[..19]).unwrap();
    drop(conn);
    let start = || {
        let cfg = VaultConfig::default();
        SqliteStore::open(StoreOptions::new(d.path(), &cfg).unwrap()).map(|s| s.close())
    };
    for f in [
        AnchorFault::AfterAnchorBeforeMarker,
        AnchorFault::AfterMarkerBeforeDatabase,
    ] {
        inject_anchor_fault(d.path(), Some(f));
        assert!(start().is_err(), "{f:?}");
        inject_anchor_fault(d.path(), None);
        let s = anchor::status(d.path()).unwrap();
        assert!(
            !matches!(s.state, AnchorState::Lost(_) | AnchorState::RolledBack(_)),
            "an interrupted establishment is not a loss: {:?}",
            s.state
        );
    }
    start().unwrap();
    start().unwrap();
    let s = anchor::status(d.path()).unwrap();
    let id = s.identity.clone().unwrap();
    assert_eq!(id.origin, "legacy");
    assert_eq!(s.state, AnchorState::Consistent);
    assert_eq!(
        s.authority,
        AuthorityState::Unresolved,
        "never selected by itself"
    );
    assert_eq!(
        s.refusal(true)
            .map(|e| format!("{e:?}").contains("AUTHORITY_UNRESOLVED")),
        Some(true)
    );
    let l = ledger::read_file(&ledger::ledger_path(d.path()), &id.vault_id)
        .unwrap()
        .unwrap();
    let established = l
        .records
        .iter()
        .filter(|r| matches!(r.body, Body::Established(_)))
        .count();
    assert_eq!(
        established, 1,
        "one establishment, even after two interruptions"
    );
    // the owner selects it explicitly; a second legacy copy cannot override it afterwards
    assert_eq!(
        memory_storage::lineage::select(d.path(), None)
            .unwrap()
            .assessment
            .authority,
        AuthorityState::Authoritative
    );
    let copy = TempDir::new().unwrap();
    for f in ["vault.db", "config.json"] {
        std::fs::copy(d.path().join(f), copy.path().join(f)).unwrap();
    }
    // the copy keeps the identity rows; make it a second pre-20 incarnation of the same vault
    let c = Connection::open(copy.path().join("vault.db")).unwrap();
    c.execute(
        "DELETE FROM meta WHERE key IN ('lineage_id', 'instance_id')",
        [],
    )
    .unwrap();
    drop(c);
    let cfg = VaultConfig::default();
    SqliteStore::open(StoreOptions::new(copy.path(), &cfg).unwrap())
        .unwrap()
        .close();
    let s2 = anchor::status(copy.path()).unwrap();
    assert!(matches!(s2.authority, AuthorityState::NotAuthoritative(_)));
    let e = memory_storage::lineage::select(copy.path(), None).unwrap_err();
    assert!(format!("{e:?}").contains("AUTHORITY_CONFLICT"), "{e:?}");
}
