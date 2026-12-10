//! ADR-0052 part C-1: protected restoration. The live vault is the authoritative freshness
//! reference; a hash-chain receipt is a historical lower bound only; a stale, diverged, foreign or
//! damaged ledger, or a missing reference, REFUSES the restore and leaves nothing accessible.
//! Disposable SYNTHETIC vaults only. Application-level: no forensic erasure is claimed, and real
//! process termination or power loss is not exercised (faults are injected at named points).

use memory_core::inbox::RedactionRequest;
use memory_core::{Limits, MemoryService, NewMemory, Principal, ServiceError, StoreError};
use memory_storage::ledger::{self, Body, Ledger, LedgerFault, Redaction, inject_ledger_fault};
use memory_storage::{
    InitOptions, RESTORE_MARKER, RestoreRequest, SqliteStore, StoreOptions, VaultConfig,
    VaultPaths, backup_database, init_vault, ledger_status, ledger_upgrade, ledger_verify_receipt,
    purge_ledger_path, restore_protected,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::Duration;
use tempfile::TempDir;

struct Vault {
    dir: TempDir,
    _store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
}

fn vault() -> Vault {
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
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    Vault {
        dir,
        _store: store,
        svc,
        owner,
        ws,
    }
}

impl Vault {
    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn remember(&self, marker: &str) -> String {
        self.svc
            .create_memory(
                &self.owner,
                &self.ws,
                NewMemory {
                    title: marker.into(),
                    content: format!("{marker} body"),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id
    }

    /// Plan and confirm, planning again when another write made the plan stale.
    fn redact(&self, id: &str) -> String {
        let request = RedactionRequest {
            memory_ids: vec![id.into()],
            ..Default::default()
        };
        loop {
            let (plan, _) = self
                .svc
                .redact(&self.owner, &self.ws, request.clone(), None)
                .unwrap();
            match self
                .svc
                .redact(&self.owner, &self.ws, request.clone(), Some(&plan.token))
            {
                Ok((r, _)) => return r.redaction_id.unwrap(),
                Err(ServiceError::Blocked {
                    code: "STALE_PLAN", ..
                }) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
    }

    fn backup(&self, name: &str) -> PathBuf {
        let p = VaultPaths::new(self.path()).backups().join(name);
        backup_database(
            &VaultPaths::new(self.path()).db(),
            &p,
            Duration::from_secs(5),
        )
        .unwrap();
        p
    }

    fn ledger(&self) -> Ledger {
        let id = ledger_status(self.path()).unwrap().vault_id;
        ledger::read_file(&purge_ledger_path(self.path()), &id)
            .unwrap()
            .expect("a ledger file")
    }
}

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

fn restore(
    backup: &Path,
    target: &Path,
    live: &Path,
    explicit: Option<&Path>,
) -> Result<(memory_storage::vault::Restored, memory_storage::Protection), StoreError> {
    restore_protected(
        &RestoreRequest {
            backup,
            target,
            live_vault: live,
            ledger: explicit,
        },
        &InitOptions::default(),
    )
}

fn code(e: &StoreError) -> String {
    match e {
        StoreError::Blocked { code, .. } => (*code).to_string(),
        other => format!("{other:?}"),
    }
}

fn is_empty_dir(p: &Path) -> bool {
    std::fs::read_dir(p)
        .map(|mut d| d.next().is_none())
        .unwrap_or(true)
}

/// Older backup; R1 redacted; the ledger copy as it was after R1; R2 redacted.
struct Lineage {
    v: Vault,
    backup: PathBuf,
    stale: PathBuf,
    _keep: TempDir,
    ids: (String, String),
}

fn lineage() -> Lineage {
    let v = vault();
    let (m1, m2) = (v.remember("zzone"), v.remember("zztwo"));
    let backup = v.backup("older.db");
    let r1 = v.redact(&m1);
    let keep = TempDir::new().unwrap();
    let stale = keep.path().join("after-r1.jsonl");
    std::fs::copy(purge_ledger_path(v.path()), &stale).unwrap();
    let r2 = v.redact(&m2);
    Lineage {
        v,
        backup,
        stale,
        _keep: keep,
        ids: (r1, r2),
    }
}

// ------------------------------------------------------------------------------ the contract

#[test]
fn a_valid_protected_restore_reports_exactly_what_it_verified() {
    let l = lineage();
    let target = TempDir::new().unwrap();
    let (restored, p) = restore(&l.backup, target.path(), l.v.path(), None).unwrap();
    assert_eq!(p.purge_safety, "verified_against_live_vault");
    assert_eq!(p.live_redaction_count, 2);
    assert_eq!(
        p.applied_from_ledger, 2,
        "both redactions postdate the backup"
    );
    assert_eq!(
        p.ledger_seq,
        l.v.ledger().seq(),
        "verified through the live ledger"
    );
    assert_eq!(p.ledger_head, l.v.ledger().head());
    assert!(p.not_covered.contains("after the verified ledger position"));
    assert!(p.snapshot_at_us > 0);
    let db = target.path().join("vault.db");
    assert!(!holds(&db, "zzone") && !holds(&db, "zztwo"));
    // the restored vault's ledger: the verified chain plus where it came from
    let rid = ledger_status(target.path()).unwrap().vault_id;
    assert_eq!(rid, restored.vault_id);
    let rl = ledger::read_file(&purge_ledger_path(target.path()), &rid)
        .unwrap()
        .unwrap();
    assert_eq!(rl.seq(), p.restored_ledger_seq);
    assert!(matches!(rl.records.last().unwrap().body, Body::Restored(_)));
    assert!(rl.obligations().unwrap().contains_key(&l.ids.0));
    assert!(rl.obligations().unwrap().contains_key(&l.ids.1));
    // not a half-made vault: the marker is gone and it opens
    assert!(!target.path().join(RESTORE_MARKER).exists());
    let cfg = VaultConfig::default();
    SqliteStore::open(StoreOptions::new(target.path(), &cfg).unwrap())
        .unwrap()
        .close();
}

#[test]
fn a_stale_ledger_is_refused_even_with_a_current_reference() {
    let l = lineage();
    let target = TempDir::new().unwrap();
    let e = restore(&l.backup, target.path(), l.v.path(), Some(&l.stale)).unwrap_err();
    assert_eq!(code(&e), "LEDGER_STALE", "{e}");
    assert!(is_empty_dir(target.path()), "nothing was left behind");
}

#[test]
fn an_old_ledger_and_an_equally_old_receipt_agree_but_prove_no_freshness() {
    let l = lineage();
    // the receipt of the stale copy, issued when it was current
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    let old = ledger::read_file(&l.stale, &id).unwrap().unwrap();
    let receipt = old.receipt();
    let check = ledger_verify_receipt(&l.stale, &receipt).unwrap();
    assert!(check.chain_intact && check.covers_receipt);
    assert_eq!(check.current_freshness, "not_established");
    // the live ledger also covers it (historical coverage only) ...
    let live = ledger_verify_receipt(&purge_ledger_path(l.v.path()), &receipt).unwrap();
    assert!(live.covers_receipt && live.ledger_seq > check.ledger_seq);
    // ... and a receipt is not an input of a restore at all: with the live vault gone the old
    // ledger and the old receipt agree with each other and the restore is still refused
    let gone = TempDir::new().unwrap();
    let target = TempDir::new().unwrap();
    let e = restore(
        &l.backup,
        target.path(),
        &gone.path().join("lost"),
        Some(&l.stale),
    )
    .unwrap_err();
    assert_eq!(code(&e), "FRESHNESS_UNVERIFIED", "{e}");
    assert!(is_empty_dir(target.path()));
    // a receipt the ledger does not contain is reported as not covered
    let mut forged = receipt.clone();
    forged.head = "0".repeat(64);
    assert!(
        !ledger_verify_receipt(&l.stale, &forged)
            .unwrap()
            .covers_receipt
    );
}

#[test]
fn a_missing_wrong_or_unreadable_reference_refuses_the_restore() {
    let l = lineage();
    let gone = TempDir::new().unwrap();
    let other = vault();
    other.remember("zzelsewhere");
    for (what, live) in [
        ("absent", gone.path().join("lost")),
        ("another vault", other.path().to_path_buf()),
    ] {
        for explicit in [None, Some(l.stale.as_path())] {
            let target = TempDir::new().unwrap();
            let e = restore(&l.backup, target.path(), &live, explicit).unwrap_err();
            assert_eq!(code(&e), "FRESHNESS_UNVERIFIED", "{what}: {e}");
            assert!(is_empty_dir(target.path()), "{what}");
        }
    }
}

#[test]
fn tampered_or_malformed_ledgers_are_refused_and_never_rewritten() {
    let l = lineage();
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    let good = std::fs::read_to_string(purge_ledger_path(l.v.path())).unwrap();
    let lines: Vec<&str> = good.lines().collect();
    assert!(lines.len() >= 3, "header and at least two records");
    let join = |ls: &[String]| format!("{}\n", ls.join("\n"));
    let owned: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    let mut cases: Vec<(&str, String)> = Vec::new();
    cases.push(("truncated mid-record", good[..good.len() - 7].to_string()));
    cases.push(("trailing garbage", format!("{good}garbage\n")));
    cases.push(("empty", String::new()));
    let mut swapped = owned.clone();
    swapped.swap(1, 2);
    cases.push(("reordered", join(&swapped)));
    let mut dropped = owned.clone();
    dropped.remove(1);
    cases.push(("a record removed", join(&dropped)));
    let mut edited = owned.clone();
    edited[1] = edited[1]
        .replacen("zz", "yy", 1)
        .replacen("\"at_us\":", "\"at_us\":1", 1);
    cases.push(("a record edited", join(&edited)));
    let mut kind = owned.clone();
    kind[1] = kind[1].replacen("\"prepared\"", "\"mystery\"", 1).replacen(
        "\"applied\"",
        "\"mystery\"",
        1,
    );
    cases.push(("unknown kind", join(&kind)));
    let mut extra = owned.clone();
    extra[1] = extra[1].replacen("{\"", "{\"extra\":1,\"", 1);
    cases.push(("an extra field", join(&extra)));
    let mut seq = owned.clone();
    seq[2] = seq[2].replacen("\"seq\":2", "\"seq\":7", 1);
    cases.push(("a sequence gap", join(&seq)));
    cases.push((
        "another vault",
        good.replacen(&id, "00000000000000000000000000000000", 1),
    ));
    cases.push(("legacy format claim", good.replacen("/2", "/9", 1)));
    let dir = TempDir::new().unwrap();
    for (what, text) in cases {
        let f = dir.path().join("bad.jsonl");
        std::fs::write(&f, &text).unwrap();
        assert!(
            Ledger::parse(text.as_bytes(), Some(&id)).is_err(),
            "{what} must fail verification"
        );
        let target = TempDir::new().unwrap();
        let before = std::fs::read(&f).unwrap();
        let e = restore(&l.backup, target.path(), l.v.path(), Some(&f)).unwrap_err();
        assert!(
            e.to_string().contains("purge ledger") && e.to_string().contains("Do not delete it"),
            "{what}: {e}"
        );
        assert!(is_empty_dir(target.path()), "{what}");
        assert_eq!(
            std::fs::read(&f).unwrap(),
            before,
            "{what}: the file is left alone"
        );
    }
    // the genuine file still verifies
    assert!(Ledger::parse(good.as_bytes(), Some(&id)).is_ok());
}

#[test]
fn a_ledger_of_another_vault_and_a_diverged_lineage_are_refused() {
    let l = lineage();
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    // another vault's ledger
    let other = vault();
    let m = other.remember("zzother");
    other.redact(&m);
    let target = TempDir::new().unwrap();
    let e = restore(
        &l.backup,
        target.path(),
        l.v.path(),
        Some(&purge_ledger_path(other.path())),
    )
    .unwrap_err();
    assert!(e.to_string().contains("another vault"), "{e}");
    // a diverged lineage: the copy after R1, plus a redaction the live vault never made (as a
    // restored copy that went on to redact something else would have)
    let mut forked = ledger::read_file(&l.stale, &id).unwrap().unwrap();
    forked.append(Body::Applied(Redaction {
        id: "red_00000000000000000000000000000000".into(),
        workspace_id: l.v.ws.clone(),
        by: "prn_x".into(),
        at_us: 1,
        spec: Default::default(),
    }));
    let f = l._keep.path().join("forked.jsonl");
    std::fs::write(&f, forked.to_bytes()).unwrap();
    let e = restore(&l.backup, target.path(), l.v.path(), Some(&f)).unwrap_err();
    assert_eq!(code(&e), "LEDGER_DIVERGED", "{e}");
    assert!(is_empty_dir(target.path()));
}

#[test]
fn an_explicit_ledger_that_is_newer_than_the_live_vault_is_kept_in_the_restore() {
    // the live ledger is the reference; a ledger that knows MORE is not stale, and its extra
    // obligation survives into the restored vault's ledger (and is applied where it can be)
    let l = lineage();
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    let mut newer = l.v.ledger();
    newer.append(Body::Applied(Redaction {
        id: "red_11111111111111111111111111111111".into(),
        workspace_id: "wrk_unknown".into(),
        by: "prn_x".into(),
        at_us: 2,
        spec: Default::default(),
    }));
    let f = l._keep.path().join("newer.jsonl");
    std::fs::write(&f, newer.to_bytes()).unwrap();
    let target = TempDir::new().unwrap();
    let (_, p) = restore(&l.backup, target.path(), l.v.path(), Some(&f)).unwrap();
    assert_eq!(p.explicit_ledger_extras, 1);
    let rl = ledger::read_file(&purge_ledger_path(target.path()), &id)
        .unwrap()
        .unwrap();
    assert!(
        rl.obligations()
            .unwrap()
            .contains_key("red_11111111111111111111111111111111")
    );
}

// ------------------------------------------------------------------------------ the ledger

#[test]
fn a_legacy_ledger_is_read_imported_and_never_rewritten() {
    let l = lineage();
    let status = ledger_status(l.v.path()).unwrap();
    let id = status.vault_id.clone();
    // as an older version left it: JSON entries, plus a redaction only this file remembers
    let live = l.v.ledger();
    let mut entries: Vec<serde_json::Value> = live
        .obligations()
        .unwrap()
        .values()
        .map(|r| serde_json::to_value(r).unwrap())
        .collect();
    entries.push(serde_json::json!({
        "id": "red_22222222222222222222222222222222", "workspace_id": l.v.ws, "by": "prn_x",
        "at_us": 3, "spec": {"sessions": [], "conversations": [], "memories": [], "events": [],
        "checkpoints": [], "tags": []}
    }));
    let legacy = l.v.path().join("purge-ledger.json");
    let text =
        serde_json::json!({"format": "kaiwen-purge-ledger/1", "vault_id": id, "entries": entries})
            .to_string();
    std::fs::write(&legacy, &text).unwrap();
    let before = std::fs::read(purge_ledger_path(l.v.path())).unwrap();
    assert_eq!(ledger_status(l.v.path()).unwrap().legacy_unimported, 1);
    let (after, written) = ledger_upgrade(l.v.path()).unwrap();
    assert!(written.is_some());
    assert_eq!(after.legacy_unimported, 0);
    let now = std::fs::read(purge_ledger_path(l.v.path())).unwrap();
    assert!(
        now.starts_with(&before),
        "append-only: the old bytes are a prefix"
    );
    assert_eq!(
        std::fs::read_to_string(&legacy).unwrap(),
        text,
        "the /1 file is untouched"
    );
    let upgraded = l.v.ledger();
    assert!(
        upgraded.records.iter().any(
            |r| matches!(&r.body, Body::Imported(i) if i.source == "ledger/1" && i.count == 1)
        )
    );
    assert!(
        upgraded
            .obligations()
            .unwrap()
            .contains_key("red_22222222222222222222222222222222")
    );
    // idempotent
    let (_, again) = ledger_upgrade(l.v.path()).unwrap();
    assert!(again.is_none());
    // the legacy file is also usable as an explicit ledger (unverifiable, but checked against the
    // live vault like any other): the live vault's redactions are all in it
    let target = TempDir::new().unwrap();
    restore(&l.backup, target.path(), l.v.path(), Some(&legacy)).unwrap();
    // and a stale legacy file is refused like a stale /2 file
    let stale_text = serde_json::json!({"format": "kaiwen-purge-ledger/1", "vault_id": id,
        "entries": [serde_json::to_value(live.obligations().unwrap().values().next().unwrap()).unwrap()]})
    .to_string();
    let f = l._keep.path().join("stale-legacy.json");
    std::fs::write(&f, stale_text).unwrap();
    let t2 = TempDir::new().unwrap();
    assert_eq!(
        code(&restore(&l.backup, t2.path(), l.v.path(), Some(&f)).unwrap_err()),
        "LEDGER_STALE"
    );
}

#[test]
fn reconciliation_preserves_every_known_obligation_and_only_appends() {
    let l = lineage();
    let before = std::fs::read(purge_ledger_path(l.v.path())).unwrap();
    let ids = l.v.ledger().obligations().unwrap();
    // a ledger-only obligation (the database never had it): kept through every refresh
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    let mut led = l.v.ledger();
    led.append(Body::Applied(Redaction {
        id: "red_33333333333333333333333333333333".into(),
        workspace_id: l.v.ws.clone(),
        by: "prn_x".into(),
        at_us: 4,
        spec: Default::default(),
    }));
    std::fs::write(purge_ledger_path(l.v.path()), led.to_bytes()).unwrap();
    for _ in 0..2 {
        ledger_upgrade(l.v.path()).unwrap();
    }
    let after = l.v.ledger();
    let now = after.obligations().unwrap();
    for k in ids.keys() {
        assert!(now.contains_key(k));
    }
    assert!(now.contains_key("red_33333333333333333333333333333333"));
    assert!(
        std::fs::read(purge_ledger_path(l.v.path()))
            .unwrap()
            .starts_with(&before)
    );
    assert!(
        ledger::read_file(&purge_ledger_path(l.v.path()), &id)
            .unwrap()
            .is_some()
    );
}

// ------------------------------------------------------------------------------ concurrency

#[test]
fn a_restore_during_redactions_verifies_a_consistent_boundary() {
    let v = vault();
    let markers: Vec<String> = (0..6).map(|i| format!("zzconc{i}")).collect();
    let ids: Vec<String> = markers.iter().map(|m| v.remember(m)).collect();
    let backup = v.backup("older.db");
    let (svc, owner, ws) = (&v.svc, &v.owner, &v.ws);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for id in &ids {
                let request = RedactionRequest {
                    memory_ids: vec![id.clone()],
                    ..Default::default()
                };
                loop {
                    let (plan, _) = svc.redact(owner, ws, request.clone(), None).unwrap();
                    match svc.redact(owner, ws, request.clone(), Some(&plan.token)) {
                        Ok(_) => break,
                        Err(ServiceError::Blocked {
                            code: "STALE_PLAN", ..
                        }) => {}
                        Err(e) => panic!("{e:?}"),
                    }
                }
            }
        });
        for _ in 0..6 {
            let target = TempDir::new().unwrap();
            let (_, p) = restore(&backup, target.path(), v.path(), None).unwrap();
            let db = target.path().join("vault.db");
            // everything redacted at the snapshot is redacted in the restore: the reference and
            // the ledger came from the same boundary
            for m in markers.iter().take(p.live_redaction_count as usize) {
                assert!(!holds(&db, m), "{m} was redacted at the snapshot");
            }
            let c = rusqlite::Connection::open(&db).unwrap();
            let n: i64 = c
                .query_row("SELECT COUNT(*) FROM redactions", [], |r| r.get(0))
                .unwrap();
            assert!(
                n as u64 >= p.live_redaction_count,
                "{n} < {}",
                p.live_redaction_count
            );
            assert!(p.restored_ledger_seq > p.ledger_seq, "origin recorded");
        }
    });
}

#[test]
fn simultaneous_restores_into_one_target_have_exactly_one_winner() {
    let l = lineage();
    for round in 0..5 {
        let root = TempDir::new().unwrap();
        let target = root.path().join(format!("t{round}"));
        // alternate: a directory that does not exist, and an existing empty one
        if round % 2 == 1 {
            std::fs::create_dir(&target).unwrap();
        }
        let gate = Barrier::new(4);
        let results: Vec<Result<(), StoreError>> = std::thread::scope(|scope| {
            let hs: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        gate.wait();
                        restore(&l.backup, &target, l.v.path(), None).map(|_| ())
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let ok = results.iter().filter(|r| r.is_ok()).count();
        assert_eq!(ok, 1, "round {round}: {results:?}");
        for r in results.iter().filter(|r| r.is_err()) {
            assert!(
                matches!(r, Err(StoreError::AlreadyExists(_))),
                "round {round}: {r:?}"
            );
        }
        assert!(!target.join(RESTORE_MARKER).exists());
        let cfg = VaultConfig::default();
        SqliteStore::open(StoreOptions::new(&target, &cfg).unwrap())
            .unwrap()
            .close();
        assert!(!holds(&target.join("vault.db"), "zzone"));
    }
}

// ------------------------------------------------------------------------------ failures

#[test]
fn a_failed_ledger_replacement_changes_nothing_and_leaves_no_vault() {
    for fault in [LedgerFault::BeforeTemp, LedgerFault::AfterTemp] {
        // 1. the live ledger cannot be brought up to the database
        let l = lineage();
        let live_file = purge_ledger_path(l.v.path());
        std::fs::remove_file(&live_file).unwrap();
        inject_ledger_fault(l.v.path(), Some(fault));
        let target = TempDir::new().unwrap();
        let e = restore(&l.backup, target.path(), l.v.path(), None).unwrap_err();
        assert!(e.to_string().contains("injected fault"), "{fault:?}: {e}");
        assert!(is_empty_dir(target.path()), "{fault:?}");
        inject_ledger_fault(l.v.path(), None);
        // the next attempt (fault consumed) succeeds and the ledger is whole and verifiable
        let (_, p) = restore(&l.backup, target.path(), l.v.path(), None).unwrap();
        assert_eq!(p.live_redaction_count, 2);
        assert!(l.v.ledger().seq() >= 2);

        // 2. the restored vault's own ledger cannot be written: nothing accessible remains
        let l = lineage();
        let root = TempDir::new().unwrap();
        let target = root.path().join("fresh");
        inject_ledger_fault(&target, Some(fault));
        let e = restore(&l.backup, &target, l.v.path(), None).unwrap_err();
        assert!(e.to_string().contains("injected fault"), "{fault:?}: {e}");
        assert!(
            !target.exists(),
            "{fault:?}: the directory this restore made is removed"
        );
        inject_ledger_fault(&target, None);
    }
}

#[test]
fn an_error_after_the_rename_is_reported_as_unknown_durability_not_as_nothing_durable() {
    let l = lineage();
    let root = TempDir::new().unwrap();
    let target = root.path().join("fresh");
    inject_ledger_fault(&target, Some(LedgerFault::AfterRename));
    let (_, p) = restore(&l.backup, &target, l.v.path(), None).unwrap();
    assert_eq!(p.ledger_durability, "directory_sync_failed");
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    assert!(
        ledger::read_file(&purge_ledger_path(&target), &id)
            .unwrap()
            .is_some()
    );
    // a normal restore reports what the platform can promise: never more
    let t2 = TempDir::new().unwrap();
    let (_, p) = restore(&l.backup, t2.path(), l.v.path(), None).unwrap();
    assert!(
        matches!(
            p.ledger_durability,
            "file_and_directory_synced" | "file_synced"
        ),
        "{}",
        p.ledger_durability
    );
    #[cfg(windows)]
    assert_eq!(
        p.ledger_durability, "file_synced",
        "no directory flush on Windows"
    );
}

#[test]
fn a_restore_that_fails_late_leaves_no_accessible_partial_vault() {
    let l = lineage();
    let root = TempDir::new().unwrap();
    // the restored vault's ledger cannot be written: after the database was copied, rewritten
    // and its redactions replayed (the point of no return of a restore is the very last step)
    let target = root.path().join("fresh");
    inject_ledger_fault(&target, Some(LedgerFault::BeforeTemp));
    let r = restore(&l.backup, &target, l.v.path(), None);
    assert!(r.is_err());
    assert!(!target.exists(), "no directory, no database, no marker");
    // an existing empty directory is emptied again, not deleted
    let target = root.path().join("existing");
    std::fs::create_dir(&target).unwrap();
    inject_ledger_fault(&target, Some(LedgerFault::BeforeTemp));
    let r = restore(&l.backup, &target, l.v.path(), None);
    assert!(r.is_err());
    assert!(target.is_dir() && is_empty_dir(&target));
    // a directory still holding the marker (a killed restore) is not a vault and is refused
    std::fs::write(target.join(RESTORE_MARKER), "x").unwrap();
    let cfg = VaultConfig::default();
    assert!(SqliteStore::open(StoreOptions::new(&target, &cfg).unwrap()).is_err());
    assert!(matches!(
        restore(&l.backup, &target, l.v.path(), None),
        Err(StoreError::AlreadyExists(_))
    ));
    // checksum and integrity validation are unchanged
    let bad = root.path().join("bad.db");
    std::fs::copy(&l.backup, &bad).unwrap();
    std::fs::copy(
        memory_storage::manifest_path(&l.backup),
        memory_storage::manifest_path(&bad),
    )
    .unwrap();
    let mut bytes = std::fs::read(&bad).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    std::fs::write(&bad, bytes).unwrap();
    let t = root.path().join("bad-target");
    let e = restore(&bad, &t, l.v.path(), None).unwrap_err();
    assert!(e.to_string().contains("checksum"), "{e}");
    assert!(!t.exists());
}

// ------------------------------------------------------------------- independent review (PR #23)

#[test]
fn a_redaction_by_a_principal_the_backup_lacks_leaves_an_openable_restore() {
    let v = vault();
    let m1 = v.remember("zzbefore");
    let backup = v.backup("older.db");
    // a principal created AFTER the backup redacts: the restore must attribute it to the owner
    // (the original principal is not in the backup) without making the vault unopenable
    let alice = v
        .svc
        .create_principal(&v.owner, "alice", memory_core::PrincipalKind::User, true)
        .unwrap();
    let alice_p = v.svc.authenticate(&alice.token).unwrap();
    let request = RedactionRequest {
        memory_ids: vec![m1.clone()],
        ..Default::default()
    };
    let (plan, _) = v
        .svc
        .redact(&alice_p, &v.ws, request.clone(), None)
        .unwrap();
    v.svc
        .redact(&alice_p, &v.ws, request, Some(&plan.token))
        .unwrap();
    let target = TempDir::new().unwrap();
    let (_, p) = restore(&backup, target.path(), v.path(), None).unwrap();
    assert_eq!(p.applied_from_ledger, 1);
    assert!(!holds(&target.path().join("vault.db"), "zzbefore"));
    let cfg = VaultConfig::default();
    // it opens (and opens again), and can itself be the reference of a later restore
    for _ in 0..2 {
        SqliteStore::open(StoreOptions::new(target.path(), &cfg).unwrap())
            .unwrap()
            .close();
    }
    assert!(ledger_status(target.path()).unwrap().behind == 0);
    let t2 = TempDir::new().unwrap();
    let (_, p2) = restore(&backup, t2.path(), target.path(), None).unwrap();
    assert!(p2.reference_is_restored_copy, "and it says so");
    assert!(!holds(&t2.path().join("vault.db"), "zzbefore"));
}

#[test]
fn the_restored_copy_flag_is_set_only_for_a_restored_reference() {
    let l = lineage();
    let t = TempDir::new().unwrap();
    let (_, p) = restore(&l.backup, t.path(), l.v.path(), None).unwrap();
    assert!(!p.reference_is_restored_copy);
}

#[test]
fn a_record_must_be_in_the_canonical_form_to_verify() {
    let l = lineage();
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    let good = std::fs::read_to_string(purge_ledger_path(l.v.path())).unwrap();
    let lines: Vec<String> = good.lines().map(str::to_string).collect();
    let join = |ls: &[String]| format!("{}\n", ls.join("\n"));
    let mut cases: Vec<(&str, String)> = Vec::new();
    // an unknown field INSIDE the body: the typed body drops it, so the hash still matched before
    let mut a = lines.clone();
    a[1] = a[1].replacen("\"body\":{", "\"body\":{\"extra\":1,", 1);
    cases.push(("an unknown field inside the body", join(&a)));
    // a repeated key (the last one wins in a parser)
    let mut b = lines.clone();
    b[1] = b[1].replacen("\"seq\":1,", "\"seq\":1,\"seq\":1,", 1);
    cases.push(("a repeated key", join(&b)));
    // whitespace
    let mut c = lines.clone();
    c[1] = c[1].replacen("\"seq\":1", "\"seq\": 1", 1);
    cases.push(("other spelling", join(&c)));
    let mut d = lines.clone();
    d[0] = d[0].replacen("{", "{ ", 1);
    cases.push(("a non-canonical header", join(&d)));
    for (what, text) in cases {
        assert_ne!(text, good, "{what}: the case changed nothing");
        assert!(
            Ledger::parse(text.as_bytes(), Some(&id)).is_err(),
            "{what} must not verify"
        );
    }
    assert!(Ledger::parse(good.as_bytes(), Some(&id)).is_ok());
}

#[test]
fn a_manifest_that_names_another_vault_than_its_database_is_refused() {
    let l = lineage();
    let other = vault();
    other.remember("zzelsewhere");
    let other_id = ledger_status(other.path()).unwrap().vault_id;
    // the manifest is edited to name the vault given as the reference; the database is not
    let mpath = memory_storage::manifest_path(&l.backup);
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    m["vault_id"] = serde_json::Value::String(other_id);
    std::fs::write(&mpath, m.to_string()).unwrap();
    let target = TempDir::new().unwrap();
    let e = restore(&l.backup, target.path(), other.path(), None).unwrap_err();
    assert!(
        e.to_string().contains("manifest names another vault"),
        "{e}"
    );
    assert!(is_empty_dir(target.path()));
}

#[test]
fn a_directory_with_the_restore_marker_is_not_a_vault_for_any_operation() {
    let l = lineage();
    let t = TempDir::new().unwrap();
    // a half-made restore: a copy of a real vault plus the marker
    for f in ["vault.db", "purge-ledger.jsonl"] {
        std::fs::copy(l.v.path().join(f), t.path().join(f)).unwrap();
    }
    std::fs::write(t.path().join(RESTORE_MARKER), "x").unwrap();
    assert!(ledger_status(t.path()).is_err());
    assert!(ledger_upgrade(t.path()).is_err());
    assert!(
        init_vault(t.path(), &InitOptions::default()).is_err(),
        "init refuses it too"
    );
    // it cannot be the reference of a restore, nor the source of a backup
    let target = TempDir::new().unwrap();
    let e = restore(&l.backup, target.path(), t.path(), None).unwrap_err();
    assert!(e.to_string().contains("interrupted"), "{e}");
    assert!(is_empty_dir(target.path()));
    let dest = t.path().join("b.db");
    assert!(backup_database(&t.path().join("vault.db"), &dest, Duration::from_secs(5)).is_err());
}

#[test]
fn a_legacy_entry_that_disagrees_with_the_ledger_is_an_error_not_ignored() {
    let l = lineage();
    let id = ledger_status(l.v.path()).unwrap().vault_id;
    let mut entry =
        serde_json::to_value(l.v.ledger().obligations().unwrap().values().next().unwrap()).unwrap();
    entry["at_us"] = serde_json::json!(entry["at_us"].as_i64().unwrap() + 1);
    let text =
        serde_json::json!({"format": "kaiwen-purge-ledger/1", "vault_id": id, "entries": [entry]})
            .to_string();
    std::fs::write(l.v.path().join("purge-ledger.json"), text).unwrap();
    let before = std::fs::read(purge_ledger_path(l.v.path())).unwrap();
    let e = ledger_upgrade(l.v.path()).unwrap_err();
    assert!(e.to_string().contains("disagrees"), "{e}");
    assert_eq!(
        std::fs::read(purge_ledger_path(l.v.path())).unwrap(),
        before
    );
}
