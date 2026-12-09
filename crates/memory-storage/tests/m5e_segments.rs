//! M5-E (ADR-0045): derived memory-mapped vector segments, coverage metadata, eligibility masks.
//! Synthetic data and the deterministic fake embedder only. The SQLite scan of M5-D is the oracle
//! every segment result is compared with.

mod dense_common;
use dense_common::*;

use memory_storage::{DenseEngine, DenseTuning};
use std::time::Duration;

fn wait(v: &Vault) {
    assert!(
        v.store.wait_segments_idle(Duration::from_secs(60)),
        "build did not finish"
    );
}

/// Prime until a request is answered by a segment: a request starts a build, the build is waited
/// for. (A build that was already running for an older generation does not count: the next
/// request schedules the follow-up.)
fn warm(v: &Vault) {
    for _ in 0..6 {
        let before = v.store.segment_counters().segment_scans;
        let _ = v.dense(&v.owner, None, 5, None);
        if v.store.segment_counters().segment_scans > before {
            return;
        }
        wait(v);
    }
    panic!(
        "no segment became usable: {:?}",
        v.store.last_segment_error()
    );
}

fn seed(v: &Vault) {
    let long = format!("{} lantern harbour compass", "filler ".repeat(200));
    v.add("long", &long);
    for i in 0..40 {
        v.add(
            &format!("r{i:02}"),
            &format!("lantern harbour {i} compass rose {}", "x".repeat(i)),
        );
    }
    v.add("tea", "unrelated kettle tea");
    v.index();
}

fn oracle(v: &Vault, limit: usize) -> (Vec<String>, Vec<f64>, bool) {
    let t = v.store.set_dense_tuning_get();
    v.store.set_dense_tuning(DenseTuning {
        engine: DenseEngine::Sqlite,
        threads: 1,
    });
    let r = v.dense(&v.owner, None, limit, None);
    v.store.set_dense_tuning(t);
    (titles(&r), scores(&r), r.complete)
}

#[test]
fn every_engine_returns_exactly_the_oracle_result() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    let (want_titles, want_scores, want_complete) = oracle(&v, 50);
    assert!(want_complete);
    warm(&v);
    for (engine, threads) in [
        (DenseEngine::SegmentScalar, 1),
        (DenseEngine::SegmentScalar, 3),
        (DenseEngine::SegmentF32, 1),
        (DenseEngine::SegmentF32, 4),
    ] {
        v.store.set_dense_tuning(DenseTuning { engine, threads });
        let before = v.store.segment_counters().segment_scans;
        for limit in [50, 7, 1] {
            let r = v.dense(&v.owner, None, limit, None);
            assert_eq!(
                titles(&r),
                want_titles[..limit.min(want_titles.len())],
                "{engine:?} x{threads} limit {limit}"
            );
            // bit-identical: the f32 engine rescored what it returns with the oracle arithmetic
            assert_eq!(
                scores(&r),
                want_scores[..limit.min(want_scores.len())],
                "{engine:?} x{threads}"
            );
            assert!(r.complete);
        }
        assert_eq!(
            v.store.segment_counters().segment_scans,
            before + 3,
            "{engine:?} used the segment"
        );
    }
    // pages
    let first = v.dense(&v.owner, None, 5, None);
    let next = v.dense(&v.owner, None, 5, first.page.next_cursor.as_deref());
    assert_eq!(titles(&next), want_titles[5..10]);
}

#[test]
fn a_stale_segment_is_never_used_and_a_rebuild_follows() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    warm(&v);
    let c0 = v.store.segment_counters();
    v.dense(&v.owner, None, 5, None);
    assert_eq!(
        v.store.segment_counters().segment_scans,
        c0.segment_scans + 1
    );
    // a new record and its vector: the generation moves on in the indexing transaction
    v.add("late", "lantern harbour compass");
    v.index();
    let r = v.dense(&v.owner, None, 50, None);
    let c1 = v.store.segment_counters();
    assert_eq!(
        c1.segment_scans,
        c0.segment_scans + 1,
        "the stale segment answered"
    );
    assert!(c1.sqlite_scans > c0.sqlite_scans);
    assert!(
        titles(&r).contains(&"late".to_string()),
        "the SQLite scan sees the new vector"
    );
    wait(&v);
    let again = v.dense(&v.owner, None, 50, None);
    assert!(v.store.segment_counters().segment_scans > c1.segment_scans);
    assert_eq!(titles(&again), titles(&r));
    assert_eq!(scores(&again), scores(&r));
}

#[test]
fn a_missing_chunk_makes_the_result_incomplete_on_both_engines() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    let chunks = v.sql_scalar("SELECT COUNT(*) FROM memory_vectors WHERE memory_id = (SELECT memory_id FROM current_state WHERE title = 'long')");
    assert!(chunks >= 2);
    assert!(v.dense(&v.owner, None, 50, None).complete);
    // lose one chunk row of a multi-chunk record
    v.sql("DELETE FROM memory_vectors WHERE chunk = 1 AND memory_id = (SELECT memory_id FROM current_state WHERE title = 'long')");
    let sqlite = v.dense(&v.owner, None, 50, None);
    assert!(
        !sqlite.complete,
        "SQLite scan: a missing chunk is not complete"
    );
    assert!(
        titles(&sqlite).contains(&"long".to_string()),
        "still scored by the chunks it has"
    );
    warm(&v);
    let before = v.store.segment_counters().segment_scans;
    let seg = v.dense(&v.owner, None, 50, None);
    assert_eq!(v.store.segment_counters().segment_scans, before + 1);
    assert!(
        !seg.complete,
        "segment scan: a missing chunk is not complete"
    );
    assert_eq!(titles(&seg), titles(&sqlite));
}

#[test]
fn a_record_that_the_caller_may_not_see_cannot_change_completeness() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    let hidden = v.add_to(
        &v.ws,
        Some(&v.project.clone()),
        "hidden",
        "lantern harbour compass",
        false,
    );
    v.index();
    warm(&v);
    // damage the hidden (not shareable) record's vectors: an external agent must not notice
    v.sql(&format!(
        "DELETE FROM memory_vectors WHERE memory_id = '{hidden}'"
    ));
    wait(&v);
    warm(&v);
    let agent = v.dense(&v.agent, None, 50, None);
    assert!(
        agent.complete,
        "an agent cannot see it, so it cannot make anything incomplete"
    );
    assert!(!titles(&agent).contains(&"hidden".to_string()));
    let owner = v.dense(&v.owner, None, 50, None);
    assert!(
        !owner.complete,
        "the owner can see it and it has no vectors"
    );
}

#[test]
fn damaged_segment_files_are_rejected_and_the_scan_falls_back() {
    for mode in [1u8, 2u8] {
        let v = Vault::new();
        v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
        seed(&v);
        let (want, scores_want, _) = oracle(&v, 50);
        v.store.fault_damage_next_segment(mode);
        // exactly one build attempt (the damaged one): a request starts it, wait for it
        let _ = v.dense(&v.owner, None, 5, None);
        wait(&v);
        let c = v.store.segment_counters();
        assert_eq!(
            c.builds_failed,
            1,
            "mode {mode}: {:?}",
            v.store.last_segment_error()
        );
        assert_eq!(c.segments_ready, 0);
        assert!(v.store.last_segment_error().is_some());
        // no damaged file is left behind, and the answer is still exact
        let r = v.dense(&v.owner, None, 50, None);
        assert_eq!((titles(&r), scores(&r)), (want, scores_want));
        wait(&v);
        let files = segment_files(&v);
        assert!(files.len() <= 1, "mode {mode}: {files:?}");
    }
}

fn segment_files(v: &Vault) -> Vec<std::path::PathBuf> {
    fn walk(p: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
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
    walk(&v.store.derived_dir(), &mut out);
    out
}

#[test]
fn redaction_removes_every_segment_file_before_it_is_acknowledged() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    warm(&v);
    assert_eq!(segment_files(&v).len(), 1);
    let id = v.add("secret", "lantern harbour compass");
    v.index();
    warm(&v);
    assert!(titles(&v.dense(&v.owner, None, 50, None)).contains(&"secret".to_string()));
    v.redact(&id);
    // acknowledged: no managed segment retains the vectors of the purged record
    assert!(segment_files(&v).is_empty(), "{:?}", segment_files(&v));
    let r = v.dense(&v.owner, None, 50, None);
    assert!(!titles(&r).contains(&"secret".to_string()));
    wait(&v);
    warm(&v);
    let r = v.dense(&v.owner, None, 50, None);
    assert!(!titles(&r).contains(&"secret".to_string()));
}

#[test]
fn archive_also_removes_segments_before_the_acknowledgement() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    let id = v.add("old", "lantern harbour compass");
    v.index();
    warm(&v);
    assert_eq!(segment_files(&v).len(), 1);
    v.archive(&id);
    assert!(segment_files(&v).is_empty());
}

#[test]
fn an_outstanding_reader_lease_delays_physical_deletion_and_the_purge_is_not_reported_complete() {
    let v = Vault::with_options(|o| o.purge_wait = Duration::from_millis(300));
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    let id = v.add("secret", "lantern harbour compass");
    v.index();
    warm(&v);
    let lease = v
        .store
        .hold_segment_lease(&v.ws)
        .expect("a segment is registered");
    let path = lease.path().to_path_buf();
    assert!(path.exists());
    // the purge commits, the segment is unusable at once, but the file cannot go while it is leased
    let request = memory_core::inbox::RedactionRequest {
        memory_ids: vec![id.clone()],
        ..Default::default()
    };
    let (plan, _) = v
        .svc
        .redact(&v.owner, &v.ws, request.clone(), None)
        .unwrap();
    let outcome = v.svc.redact(&v.owner, &v.ws, request, Some(&plan.token));
    assert!(
        outcome.is_err(),
        "not reported complete while a lease holds the data: {outcome:?}"
    );
    assert!(path.exists(), "the leased file is still there");
    // searches already cannot use it: no stale segment answers after the purge
    let r = v.dense(&v.owner, None, 50, None);
    assert!(!titles(&r).contains(&"secret".to_string()));
    // the search above may have requested a rebuild, and a build in flight also keeps a purge
    // from being complete (by contract): wait for it, so that only the lease is under test here
    assert!(v.store.wait_segments_idle(Duration::from_secs(60)));
    drop(lease);
    v.store
        .sweep_derived()
        .expect("sweep completes once the lease is gone");
    assert!(!path.exists());
}

#[test]
fn backups_never_contain_segments_and_a_restore_starts_without_any() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    warm(&v);
    assert_eq!(segment_files(&v).len(), 1);
    let dest = v.dir.path().join("b.db");
    memory_storage::backup_database(&v.store.paths().db(), &dest, Duration::from_secs(5)).unwrap();
    // the backup is one SQLite file: derived segments are not exported unless separately authorised
    let bytes = std::fs::read(&dest).unwrap();
    assert!(!bytes.windows(8).any(|w| w == b"KWSEG\0\0\x01"));
    let restored = tempfile::TempDir::new().unwrap();
    let target = restored.path().join("r");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &dest,
            target: &target,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    assert!(
        !target.join("derived").exists(),
        "a restored vault has no derived data"
    );
    let cfg = memory_storage::VaultConfig::default();
    let s2 = memory_storage::SqliteStore::open(
        memory_storage::StoreOptions::new(&target, &cfg).unwrap(),
    )
    .unwrap();
    assert_eq!(s2.segment_counters().segments_ready, 0);
}

#[test]
fn a_slow_segment_build_never_blocks_canonical_commits() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    v.store.fault_slow_segment_builds(2_000); // 2 ms per row: the 42-row build takes about 0.1 s
    for i in 0..300 {
        v.add(&format!("pad{i}"), "padding record for a longer build");
    }
    v.index();
    v.store.fault_slow_segment_builds(5_000); // 343 rows x 5 ms: about 1.7 s
    let _ = v.dense(&v.owner, None, 5, None); // starts the build
    let began = std::time::Instant::now();
    let mut slowest = Duration::ZERO;
    for i in 0..30 {
        let t = std::time::Instant::now();
        v.add(
            &format!("during{i}"),
            "written while the segment is being built",
        );
        slowest = slowest.max(t.elapsed());
    }
    let wrote = began.elapsed();
    assert!(
        !v.store.wait_segments_idle(Duration::ZERO),
        "the build was still running while 30 canonical writes completed ({wrote:?})"
    );
    assert!(
        slowest < Duration::from_millis(1500),
        "slowest commit {slowest:?}"
    );
    v.store.fault_slow_segment_builds(0);
    wait(&v);
}

#[test]
fn concurrent_publication_and_readers_never_see_a_wrong_or_torn_answer() {
    let v = std::sync::Arc::new(Vault::new());
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    warm(&v);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let readers: Vec<_> = (0..3)
        .map(|_| {
            let (v, stop) = (v.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut n = 0u32;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let r = v.dense(&v.owner, None, 20, None);
                    let s = scores(&r);
                    assert!(s.windows(2).all(|w| w[0] >= w[1]), "unsorted: {s:?}");
                    let t = titles(&r);
                    assert_eq!(
                        t.len(),
                        t.iter().collect::<std::collections::BTreeSet<_>>().len(),
                        "duplicate"
                    );
                    n += 1;
                }
                n
            })
        })
        .collect();
    for round in 0..6 {
        v.add(&format!("round{round}"), "lantern harbour compass");
        v.index(); // moves the generation: the registered segment goes stale mid-flight
        std::thread::sleep(Duration::from_millis(40));
    }
    wait(&v);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let total: u32 = readers.into_iter().map(|h| h.join().unwrap()).sum();
    assert!(total > 0);
    // settled: the answer is the oracle's again, from a fresh segment
    warm(&v);
    let t = v.store.set_dense_tuning_get();
    v.store.set_dense_tuning(DenseTuning {
        engine: DenseEngine::Sqlite,
        threads: 1,
    });
    let want = v.dense(&v.owner, None, 50, None);
    v.store.set_dense_tuning(t);
    let before = v.store.segment_counters().segment_scans;
    let got = v.dense(&v.owner, None, 50, None);
    assert_eq!(v.store.segment_counters().segment_scans, before + 1);
    assert_eq!((titles(&got), scores(&got)), (titles(&want), scores(&want)));
    assert!(got.complete);
}

#[test]
fn a_retired_segment_file_waits_for_its_lease_and_is_removed_afterwards() {
    let v = Vault::new();
    v.warm.store(false, std::sync::atomic::Ordering::Relaxed);
    seed(&v);
    warm(&v);
    let lease = v.store.hold_segment_lease(&v.ws).unwrap();
    let old = lease.path().to_path_buf();
    v.add("newer", "lantern harbour compass");
    v.index();
    let _ = v.dense(&v.owner, None, 5, None); // stale: starts the rebuild
    wait(&v);
    assert_eq!(
        segment_files(&v).len(),
        2,
        "the leased old file and the new one"
    );
    assert!(old.exists());
    drop(lease);
    let _ = v.dense(&v.owner, None, 5, None); // any request reaps retired files without leases
    assert!(!old.exists());
    assert_eq!(segment_files(&v).len(), 1);
}
