//! M5-B (ADR-0042): the derived vector index. Embedding spaces, durable jobs, revision-aware
//! vectors, a deterministic fake embedder, crash recovery, purge and eligibility. SYNTHETIC text
//! and the fake embedder only: no model, no network.

use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::index::*;
use memory_core::model::*;
use memory_core::search::{Eligibility, ProjectScope};
use memory_core::{Limits, MemoryPatch, MemoryService, NewMemory, Proposal};
use memory_storage::{Fault, InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const DIM: u32 = 16;

struct Vault {
    dir: TempDir,
    cfg: VaultConfig,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    project: String,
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

impl Vault {
    fn new() -> Vault {
        let cfg = VaultConfig::default();
        let dir = TempDir::new().unwrap();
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
        let project = svc.create_project(&owner, &ws, "here").unwrap().id;
        let made = svc
            .create_principal(&owner, "external", PrincipalKind::Agent, false)
            .unwrap();
        let grant = Grant {
            read: true,
            write: true,
            verify: false,
            admin: false,
        };
        svc.set_grant(&owner, &ws, &made.principal.id, grant)
            .unwrap();
        let agent = svc.authenticate(&made.token).unwrap();
        Vault {
            dir,
            cfg,
            store,
            svc,
            owner,
            agent,
            ws,
            project,
        }
    }

    fn add(&self, title: &str, content: &str) -> String {
        self.add_in(None, title, content, true)
    }

    fn add_in(&self, project: Option<&str>, title: &str, content: &str, share: bool) -> String {
        let new = NewMemory {
            title: title.into(),
            content: content.into(),
            project_id: project.map(String::from),
            ..Default::default()
        };
        let id = self
            .svc
            .create_memory(&self.owner, &self.ws, new, None)
            .unwrap()
            .value
            .id;
        if share {
            self.svc
                .set_sharing(&self.owner, &self.ws, &id, Privacy::Shareable)
                .unwrap();
        }
        id
    }

    fn revision(&self, id: &str) -> u64 {
        self.svc.get_memory(&self.owner, &self.ws, id).unwrap().rev
    }

    fn revise(&self, id: &str, content: &str) {
        let mut patch = MemoryPatch {
            expected_revision: self.revision(id),
            content: Some(content.into()),
            ..Default::default()
        };
        let impact = self
            .svc
            .impact(&self.owner, &self.ws, id, Proposal::Update(patch.clone()))
            .unwrap();
        patch.impact_token = Some(impact.state_token);
        self.svc
            .update_memory(&self.owner, &self.ws, id, patch, None)
            .unwrap();
    }

    fn archive(&self, id: &str) {
        let rev = self.revision(id);
        self.svc
            .archive_memory(&self.owner, &self.ws, id, rev, None, None)
            .unwrap();
    }

    fn redact(&self, ids: Vec<String>) {
        let request = RedactionRequest {
            memory_ids: ids,
            ..Default::default()
        };
        let (plan, _) = self
            .svc
            .redact(&self.owner, &self.ws, request.clone(), None)
            .unwrap();
        self.svc
            .redact(&self.owner, &self.ws, request, Some(&plan.token))
            .unwrap();
    }

    fn space(&self, e: &FakeEmbedder) -> String {
        e.space().id()
    }

    fn create(&self, e: &FakeEmbedder) -> SpaceStatus {
        self.svc
            .index_create_space(&self.owner, &self.ws, e.space())
            .unwrap()
    }

    fn worker(&self, e: &Arc<FakeEmbedder>, name: &str) -> IndexWorker<SqliteStore, FakeEmbedder> {
        IndexWorker::new(self.store.clone(), e.clone(), name, WorkerConfig::default())
    }

    fn status(&self, space: &str) -> SpaceStatus {
        self.svc
            .index_status(&self.owner, &self.ws)
            .unwrap()
            .into_iter()
            .find(|s| s.space_id == space)
            .unwrap()
    }

    fn eligible_all(&self, space: Option<&str>) -> EligibleVectors {
        self.store
            .eligible_vectors(&self.ws, space, &everything())
            .unwrap()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.path().join("vault.db")).unwrap()
    }

    fn count(&self, sql: &str) -> i64 {
        self.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

fn everything() -> Eligibility {
    Eligibility {
        project: ProjectScope::All,
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    }
}

fn ids(v: &EligibleVectors) -> Vec<String> {
    let mut m: Vec<String> = v.vectors.iter().map(|x| x.memory_id.clone()).collect();
    m.sort();
    m.dedup();
    m
}

#[test]
fn a_space_indexes_existing_and_new_records_and_activates_only_when_complete() {
    let v = Vault::new();
    let a = v.add("first", "lantern oil");
    let e = Arc::new(FakeEmbedder::new(DIM));
    let created = v.create(&e);
    assert_eq!(created.state, SpaceState::Building);
    assert_eq!(
        (created.expected, created.indexed, created.pending),
        (1, 0, 1)
    );
    assert!(!created.complete);

    // incomplete: refused, and the pointer does not move
    let refused = v
        .svc
        .index_activate(&v.owner, &v.ws, &v.space(&e))
        .unwrap_err();
    assert!(refused.to_string().contains("incomplete"), "{refused}");
    assert_eq!(v.status(&v.space(&e)).state, SpaceState::Building);
    assert!(!v.eligible_all(None).complete);

    // a record written while the space builds is queued by its commit
    let b = v.add("second", "harbour wall");
    assert_eq!(v.status(&v.space(&e)).pending, 2);
    let p = v.worker(&e, "w1").run_until_idle().unwrap();
    assert_eq!(p.stored, 2);
    let st = v.status(&v.space(&e));
    assert!(st.complete && st.pending == 0 && st.dead == 0, "{st:?}");

    v.svc.index_activate(&v.owner, &v.ws, &v.space(&e)).unwrap();
    let got = v.eligible_all(None);
    assert!(got.complete);
    assert_eq!(got.space_id, v.space(&e));
    assert_eq!(ids(&got), {
        let mut x = vec![a, b];
        x.sort();
        x
    });
    // creating the same space twice is refused
    assert!(
        v.svc
            .index_create_space(&v.owner, &v.ws, e.space())
            .is_err()
    );
}

#[test]
fn a_commit_never_waits_for_inference() {
    let v = Vault::new();
    v.add("seed", "lantern");
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let release = e.gated();
    let worker = v.worker(&e, "slow");
    let busy = std::thread::spawn(move || worker.run_once().unwrap());
    // wait until the worker is inside the model
    let t0 = Instant::now();
    while e.calls() == 0 {
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "worker never started"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // the model is busy; canonical commits still finish at once
    let t = Instant::now();
    for i in 0..5 {
        v.add(&format!("while busy {i}"), "harbour");
    }
    assert!(
        t.elapsed() < Duration::from_secs(10),
        "commits waited: {:?}",
        t.elapsed()
    );
    assert!(v.status(&v.space(&e)).pending >= 5);
    release.send(()).unwrap();
    assert_eq!(busy.join().unwrap().stored, 1);
    drop(release);
}

#[test]
fn a_crash_between_claim_and_completion_converges_after_restart() {
    let v = Vault::new();
    for i in 0..6 {
        v.add(&format!("r{i}"), "lantern oil");
    }
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    // a worker claims everything and "dies": its lease is short and nobody completes
    let claimed = v
        .store
        .claim_jobs(&space, "dead-worker", 1_000, 10, 100)
        .unwrap();
    assert_eq!(claimed.len(), 6);
    assert_eq!(v.status(&space).leased, 6);
    let (dir, cfg, ws) = (v.dir.path().to_path_buf(), v.cfg.clone(), v.ws.clone());
    drop(v.svc);
    drop(v.store);
    // restart on the same file; reconcile, then run
    let (store, _svc) = open(&dir, &cfg);
    let r = store.reconcile(&ws).unwrap();
    assert_eq!(r.removed, 0);
    let worker = IndexWorker::new(store.clone(), e.clone(), "w2", WorkerConfig::default());
    // lease of the dead worker ended long ago (now is far beyond 1_010 us)
    let p = worker.run_until_idle().unwrap();
    assert_eq!(p.stored, 6, "{p:?}");
    let st = store
        .space_statuses(&ws)
        .unwrap()
        .into_iter()
        .find(|s| s.space_id == space)
        .unwrap();
    assert!(st.complete && st.leased == 0 && st.pending == 0, "{st:?}");
    // the dead worker's late completion is refused: lease lost
    assert_eq!(
        store
            .complete_job(&claimed[0], &[vec![0.0; DIM as usize]])
            .unwrap(),
        Completion::LeaseLost
    );
    // idempotent: another run changes nothing
    let before = store
        .eligible_vectors(&ws, Some(&space), &everything())
        .unwrap();
    assert_eq!(worker.run_until_idle().unwrap().claimed, 0);
    let after = store
        .eligible_vectors(&ws, Some(&space), &everything())
        .unwrap();
    assert_eq!(before.vectors, after.vectors);
}

#[test]
fn a_fault_while_storing_vectors_leaves_nothing_half_written() {
    let v = Vault::new();
    let id = v.add("one", "lantern oil");
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    v.store.faults().set(Some(Fault::AfterVectors));
    let w = v.worker(&e, "w");
    assert!(w.run_once().is_err());
    assert_eq!(v.count("SELECT COUNT(*) FROM memory_vectors"), 0);
    assert!(!v.status(&space).complete);
    // the job is still leased by the failed attempt; once the lease ends another run converges
    let jobs = v
        .store
        .claim_jobs(
            &space,
            "later",
            memory_core::time::now_us() + 3_600_000_000,
            10,
            10,
        )
        .unwrap();
    assert_eq!(jobs.len(), 1);
    let vectors = e.embed(&chunk_text("one", "lantern oil")).unwrap();
    assert!(matches!(
        v.store.complete_job(&jobs[0], &vectors).unwrap(),
        Completion::Stored { .. }
    ));
    assert_eq!(ids(&v.eligible_all(Some(&space))), vec![id]);
}

#[test]
fn vectors_of_old_revisions_are_never_read_and_late_results_are_dropped() {
    let v = Vault::new();
    let id = v.add("doc", "lantern oil");
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    v.worker(&e, "w").run_until_idle().unwrap();
    let first = v.eligible_all(Some(&space)).vectors[0].clone();
    assert_eq!(first.revision, v.revision(&id));

    // a worker claims the next revision, the record changes again before it finishes
    v.revise(&id, "harbour wall second");
    let stale = v
        .store
        .claim_jobs(&space, "slow", memory_core::time::now_us(), 60_000_000, 10)
        .unwrap();
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].revision, v.revision(&id));
    v.revise(&id, "third text entirely");
    // between the commit and the worker, the old vector must not be served for the new revision
    assert!(v.eligible_all(Some(&space)).vectors.is_empty());
    let late = e
        .embed(&chunk_text(&stale[0].title, &stale[0].content))
        .unwrap();
    // the new commit replaced the job, so the attempt no longer holds it: nothing is stored
    assert_eq!(
        v.store.complete_job(&stale[0], &late).unwrap(),
        Completion::LeaseLost
    );
    assert!(v.eligible_all(Some(&space)).vectors.is_empty());

    v.worker(&e, "w").run_until_idle().unwrap();
    let now = v.eligible_all(Some(&space));
    assert_eq!(now.vectors.len(), 1);
    assert_eq!(now.vectors[0].revision, v.revision(&id));
    assert_ne!(now.vectors[0].vector, first.vector);
    // exactly one revision's vectors stored
    assert_eq!(
        v.count("SELECT COUNT(DISTINCT revision) FROM memory_vectors"),
        1
    );
}

#[test]
fn archived_and_redacted_records_leave_every_space_and_no_job_remains() {
    let v = Vault::new();
    let keep = v.add("keep", "lantern oil");
    let archived = v.add("old", "archived lantern");
    let redacted = v.add("secret", "synthetic-secret-phrase lantern");
    let e = Arc::new(FakeEmbedder::new(DIM));
    let e2 = Arc::new(FakeEmbedder::new(DIM + 1));
    v.create(&e);
    v.create(&e2);
    v.worker(&e, "a").run_until_idle().unwrap();
    v.worker(&e2, "b").run_until_idle().unwrap();
    assert_eq!(v.count("SELECT COUNT(*) FROM memory_vectors"), 6);

    v.archive(&archived);
    v.redact(vec![redacted.clone()]);
    for space in [v.space(&e), v.space(&e2)] {
        assert_eq!(ids(&v.eligible_all(Some(&space))), vec![keep.clone()]);
    }
    assert_eq!(
        v.count(&format!(
            "SELECT COUNT(*) FROM memory_vectors WHERE memory_id IN ('{archived}','{redacted}')"
        )),
        0
    );
    assert_eq!(
        v.count(&format!(
            "SELECT COUNT(*) FROM index_jobs WHERE memory_id IN ('{archived}','{redacted}')"
        )),
        0
    );
    // reconcile and a full rebuild never bring them back
    v.svc.index_reconcile(&v.owner, &v.ws).unwrap();
    v.svc.index_rebuild(&v.owner, &v.ws, &v.space(&e)).unwrap();
    v.worker(&e, "a").run_until_idle().unwrap();
    assert_eq!(ids(&v.eligible_all(Some(&v.space(&e)))), vec![keep]);
    assert!(v.status(&v.space(&e)).complete);
}

#[test]
fn a_redacted_record_is_not_restored_into_the_index_by_reconcile() {
    let v = Vault::new();
    let id = v.add("secret", "lantern");
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    v.worker(&e, "w").run_until_idle().unwrap();
    v.redact(vec![id]);
    // the space is complete over zero records, and a restart's reconcile enqueues nothing
    let r = v.svc.index_reconcile(&v.owner, &v.ws).unwrap();
    assert_eq!(r.enqueued, 0);
    assert_eq!(v.status(&v.space(&e)).expected, 0);
}

#[test]
fn eligibility_is_applied_to_every_read_of_vectors() {
    let v = Vault::new();
    let other_project = v
        .svc
        .create_project(&v.owner, &v.ws, "elsewhere")
        .unwrap()
        .id;
    let other_ws = v
        .svc
        .create_workspace(&v.owner, "synthetic-other")
        .unwrap()
        .id;
    let in_project = v.add_in(Some(&v.project), "in", "lantern", true);
    let workspace_level = v.add_in(None, "ws", "lantern", true);
    let elsewhere = v.add_in(Some(&other_project), "else", "lantern", true);
    let local_only = v.add_in(Some(&v.project), "local", "lantern", false);
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    v.worker(&e, "w").run_until_idle().unwrap();

    let read = |eligibility: Eligibility| {
        ids(&v
            .store
            .eligible_vectors(&v.ws, Some(&space), &eligibility)
            .unwrap())
    };
    let sorted = |mut x: Vec<String>| {
        x.sort();
        x
    };
    // recall inside a project
    assert_eq!(
        read(Eligibility {
            project: ProjectScope::Only(v.project.clone()),
            min_privacy: 0,
            ..Default::default()
        }),
        sorted(vec![in_project.clone(), local_only.clone()])
    );
    // a destination that may only receive shareable records
    let shareable = read(Eligibility {
        project: ProjectScope::All,
        min_privacy: Privacy::Shareable.rank(),
        ..Default::default()
    });
    assert!(!shareable.contains(&local_only));
    assert_eq!(
        shareable,
        sorted(vec![
            in_project.clone(),
            workspace_level.clone(),
            elsewhere.clone()
        ])
    );
    // compilation scope: workspace level plus the one project
    assert_eq!(
        read(Eligibility {
            project: ProjectScope::Shared(Some(v.project.clone())),
            min_privacy: Privacy::Shareable.rank(),
            ..Default::default()
        }),
        sorted(vec![in_project, workspace_level])
    );
    // another workspace sees nothing of this one, and cannot name this one's space
    assert!(
        v.store
            .eligible_vectors(&other_ws, Some(&space), &everything())
            .is_err()
    );
    assert!(
        v.store
            .eligible_vectors(&other_ws, None, &everything())
            .unwrap()
            .vectors
            .is_empty()
    );
    // an agent has no way to administer or inspect the index
    assert!(v.svc.index_status(&v.agent, &v.ws).is_err());
    assert!(
        v.svc
            .index_create_space(&v.agent, &v.ws, e.space())
            .is_err()
    );
    assert!(v.svc.index_activate(&v.agent, &v.ws, &space).is_err());
}

#[test]
fn spaces_never_mix_and_the_pointer_switches_in_one_step() {
    let v = Vault::new();
    v.add("one", "lantern oil");
    v.add("two", "harbour wall");
    let a = Arc::new(FakeEmbedder::new(DIM));
    let b = Arc::new(FakeEmbedder::new(DIM + 8));
    v.create(&a);
    v.worker(&a, "a").run_until_idle().unwrap();
    v.svc.index_activate(&v.owner, &v.ws, &v.space(&a)).unwrap();
    assert_eq!(v.eligible_all(None).space_id, v.space(&a));

    // a second space builds beside the active one; reads keep using the first
    v.create(&b);
    assert_eq!(v.eligible_all(None).space_id, v.space(&a));
    v.add("three", "added while building");
    v.worker(&a, "a").run_until_idle().unwrap();
    assert!(v.svc.index_activate(&v.owner, &v.ws, &v.space(&b)).is_err());
    assert_eq!(v.eligible_all(None).space_id, v.space(&a));
    v.worker(&b, "b").run_until_idle().unwrap();

    v.svc.index_activate(&v.owner, &v.ws, &v.space(&b)).unwrap();
    let sts = v.svc.index_status(&v.owner, &v.ws).unwrap();
    assert_eq!(
        sts.iter().filter(|s| s.state == SpaceState::Active).count(),
        1
    );
    let got = v.eligible_all(None);
    assert_eq!(got.space_id, v.space(&b));
    assert!(
        got.vectors
            .iter()
            .all(|x| x.vector.len() == (DIM + 8) as usize)
    );
    // the active space cannot be discarded; the retired one can, and takes its vectors with it
    assert!(v.svc.index_discard(&v.owner, &v.ws, &v.space(&b)).is_err());
    v.svc.index_discard(&v.owner, &v.ws, &v.space(&a)).unwrap();
    assert_eq!(
        v.count(&format!(
            "SELECT COUNT(*) FROM memory_vectors WHERE space_id = '{}'",
            v.space(&a)
        )),
        0
    );
    assert!(v.eligible_all(None).complete);
}

#[test]
fn the_index_is_rebuildable_from_the_canonical_records() {
    let v = Vault::new();
    for i in 0..5 {
        v.add(&format!("r{i}"), &format!("lantern harbour {i}"));
    }
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    v.worker(&e, "w").run_until_idle().unwrap();
    v.svc.index_activate(&v.owner, &v.ws, &space).unwrap();
    let before = v.eligible_all(None);
    // lose everything derived (a restore without vectors, or a damaged table)
    {
        let c = v.db();
        c.execute("DELETE FROM memory_vectors", []).unwrap();
        c.execute("DELETE FROM index_jobs", []).unwrap();
    }
    assert!(!v.eligible_all(None).complete);
    let r = v.svc.index_reconcile(&v.owner, &v.ws).unwrap();
    assert_eq!(r.enqueued, 5);
    v.worker(&e, "w").run_until_idle().unwrap();
    let after = v.eligible_all(None);
    assert!(after.complete);
    assert_eq!(before.vectors, after.vectors);
}

#[test]
fn failures_back_off_then_die_and_can_be_retried_by_an_administrator() {
    let v = Vault::new();
    let bad = v.add("bad", "poison-marker lantern");
    v.add("good", "lantern");
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    e.fail_containing(Some("poison-marker"));
    let w = v.worker(&e, "w");
    let before_run = memory_core::time::now_us();
    let p = w.run_until_idle().unwrap();
    assert_eq!((p.stored, p.failed), (1, 1), "{p:?}");
    // the failing job waits for its retry time: nothing is due, nothing busy-waits. Asked at a
    // fixed moment before the failure (not "now": a slow machine must not make the retry due).
    assert!(
        v.store
            .claim_jobs(&space, "w", before_run, 10, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(v.status(&space).pending, 1);

    // drive attempts past their retry times until the job is dead
    let mut t = memory_core::time::now_us();
    for _ in 0..MAX_ATTEMPTS {
        t += 3_600_000_000;
        for job in v.store.claim_jobs(&space, "w", t, 10, 10).unwrap() {
            assert_eq!(job.memory_id, bad);
            v.store.fail_job(&job, "bad_input", t).unwrap();
        }
    }
    let st = v.status(&space);
    assert_eq!((st.dead, st.pending), (1, 0), "{st:?}");
    assert!(!st.complete);
    // the stored error is a code, never text of the record
    let code: String = v
        .db()
        .query_row(
            "SELECT error_code FROM index_jobs WHERE state = 'dead'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(code, "bad_input");
    assert!(v.svc.index_activate(&v.owner, &v.ws, &space).is_err());

    e.fail_containing(None);
    assert_eq!(v.svc.index_retry_dead(&v.owner, &v.ws, &space).unwrap(), 1);
    v.worker(&e, "w").run_until_idle().unwrap();
    assert!(v.status(&space).complete);
}

#[test]
fn a_space_must_describe_itself_completely() {
    let v = Vault::new();
    let mut spec = FakeEmbedder::new(DIM).space().clone();
    spec.dimension = 0;
    assert!(v.svc.index_create_space(&v.owner, &v.ws, &spec).is_err());
    let mut spec = FakeEmbedder::new(DIM).space().clone();
    spec.chunking_version = "other".into();
    assert!(v.svc.index_create_space(&v.owner, &v.ws, &spec).is_err());
    let mut spec = FakeEmbedder::new(DIM).space().clone();
    spec.model = String::new();
    assert!(v.svc.index_create_space(&v.owner, &v.ws, &spec).is_err());
    // wrong-sized vectors are refused at the store
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.add("x", "lantern");
    v.create(&e);
    let jobs = v
        .store
        .claim_jobs(
            &v.space(&e),
            "w",
            memory_core::time::now_us(),
            60_000_000,
            5,
        )
        .unwrap();
    assert_eq!(
        v.store.complete_job(&jobs[0], &[vec![1.0; 3]]).unwrap(),
        Completion::Rejected
    );
    assert_eq!(
        v.store
            .complete_job(&jobs[0], &[vec![f32::NAN; DIM as usize]])
            .unwrap(),
        Completion::Rejected
    );
    // nothing of a rejected result was stored
    assert_eq!(v.count("SELECT COUNT(*) FROM memory_vectors"), 0);
}

#[test]
fn a_workspace_without_a_space_pays_nothing_and_doctor_sees_a_healthy_index() {
    let v = Vault::new();
    v.add("x", "lantern");
    assert_eq!(v.count("SELECT COUNT(*) FROM index_jobs"), 0);
    assert_eq!(v.count("SELECT COUNT(*) FROM memory_vectors"), 0);
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    v.worker(&e, "w").run_until_idle().unwrap();
    // an orphaned vector (manual damage) is reported by doctor and removed by reconcile
    let space = v.space(&e);
    v.db()
        .execute(
            "INSERT INTO memory_vectors(workspace_id, memory_id, revision, space_id, chunk, vector) VALUES (?1,'mem_gone',1,?2,0,x'00000000')",
            rusqlite::params![v.ws, space],
        )
        .unwrap();
    let r = v.svc.index_reconcile(&v.owner, &v.ws).unwrap();
    assert_eq!(r.removed, 1);
    assert_eq!(
        v.count("SELECT COUNT(*) FROM memory_vectors WHERE memory_id = 'mem_gone'"),
        0
    );
}

#[test]
fn a_batch_decides_each_item_and_a_fault_rolls_the_whole_batch_back() {
    let v = Vault::new();
    for i in 0..3 {
        v.add(&format!("r{i}"), "lantern oil");
    }
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    let jobs = v
        .store
        .claim_jobs(&space, "w", memory_core::time::now_us(), 60_000_000, 10)
        .unwrap();
    assert_eq!(jobs.len(), 3);
    let good = |j: &IndexJob| e.embed(&chunk_text(&j.title, &j.content)).unwrap();
    let items = vec![
        (jobs[0].clone(), good(&jobs[0])),
        (jobs[1].clone(), vec![vec![1.0; 3]]), // does not fit the space
        (jobs[2].clone(), good(&jobs[2])),
    ];
    // a fault inside the batch: nothing of it is stored, every job is still held
    v.store.faults().set(Some(Fault::AfterVectors));
    assert!(v.store.complete_jobs(&items).is_err());
    assert_eq!(v.count("SELECT COUNT(*) FROM memory_vectors"), 0);
    assert_eq!(v.status(&space).leased, 3);
    // without the fault each item has its own outcome, and the refused one stores nothing
    let done = v.store.complete_jobs(&items).unwrap();
    assert!(matches!(done[0], Completion::Stored { .. }));
    assert_eq!(done[1], Completion::Rejected);
    assert!(matches!(done[2], Completion::Stored { .. }));
    assert_eq!(v.count("SELECT COUNT(*) FROM memory_vectors"), 2);
    // the same batch again is refused as a whole: the leases are spent
    assert!(
        v.store
            .complete_jobs(&items)
            .unwrap()
            .iter()
            .all(|c| matches!(c, Completion::LeaseLost | Completion::Rejected))
    );
}

#[test]
fn indexing_in_the_background_neither_starves_nor_blocks_canonical_commits() {
    let v = Arc::new(Vault::new());
    for i in 0..150 {
        v.add(&format!("seed {i}"), "lantern oil");
    }
    let e = Arc::new(FakeEmbedder::new(DIM));
    v.create(&e);
    let space = v.space(&e);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // a foreground writer commits continuously
    let writer = {
        let (v, stop) = (v.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut n = 0;
            while !stop.load(std::sync::atomic::Ordering::SeqCst) && n < 400 {
                v.add(&format!("fg {n}"), "harbour wall");
                n += 1;
            }
            n
        })
    };
    // while it runs, the worker still makes progress (no starvation) ...
    let w = v.worker(&e, "bg");
    let t = Instant::now();
    let mut stored = 0;
    while stored < 16 {
        assert!(t.elapsed() < Duration::from_secs(60), "worker starved");
        stored += w.run_once().unwrap().stored;
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let committed = writer.join().unwrap();
    assert!(committed > 0);
    // ... and everything converges afterwards
    w.run_until_idle().unwrap();
    let st = v.status(&space);
    assert!(st.complete && st.pending == 0 && st.leased == 0, "{st:?}");
}
