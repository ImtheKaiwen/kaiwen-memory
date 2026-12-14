//! WP-05B / ADR-0053: restore lineage identity, the vault-level authority reference and the
//! ledger anchor kept outside the vault directory. Real SQLite vaults with synthetic data only.
//! Crashes are the durable state a process leaves when it stops at a named point (injected faults
//! or a ledger file written as an interrupted process would leave it); this is ordinary process
//! termination, NOT power loss. Tests named `limitation_*` demonstrate a documented boundary: they
//! assert what is NOT detected, never claim it as a guarantee.

use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::{Limits, MemoryService, NewMemory, StoreError};
use memory_storage::anchor::{
    self, AnchorFault, AnchorState, AuthorityState, anchor_path, default_root, inject_anchor_fault,
};
use memory_storage::ledger::{self, Body, Ledger, LedgerFault, inject_ledger_fault};
use memory_storage::lineage::{self, Evidence};
use memory_storage::{
    InitOptions, Protection, RestoreRequest, Restored, SqliteStore, StoreOptions, VaultConfig,
    VaultPaths, backup_database, init_vault, restore_protected,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct V {
    dir: PathBuf,
    _tmp: Option<TempDir>,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
}

fn start(dir: &Path) -> Result<(Arc<SqliteStore>, MemoryService<SqliteStore>), StoreError> {
    let cfg = VaultConfig::default();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir, &cfg)?)?);
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    Ok((store, svc))
}

impl V {
    fn init() -> V {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("vault");
        let init = init_vault(&dir, &InitOptions::default()).unwrap();
        let (store, svc) = start(&dir).unwrap();
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
        V {
            dir,
            _tmp: Some(tmp),
            store,
            svc,
            owner,
            ws,
        }
    }
    /// The restored directory, opened with its fresh owner token.
    fn restored(r: &Restored, ws: &str) -> V {
        let (store, svc) = start(&r.paths.dir).unwrap();
        let owner = svc.authenticate(&r.owner_token).unwrap();
        V {
            dir: r.paths.dir.clone(),
            _tmp: None,
            store,
            svc,
            owner,
            ws: ws.into(),
        }
    }
    fn reopen(&mut self) -> Result<(), StoreError> {
        self.store.close();
        let (store, svc) = start(&self.dir)?;
        self.store = store;
        self.svc = svc;
        Ok(())
    }
    fn remember(&self, marker: &str) -> String {
        self.svc
            .create_memory(
                &self.owner,
                &self.ws,
                NewMemory {
                    title: format!("{marker} title"),
                    content: format!("{marker} content"),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id
    }
    fn redact(&self, id: &str) {
        let r = RedactionRequest {
            memory_ids: vec![id.into()],
            ..Default::default()
        };
        let (plan, _) = self
            .svc
            .redact(&self.owner, &self.ws, r.clone(), None)
            .unwrap();
        self.svc
            .redact(&self.owner, &self.ws, r, Some(&plan.token))
            .unwrap();
    }
    fn backup(&self, name: &str) -> PathBuf {
        let to = VaultPaths::new(&self.dir).backups().join(name);
        backup_database(
            &VaultPaths::new(&self.dir).db(),
            &to,
            Duration::from_secs(5),
        )
        .unwrap();
        to
    }
    fn status(&self) -> anchor::Assessment {
        anchor::status(&self.dir).unwrap()
    }
    fn lineage(&self) -> String {
        self.status().identity.unwrap().lineage_id
    }
    fn vault_id(&self) -> String {
        self.status().identity.unwrap().vault_id
    }
    fn anchor_file(&self) -> PathBuf {
        anchor_path(&default_root().unwrap(), &self.vault_id(), &self.lineage())
    }
    fn ledger(&self) -> Ledger {
        ledger::read_file(&ledger::ledger_path(&self.dir), &self.vault_id())
            .unwrap()
            .unwrap()
    }
    fn holds(&self, marker: &str) -> bool {
        holds(&VaultPaths::new(&self.dir).db(), marker)
    }
}

/// Whether `marker` occurs in any text value of the database.
fn holds(db: &Path, marker: &str) -> bool {
    let c = rusqlite::Connection::open(db).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_fts%' AND name NOT LIKE 'memory_terms%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for t in tables {
        let mut st = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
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

fn code(e: &StoreError) -> &'static str {
    match e {
        StoreError::Blocked { code, .. } => code,
        _ => "",
    }
}

fn restore(backup: &Path, live: &Path) -> Result<(TempDir, Restored, Protection), StoreError> {
    let t = TempDir::new().unwrap();
    let target = t.path().join("restored");
    let (r, p) = restore_protected(
        &RestoreRequest {
            backup,
            target: &target,
            live_vault: live,
            ledger: None,
        },
        &InitOptions::default(),
    )?;
    Ok((t, r, p))
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

fn write_ledger(dir: &Path, l: &Ledger) {
    std::fs::write(ledger::ledger_path(dir), l.to_bytes()).unwrap();
}

// ------------------------------------------------------------------------------- lineage

#[test]
fn a_fresh_vault_has_its_lineage_its_anchor_and_the_authority() {
    let v = V::init();
    let s = v.status();
    let id = s.identity.clone().unwrap();
    assert_eq!(id.origin, "init");
    assert!(id.parent_lineage_id.is_none());
    assert_eq!(s.state, AnchorState::Consistent);
    assert_eq!(s.authority, AuthorityState::Authoritative);
    assert_eq!(
        s.anchor_seq,
        Some(s.ledger_seq),
        "the anchor is at the head"
    );
    // the database and the ledger both hold the identity; the anchor lives outside the vault
    let l = v.ledger();
    assert!(l.records.iter().any(|r| matches!(&r.body, Body::Established(e) if e.lineage_id == id.lineage_id && e.instance_id == id.instance_id)));
    assert!(!v.anchor_file().starts_with(&v.dir));
    assert!(v.anchor_file().is_file());
    let r: anchor::AnchorRecord =
        serde_json::from_slice(&std::fs::read(v.anchor_file()).unwrap()).unwrap();
    assert_eq!(
        (r.vault_id, r.lineage_id, r.ledger_seq, r.ledger_head),
        (id.vault_id, id.lineage_id, l.seq(), l.head())
    );
}

#[test]
fn every_restore_is_a_new_instance_of_a_new_child_lineage_and_not_authoritative() {
    let v = V::init();
    let a = v.remember("alpha");
    let b = v.backup("b1");
    v.redact(&a);
    let live = v.status();
    let (_t1, r1, p1) = restore(&b, &v.dir).unwrap();
    let (_t2, r2, p2) = restore(&b, &v.dir).unwrap();
    assert_ne!(p1.lineage_id, p2.lineage_id);
    assert_ne!(p1.instance_id, p2.instance_id);
    for (r, p) in [(&r1, &p1), (&r2, &p2)] {
        assert_eq!(
            r.vault_id,
            v.vault_id(),
            "the original vault identity is kept"
        );
        assert_eq!(p.parent_lineage_id, v.lineage());
        assert_eq!(p.reference_lineage_id, v.lineage());
        assert_eq!(p.backup_relation, "ancestor");
        let s = anchor::status(&r.paths.dir).unwrap();
        let id = s.identity.clone().unwrap();
        assert_eq!(id.origin, "restore");
        assert_eq!(
            id.parent_lineage_id.as_deref(),
            Some(live.identity.as_ref().unwrap().lineage_id.as_str())
        );
        // the verified source checkpoint is the reference's ledger position at the snapshot
        assert_eq!(id.source_seq, Some(p.ledger_seq));
        assert_eq!(id.source_head.as_deref(), Some(p.ledger_head.as_str()));
        assert_eq!(s.state, AnchorState::Consistent);
        assert_eq!(
            s.authority,
            AuthorityState::NotAuthoritative(v.lineage()),
            "a restore never selects itself"
        );
        // the redaction the backup predates is in the restore
        assert!(!holds(&r.paths.db(), "alpha"));
    }
    assert_eq!(v.status().authority, AuthorityState::Authoritative);
}

#[test]
fn an_older_lineage_or_a_copy_cannot_stand_in_for_the_vault_in_use() {
    let v = V::init();
    let a = v.remember("alpha");
    let b = v.backup("b1");
    // a restored child: valid identities, valid anchor, older than the vault in use
    let (_t, r, _) = restore(&b, &v.dir).unwrap();
    v.redact(&a);
    let child = V::restored(&r, &v.ws);
    child.store.close();
    let e = restore(&b, &child.dir).unwrap_err();
    assert_eq!(code(&e), "LINEAGE_NOT_AUTHORITATIVE");
    // the child, given ancestry and a receipt of its own, still cannot select itself
    let receipt = lineage::receipt_of(&child.ledger(), Some(&child.lineage()));
    let e = lineage::select(&child.dir, Some(&receipt)).unwrap_err();
    assert_eq!(code(&e), "AUTHORITY_CONFLICT");
    // an exact copy of the vault in use, taken before its last redaction
    v.store.close();
    let t = TempDir::new().unwrap();
    let copy = t.path().join("copy");
    copy_dir(&v.dir, &copy);
    let mut v = v;
    v.reopen().unwrap();
    let c = v.remember("beta");
    v.redact(&c);
    v.store.close();
    let e = restore(&b, &copy).unwrap_err();
    assert_eq!(code(&e), "LEDGER_ROLLED_BACK");
    assert_eq!(code(&start(&copy).err().unwrap()), "LEDGER_ROLLED_BACK");
    // the vault in use is unaffected
    restore(&b, &v.dir).unwrap();
}

#[test]
fn a_backup_of_a_diverged_lineage_is_refused_against_the_vault_in_use() {
    let v = V::init();
    let _ = v.remember("alpha");
    let b = v.backup("b1");
    let (_t, r, _) = restore(&b, &v.dir).unwrap();
    let child = V::restored(&r, &v.ws);
    let from_child = child.backup("c1");
    child.store.close();
    // descendant of the reference's chain: refused, not interchangeable
    let e = restore(&from_child, &v.dir).unwrap_err();
    assert_eq!(code(&e), "LINEAGE_DIVERGED");
    // stripping the lineage fields from its manifest does not get it past the check
    let mpath = memory_storage::manifest_path(&from_child);
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    for k in ["lineage_id", "ledger_seq", "ledger_head"] {
        m.as_object_mut().unwrap().remove(k);
    }
    std::fs::write(&mpath, serde_json::to_vec(&m).unwrap()).unwrap();
    let e = restore(&from_child, &v.dir).unwrap_err();
    assert_eq!(code(&e), "LINEAGE_DIVERGED");
    // an ancestor backup of the vault in use is accepted
    assert_eq!(restore(&b, &v.dir).unwrap().2.backup_relation, "ancestor");
}

// ------------------------------------------------------------------------------- authority

#[test]
fn owner_transitions_need_the_ownership_lock_and_refuse_while_the_vault_runs() {
    let v = V::init();
    let b = v.backup("b1");
    let (_t, r, _) = restore(&b, &v.dir).unwrap();
    // no HTTP route reaches these functions; an open vault holds them off
    let _lock = memory_storage::acquire_daemon_lock(&VaultPaths::new(&v.dir)).unwrap();
    assert!(matches!(
        lineage::adopt(&r.paths.dir, &v.dir),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(matches!(
        lineage::select(&v.dir, None),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(matches!(
        lineage::reestablish(&v.dir, &v.lineage(), None),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn adoption_takes_over_every_redaction_of_both_lineages_and_moves_authority_last() {
    let v = V::init();
    let (a, b, c) = (v.remember("alpha"), v.remember("beta"), v.remember("gamma"));
    let bk = v.backup("b1");
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    // after the restore boundary: the vault in use redacts alpha, the child redacts beta
    v.redact(&a);
    let child = V::restored(&r, &v.ws);
    child.redact(&b);
    assert!(child.holds("alpha"), "the child predates alpha's redaction");
    child.store.close();
    v.store.close();
    let before = v.lineage();
    let out = lineage::adopt(&child.dir, &v.dir).unwrap();
    assert!(!out.already);
    assert_eq!(out.imported, 1);
    assert_eq!(out.from_lineage_id, before);
    assert!(!child.holds("alpha") && !child.holds("beta"));
    assert!(child.holds("gamma"), "nothing else is touched");
    assert_eq!(child.status().authority, AuthorityState::Authoritative);
    assert_eq!(
        v.status().authority,
        AuthorityState::NotAuthoritative(child.lineage())
    );
    // the superseded lineage can no longer serve as the reference, nor take authority back
    assert_eq!(
        code(&restore(&bk, &v.dir).unwrap_err()),
        "LINEAGE_NOT_AUTHORITATIVE"
    );
    assert_eq!(
        code(&lineage::adopt(&v.dir, &child.dir).unwrap_err()),
        "LINEAGE_DIVERGED"
    );
    // a repeat is recognised, nothing changes
    let again = lineage::adopt(&child.dir, &v.dir).unwrap();
    assert!(again.already);
    // the adopted lineage is a valid reference now, and its restores carry both redactions
    let (_t2, r2, p2) = restore(&bk, &child.dir).unwrap();
    assert_eq!(p2.reference_lineage_id, child.lineage());
    assert!(!holds(&r2.paths.db(), "alpha") && !holds(&r2.paths.db(), "beta"));
    let _ = c;
}

#[test]
fn an_interrupted_adoption_never_makes_a_partial_lineage_authoritative() {
    let v = V::init();
    let a = v.remember("alpha");
    let bk = v.backup("b1");
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    v.redact(&a);
    v.store.close();
    let child = V::restored(&r, &v.ws);
    child.store.close();
    // stops after the obligations are durable in the candidate, before anything is applied
    inject_anchor_fault(&child.dir, Some(AnchorFault::AdoptAfterPrepared));
    assert!(lineage::adopt(&child.dir, &v.dir).is_err());
    assert_eq!(v.status().authority, AuthorityState::Authoritative);
    assert!(matches!(
        child.status().authority,
        AuthorityState::NotAuthoritative(_)
    ));
    assert!(child.holds("alpha"), "nothing applied yet");
    // the candidate's own start completes the recorded obligation, authority still unmoved
    let mut c2 = child;
    c2.reopen().unwrap();
    assert!(!c2.holds("alpha"));
    c2.store.close();
    // stops after everything is applied and recorded, before the authority switch
    inject_anchor_fault(&c2.dir, Some(AnchorFault::AdoptBeforeAuthority));
    assert!(lineage::adopt(&c2.dir, &v.dir).is_err());
    assert_eq!(v.status().authority, AuthorityState::Authoritative);
    // a repeat completes it, exactly once
    let out = lineage::adopt(&c2.dir, &v.dir).unwrap();
    assert!(!out.already);
    let adopted = c2
        .ledger()
        .records
        .iter()
        .filter(|r| matches!(r.body, Body::Adopted(_)))
        .count();
    assert_eq!(adopted, 1, "the adoption is recorded once");
    assert_eq!(c2.status().authority, AuthorityState::Authoritative);
}

#[test]
fn a_grandchild_or_a_sibling_is_never_adopted() {
    let v = V::init();
    let _ = v.remember("alpha");
    let bk = v.backup("b1");
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    let child = V::restored(&r, &v.ws);
    // a sibling restore made against the same authority is adoptable; one made from the child's
    // backup cannot even be restored (diverged), so build a grandchild by restoring against a
    // child that was adopted, then re-adopting from the original is refused
    child.store.close();
    v.store.close();
    lineage::adopt(&child.dir, &v.dir).unwrap();
    let (_t2, sib, _) = restore(&bk, &child.dir).unwrap();
    // `sib` is a child of the adopted lineage: adopting it with the OLD lineage named is refused
    let e = lineage::adopt(&sib.paths.dir, &v.dir).unwrap_err();
    assert_eq!(code(&e), "LINEAGE_NOT_AUTHORITATIVE");
}

// ------------------------------------------------------------------------------- anchoring

#[test]
fn an_anchor_that_is_a_strict_prefix_is_consistent_and_moves_forward() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.redact(&a);
    v.store.close();
    // a process stopped after writing a ledger record and before moving the anchor
    let mut l = v.ledger();
    let anchored = v.status().anchor_seq.unwrap();
    l.append(Body::Finalized(ledger::Finalized {
        id: "red_00".into(),
    }));
    write_ledger(&v.dir, &l);
    let s = v.status();
    assert_eq!(s.state, AnchorState::Consistent);
    assert_eq!(s.anchor_seq, Some(anchored));
    v.reopen().unwrap();
    let s = v.status();
    assert_eq!(s.anchor_seq, Some(s.ledger_seq), "start-up advanced it");
}

#[test]
fn a_ledger_truncated_deleted_or_replaced_behind_the_anchor_refuses_the_start() {
    for case in ["truncated", "deleted", "replaced"] {
        let mut v = V::init();
        let a = v.remember("alpha");
        v.store.close();
        let t = TempDir::new().unwrap();
        let old = t.path().join("old-ledger");
        std::fs::copy(ledger::ledger_path(&v.dir), &old).unwrap();
        v.reopen().unwrap();
        v.redact(&a);
        v.store.close();
        match case {
            "truncated" => {
                let mut l = v.ledger();
                l.records.truncate(l.records.len() - 2);
                write_ledger(&v.dir, &l);
            }
            "deleted" => std::fs::remove_file(ledger::ledger_path(&v.dir)).unwrap(),
            _ => {
                std::fs::copy(&old, ledger::ledger_path(&v.dir)).unwrap();
            }
        }
        let e = v.reopen().unwrap_err();
        assert_eq!(code(&e), "LEDGER_ROLLED_BACK", "{case}");
        assert!(
            matches!(v.status().state, AnchorState::RolledBack(_)),
            "{case}"
        );
        // the refusal holds for every protected path, and the anchor was not moved back
        let anchor_before = std::fs::read(v.anchor_file()).unwrap();
        assert!(matches!(
            lineage::reestablish(&v.dir, &v.lineage(), None),
            Err(e) if code(&e) == "LEDGER_ROLLED_BACK"
        ));
        assert_eq!(
            std::fs::read(v.anchor_file()).unwrap(),
            anchor_before,
            "{case}"
        );
    }
}

#[test]
fn a_rolled_back_vault_directory_is_refused_while_the_anchor_is_current() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.store.close();
    let t = TempDir::new().unwrap();
    let snapshot = t.path().join("snapshot");
    copy_dir(&v.dir, &snapshot);
    v.reopen().unwrap();
    v.redact(&a);
    v.store.close();
    // the earlier copy of the whole directory is what is opened now (put back elsewhere: on
    // Windows the live files stay mapped by this process)
    let e = start(&snapshot).err().unwrap();
    assert_eq!(code(&e), "LEDGER_ROLLED_BACK");
    assert!(
        holds(&VaultPaths::new(&snapshot).db(), "alpha"),
        "the rolled-back text exists on disk; the vault refuses to open"
    );
}

#[test]
fn a_rolled_back_database_alone_is_redacted_again() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.store.close();
    let t = TempDir::new().unwrap();
    // the database files alone (with their write-ahead log), not the ledger
    let files = ["vault.db", "vault.db-wal", "vault.db-shm"];
    for f in files {
        let _ = std::fs::copy(v.dir.join(f), t.path().join(f));
    }
    v.reopen().unwrap();
    v.redact(&a);
    v.store.close();
    // the current directory, with the older database files put back (in a copy: on Windows the
    // live files stay mapped by this process)
    let rolled = t.path().join("rolled");
    copy_dir(&v.dir, &rolled);
    for f in files {
        if t.path().join(f).exists() {
            std::fs::copy(t.path().join(f), rolled.join(f)).unwrap();
        } else {
            let _ = std::fs::remove_file(rolled.join(f));
        }
    }
    let db = VaultPaths::new(&rolled).db();
    assert!(holds(&db, "alpha"));
    let (store, _svc) = start(&rolled).unwrap();
    store.close();
    assert!(
        !holds(&db, "alpha"),
        "the ledger, current and anchored, brings the redaction back"
    );
    assert_eq!(
        anchor::status(&rolled).unwrap().state,
        AnchorState::Consistent
    );
}

#[test]
fn a_lost_anchor_is_not_a_new_installation_and_needs_owner_evidence() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.redact(&a);
    let receipt = lineage::receipt_of(&v.ledger(), Some(&v.lineage()));
    let bk = v.backup("b1");
    v.store.close();
    let copy = TempDir::new().unwrap().keep().join("anchor-copy.json");
    std::fs::copy(v.anchor_file(), &copy).unwrap();
    std::fs::remove_file(v.anchor_file()).unwrap();
    // the vault opens (privacy actions stay available) and nothing re-creates the anchor
    v.reopen().unwrap();
    v.store.close();
    assert!(!v.anchor_file().exists());
    assert!(matches!(v.status().state, AnchorState::Lost(_)));
    assert_eq!(code(&restore(&bk, &v.dir).unwrap_err()), "ANCHOR_LOST");
    let e = backup_database(
        &VaultPaths::new(&v.dir).db(),
        &VaultPaths::new(&v.dir).backups().join("b2"),
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOST");
    // no evidence, or evidence of another lineage: refused
    assert_eq!(
        code(&lineage::reestablish(&v.dir, &v.lineage(), None).unwrap_err()),
        "EVIDENCE_REQUIRED"
    );
    let foreign = ledger::Receipt {
        lineage_id: Some("lin_other".into()),
        ..receipt.clone()
    };
    assert_eq!(
        code(
            &lineage::reestablish(&v.dir, &v.lineage(), Some(Evidence::Receipt(foreign)))
                .unwrap_err()
        ),
        "EVIDENCE_REJECTED"
    );
    // a copy of this establishment's anchor is accepted
    let s = lineage::reestablish(&v.dir, &v.lineage(), Some(Evidence::AnchorCopy(copy))).unwrap();
    assert_eq!(s.state, AnchorState::Consistent);
    restore(&bk, &v.dir).unwrap();
}

#[test]
fn an_anchor_write_failure_completes_the_redaction_and_degrades_durably() {
    let mut v = V::init();
    let (a, b) = (v.remember("alpha"), v.remember("beta"));
    let bk = v.backup("b1");
    inject_anchor_fault(&v.dir, Some(AnchorFault::WriteFails));
    v.redact(&a);
    assert!(!v.holds("alpha"), "the privacy action is never withheld");
    // a later successful anchor write does not clear the degraded state, nor does a restart
    v.redact(&b);
    v.reopen().unwrap();
    v.store.close();
    let s = v.status();
    assert!(matches!(s.state, AnchorState::Degraded(_)), "{:?}", s.state);
    assert_eq!(
        s.anchor_seq,
        Some(s.ledger_seq),
        "the anchor kept moving forward"
    );
    assert_eq!(code(&restore(&bk, &v.dir).unwrap_err()), "ANCHOR_DEGRADED");
    let e = backup_database(
        &VaultPaths::new(&v.dir).db(),
        &VaultPaths::new(&v.dir).backups().join("b2"),
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert_eq!(code(&e), "ANCHOR_DEGRADED");
    // diagnostic inspection is available; the owner re-establishes explicitly
    let s = lineage::reestablish(&v.dir, &v.lineage(), None).unwrap();
    assert_eq!(s.state, AnchorState::Consistent);
    restore(&bk, &v.dir).unwrap();
}

#[test]
fn a_degraded_marker_that_cannot_reach_the_ledger_is_kept_by_the_database() {
    let mut v = V::init();
    let a = v.remember("alpha");
    // the anchor write fails AND the degraded record cannot be written to the ledger
    inject_anchor_fault(&v.dir, Some(AnchorFault::WriteFails));
    inject_anchor_fault(&v.dir, Some(AnchorFault::DegradedLedgerFails));
    v.redact(&a);
    assert!(!v.holds("alpha"));
    v.reopen().unwrap();
    v.store.close();
    assert!(matches!(v.status().state, AnchorState::Degraded(_)));
    let n: i64 = rusqlite::Connection::open(VaultPaths::new(&v.dir).db())
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM anchor_events WHERE kind = 'degraded'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(n >= 1, "the database mirrors the degraded state");
}

#[test]
fn optional_anchor_locations_are_checked_and_unsafe_ones_refused() {
    let mut v = V::init();
    v.store.close();
    // inside the vault, under any spelling
    for inside in [
        v.dir.join("anchors"),
        v.dir.join("x").join("..").join("anchors2"),
    ] {
        assert_eq!(
            code(&lineage::add_location(&v.dir, &inside).unwrap_err()),
            "ANCHOR_LOCATION_UNSAFE"
        );
    }
    assert_eq!(
        code(&lineage::add_location(&v.dir, Path::new("relative/anchors")).unwrap_err()),
        "ANCHOR_LOCATION_UNSAFE"
    );
    // a link to the vault directory is resolved (a junction on Windows, a symlink elsewhere)
    let lt = TempDir::new().unwrap();
    let link = lt.path().join("link");
    #[cfg(windows)]
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&v.dir)
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&v.dir, &link).is_ok();
    if made {
        assert_eq!(
            code(&lineage::add_location(&v.dir, &link.join("a")).unwrap_err()),
            "ANCHOR_LOCATION_UNSAFE"
        );
    }
    // an extra location outside: written now and at every advancement
    let extra = TempDir::new().unwrap();
    let s = lineage::add_location(&v.dir, extra.path()).unwrap();
    assert_eq!(s.locations.len(), 2);
    v.reopen().unwrap();
    let a = v.remember("alpha");
    v.redact(&a);
    v.store.close();
    let extra_file = anchor_path(extra.path(), &v.vault_id(), &v.lineage());
    let r: anchor::AnchorRecord =
        serde_json::from_slice(&std::fs::read(&extra_file).unwrap()).unwrap();
    assert_eq!(r.ledger_seq, v.ledger().seq());
    // a conflicting optional anchor (a position not on this chain) refuses the start
    let mut bad = r.clone();
    bad.ledger_head = "0".repeat(64);
    std::fs::write(&extra_file, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert_eq!(code(&v.reopen().unwrap_err()), "LEDGER_ROLLED_BACK");
    // a missing optional anchor is a loss, like the default one's
    std::fs::remove_file(&extra_file).unwrap();
    v.reopen().unwrap();
    v.store.close();
    assert!(matches!(v.status().state, AnchorState::Lost(_)));
}

#[test]
fn concurrent_redactions_keep_the_anchor_on_the_chain() {
    let v = Arc::new(V::init());
    let ids: Vec<String> = (0..8).map(|i| v.remember(&format!("m{i}x"))).collect();
    let handles: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let v = v.clone();
            // a plan made while another redaction commits is stale: plan again, as a caller does
            std::thread::spawn(move || {
                let r = RedactionRequest {
                    memory_ids: vec![id],
                    ..Default::default()
                };
                loop {
                    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
                    match v.svc.redact(&v.owner, &v.ws, r.clone(), Some(&plan.token)) {
                        Ok(_) => break,
                        Err(e) if format!("{e:?}").contains("STALE_PLAN") => continue,
                        Err(e) => panic!("{e:?}"),
                    }
                }
            })
        })
        .collect();
    let readers: Vec<_> = (0..2)
        .map(|_| {
            let d = v.dir.clone();
            std::thread::spawn(move || {
                for _ in 0..10 {
                    let s = anchor::status(&d).unwrap();
                    assert!(matches!(s.state, AnchorState::Consistent), "{:?}", s.state);
                }
            })
        })
        .collect();
    for h in handles.into_iter().chain(readers) {
        h.join().unwrap();
    }
    v.store.close();
    let s = v.status();
    assert_eq!(s.state, AnchorState::Consistent);
    assert_eq!(s.anchor_seq, Some(s.ledger_seq));
}

// ------------------------------------------------------------------------------- crash points

#[test]
fn crash_points_of_a_redaction_around_the_anchor() {
    // before the prepared obligation is durable: nothing is owed, the anchor is untouched
    let mut v = V::init();
    let a = v.remember("alpha");
    let anchored = v.status().anchor_seq;
    inject_ledger_fault(&v.dir, Some(LedgerFault::BeforeTemp));
    let r = RedactionRequest {
        memory_ids: vec![a.clone()],
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    assert!(
        v.svc
            .redact(&v.owner, &v.ws, r.clone(), Some(&plan.token))
            .is_err()
    );
    assert_eq!(v.status().anchor_seq, anchored);
    assert!(v.holds("alpha"));
    // after the obligation, before the anchor moved (the process stopped): a durable prepared
    // record with an anchor that is a strict prefix; start-up completes it and moves the anchor
    v.store.close();
    let mut l = v.ledger();
    let red = ledger::Redaction {
        id: "red_00000000000000000000000000000001".into(),
        workspace_id: v.ws.clone(),
        by: v.owner.id.clone(),
        at_us: 1,
        spec: memory_core::inbox::RedactionSpec {
            memories: vec![a.clone()],
            ..Default::default()
        },
    };
    l.append(Body::Prepared(red));
    write_ledger(&v.dir, &l);
    assert_eq!(v.status().state, AnchorState::Consistent);
    v.reopen().unwrap();
    assert!(
        !v.holds("alpha"),
        "the obligation is owed whether or not the anchor advanced"
    );
    let s = v.status();
    assert_eq!(
        (s.state, s.anchor_seq),
        (AnchorState::Consistent, Some(s.ledger_seq))
    );
}

#[test]
fn crash_after_the_anchor_and_before_the_commit() {
    let mut v = V::init();
    let a = v.remember("alpha");
    // the commit fails after the obligation and the anchor are durable
    v.store
        .faults()
        .set(Some(memory_storage::Fault::BeforeRedactionCommit));
    let r = RedactionRequest {
        memory_ids: vec![a.clone()],
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    let e = v
        .svc
        .redact(&v.owner, &v.ws, r, Some(&plan.token))
        .unwrap_err();
    assert!(format!("{e:?}").contains("REDACTION_PENDING"), "{e:?}");
    let l = v.ledger();
    assert!(matches!(
        l.records.last().map(|r| &r.body),
        Some(Body::Prepared(_))
    ));
    assert_eq!(
        v.status().anchor_seq,
        Some(l.seq()),
        "anchored before the commit"
    );
    // the start completes the commit and records the finalization, the anchor follows
    v.reopen().unwrap();
    assert!(!v.holds("alpha"));
    v.store.close();
    let s = v.status();
    assert_eq!(
        (s.state, s.anchor_seq),
        (AnchorState::Consistent, Some(s.ledger_seq))
    );
    assert!(
        v.ledger().unfinalized().is_empty(),
        "start-up recorded the completions"
    );
}

#[test]
fn a_restore_applies_obligations_only_the_ledger_holds_and_anchors_the_child() {
    let v = V::init();
    let a = v.remember("alpha");
    let bk = v.backup("b1");
    v.store.close();
    // an authorized obligation that never committed in the live vault
    let mut l = v.ledger();
    l.append(Body::Prepared(ledger::Redaction {
        id: "red_00000000000000000000000000000002".into(),
        workspace_id: v.ws.clone(),
        by: v.owner.id.clone(),
        at_us: 1,
        spec: memory_core::inbox::RedactionSpec {
            memories: vec![a],
            ..Default::default()
        },
    }));
    write_ledger(&v.dir, &l);
    let (_t, r, p) = restore(&bk, &v.dir).unwrap();
    assert_eq!(p.applied_from_ledger, 1);
    assert!(!holds(&r.paths.db(), "alpha"));
    assert_eq!(
        anchor::status(&r.paths.dir).unwrap().state,
        AnchorState::Consistent
    );
}

// ------------------------------------------------------------------------------- limitations

#[test]
fn limitation_a_joint_rollback_of_the_vault_and_every_anchor_is_not_detected() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.store.close();
    let t = TempDir::new().unwrap();
    copy_dir(&v.dir, &t.path().join("vault"));
    let anchor_copy = std::fs::read(v.anchor_file()).unwrap();
    v.reopen().unwrap();
    v.redact(&a);
    v.store.close();
    // the vault directory AND the per-user anchor are put back together
    std::fs::write(v.anchor_file(), anchor_copy).unwrap();
    let back = t.path().join("vault");
    let (store, _svc) = start(&back).unwrap();
    store.close();
    assert!(
        holds(&VaultPaths::new(&back).db(), "alpha"),
        "LIMITATION: only a reference outside the rolled-back state can show this"
    );
}

#[test]
fn limitation_an_unanchored_prepared_tail_lost_with_all_its_evidence_is_not_detected() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.store.close();
    let anchored = v.ledger();
    // a prepared record written, the process stopped before the anchor moved and before the
    // commit, and then exactly that tail is lost: the anchor never covered it
    let mut l = anchored.clone();
    l.append(Body::Prepared(ledger::Redaction {
        id: "red_00000000000000000000000000000003".into(),
        workspace_id: v.ws.clone(),
        by: v.owner.id.clone(),
        at_us: 1,
        spec: memory_core::inbox::RedactionSpec {
            memories: vec![a],
            ..Default::default()
        },
    }));
    write_ledger(&v.dir, &l);
    write_ledger(&v.dir, &anchored);
    v.reopen().unwrap();
    assert!(
        v.holds("alpha"),
        "LIMITATION: the lost unanchored obligation is not detectable"
    );
}

#[test]
fn limitation_a_receipt_shows_coverage_never_current_freshness() {
    let v = V::init();
    let receipt = lineage::receipt_of(&v.ledger(), Some(&v.lineage()));
    let a = v.remember("alpha");
    v.redact(&a);
    let c = memory_storage::ledger_verify_receipt(&ledger::ledger_path(&v.dir), &receipt).unwrap();
    assert!(c.covers_receipt);
    assert_eq!(c.current_freshness, "not_established");
}

#[test]
fn a_lost_authority_reference_is_never_recreated_by_a_start_and_needs_evidence() {
    let mut v = V::init();
    v.store.close();
    // the owner's receipt, kept while this lineage was the one in use
    let kept = memory_storage::ledger_status(&v.dir).unwrap().receipt;
    assert!(kept.lineage_id.is_some());
    let root = default_root().unwrap();
    std::fs::remove_file(anchor::authority_path(&root, &v.vault_id())).unwrap();
    v.reopen().unwrap();
    v.store.close();
    assert!(matches!(v.status().authority, AuthorityState::Lost(_)));
    assert!(!anchor::authority_path(&root, &v.vault_id()).exists());
    assert_eq!(
        code(&lineage::select(&v.dir, None).unwrap_err()),
        "EVIDENCE_REQUIRED"
    );
    // a receipt made NOW (the authority is unresolved) names no lineage: no circular evidence
    let now = memory_storage::ledger_status(&v.dir).unwrap().receipt;
    assert!(now.lineage_id.is_none());
    assert_eq!(
        code(&lineage::select(&v.dir, Some(&now)).unwrap_err()),
        "EVIDENCE_REQUIRED"
    );
    // the only lineage ever anchored, with the receipt kept before the loss: recovered
    let s = lineage::select(&v.dir, Some(&kept)).unwrap();
    assert_eq!(s.assessment.authority, AuthorityState::Authoritative);
    assert!(s.authority_durability.is_some());
    // a repeat changes nothing
    assert!(
        lineage::select(&v.dir, Some(&kept))
            .unwrap()
            .authority_durability
            .is_none()
    );
}

#[test]
fn a_receipt_made_while_the_anchor_is_lost_is_not_evidence() {
    let mut v = V::init();
    v.store.close();
    std::fs::remove_file(v.anchor_file()).unwrap();
    let st = memory_storage::ledger_status(&v.dir).unwrap();
    assert!(st.receipt.lineage_id.is_none(), "no lineage is vouched for");
    assert_eq!(
        code(
            &lineage::reestablish(&v.dir, &v.lineage(), Some(Evidence::Receipt(st.receipt)))
                .unwrap_err()
        ),
        "EVIDENCE_REJECTED"
    );
    let _ = v.reopen();
}

// ------------------------------------------------------------------------------- WP-05B final corrections

/// A directory link: a symbolic link on Unix, a junction on Windows.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

fn unlink_dir(link: &Path) {
    #[cfg(unix)]
    std::fs::remove_file(link).unwrap();
    #[cfg(windows)]
    std::fs::remove_dir(link).unwrap();
}

fn remove_authority(v: &V) {
    std::fs::remove_file(anchor::authority_path(
        &default_root().unwrap(),
        &v.vault_id(),
    ))
    .unwrap();
}

fn selected(v: &V) -> usize {
    let lineage = v.lineage();
    v.ledger()
        .records
        .iter()
        .filter(|r| matches!(&r.body, Body::Selected(s) if s.lineage_id == lineage))
        .count()
}

/// F01: A -> B (restored, adopted, redacting), the reference is lost: A's historical receipt
/// proves what A's ledger covered, never that A is still the one in use.
#[test]
fn f01_a_superseded_lineage_never_regains_authority_with_a_historical_receipt() {
    let v = V::init();
    let a = v.remember("alpha");
    let bk = v.backup("b1");
    v.store.close();
    let old = memory_storage::ledger_status(&v.dir).unwrap().receipt;
    assert_eq!(old.lineage_id.as_deref(), Some(v.lineage().as_str()));
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    let child = V::restored(&r, &v.ws);
    child.store.close();
    lineage::adopt(&child.dir, &v.dir).unwrap();
    let mut child = child;
    child.reopen().unwrap();
    child.redact(&a);
    child.store.close();
    let kept = memory_storage::ledger_status(&child.dir).unwrap().receipt;
    remove_authority(&v);
    // the superseded lineage: refused with its historical receipt, and without one
    assert_eq!(
        code(&lineage::select(&v.dir, Some(&old)).unwrap_err()),
        "AUTHORITY_UNRESOLVED"
    );
    assert_eq!(
        code(&lineage::select(&v.dir, None).unwrap_err()),
        "EVIDENCE_REQUIRED"
    );
    // receipts made now name no lineage: no circular evidence
    for d in [&v.dir, &child.dir] {
        assert!(
            memory_storage::ledger_status(d)
                .unwrap()
                .receipt
                .lineage_id
                .is_none()
        );
    }
    assert!(matches!(v.status().authority, AuthorityState::Lost(_)));
    // the lineage that held the authority last, whose records show that it superseded every other
    // lineage anchored here, is recoverable with its own receipt
    let s = lineage::select(&child.dir, Some(&kept)).unwrap();
    assert_eq!(s.assessment.authority, AuthorityState::Authoritative);
    assert_eq!(
        v.status().authority,
        AuthorityState::NotAuthoritative(child.lineage())
    );
    assert!(!child.holds("alpha"));
}

/// F01: an unadopted restore leaves two plausible lineages: neither is selected.
#[test]
fn f01_an_undecidable_choice_between_lineages_fails_closed() {
    let v = V::init();
    let _ = v.remember("alpha");
    let bk = v.backup("b1");
    v.store.close();
    let old = memory_storage::ledger_status(&v.dir).unwrap().receipt;
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    let child = V::restored(&r, &v.ws);
    child.store.close();
    let theirs = memory_storage::ledger_status(&child.dir).unwrap().receipt;
    assert!(
        theirs.lineage_id.is_some(),
        "made while a reference existed"
    );
    remove_authority(&v);
    assert_eq!(
        code(&lineage::select(&v.dir, Some(&old)).unwrap_err()),
        "AUTHORITY_UNRESOLVED"
    );
    assert_eq!(
        code(&lineage::select(&child.dir, Some(&theirs)).unwrap_err()),
        "AUTHORITY_UNRESOLVED",
        "a lineage that never held the authority does not take it"
    );
    assert!(
        !anchor::authority_path(&default_root().unwrap(), &v.vault_id()).exists(),
        "nothing was written"
    );
    assert_eq!(
        code(&restore(&bk, &v.dir).unwrap_err()),
        "AUTHORITY_UNRESOLVED"
    );
}

/// F02: the destination is the PHYSICAL one: a link followed by `..` or by a missing suffix is
/// checked where it really leads, and the anchor is written exactly there.
#[test]
fn f02_links_are_checked_where_they_really_lead() {
    let mut v = V::init();
    v.store.close();
    let out = TempDir::new().unwrap();
    std::fs::create_dir_all(v.dir.join("child")).unwrap();
    let link = out.path().join("link");
    link_dir(&v.dir.join("child"), &link);
    for p in [
        link.join("anchors"),
        link.join("new").join("anchors"),
        link.join("new").join("..").join("anchors"),
    ] {
        assert_eq!(
            code(&lineage::add_location(&v.dir, &p).unwrap_err()),
            "ANCHOR_LOCATION_UNSAFE",
            "{}",
            p.display()
        );
    }
    // `link/..`: on Unix the parent of the link's TARGET (the vault); Windows folds `..` before it
    // reaches the link (the parent of the link itself). Either way it is checked as resolved.
    let up = link.join("..").join("anchors");
    if cfg!(unix) {
        assert_eq!(
            code(&lineage::add_location(&v.dir, &up).unwrap_err()),
            "ANCHOR_LOCATION_UNSAFE"
        );
    } else {
        lineage::add_location(&v.dir, &up).unwrap();
        assert!(anchor_path(&out.path().join("anchors"), &v.vault_id(), &v.lineage()).is_file());
    }
    // a link that leads outside the vault: written at the destination that was checked
    let elsewhere = TempDir::new().unwrap();
    std::fs::create_dir_all(elsewhere.path().join("sub")).unwrap();
    let ok = out.path().join("ok");
    link_dir(&elsewhere.path().join("sub"), &ok);
    let s = lineage::add_location(&v.dir, &ok.join("extra")).unwrap();
    assert_eq!(s.state, AnchorState::Consistent);
    assert!(
        anchor_path(
            &elsewhere.path().join("sub").join("extra"),
            &v.vault_id(),
            &v.lineage()
        )
        .is_file()
    );
    // the vault's own path spelled in another case
    let upper = PathBuf::from(v.dir.to_string_lossy().to_uppercase()).join("anchors");
    assert_eq!(
        code(&lineage::add_location(&v.dir, &upper).unwrap_err()),
        "ANCHOR_LOCATION_UNSAFE"
    );
    v.reopen().unwrap();
}

/// F02: every write re-resolves its location: one that comes to lead into the vault is never
/// written, and the vault loses its protected operations (the privacy action still completes).
#[test]
fn f02_a_location_that_comes_to_lead_into_the_vault_is_never_written() {
    let mut v = V::init();
    let a = v.remember("alpha");
    v.store.close();
    let out = TempDir::new().unwrap();
    let elsewhere = TempDir::new().unwrap();
    let link = out.path().join("l");
    link_dir(elsewhere.path(), &link);
    lineage::add_location(&v.dir, &link).unwrap();
    unlink_dir(&link);
    std::fs::create_dir_all(v.dir.join("inside")).unwrap();
    link_dir(&v.dir.join("inside"), &link);
    v.reopen().unwrap();
    v.redact(&a);
    assert!(!v.holds("alpha"));
    v.store.close();
    assert!(
        std::fs::read_dir(v.dir.join("inside"))
            .unwrap()
            .next()
            .is_none(),
        "nothing was written inside the vault"
    );
    let s = v.status();
    assert!(matches!(s.state, AnchorState::Lost(_)), "{:?}", s.state);
    let e = backup_database(
        &VaultPaths::new(&v.dir).db(),
        &VaultPaths::new(&v.dir).backups().join("b2"),
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOST");
    unlink_dir(&link);
}

/// F02: an existing anchor directory that others can write is no independent evidence.
#[test]
fn f02_an_existing_anchor_directory_that_is_not_private_is_refused() {
    let mut v = V::init();
    v.store.close();
    let extra = TempDir::new().unwrap();
    let dir = extra.path().join(v.vault_id());
    std::fs::create_dir_all(&dir).unwrap();
    // open to everyone (Unix: mode bits; Windows: an explicit entry for Everyone, S-1-1-0)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    }
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let out = std::process::Command::new(Path::new(&root).join("System32").join("icacls.exe"))
            .arg(&dir)
            .args(["/grant", "*S-1-1-0:(OI)(CI)F"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    assert_eq!(
        code(&lineage::add_location(&v.dir, extra.path()).unwrap_err()),
        "ANCHOR_LOCATION_UNSAFE"
    );
    v.reopen().unwrap();
}

/// F02: network and device spellings cannot be shown to be distinct from the vault: refused.
#[cfg(windows)]
#[test]
fn f02_network_and_device_paths_are_refused() {
    let mut v = V::init();
    v.store.close();
    let extra = TempDir::new().unwrap();
    let s = extra.path().to_string_lossy().to_string();
    let (drive, rest) = (&s[..1], &s[3..]);
    for p in [
        format!(r"\\localhost\{drive}$\{rest}"),
        format!(r"\\?\UNC\localhost\{drive}$\{rest}"),
        format!(r"\\.\{s}"),
    ] {
        assert_eq!(
            code(&lineage::add_location(&v.dir, Path::new(&p)).unwrap_err()),
            "ANCHOR_LOCATION_UNSAFE",
            "{p}"
        );
    }
    v.reopen().unwrap();
}

/// F03: two adoptions through two directory copies of the vault in use (two daemon locks, one
/// authority): the switch is a compare-and-swap, so only one succeeds.
#[test]
fn f03_competing_adoptions_through_two_copies_cannot_both_succeed() {
    let v = V::init();
    let _ = v.remember("alpha");
    let bk = v.backup("b1");
    let (_t1, rb, _) = restore(&bk, &v.dir).unwrap();
    let (_t2, rc, _) = restore(&bk, &v.dir).unwrap();
    let (cb, cc) = (V::restored(&rb, &v.ws), V::restored(&rc, &v.ws));
    cb.store.close();
    cc.store.close();
    v.store.close();
    let copy = TempDir::new().unwrap();
    let a2 = copy.path().join("vault");
    copy_dir(&v.dir, &a2);
    let (bd, a2d) = (cb.dir.clone(), a2.clone());
    anchor::inject_before_authority(
        &cc.dir,
        Box::new(move || {
            lineage::adopt(&bd, &a2d).unwrap();
        }),
    );
    let e = lineage::adopt(&cc.dir, &v.dir).unwrap_err();
    assert_eq!(code(&e), "AUTHORITY_CONFLICT", "{e}");
    assert_eq!(cb.status().authority, AuthorityState::Authoritative);
    assert_eq!(
        cc.status().authority,
        AuthorityState::NotAuthoritative(cb.lineage())
    );
    assert_eq!(selected(&cc), 0, "the loser never recorded holding it");
}

/// F03: the vault in use moved (another copy of it redacted and advanced the shared anchor) after
/// its obligations were taken over: the switch is refused, nothing is lost.
#[test]
fn f03_an_adoption_does_not_switch_when_the_vault_in_use_moved_meanwhile() {
    let v = V::init();
    let (_a, b) = (v.remember("alpha"), v.remember("beta"));
    let bk = v.backup("b1");
    let (_t, rc, _) = restore(&bk, &v.dir).unwrap();
    let cand = V::restored(&rc, &v.ws);
    cand.store.close();
    v.store.close();
    let copy = TempDir::new().unwrap();
    let a2 = copy.path().join("vault");
    copy_dir(&v.dir, &a2);
    let (owner, ws, a2d) = (v.owner.clone(), v.ws.clone(), a2.clone());
    anchor::inject_before_authority(
        &cand.dir,
        Box::new(move || {
            let (store, svc) = start(&a2d).unwrap();
            let r = RedactionRequest {
                memory_ids: vec![b],
                ..Default::default()
            };
            let (plan, _) = svc.redact(&owner, &ws, r.clone(), None).unwrap();
            svc.redact(&owner, &ws, r, Some(&plan.token)).unwrap();
            store.close();
        }),
    );
    let e = lineage::adopt(&cand.dir, &v.dir).unwrap_err();
    assert_eq!(code(&e), "AUTHORITY_CONFLICT", "{e}");
    assert!(matches!(
        cand.status().authority,
        AuthorityState::NotAuthoritative(_)
    ));
    assert!(cand.holds("beta"), "the candidate never took over");
}

/// F03: interrupted after the switch, before its audit record: the reference already names the
/// candidate; a repeat completes the record once and reports the adoption as already done. A
/// repeat for a candidate whose anchor is no longer consistent is not a success.
#[test]
fn f03_an_adoption_interrupted_after_the_switch_is_completed_by_a_repeat() {
    let v = V::init();
    let a = v.remember("alpha");
    let bk = v.backup("b1");
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    v.redact(&a);
    v.store.close();
    let child = V::restored(&r, &v.ws);
    child.store.close();
    inject_anchor_fault(&child.dir, Some(AnchorFault::AdoptAfterAuthority));
    assert!(lineage::adopt(&child.dir, &v.dir).is_err());
    assert_eq!(child.status().authority, AuthorityState::Authoritative);
    assert_eq!(selected(&child), 0);
    assert!(
        !child.holds("alpha"),
        "every obligation preceded the switch"
    );
    let again = lineage::adopt(&child.dir, &v.dir).unwrap();
    assert!(again.already);
    assert_eq!(selected(&child), 1);
    assert_eq!(selected(&child), {
        lineage::adopt(&child.dir, &v.dir).unwrap();
        1
    });
    std::fs::remove_file(child.anchor_file()).unwrap();
    assert_eq!(
        code(&lineage::adopt(&child.dir, &v.dir).unwrap_err()),
        "ANCHOR_LOST"
    );
}

/// F03: the reference must name this lineage AND this instance.
#[test]
fn f03_an_authority_reference_for_another_instance_is_not_authority() {
    let v = V::init();
    let bk = v.backup("b1");
    v.store.close();
    let root = default_root().unwrap();
    let mut auth = anchor::read_authority(&root, &v.vault_id())
        .unwrap()
        .unwrap();
    auth.instance_id = "ins_another".into();
    std::fs::write(
        anchor::authority_path(&root, &v.vault_id()),
        serde_json::to_vec(&auth).unwrap(),
    )
    .unwrap();
    assert!(matches!(v.status().authority, AuthorityState::Lost(_)));
    assert_eq!(
        code(&restore(&bk, &v.dir).unwrap_err()),
        "AUTHORITY_UNRESOLVED"
    );
    assert_eq!(
        code(&lineage::select(&v.dir, None).unwrap_err()),
        "AUTHORITY_CONFLICT"
    );
}

/// F04: neither the ledger nor the database can record the degradation. The redaction is complete
/// and committed; nothing in this process reports the anchor as kept; the next advancement
/// records the degradation durably.
#[test]
fn f04_a_degradation_nothing_could_record_is_never_reported_as_protection() {
    let v = V::init();
    let (a, b) = (v.remember("alpha"), v.remember("beta"));
    // twice each: the advancement before the commit and the one after it (the second one would
    // otherwise already record what the first could not)
    for f in [
        AnchorFault::WriteFails,
        AnchorFault::DegradedLedgerFails,
        AnchorFault::DegradedDatabaseFails,
    ] {
        inject_anchor_fault(&v.dir, Some(f));
        inject_anchor_fault(&v.dir, Some(f));
    }
    v.redact(&a);
    assert!(!v.holds("alpha"), "committed: never withheld, never undone");
    let degraded_rows = || -> i64 {
        rusqlite::Connection::open(VaultPaths::new(&v.dir).db())
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM anchor_events WHERE kind = 'degraded'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    let in_ledger = |v: &V| {
        v.ledger()
            .records
            .iter()
            .any(|r| matches!(r.body, Body::AnchorDegraded(_)))
    };
    assert!(!in_ledger(&v) && degraded_rows() == 0, "nothing durable");
    match v.status().state {
        AnchorState::Degraded(d) => assert!(d.contains("only this process"), "{d}"),
        s => panic!("{s:?}"),
    }
    assert!(
        memory_storage::ledger_status(&v.dir)
            .unwrap()
            .receipt
            .lineage_id
            .is_none()
    );
    let e = backup_database(
        &VaultPaths::new(&v.dir).db(),
        &VaultPaths::new(&v.dir).backups().join("b2"),
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert_eq!(code(&e), "ANCHOR_DEGRADED");
    // the next advancement records it
    v.redact(&b);
    assert!(in_ledger(&v) && degraded_rows() >= 1);
    assert!(matches!(v.status().state, AnchorState::Degraded(_)));
}

/// Adoption and authority replacement never discard the candidate's unfulfilled derived-data purge
/// obligation, never copy the superseded lineage's consent, and never bring redacted text back.
#[test]
fn adoption_keeps_purge_obligations_and_brings_back_no_consent_or_text() {
    let v = V::init();
    let a = v.remember("alpha");
    let bk = v.backup("b1");
    let (_t, r, _) = restore(&bk, &v.dir).unwrap();
    v.redact(&a);
    v.store.close();
    let child = V::restored(&r, &v.ws);
    child.store.close();
    let db = VaultPaths::new(&child.dir).db();
    let q = |sql: &str| -> i64 {
        rusqlite::Connection::open(&db)
            .unwrap()
            .query_row(sql, [], |r| r.get(0))
            .unwrap()
    };
    // an unfulfilled obligation of the candidate (as a purge whose sweep had not run would leave)
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO derived_purge_seq(workspace_id, seq) VALUES (?1, 7) ON CONFLICT(workspace_id) DO UPDATE SET seq = 7",
            [&v.ws],
        )
        .unwrap();
    lineage::adopt(&child.dir, &v.dir).unwrap();
    assert!(q("SELECT COALESCE(MAX(seq), 0) FROM derived_purge_seq") >= 7);
    assert_eq!(
        q("SELECT COUNT(*) FROM consent_grants WHERE revoked_at_us IS NULL"),
        0
    );
    assert!(!child.holds("alpha"));
    let (_t2, r2, _) = restore(&bk, &child.dir).unwrap();
    assert!(!holds(&r2.paths.db(), "alpha"));
}

/// F02: a protected backup kept inside an anchor directory (or around one) would carry the anchor
/// along: refused, and nothing is written.
#[test]
fn f02_a_backup_inside_an_anchor_directory_is_refused() {
    let v = V::init();
    let inside = default_root().unwrap().join(v.vault_id()).join("backups");
    std::fs::create_dir_all(&inside).unwrap();
    let to = inside.join("b1");
    let e =
        backup_database(&VaultPaths::new(&v.dir).db(), &to, Duration::from_secs(5)).unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOCATION_UNSAFE");
    assert!(!to.exists());
    std::fs::remove_dir(&inside).unwrap();
}

/// A backup directory that merely CONTAINS the anchor root (a home directory) is fine: the backup
/// is one file and carries no anchor.
#[test]
fn f02_a_backup_beside_the_anchor_root_is_allowed() {
    let v = V::init();
    let around = default_root().unwrap().parent().unwrap().to_path_buf();
    let to = around.join(format!("wp05b-{}.kmb", v.lineage()));
    backup_database(&VaultPaths::new(&v.dir).db(), &to, Duration::from_secs(5)).unwrap();
    let _ = std::fs::remove_file(&to);
    let _ = std::fs::remove_file(to.with_extension("kmb.manifest.json"));
    for e in std::fs::read_dir(&around).unwrap().flatten() {
        if e.file_name()
            .to_string_lossy()
            .starts_with(&format!("wp05b-{}", v.lineage()))
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
