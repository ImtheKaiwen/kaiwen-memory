//! M5-E review findings on purge correctness (ADR-0045): a purge is acknowledged only when every
//! managed segment file and mapping of the workspace is gone; obligations are committed with the
//! purge, never lost, and never satisfied by somebody else's empty queue. Deterministic: lease
//! holders, counters and fault injection decide the order, not sleeps.

mod dense_common;
use dense_common::*;

use memory_core::inbox::RedactionRequest;
use memory_storage::{SqliteStore, StoreOptions, VaultConfig};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn wait(v: &Vault) {
    assert!(v.store.wait_segments_idle(Duration::from_secs(60)));
}

fn seed_in(v: &Vault, ws: &str) {
    for i in 0..12 {
        v.add_to(
            ws,
            None,
            &format!("r{i:02}"),
            &format!("lantern harbour {i} compass"),
            true,
        );
    }
}

/// Request until a segment answers for the workspace.
fn warm_ws(v: &Vault, ws: &str) {
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    for _ in 0..8 {
        let before = v.store.segment_counters().segment_scans;
        let _ = v.try_dense(
            &v.owner,
            ws,
            QUERY,
            None,
            5,
            None,
            &v.query,
            memory_core::DenseFallback::None,
        );
        if v.store.segment_counters().segment_scans > before {
            return;
        }
        wait(v);
    }
    panic!("no segment: {:?}", v.store.last_segment_error());
}

fn redact_in(
    v: &Vault,
    ws: &str,
    id: &str,
) -> Result<memory_core::inbox::RedactionReport, memory_core::ServiceError> {
    let request = RedactionRequest {
        memory_ids: vec![id.to_string()],
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, ws, request.clone(), None)?;
    v.svc
        .redact(&v.owner, ws, request, Some(&plan.token))
        .map(|(r, _)| r)
}

fn files(dir: &std::path::Path) -> Vec<PathBuf> {
    fn walk(p: &std::path::Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, out)
                } else {
                    out.push(path)
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out
}

fn ws_dir(v: &Vault, ws: &str) -> PathBuf {
    v.store.derived_dir().join(ws)
}

/// A purge-able record plus a warm segment containing it.
fn secret_with_segment(v: &Vault, ws: &str) -> String {
    seed_in(v, ws);
    let id = v.add_to(ws, None, "secret", "lantern harbour compass", true);
    v.index();
    warm_ws(v, ws);
    id
}

#[test]
fn a_failed_file_removal_is_never_reported_complete_and_is_retried() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let id = secret_with_segment(&v, &v.ws);
    assert!(!files(&ws_dir(&v, &v.ws)).is_empty());
    v.store.fault_fail_segment_removals(true);
    let r = redact_in(&v, &v.ws, &id);
    assert!(
        r.is_err(),
        "removal failed: must not be acknowledged: {r:?}"
    );
    assert!(
        !files(&ws_dir(&v, &v.ws)).is_empty(),
        "the file is still there"
    );
    // an unrelated write is not blamed for somebody else's pending purge
    v.add_to(&v.other_ws, None, "unrelated", "kettle tea", true);
    // retry with the fault gone: complete, and nothing is left
    v.store.fault_fail_segment_removals(false);
    v.store.sweep_derived().expect("retry completes");
    assert!(files(&ws_dir(&v, &v.ws)).is_empty());
    assert!(!titles(&v.dense(&v.owner, None, 50, None)).contains(&"secret".to_string()));
}

#[test]
fn orphaned_published_and_partial_files_are_removed_and_block_completion() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let id = secret_with_segment(&v, &v.ws);
    // files nobody tracks: a published segment of an earlier generation and a half-written one
    let space_dir = files(&ws_dir(&v, &v.ws))
        .first()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    std::fs::write(space_dir.join("g1-0000000000000000.seg"), b"orphan").unwrap();
    std::fs::write(space_dir.join("tmp-orphan.part"), b"partial").unwrap();
    v.store.fault_fail_segment_removals(true);
    assert!(redact_in(&v, &v.ws, &id).is_err());
    assert!(space_dir.join("g1-0000000000000000.seg").exists());
    v.store.fault_fail_segment_removals(false);
    v.store.sweep_derived().unwrap();
    assert!(
        files(&ws_dir(&v, &v.ws)).is_empty(),
        "{:?}",
        files(&ws_dir(&v, &v.ws))
    );
}

#[test]
fn one_failing_workspace_never_loses_the_obligation_of_another() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let a = secret_with_segment(&v, &v.ws);
    let b = v.add_to(
        &v.other_ws,
        None,
        "secret-b",
        "lantern harbour compass",
        true,
    );
    seed_in(&v, &v.other_ws);
    v.index();
    warm_ws(&v, &v.other_ws);
    // the workspace that sorts first is leased, so its retirement cannot finish
    let mut order = [v.ws.clone(), v.other_ws.clone()];
    order.sort();
    let (first, second) = (order[0].clone(), order[1].clone());
    let lease = v.store.hold_segment_lease(&first).expect("segment");
    // both purges commit while the first workspace cannot be cleaned
    let ra = redact_in(&v, &v.ws, &a);
    let rb = redact_in(&v, &v.other_ws, &b);
    assert!(ra.is_err() || rb.is_err());
    assert!(
        files(&ws_dir(&v, &second)).is_empty(),
        "the second workspace was still cleaned although the first failed"
    );
    assert!(!files(&ws_dir(&v, &first)).is_empty());
    // while the lease is held every retry still fails for the first workspace
    assert!(v.store.sweep_derived().is_err());
    drop(lease);
    v.store
        .sweep_derived()
        .expect("everything unfinished is retried");
    assert!(files(&ws_dir(&v, &first)).is_empty());
    assert!(files(&ws_dir(&v, &second)).is_empty());
}

#[test]
fn a_concurrent_caller_cannot_acknowledge_while_another_sweep_is_still_waiting() {
    let v = Arc::new(Vault::with_options(|o| {
        o.purge_wait = Duration::from_millis(1500)
    }));
    let a = secret_with_segment(&v, &v.ws);
    let b = v.add_to(&v.ws, None, "secret-2", "lantern harbour compass", true);
    v.index();
    warm_ws(&v, &v.ws);
    let lease = v.store.hold_segment_lease(&v.ws).expect("segment");
    let before = v.store.sweeps_started();
    let first = {
        let v = v.clone();
        std::thread::spawn(move || redact_in(&v, &v.ws, &a))
    };
    // deterministic: wait until the first caller's sweep is running (it is waiting for the lease)
    let t0 = std::time::Instant::now();
    while v.store.sweeps_started() == before {
        assert!(t0.elapsed() < Duration::from_secs(30), "sweep never began");
        std::thread::yield_now();
    }
    // a second purge of the same workspace while the first sweep still holds the obligation
    let second = redact_in(&v, &v.ws, &b);
    assert!(
        second.is_err(),
        "must not be acknowledged while a managed segment is still leased: {second:?}"
    );
    assert!(first.join().unwrap().is_err());
    drop(lease);
    v.store.sweep_derived().unwrap();
    assert!(files(&ws_dir(&v, &v.ws)).is_empty());
}

#[test]
fn a_purge_during_a_build_waits_for_it_and_leaves_no_file() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_secs(20));
    let id = secret_with_segment(&v, &v.ws);
    // start a slow rebuild (the generation moved), then purge while it is running
    v.add_to(&v.ws, None, "newer", "lantern harbour compass again", true);
    v.index();
    v.store.fault_slow_segment_builds(100_000); // 0.1 s per row: the build is in flight for seconds
    let started = v.store.segment_counters().builds_started;
    let _ = v.dense(&v.owner, None, 5, None); // falls back to the scan and requests the build
    let t0 = std::time::Instant::now();
    while v.store.segment_counters().builds_started == started {
        assert!(t0.elapsed() < Duration::from_secs(30));
        std::thread::yield_now();
    }
    let r = redact_in(&v, &v.ws, &id);
    assert!(r.is_ok(), "{r:?}");
    assert!(v.store.wait_segments_idle(Duration::from_secs(60)));
    assert!(
        files(&ws_dir(&v, &v.ws)).is_empty(),
        "{:?}",
        files(&ws_dir(&v, &v.ws))
    );
    assert!(v.store.segment_counters().builds_cancelled >= 1);
    v.store.fault_slow_segment_builds(0);
}

#[test]
fn the_obligation_is_committed_with_the_purge() {
    let v = Vault::new();
    let id = secret_with_segment(&v, &v.ws);
    let n = |v: &Vault| {
        v.sql_scalar(&format!(
            "SELECT COALESCE((SELECT seq FROM derived_purge_seq WHERE workspace_id = '{}'), 0)",
            v.ws
        ))
    };
    assert_eq!(n(&v), 0);
    redact_in(&v, &v.ws, &id).unwrap();
    assert!(n(&v) >= 1, "the purge recorded its obligation");
}

#[test]
fn after_a_crash_or_restart_no_segment_file_survives_and_obligations_are_fulfilled() {
    let cfg = VaultConfig::default();
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let id = secret_with_segment(&v, &v.ws);
    v.store.fault_fail_segment_removals(true);
    assert!(redact_in(&v, &v.ws, &id).is_err());
    let leftover = files(&v.store.derived_dir());
    assert!(!leftover.is_empty());
    // the process "dies" with the obligation unfinished; a new process opens the same vault
    let Vault {
        store, svc, dir, ..
    } = v;
    drop(svc);
    drop(store);
    let reopened = SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap();
    assert!(
        files(&reopened.derived_dir()).is_empty(),
        "{:?}",
        files(&reopened.derived_dir())
    );
    // the first sweep of the new process looks at every recorded obligation and fulfils it
    reopened.sweep_derived().unwrap();
}

fn archive_in(
    v: &Vault,
    ws: &str,
    id: &str,
    key: Option<&str>,
) -> Result<(), memory_core::ServiceError> {
    let rev = v.svc.get_memory(&v.owner, ws, id)?.rev;
    v.svc
        .archive_memory(&v.owner, ws, id, rev, None, key)
        .map(|_| ())
}

#[test]
fn retrying_a_committed_archive_is_never_acknowledged_while_cleanup_is_unfinished() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let id = secret_with_segment(&v, &v.ws);
    v.store.fault_fail_segment_removals(true);
    let first = archive_in(&v, &v.ws, &id, Some("k1"));
    assert!(first.is_err(), "{first:?}");
    assert!(!files(&ws_dir(&v, &v.ws)).is_empty());
    // the same call again (same idempotency key), a call without a key, and a different key:
    // none may report success while a managed file remains
    for key in [Some("k1"), None, Some("k2")] {
        let r = archive_in(&v, &v.ws, &id, key);
        assert!(
            r.is_err() || files(&ws_dir(&v, &v.ws)).is_empty(),
            "key {key:?}: acknowledged with a segment file left: {r:?}"
        );
    }
    v.store.fault_fail_segment_removals(false);
    // with the fault gone the retry completes and nothing is left
    let _ = archive_in(&v, &v.ws, &id, Some("k1"));
    v.store.sweep_derived().unwrap();
    assert!(files(&ws_dir(&v, &v.ws)).is_empty());
}

#[test]
fn retrying_a_committed_redaction_is_never_acknowledged_while_cleanup_is_unfinished() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let id = secret_with_segment(&v, &v.ws);
    v.store.fault_fail_segment_removals(true);
    let request = RedactionRequest {
        memory_ids: vec![id.clone()],
        ..Default::default()
    };
    let (plan, _) = v
        .svc
        .redact(&v.owner, &v.ws, request.clone(), None)
        .unwrap();
    let first = v
        .svc
        .redact(&v.owner, &v.ws, request.clone(), Some(&plan.token));
    assert!(first.is_err());
    // replay with the committed plan's token, and a fresh plan for the (now gone) record
    let again = v
        .svc
        .redact(&v.owner, &v.ws, request.clone(), Some(&plan.token));
    assert!(
        again.is_err() || files(&ws_dir(&v, &v.ws)).is_empty(),
        "acknowledged with a segment file left: {:?}",
        again.as_ref().map(|_| ())
    );
    if let Ok((plan2, _)) = v.svc.redact(&v.owner, &v.ws, request.clone(), None) {
        let r = v.svc.redact(&v.owner, &v.ws, request, Some(&plan2.token));
        assert!(
            r.is_err() || files(&ws_dir(&v, &v.ws)).is_empty(),
            "acknowledged with a segment file left"
        );
    }
    v.store.fault_fail_segment_removals(false);
    v.store.sweep_derived().unwrap();
    assert!(files(&ws_dir(&v, &v.ws)).is_empty());
}

#[test]
fn a_write_to_a_workspace_with_an_open_obligation_is_not_acknowledged_but_other_workspaces_are() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(200));
    let id = secret_with_segment(&v, &v.ws);
    v.store.fault_fail_segment_removals(true);
    assert!(redact_in(&v, &v.ws, &id).is_err());
    // a command about the same workspace commits nothing purge-related, but the cleanup is open:
    // it must not be told "done"
    let new = memory_core::NewMemory {
        title: "later".into(),
        content: "kettle".into(),
        ..Default::default()
    };
    let r = v.svc.create_memory(&v.owner, &v.ws, new, None);
    assert!(r.is_err(), "acknowledged while the obligation is open");
    // another workspace is not affected
    let other = memory_core::NewMemory {
        title: "elsewhere".into(),
        content: "tea".into(),
        ..Default::default()
    };
    assert!(
        v.svc
            .create_memory(&v.owner, &v.other_ws, other, None)
            .is_ok()
    );
    v.store.fault_fail_segment_removals(false);
    v.store.sweep_derived().unwrap();
    let again = memory_core::NewMemory {
        title: "now".into(),
        content: "kettle".into(),
        ..Default::default()
    };
    assert!(v.svc.create_memory(&v.owner, &v.ws, again, None).is_ok());
}

#[test]
fn a_restore_that_cannot_remove_the_derived_directory_fails_instead_of_claiming_success() {
    let v = Vault::new();
    seed_in(&v, &v.ws);
    let backup = v.dir.path().join("backup.db");
    memory_storage::backup_database(&v.store.paths().db(), &backup, Duration::from_secs(5))
        .unwrap();
    let target = tempfile::TempDir::new().unwrap();
    // the removal step of the restore fails (a mapped or locked file): the restore must say so
    // (a restore refuses a non-empty target, so the failure is injected at the removal itself)
    let dest = target.path().join("restored");
    memory_storage::fault_fail_restore_wipe(true);
    let r = memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &backup,
            target: &dest,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .map(|r| r.0);
    memory_storage::fault_fail_restore_wipe(false);
    let err = r.expect_err("restore claimed success although the removal failed");
    assert!(format!("{err:?}").contains("derived"), "{err:?}");
    // without the fault a fresh restore succeeds and has no derived directory
    let dest2 = target.path().join("restored2");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &backup,
            target: &dest2,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    assert!(!dest2.join("derived").exists());
}
