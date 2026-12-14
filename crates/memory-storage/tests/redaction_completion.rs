//! Finding C of ADR-0052. The restore tests are REGRESSION tests of the protected restoration
//! (C-1: C6, the stale ledger accepted without the live vault, is closed). The tests of the
//! interval between a redaction commit and the ledger remain CHARACTERISATIONS of the existing
//! behaviour, replaced when C-2 (redaction durability) is implemented. Design evidence for finding C of the atomic write and retry contract: the interval between a
//! durable redaction commit and the purge-ledger file, and what an older backup does in it.
//! Disposable synthetic vaults only. The unknown outcome is forced deterministically (an external
//! connection holds the SQLite write lock; the caller's acknowledgement wait is short), and the
//! "process stops before the ledger is written" state is the state the service leaves when its
//! `redact` returns before `write_purge_ledger` (the ledger file lacks the redaction).
//! Application-level only: nothing here claims forensic deletion.

use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::{Limits, MemoryService, NewMemory, ServiceError};
use memory_storage::ledger::{Body, LedgerFault, inject_ledger_fault, read_file};
use memory_storage::{
    Fault, InitOptions, RestoreRequest, SqliteStore, StoreOptions, VaultConfig, VaultPaths,
    backup_database, ledger_status, purge_ledger_path, restore_protected,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Vault {
    dir: TempDir,
    cfg: VaultConfig,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
    secrets: Vec<(String, String)>, // (memory id, marker)
}

fn open(
    dir: &Path,
    cfg: &VaultConfig,
    short_ack: bool,
) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
    let mut o = StoreOptions::new(dir, cfg).unwrap();
    if short_ack {
        o.ack_timeout = Duration::from_millis(200);
        o.busy_timeout = Duration::from_secs(60);
    }
    let store = Arc::new(SqliteStore::open(o).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    (store, svc)
}

fn vault() -> Vault {
    let dir = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = memory_storage::init_vault(dir.path(), &InitOptions::default()).unwrap();
    let (store, svc) = open(dir.path(), &cfg, false);
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    Vault {
        dir,
        cfg,
        store,
        svc,
        owner,
        ws,
        secrets: Vec::new(),
    }
}

impl Vault {
    /// Reopens the store with the short acknowledgement wait. Called only right before the forced
    /// unknown outcome, so that no setup step can time out under load.
    fn arm(&mut self) {
        self.store.close();
        let (store, svc) = open(self.dir.path(), &self.cfg, true);
        self.store = store;
        self.svc = svc;
    }
    fn remember(&mut self, marker: &str) -> String {
        let id = self
            .svc
            .create_memory(
                &self.owner,
                &self.ws,
                NewMemory {
                    title: format!("{marker}title"),
                    content: format!("{marker}content"),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id;
        self.secrets.push((id.clone(), marker.into()));
        id
    }
    fn request(id: &str) -> RedactionRequest {
        RedactionRequest {
            memory_ids: vec![id.into()],
            ..Default::default()
        }
    }
    fn token(&self, id: &str) -> String {
        self.svc
            .redact(&self.owner, &self.ws, Self::request(id), None)
            .unwrap()
            .0
            .token
    }
    fn db(&self) -> PathBuf {
        VaultPaths::new(self.dir.path()).db()
    }
    fn backup(&self, name: &str) -> PathBuf {
        let to = VaultPaths::new(self.dir.path()).backups().join(name);
        backup_database(&self.db(), &to, Duration::from_secs(5)).unwrap();
        to
    }
}

fn recorded(db: &Path) -> Vec<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    c.prepare("SELECT id FROM redactions")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Whether `marker` still occurs in any text column of the database file.
fn holds(db: &Path, marker: &str) -> bool {
    let c = rusqlite::Connection::open(db).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for t in tables {
        let Ok(mut st) = c.prepare(&format!("SELECT * FROM \"{t}\"")) else {
            continue;
        };
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Ok(Some(row)) = rows.next() {
            for i in 0..n {
                if let Ok(rusqlite::types::ValueRef::Text(b)) = row.get_ref(i)
                    && String::from_utf8_lossy(b).contains(marker)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn ledger_ids(dir: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(purge_ledger_path(dir)).ok()?;
    // ledger /2: one record per line after the header; redactions are `applied` or `prepared`
    Some(
        text.lines()
            .skip(1)
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|r| matches!(r["kind"].as_str(), Some("applied" | "prepared")))
            .filter_map(|r| r["body"]["id"].as_str().map(str::to_string))
            .collect(),
    )
}

/// Forces the unknown outcome: the redaction is admitted, the caller times out, and the writer
/// commits only after the external lock is released. Returns once the commit is durable.
fn redact_with_expired_ack(v: &mut Vault, id: &str, confirm: &str) -> ServiceError {
    v.arm();
    let before = recorded(&v.db()).len();
    let lock = rusqlite::Connection::open(v.db()).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let err = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(id), Some(confirm))
        .unwrap_err();
    // the caller has given up; the commit has not happened yet
    assert_eq!(
        recorded(&v.db()).len(),
        before,
        "nothing committed under the lock"
    );
    lock.execute_batch("ROLLBACK").unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    while recorded(&v.db()).len() == before {
        assert!(
            Instant::now() < until,
            "the admitted redaction never committed"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    err
}

#[test]
fn a_redaction_whose_ack_expired_still_commits_and_its_obligation_was_in_the_ledger_before_the_commit()
 {
    let mut v = vault();
    let id = v.remember("zzalpha");
    let token = v.token(&id);
    let err = redact_with_expired_ack(&mut v, &id, &token);
    assert_eq!(err.code(), "TIMEOUT", "{err:?}");
    // logical redaction durable ...
    assert_eq!(recorded(&v.db()).len(), 1);
    assert!(
        !holds(&v.db(), "zzalpha"),
        "content replaced in the live database"
    );
    // ... and (ADR-0052 C-2) the ledger already held the obligation BEFORE the commit, as a
    // `prepared` record: the service returning early no longer leaves the file unaware
    assert_eq!(
        ledger_ids(v.dir.path()).map(|l| l.len()),
        Some(1),
        "the prepared obligation was written before the commit"
    );
    // the next start only adds the completing `finalized` record
    v.store.close();
    let (store, _svc) = open(v.dir.path(), &v.cfg, false);
    assert_eq!(ledger_ids(v.dir.path()).map(|l| l.len()), Some(1));
    store.close();
}

#[test]
fn retrying_the_same_confirmation_after_the_commit_does_not_complete_the_ledger() {
    let mut v = vault();
    let id = v.remember("zzbeta");
    let token = v.token(&id);
    let _ = redact_with_expired_ack(&mut v, &id, &token);
    let retry = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&id), Some(&token));
    // whatever the retry answers, the ledger step it would have performed is not what ran
    let after = ledger_ids(v.dir.path());
    match retry {
        Ok((_, cleaned)) => assert!(
            cleaned && after.is_some(),
            "an Ok retry must have written the ledger"
        ),
        Err(e) => {
            eprintln!("retry refused: {} ({e:?})", e.code());
            assert_eq!(after, None, "a refused retry leaves the ledger unwritten");
        }
    }
}

/// Older backup, then two redactions: R1 complete (ledger has it), R2 committed with an expired ack
/// (ledger lacks it).
struct Gap {
    v: Vault,
    backup: PathBuf,
    stale_ledger: PathBuf,
    _keep: TempDir,
}

fn gap() -> Gap {
    let mut v = vault();
    let (r1, r2) = (v.remember("zzone"), v.remember("zztwo"));
    let backup = v.backup("older.db");
    let t1 = v.token(&r1);
    let (_, cleaned) = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&r1), Some(&t1))
        .unwrap();
    assert!(cleaned);
    let keep = TempDir::new().unwrap();
    let stale_ledger = keep.path().join("ledger-after-r1.json");
    std::fs::copy(purge_ledger_path(v.dir.path()), &stale_ledger).unwrap();
    let t2 = v.token(&r2);
    let _ = redact_with_expired_ack(&mut v, &r2, &t2);
    assert_eq!(
        ledger_ids(v.dir.path()).unwrap().len(),
        2,
        "R2 is in the file as a prepared obligation (C-2); only the copy taken after R1 is stale"
    );
    assert_eq!(recorded(&v.db()).len(), 2);
    Gap {
        v,
        backup,
        stale_ledger,
        _keep: keep,
    }
}

#[test]
fn restoring_the_older_backup_with_the_live_vault_available_is_protected() {
    let g = gap();
    let current = g.v.dir.path();
    let target = TempDir::new().unwrap();
    let (_, p) = restore_protected(
        &RestoreRequest {
            backup: &g.backup,
            target: target.path(),
            live_vault: current,
            ledger: None,
        },
        &InitOptions::default(),
    )
    .unwrap();
    assert_eq!(
        ledger_ids(current).unwrap().len(),
        2,
        "brought up to the database by appending"
    );
    assert_eq!(p.purge_safety, "verified_against_live_vault");
    assert_eq!(p.live_redaction_count, 2);
    let db = target.path().join("vault.db");
    assert!(!holds(&db, "zzone") && !holds(&db, "zztwo"));
}

#[test]
fn a_stale_explicit_ledger_is_rejected_while_the_live_vault_can_be_compared() {
    let g = gap();
    let target = TempDir::new().unwrap();
    let err = restore_protected(
        &RestoreRequest {
            backup: &g.backup,
            target: target.path(),
            live_vault: g.v.dir.path(),
            ledger: Some(&g.stale_ledger),
        },
        &InitOptions::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("LEDGER_STALE"), "{err}");
    assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
}

#[test]
fn without_the_live_vault_a_ledger_is_never_taken_at_its_word() {
    // C6 is closed: a ledger copy the operator names, with the live vault unavailable, cannot be
    // told from a stale one, so the protected restore is REFUSED and creates nothing.
    let g = gap();
    let Gap {
        v,
        backup,
        stale_ledger,
        _keep,
    } = g;
    let gone = TempDir::new().unwrap();
    let nothing = gone.path().join("lost");
    for explicit in [None, Some(stale_ledger.as_path())] {
        let target = TempDir::new().unwrap();
        let err = restore_protected(
            &RestoreRequest {
                backup: &backup,
                target: target.path(),
                live_vault: &nothing,
                ledger: explicit,
            },
            &InitOptions::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("FRESHNESS_UNVERIFIED"), "{err}");
        assert_eq!(
            std::fs::read_dir(target.path()).unwrap().count(),
            0,
            "no partial vault"
        );
    }
    drop(v);
}

// ---------------------------------------------------------------------------------------------
// ADR-0052 C-2: redaction durability. Faults are injected at named points (the ledger writer and
// the redaction transaction); real process termination and power loss are not exercised.

fn ledger_of(dir: &Path) -> memory_storage::ledger::Ledger {
    let id = ledger_status(dir).unwrap().vault_id;
    read_file(&purge_ledger_path(dir), &id).unwrap().unwrap()
}

fn kinds(dir: &Path) -> Vec<&'static str> {
    ledger_of(dir)
        .records
        .iter()
        // the redaction records only: lineage and anchor records (ADR-0053) are not counted here
        .filter_map(|r| {
            Some(match r.body {
                Body::Applied(_) => "applied",
                Body::Prepared(_) => "prepared",
                Body::Finalized(_) => "finalized",
                Body::Imported(_) => "imported",
                Body::Restored(_) => "restored",
                _ => return None,
            })
        })
        .collect()
}

fn op_id(ws: &str, token: &str) -> String {
    format!(
        "red_{}",
        &memory_core::ids::sha256_hex(format!("kaiwen-redaction-id/1\n{ws}\n{token}").as_bytes())
            [..32]
    )
}

fn code_of(e: &ServiceError) -> String {
    match e {
        ServiceError::Blocked { code, .. } => (*code).to_string(),
        other => format!("{other:?}"),
    }
}

#[test]
fn the_identity_is_deterministic_and_a_repeated_confirmation_is_the_same_operation() {
    let mut v = vault();
    let m = v.remember("zzidem");
    let token = v.token(&m);
    let (first, _) = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    assert_eq!(
        first.redaction_id.as_deref(),
        Some(op_id(&v.ws, &token).as_str())
    );
    // the same confirmation again: not STALE_PLAN (the records changed because of it), not a
    // second redaction, and the report is the one the first call returned
    let (again, _) = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(recorded(&v.db()).len(), 1);
    assert_eq!(kinds(v.dir.path()), ["prepared", "finalized"]);
    // a different confirmation is a different operation
    let m2 = v.remember("zzidem2");
    let t2 = v.token(&m2);
    assert_ne!(op_id(&v.ws, &t2), op_id(&v.ws, &token));
}

#[test]
fn a_failure_to_record_the_obligation_leaves_nothing_durable_and_can_be_repeated() {
    for fault in [LedgerFault::BeforeTemp, LedgerFault::AfterTemp] {
        let mut v = vault();
        let m = v.remember("zzprep");
        let token = v.token(&m);
        inject_ledger_fault(v.dir.path(), Some(fault));
        let e = v
            .svc
            .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
            .unwrap_err();
        assert_ne!(code_of(&e), "REDACTION_PENDING", "{fault:?}: {e:?}");
        assert!(recorded(&v.db()).is_empty(), "{fault:?}: no row");
        assert!(holds(&v.db(), "zzprep"), "{fault:?}: text untouched");
        assert!(
            ledger_status(v.dir.path()).unwrap().recorded == 0,
            "{fault:?}: no obligation"
        );
        inject_ledger_fault(v.dir.path(), None);
        // the same confirmation still works (nothing changed): one redaction
        v.svc
            .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
            .unwrap();
        assert_eq!(recorded(&v.db()).len(), 1, "{fault:?}");
        assert!(!holds(&v.db(), "zzprep"));
    }
}

#[test]
fn a_failure_after_the_point_of_no_return_is_pending_never_not_redacted() {
    let mut v = vault();
    let m = v.remember("zzpend");
    let token = v.token(&m);
    for fault in [Fault::DuringRedaction, Fault::BeforeRedactionCommit] {
        v.store.faults().set(Some(fault));
        let e = v
            .svc
            .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
            .unwrap_err();
        assert_eq!(code_of(&e), "REDACTION_PENDING", "{fault:?}: {e:?}");
        // the transaction rolled back: no row, text still there; the obligation is durable
        assert!(recorded(&v.db()).is_empty());
        assert!(holds(&v.db(), "zzpend"));
        assert_eq!(kinds(v.dir.path()), ["prepared"], "{fault:?}");
    }
    v.store.faults().set(None);
    // repeating the same confirmation completes exactly that plan, once
    let (done, _) = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    assert_eq!(
        done.redaction_id.as_deref(),
        Some(op_id(&v.ws, &token).as_str())
    );
    assert_eq!(recorded(&v.db()).len(), 1);
    assert!(!holds(&v.db(), "zzpend"));
    assert_eq!(kinds(v.dir.path()), ["prepared", "finalized"]);
    // the audit columns are set once the ledger and the derived data are complete
    let c = rusqlite::Connection::open(v.db()).unwrap();
    let (led, der): (Option<i64>, Option<i64>) = c
        .query_row(
            "SELECT ledger_marked_at_us, derived_cleaned_at_us FROM redactions",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(led.is_some() && der.is_some(), "{led:?} {der:?}");
}

#[test]
fn a_restart_completes_an_authorized_redaction_that_never_committed() {
    // F3: the process stops after the obligation was recorded and before the commit
    let mut v = vault();
    let m = v.remember("zzcrash");
    let token = v.token(&m);
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    let e = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap_err();
    assert_eq!(code_of(&e), "REDACTION_PENDING");
    assert!(recorded(&v.db()).is_empty());
    v.store.close();
    let (store, _svc) = open(v.dir.path(), &v.cfg, false);
    assert_eq!(recorded(&v.db()).len(), 1, "applied at start-up");
    assert!(!holds(&v.db(), "zzcrash"));
    assert_eq!(kinds(v.dir.path()), ["prepared", "finalized"]);
    store.close();
    // and again: everything is idempotent
    let (store, _svc) = open(v.dir.path(), &v.cfg, false);
    assert_eq!(recorded(&v.db()).len(), 1);
    assert_eq!(kinds(v.dir.path()), ["prepared", "finalized"]);
    store.close();
}

#[test]
fn an_unknown_outcome_is_resolved_by_repeating_the_confirmation() {
    // F5: the acknowledgement expired while the writer was committing
    let mut v = vault();
    let m = v.remember("zzunknown");
    let token = v.token(&m);
    let err = redact_with_expired_ack(&mut v, &m, &token);
    assert_eq!(err.code(), "TIMEOUT", "{err:?}");
    assert_eq!(kinds(v.dir.path()), ["prepared"]);
    // not STALE_PLAN, not a second redaction: the stored report of the committed operation
    let (rep, _) = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    assert_eq!(
        rep.redaction_id.as_deref(),
        Some(op_id(&v.ws, &token).as_str())
    );
    assert_eq!(recorded(&v.db()).len(), 1);
    assert_eq!(kinds(v.dir.path()), ["prepared", "finalized"]);
}

#[test]
fn a_restore_applies_an_obligation_whose_commit_never_happened() {
    let mut v = vault();
    let m = v.remember("zzrestore");
    let backup = v.backup("older.db");
    let token = v.token(&m);
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    let e = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap_err();
    assert_eq!(code_of(&e), "REDACTION_PENDING");
    // the live vault still holds the text (nothing committed); its ledger holds the obligation
    assert!(holds(&v.db(), "zzrestore"));
    let target = TempDir::new().unwrap();
    let (_, p) = restore_protected(
        &RestoreRequest {
            backup: &backup,
            target: target.path(),
            live_vault: v.dir.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .unwrap();
    assert_eq!(p.applied_from_ledger, 1, "more redaction, never less");
    assert!(!holds(&target.path().join("vault.db"), "zzrestore"));
}

#[test]
fn an_authorized_obligation_that_cannot_be_applied_refuses_the_start_and_is_kept() {
    let mut v = vault();
    let m = v.remember("zzunrec");
    let token = v.token(&m);
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    let _ = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap_err();
    v.store.close();
    // a prepared obligation for a workspace this vault does not have (not a restored vault)
    let id = ledger_status(v.dir.path()).unwrap().vault_id;
    let mut l = ledger_of(v.dir.path());
    l.append(Body::Prepared(memory_storage::ledger::Redaction {
        id: "red_44444444444444444444444444444444".into(),
        workspace_id: "wrk_missing".into(),
        by: "prn_x".into(),
        at_us: 9,
        spec: Default::default(),
    }));
    let _ = id;
    let file = purge_ledger_path(v.dir.path());
    std::fs::write(&file, l.to_bytes()).unwrap();
    let before = std::fs::read(&file).unwrap();
    let cfg = VaultConfig::default();
    let e = match SqliteStore::open(StoreOptions::new(v.dir.path(), &cfg).unwrap()) {
        Ok(_) => panic!("the vault must not open"),
        Err(e) => e,
    };
    assert!(e.to_string().contains("authorized redaction"), "{e}");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "the ledger is left alone"
    );
}

#[test]
fn the_completion_audit_is_written_once_and_history_stays_immutable() {
    let mut v = vault();
    let m = v.remember("zzaudit");
    let token = v.token(&m);
    v.svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    let c = rusqlite::Connection::open(v.db()).unwrap();
    for sql in [
        "UPDATE redactions SET spec_json = '{}'",
        "UPDATE redactions SET redacted_by = 'x'",
        "UPDATE redactions SET report_json = '{}'",
        "UPDATE redactions SET ledger_marked_at_us = 1",
        "UPDATE redactions SET derived_cleaned_at_us = 1",
        "UPDATE redactions SET state = 'applying'",
        "DELETE FROM redactions",
    ] {
        assert!(c.execute(sql, []).is_err(), "{sql} must be refused");
    }
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM redactions WHERE ledger_marked_at_us IS NOT NULL AND derived_cleaned_at_us IS NOT NULL", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn a_row_made_before_the_audit_columns_returns_a_rebuilt_report() {
    // a pre-migration-14 row: no stored report, no audit; made through the permitted transitions
    let mut v = vault();
    let m = v.remember("zzold");
    let token = v.token(&m);
    let id = op_id(&v.ws, &token);
    {
        let c = rusqlite::Connection::open(v.db()).unwrap();
        let by: String = c
            .query_row("SELECT id FROM principals LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let spec = serde_json::json!({"sessions": [], "conversations": [], "memories": [m],
            "events": [], "checkpoints": [], "tags": []})
        .to_string();
        c.execute(
            "INSERT INTO redactions(id, workspace_id, redacted_by, at_us, state, spec_json) VALUES (?1,?2,?3,1,'applying',?4)",
            rusqlite::params![id, v.ws, by, spec],
        )
        .unwrap();
        c.execute(
            "UPDATE redactions SET state = 'applied' WHERE id = ?1",
            [&id],
        )
        .unwrap();
    }
    let (rep, _) = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    assert_eq!(rep.redaction_id.as_deref(), Some(id.as_str()));
    assert_eq!(rep.memories, vec![m]);
    assert!(!rep.dry_run);
    assert_eq!(recorded(&v.db()).len(), 1, "no second redaction");
}

#[test]
fn a_redaction_waiting_for_the_ledger_lock_times_out_with_nothing_durable() {
    let mut v = vault();
    let m = v.remember("zzlock");
    let token = v.token(&m);
    let held = memory_storage::ledger::lock(v.dir.path()).unwrap();
    let e = v
        .svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap_err();
    assert!(
        !matches!(
            &e,
            ServiceError::Blocked {
                code: "REDACTION_PENDING",
                ..
            }
        ),
        "{e:?}"
    );
    assert!(recorded(&v.db()).is_empty());
    assert!(holds(&v.db(), "zzlock"));
    drop(held);
    assert_eq!(ledger_status(v.dir.path()).unwrap().recorded, 0);
    v.svc
        .redact(&v.owner, &v.ws, Vault::request(&m), Some(&token))
        .unwrap();
    assert_eq!(recorded(&v.db()).len(), 1);
}

#[test]
fn recording_an_obligation_never_finalizes_an_uncommitted_row_of_the_same_group() {
    // two redactions in one writer group: the second one's `prepare` runs on the writer's own
    // uncommitted transaction, which already holds the first one's row. If the group commit then
    // fails, the first must still be an unsettled obligation, not a finalized one.
    let mut v = vault();
    let (a, b) = (v.remember("zzgroupa"), v.remember("zzgroupb"));
    let c = rusqlite::Connection::open(v.db()).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    let by: String = c
        .query_row("SELECT id FROM principals LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let red = |id: &str, m: &str| memory_storage::ledger::Redaction {
        id: id.into(),
        workspace_id: v.ws.clone(),
        by: by.clone(),
        at_us: 7,
        spec: memory_core::inbox::RedactionSpec {
            memories: vec![m.into()],
            ..Default::default()
        },
    };
    let (ra, rb) = (
        red("red_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", &a),
        red("red_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", &b),
    );
    memory_storage::ledger::prepare(&c, &ra).unwrap();
    // A's row is in the transaction, not committed
    c.execute(
        "INSERT INTO redactions(id, workspace_id, redacted_by, at_us, state, spec_json) VALUES (?1,?2,?3,7,'applying','{}')",
        rusqlite::params![ra.id, v.ws, by],
    )
    .unwrap();
    c.execute(
        "UPDATE redactions SET state = 'applied' WHERE id = ?1",
        [&ra.id],
    )
    .unwrap();
    memory_storage::ledger::prepare(&c, &rb).unwrap();
    c.execute_batch("ROLLBACK").unwrap(); // the group commit "failed"
    let l = ledger_of(v.dir.path());
    let pending: Vec<String> = l.unfinalized().into_keys().collect();
    assert_eq!(
        pending,
        [ra.id.clone(), rb.id.clone()],
        "both stay authorized"
    );
    assert!(!l.settled().contains(&ra.id), "A was never finalized");
}
