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
use memory_storage::{
    InitOptions, RestoreRequest, SqliteStore, StoreOptions, VaultConfig, VaultPaths,
    backup_database, purge_ledger_path, restore_protected,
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
fn a_redaction_whose_ack_expired_still_commits_and_only_the_next_start_writes_the_ledger() {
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
    // ... but the service returned before the ledger step: the file does not know it
    assert_eq!(ledger_ids(v.dir.path()), None, "no ledger file was written");
    // only the next start repairs it (`finish_redactions`), not a retry
    v.store.close();
    let (store, _svc) = open(v.dir.path(), &v.cfg, false);
    assert_eq!(
        ledger_ids(v.dir.path()).map(|l| l.len()),
        Some(1),
        "written at the next start"
    );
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
        1,
        "R2 is missing from the file"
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
