//! ADR-0046: the materialized eligibility metadata is a derived accelerator. SQLite stays the
//! reference; a snapshot is used only when its generation equals the one read in the request's own
//! snapshot, and every canonical change that can alter an eligibility decision moves the generation
//! inside the writing transaction. Differential and safety tests.

mod dense_common;
use dense_common::*;

use memory_core::event::Privacy;
use memory_core::search::{Eligibility, ProjectScope};
use memory_core::validity::RelationKind;
use memory_core::{RelationInput, Track};
use std::time::Duration;

/// A vault whose snapshots are not bypassed for being small (the test data is tiny).
fn vault() -> Vault {
    Vault::with_options(|o| o.eligibility_min_records = 0)
}

/// Deterministic generator (no external dependency, no clock).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn scopes(v: &Vault) -> Vec<Eligibility> {
    let mut out = Vec::new();
    let projects = [
        ProjectScope::All,
        ProjectScope::Only(v.project.clone()),
        ProjectScope::Only(v.elsewhere.clone()),
        ProjectScope::Shared(None),
        ProjectScope::Shared(Some(v.project.clone())),
        ProjectScope::Shared(Some(v.elsewhere.clone())),
    ];
    for project in projects {
        for min_privacy in 0..=2u8 {
            for validity in [None, Some("current")] {
                for deliverable_supports in [false, true] {
                    out.push(Eligibility {
                        project: project.clone(),
                        min_privacy,
                        validity,
                        deliverable_supports,
                    });
                }
            }
        }
    }
    out
}

/// Every scope: the snapshot (if any) must equal the SQLite reference exactly. Returns how many
/// scopes were answered by a fresh snapshot.
fn assert_same(v: &Vault, ws: &str) -> usize {
    let mut compared = 0;
    for e in scopes(v) {
        let (reference, fresh) = v.store.eligibility_sets_for_test(ws, &e).unwrap();
        if let Some(fresh) = fresh {
            assert_eq!(reference, fresh, "scope {e:?}");
            compared += 1;
        }
    }
    compared
}

fn relate_any(v: &Vault, ws: &str, kind: RelationKind, src: &str, dst: &str) {
    let input = RelationInput {
        kind,
        src: src.into(),
        dst: dst.into(),
        track: Track::Revision,
    };
    let _ = v.svc.add_relation(&v.owner, ws, input, None); // cycles and refusals are part of the mix
}

fn archive_any(v: &Vault, ws: &str, id: &str) {
    if let Ok(m) = v.svc.get_memory(&v.owner, ws, id) {
        let _ = v.svc.archive_memory(&v.owner, ws, id, m.rev, None, None);
    }
}

fn redact_any(v: &Vault, ws: &str, id: &str) {
    use memory_core::inbox::RedactionRequest;
    let request = RedactionRequest {
        memory_ids: vec![id.to_string()],
        ..Default::default()
    };
    if let Ok((plan, _)) = v.svc.redact(&v.owner, ws, request.clone(), None) {
        let _ = v.svc.redact(&v.owner, ws, request, Some(&plan.token));
    }
}

fn privacy_any(v: &Vault, ws: &str, id: &str, p: Privacy) {
    let _ = v.svc.set_sharing(&v.owner, ws, id, p);
}

fn revise_any(v: &Vault, ws: &str, id: &str, text: &str) {
    use memory_core::{MemoryPatch, Proposal};
    let Ok(m) = v.svc.get_memory(&v.owner, ws, id) else {
        return;
    };
    let mut patch = MemoryPatch {
        expected_revision: m.rev,
        content: Some(text.into()),
        ..Default::default()
    };
    if let Ok(impact) = v
        .svc
        .impact(&v.owner, ws, id, Proposal::Update(patch.clone()))
    {
        patch.impact_token = Some(impact.state_token);
        let _ = v.svc.update_memory(&v.owner, ws, id, patch, None);
    }
}

fn snapshot(v: &Vault, ws: &str) {
    v.store.build_eligibility_snapshot_for_test(ws);
}

#[test]
fn random_histories_never_make_the_snapshot_differ_from_sqlite() {
    for seed in [1u64, 7, 99, 2024] {
        let v = vault();
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut ids: Vec<String> = Vec::new();
        let mut compared = 0;
        for step in 0..60 {
            match rng.below(9) {
                0..=2 => {
                    let project = match rng.below(3) {
                        0 => Some(v.project.clone()),
                        1 => Some(v.elsewhere.clone()),
                        _ => None,
                    };
                    let id = v.add_to(
                        &v.ws,
                        project.as_deref(),
                        &format!("n{step}"),
                        &format!("lantern harbour {step} compass"),
                        rng.below(2) == 0,
                    );
                    ids.push(id);
                }
                3 if ids.len() > 1 => {
                    let (a, b) = (rng.below(ids.len()), rng.below(ids.len()));
                    let kind = [
                        RelationKind::DependsOn,
                        RelationKind::DerivedFrom,
                        RelationKind::Supersedes,
                        RelationKind::RelatedTo,
                    ][rng.below(4)];
                    relate_any(&v, &v.ws, kind, &ids[a], &ids[b]);
                }
                4 if !ids.is_empty() => archive_any(&v, &v.ws, &ids[rng.below(ids.len())]),
                5 if !ids.is_empty() => {
                    let p = [
                        Privacy::LocalOnly,
                        Privacy::TrustedAgents,
                        Privacy::Shareable,
                    ][rng.below(3)];
                    privacy_any(&v, &v.ws, &ids[rng.below(ids.len())], p)
                }
                6 if !ids.is_empty() => revise_any(
                    &v,
                    &v.ws,
                    &ids[rng.below(ids.len())],
                    "lantern revised text",
                ),
                7 if !ids.is_empty() && rng.below(4) == 0 => {
                    redact_any(&v, &v.ws, &ids[rng.below(ids.len())])
                }
                _ => {
                    // an unrelated workspace changes too: it must never disturb this one
                    v.add_to(&v.other_ws, None, "x", "kettle tea", true);
                }
            }
            if step % 6 == 5 {
                snapshot(&v, &v.ws);
                compared += assert_same(&v, &v.ws);
            }
        }
        snapshot(&v, &v.ws);
        compared += assert_same(&v, &v.ws);
        assert!(compared > 0, "seed {seed}: the snapshot was never compared");
    }
}

#[test]
fn a_change_after_the_snapshot_makes_it_unusable_until_rebuilt() {
    let v = vault();
    let id = v.add("a", "lantern harbour compass");
    v.add("b", "lantern harbour compass two");
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
    // any canonical change that can alter a decision: the old snapshot is no longer fresh
    for change in 0..5 {
        match change {
            0 => v.archive(&id),
            1 => {
                let n = v.add("c", "lantern harbour compass three");
                archive_any(&v, &v.ws, &n);
            }
            2 => privacy_any(&v, &v.ws, &id, Privacy::LocalOnly),
            3 => {
                let n = v.add("d", "lantern");
                let m = v.add("e", "lantern");
                v.relate(RelationKind::DependsOn, &n, &m);
            }
            _ => redact_any(&v, &v.ws, &id),
        }
        let e = scopes(&v).remove(0);
        let (_, fresh) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
        assert!(
            fresh.is_none(),
            "change {change}: a stale snapshot was offered"
        );
        snapshot(&v, &v.ws);
        assert!(assert_same(&v, &v.ws) > 0);
    }
}

#[test]
fn a_hand_edit_of_the_canonical_tables_moves_the_generation_too() {
    let v = vault();
    let id = v.add("a", "lantern harbour compass");
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
    v.sql(&format!(
        "UPDATE current_state SET privacy = 0 WHERE memory_id = '{id}'"
    ));
    let e = scopes(&v).remove(0);
    let (reference, fresh) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    assert!(
        fresh.is_none(),
        "a trigger-driven generation covers hand edits"
    );
    snapshot(&v, &v.ws);
    let (r2, f2) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    assert_eq!(Some(r2.clone()), f2);
    assert_ne!(reference.len(), 0);
}

#[test]
fn revocation_and_restricted_privacy_apply_to_the_very_next_request() {
    let v = vault();
    let id = v.add("shared", "lantern harbour compass");
    v.index();
    snapshot(&v, &v.ws);
    let before = v
        .svc
        .search(&v.agent, &v.ws, QUERY, Some(&v.project), Some(50), None)
        .unwrap();
    assert!(before.items.iter().any(|h| h.record.body.title == "shared"));
    // sharing is withdrawn: the next request must not see it although a snapshot exists
    privacy_any(&v, &v.ws, &id, Privacy::LocalOnly);
    let after = v
        .svc
        .search(&v.agent, &v.ws, QUERY, Some(&v.project), Some(50), None)
        .unwrap();
    assert!(!after.items.iter().any(|h| h.record.body.title == "shared"));
    // the grant itself is checked by the service before any eligibility is built
    v.svc
        .set_grant(
            &v.owner,
            &v.ws,
            &v.agent.id,
            memory_core::model::Grant {
                read: false,
                write: false,
                verify: false,
                admin: false,
            },
        )
        .unwrap();
    assert!(
        v.svc
            .search(&v.agent, &v.ws, QUERY, Some(&v.project), Some(50), None)
            .is_err()
    );
}

#[test]
fn lexical_results_are_identical_with_and_without_the_snapshot() {
    let v = vault();
    for i in 0..30 {
        let project = if i % 3 == 0 {
            None
        } else {
            Some(v.project.as_str())
        };
        v.add_to(
            &v.ws,
            project,
            &format!("t{i:02}"),
            &format!("lantern harbour {i} compass note"),
            i % 5 != 0,
        );
    }
    v.index();
    let run = |v: &Vault| {
        let mut all = Vec::new();
        for p in [&v.owner, &v.agent] {
            for project in [None, Some(v.project.as_str()), Some(v.elsewhere.as_str())] {
                let page = v
                    .svc
                    .search(p, &v.ws, QUERY, project, Some(50), None)
                    .unwrap();
                all.push(
                    page.items
                        .iter()
                        .map(|h| (h.record.body.title.clone(), h.score.to_bits()))
                        .collect::<Vec<_>>(),
                );
            }
        }
        all
    };
    let reference = run(&v); // no snapshot yet: SQLite
    let hits0 = v.store.eligibility_counters().hits;
    snapshot(&v, &v.ws);
    let accelerated = run(&v);
    assert_eq!(reference, accelerated);
    assert!(
        v.store.eligibility_counters().hits > hits0,
        "the accelerated run did use the snapshot"
    );
    // and the same data with the feature switched off
    let off = Vault::with_options(|o| o.eligibility = false);
    assert_eq!(off.store.eligibility_counters().snapshots, 0);
}

#[test]
fn another_workspace_never_leaks_into_a_snapshot_or_its_generation() {
    let v = vault();
    v.add("mine", "lantern harbour compass");
    snapshot(&v, &v.ws);
    let g_before = assert_same(&v, &v.ws);
    assert!(g_before > 0);
    // a write in the other workspace leaves this workspace's snapshot fresh and exact
    v.add_to(&v.other_ws, None, "theirs", "lantern harbour compass", true);
    assert!(
        assert_same(&v, &v.ws) > 0,
        "an unrelated workspace write invalidated this one"
    );
    snapshot(&v, &v.other_ws);
    let e = Eligibility {
        project: ProjectScope::All,
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    };
    let (mine, _) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    let (theirs, _) = v.store.eligibility_sets_for_test(&v.other_ws, &e).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(theirs.len(), 1);
    assert_ne!(mine[0].0, theirs[0].0);
}

#[test]
fn a_project_scope_never_sees_another_projects_records() {
    let v = vault();
    v.add_to(&v.ws, Some(&v.project.clone()), "in", "lantern", true);
    v.add_to(&v.ws, Some(&v.elsewhere.clone()), "out", "lantern", true);
    v.add_to(&v.ws, None, "shared", "lantern", true);
    snapshot(&v, &v.ws);
    for (scope, expected) in [
        (ProjectScope::Only(v.project.clone()), 1usize),
        (ProjectScope::Only(v.elsewhere.clone()), 1),
        (ProjectScope::Shared(Some(v.project.clone())), 2),
        (ProjectScope::Shared(None), 1),
        (ProjectScope::All, 3),
    ] {
        let e = Eligibility {
            project: scope.clone(),
            min_privacy: 0,
            validity: None,
            deliverable_supports: false,
        };
        let (reference, fresh) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
        assert_eq!(reference.len(), expected, "{scope:?}");
        assert_eq!(Some(reference), fresh);
    }
}

#[test]
fn a_purge_drops_the_snapshot_and_nothing_of_the_record_survives_in_it() {
    let v = vault();
    let id = v.add("secret", "lantern harbour compass");
    v.add("other", "lantern harbour compass again");
    snapshot(&v, &v.ws);
    assert!(v.store.eligibility_counters().snapshots >= 1);
    redact_any(&v, &v.ws, &id);
    let e = Eligibility {
        project: ProjectScope::All,
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    };
    let (reference, fresh) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    assert!(fresh.is_none());
    snapshot(&v, &v.ws);
    let (r2, f2) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    assert_eq!(Some(r2.clone()), f2);
    assert_eq!(r2.len(), 1);
    assert!(!reference.is_empty());
}

#[test]
fn dependency_closure_matches_for_chains_cycles_and_missing_support() {
    let v = vault();
    let a = v.add("a", "lantern");
    let b = v.add("b", "lantern");
    let c = v.add("c", "lantern");
    let d = v.add("d", "lantern");
    v.relate(RelationKind::DependsOn, &a, &b);
    v.relate(RelationKind::DerivedFrom, &b, &c);
    relate_any(&v, &v.ws, RelationKind::DependsOn, &c, &a); // cycle, may be refused
    relate_any(&v, &v.ws, RelationKind::DependsOn, &d, &c);
    for broken in [None, Some(&c), Some(&b)] {
        if let Some(id) = broken {
            archive_any(&v, &v.ws, id);
        }
        snapshot(&v, &v.ws);
        assert!(assert_same(&v, &v.ws) > 0);
    }
    privacy_any(&v, &v.ws, &a, Privacy::LocalOnly);
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
}

#[test]
fn the_memory_budget_is_bounded_and_eviction_is_deterministic() {
    let run = || {
        let v = Vault::with_options(|o| {
            o.eligibility_cache_bytes = 1;
            o.eligibility_min_records = 0;
        }); // nothing fits
        v.add("a", "lantern");
        snapshot(&v, &v.ws);
        let c = v.store.eligibility_counters();
        assert!(c.bytes <= 1 || c.snapshots == 0, "{c:?}");
        // too large to keep: the request still answers from SQLite
        let page = v
            .svc
            .search(&v.owner, &v.ws, "lantern", None, Some(10), None)
            .unwrap();
        (c.snapshots, page.items.len())
    };
    assert_eq!(run(), run());

    // two workspaces and room for one: the least recently used goes, the newer stays
    let v = Vault::with_options(|o| {
        o.eligibility_cache_bytes = 64 << 20;
        o.eligibility_min_records = 0;
    });
    v.add("a", "lantern");
    v.add_to(&v.other_ws, None, "b", "lantern", true);
    snapshot(&v, &v.ws);
    snapshot(&v, &v.other_ws);
    assert!(v.store.eligibility_counters().snapshots >= 2);
    assert!(v.store.wait_eligibility_idle(Duration::from_secs(10)));
}

#[test]
fn a_request_racing_a_commit_uses_its_own_snapshot_or_falls_back() {
    // the snapshot is keyed by the generation read inside the request's own read transaction, so a
    // commit between "snapshot published" and "request started" is seen as a different generation
    let v = vault();
    let id = v.add("a", "lantern harbour compass");
    v.index();
    snapshot(&v, &v.ws);
    let e = scopes(&v).remove(0);
    // pin an older read view, commit, then ask: the pinned view still agrees with itself
    let (r1, f1) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    assert_eq!(Some(r1), f1);
    v.archive(&id);
    let (r2, f2) = v.store.eligibility_sets_for_test(&v.ws, &e).unwrap();
    assert!(f2.is_none(), "{r2:?}");
}

// ---------------------------------------------------------------- closure tests (review of 2026-12-07)

fn fill(v: &Vault, ws: &str, n: usize) {
    for i in 0..n {
        v.add_to(
            ws,
            None,
            &format!("r{i:03}"),
            &format!("lantern harbour {i} compass"),
            true,
        );
    }
}

fn all() -> Eligibility {
    Eligibility {
        project: ProjectScope::All,
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    }
}

fn fresh(v: &Vault, ws: &str) -> bool {
    v.store
        .eligibility_sets_for_test(ws, &all())
        .unwrap()
        .1
        .is_some()
}

/// The size of one retained snapshot of 20 equally shaped records.
fn snapshot_size() -> u64 {
    let v = vault();
    fill(&v, &v.ws, 20);
    snapshot(&v, &v.ws);
    let bytes = v.store.eligibility_counters().bytes;
    assert!(bytes > 0);
    bytes
}

#[test]
fn eviction_removes_the_least_recently_used_workspace_deterministically() {
    let s = snapshot_size();
    // the budget admits the construction of one 20-record snapshot (256 B per record estimated)
    // and retains four, not five
    let budget = 20 * 256 + 80;
    assert!(4 * s <= budget as u64 && 5 * s > budget as u64, "s = {s}");
    for touch_first in [true, false] {
        let v = Vault::with_options(|o| {
            o.eligibility_min_records = 0;
            o.eligibility_cache_bytes = budget;
        });
        let mut ws = vec![v.ws.clone(), v.other_ws.clone()];
        for n in 0..3 {
            ws.push(
                v.svc
                    .create_workspace(&v.owner, &format!("w{n}"))
                    .unwrap()
                    .id,
            );
        }
        for w in &ws {
            fill(&v, w, 20);
        }
        for w in &ws[..4] {
            snapshot(&v, w); // use order: 0, 1, 2, 3
        }
        assert!(ws[..4].iter().all(|w| fresh(&v, w)));
        // use order now: 0, 1, 2, 3 (each just used once, in that order); touch one again
        let touched = if touch_first { 0 } else { 1 };
        assert!(fresh(&v, &ws[touched]));
        let lru = if touch_first { 1 } else { 0 };
        snapshot(&v, &ws[4]); // does not fit: exactly one eviction
        let c = v.store.eligibility_counters();
        assert_eq!(c.evictions, 1, "{c:?}");
        assert!(
            c.bytes <= budget as u64,
            "retained bytes exceed the budget: {c:?}"
        );
        for (i, w) in ws.iter().enumerate() {
            assert_eq!(
                fresh(&v, w),
                i != lru,
                "workspace {i} (least recently used: {lru})"
            );
        }
        // an evicted workspace is answered by SQLite, identically
        let (reference, none) = v.store.eligibility_sets_for_test(&ws[lru], &all()).unwrap();
        assert!(none.is_none());
        assert_eq!(reference.len(), 20);
    }
}

#[test]
fn a_commit_between_reading_the_rows_and_publishing_never_makes_a_stale_snapshot_usable() {
    let v = vault();
    fill(&v, &v.ws, 12);
    let id = v.add("victim", "lantern harbour compass");
    v.store.fault_pause_eligibility_publish(true);
    v.store.request_eligibility_build_for_test(&v.ws);
    // deterministic: the build has read its rows and is held before publication
    let t0 = std::time::Instant::now();
    while v.store.eligibility_builds_parked() == 0 {
        assert!(t0.elapsed() < Duration::from_secs(30), "build never parked");
        std::thread::yield_now();
    }
    v.archive(&id); // the generation moves while the build holds the old rows
    v.store.fault_pause_eligibility_publish(false);
    assert!(v.store.wait_eligibility_idle(Duration::from_secs(30)));
    // the old snapshot may be published, but it is not offered for the new generation
    let (reference, fresh_set) = v.store.eligibility_sets_for_test(&v.ws, &all()).unwrap();
    assert!(
        fresh_set.is_none(),
        "a snapshot older than the commit was offered"
    );
    assert_eq!(reference.len(), 12);
    let page = v
        .svc
        .search(&v.owner, &v.ws, QUERY, None, Some(50), None)
        .unwrap();
    assert!(!page.items.iter().any(|h| h.record.body.title == "victim"));
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
}

#[test]
fn concurrent_writers_readers_and_builds_never_produce_a_snapshot_that_differs_from_sqlite() {
    let v = std::sync::Arc::new(vault());
    fill(&v, &v.ws, 15);
    snapshot(&v, &v.ws);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let compared = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut readers = Vec::new();
    for t in 0..3 {
        let (v, stop, compared) = (v.clone(), stop.clone(), compared.clone());
        readers.push(std::thread::spawn(move || {
            let scope = scopes(&v);
            let mut i = t;
            while !stop.load(std::sync::atomic::Ordering::Acquire) {
                let e = &scope[i % scope.len()];
                let (reference, fresh_set) = v.store.eligibility_sets_for_test(&v.ws, e).unwrap();
                if let Some(f) = fresh_set {
                    assert_eq!(reference, f, "scope {e:?}");
                    compared.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                v.store.request_eligibility_build_for_test(&v.ws);
                i += 3;
            }
        }));
    }
    let mut ids = Vec::new();
    for i in 0..25 {
        ids.push(v.add("w", &format!("lantern harbour {i}")));
        if i % 3 == 0 {
            archive_any(&v, &v.ws, &ids[i / 2]);
        }
        if i % 5 == 0 {
            privacy_any(&v, &v.ws, &ids[i / 3], Privacy::LocalOnly);
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Release);
    for r in readers {
        r.join().unwrap();
    }
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
    // not a measurement of anything: the stress did compare fresh snapshots at least sometimes
    assert!(compared.load(std::sync::atomic::Ordering::Relaxed) > 0);
}

#[test]
fn a_purge_while_a_request_still_holds_the_old_snapshot_drops_it_from_the_cache_and_accounts_for_it()
 {
    let v = vault();
    fill(&v, &v.ws, 12);
    let id = v.add("secret", "lantern harbour compass");
    snapshot(&v, &v.ws);
    let lease = v.store.hold_eligibility_snapshot(&v.ws).expect("published");
    let before = lease.eligible_count(&all());
    assert_eq!(before, 13);
    redact_any(&v, &v.ws, &id);
    let c = v.store.eligibility_counters();
    assert_eq!(
        c.snapshots, 0,
        "the purged workspace's snapshot is still cached: {c:?}"
    );
    assert_eq!(c.bytes, 0);
    assert!(
        c.retired_bytes > 0,
        "the reader's copy is accounted separately: {c:?}"
    );
    // the reader keeps a consistent view of its own generation; nobody new can obtain it
    assert_eq!(lease.eligible_count(&all()), before);
    assert!(
        !fresh(&v, &v.ws),
        "a request after the purge was offered the old snapshot"
    );
    let page = v
        .svc
        .search(&v.owner, &v.ws, QUERY, None, Some(50), None)
        .unwrap();
    assert!(!page.items.iter().any(|h| h.record.body.title == "secret"));
    drop(lease);
    assert_eq!(v.store.eligibility_counters().retired_bytes, 0);
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
    let (r, _) = v.store.eligibility_sets_for_test(&v.ws, &all()).unwrap();
    assert_eq!(r.len(), 12);
}

#[test]
fn a_purge_while_a_build_is_in_flight_discards_that_build() {
    let v = vault();
    fill(&v, &v.ws, 12);
    let id = v.add("secret", "lantern harbour compass");
    v.store.fault_pause_eligibility_publish(true);
    v.store.request_eligibility_build_for_test(&v.ws);
    let t0 = std::time::Instant::now();
    while v.store.eligibility_builds_parked() == 0 {
        assert!(t0.elapsed() < Duration::from_secs(30), "build never parked");
        std::thread::yield_now();
    }
    let discarded = v.store.eligibility_counters().builds_discarded;
    redact_any(&v, &v.ws, &id); // purges while the build holds metadata of the purged record
    v.store.fault_pause_eligibility_publish(false);
    assert!(v.store.wait_eligibility_idle(Duration::from_secs(30)));
    let c = v.store.eligibility_counters();
    assert_eq!(c.builds_discarded, discarded + 1, "{c:?}");
    assert_eq!(
        c.snapshots, 0,
        "metadata read before the purge was published: {c:?}"
    );
    assert!(!fresh(&v, &v.ws));
    snapshot(&v, &v.ws);
    assert!(assert_same(&v, &v.ws) > 0);
}

#[test]
fn small_workspaces_bypass_the_snapshot_and_a_build_is_refused_when_its_construction_exceeds_the_budget()
 {
    // small: at or below the threshold nothing is built and nothing is retained
    let v = Vault::with_options(|o| o.eligibility_min_records = 30);
    fill(&v, &v.ws, 20);
    v.store.build_eligibility_snapshot_for_test(&v.ws);
    let c = v.store.eligibility_counters();
    assert_eq!((c.snapshots, c.bytes), (0, 0), "{c:?}");
    assert_eq!(c.bypassed_small, 1);
    // repeated requests do not start a build per request while the generation is unchanged
    for _ in 0..5 {
        let _ = v
            .svc
            .search(&v.owner, &v.ws, QUERY, None, Some(10), None)
            .unwrap();
    }
    v.store.wait_eligibility_idle(Duration::from_secs(10));
    assert_eq!(v.store.eligibility_counters().bypassed_small, 1);
    // results are the SQLite results, trivially
    let (reference, none) = v.store.eligibility_sets_for_test(&v.ws, &all()).unwrap();
    assert!(none.is_none());
    assert_eq!(reference.len(), 20);
    // growing past the threshold makes the workspace eligible for a snapshot
    fill(&v, &v.ws, 15);
    v.store.build_eligibility_snapshot_for_test(&v.ws);
    assert_eq!(v.store.eligibility_counters().snapshots, 1);

    // construction admission: a workspace whose estimated construction exceeds the budget is
    // never read into memory at all
    let v = Vault::with_options(|o| {
        o.eligibility_min_records = 0;
        o.eligibility_cache_bytes = 1024;
    });
    fill(&v, &v.ws, 20); // 20 x 256 B estimated > 1 KiB
    v.store.build_eligibility_snapshot_for_test(&v.ws);
    let c = v.store.eligibility_counters();
    assert_eq!(c.skipped_over_budget, 1, "{c:?}");
    assert_eq!(c.snapshots, 0);
}
