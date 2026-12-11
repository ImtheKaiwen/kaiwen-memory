//! M5-G: the indexing worker under resource pressure, against the real store. Synthetic data and
//! the deterministic fake embedder. The point: canonical writes never wait for the worker, a
//! paused worker loses no job, a shrunk worker claims fewer jobs, and the embedding space never
//! changes because of pressure.

mod dense_common;
use dense_common::*;

use memory_core::index::{Embedder, Governor, IndexWorker, WorkerConfig, shrunk_batch};
use memory_core::resources::{Pace, Reasons, Schedule};
use std::sync::{Arc, Mutex};

struct Dial(Mutex<Pace>);
impl Governor for Dial {
    fn pace(&self) -> Schedule {
        Schedule {
            pace: *self.0.lock().unwrap(),
            reasons: Reasons::new(),
        }
    }
}

#[test]
fn a_paused_worker_loses_nothing_a_shrunk_one_claims_less_and_writes_never_wait() {
    let v = Vault::new();
    for i in 0..12 {
        v.add(&format!("r{i}"), &format!("lantern harbour {i}"));
    }
    let space = Embedder::space(&*v.embedder).clone();
    v.svc.index_create_space(&v.owner, &v.ws, &space).unwrap();
    let before = v.space_id();
    let dial = Arc::new(Dial(Mutex::new(Pace::Pause)));
    let worker = IndexWorker::new(
        v.store.clone(),
        v.embedder.clone(),
        "governed",
        WorkerConfig::default(),
    )
    .with_governor(dial.clone());

    // paused: nothing is claimed, nothing fails, the queue is intact
    let p = worker.run_until_idle().unwrap();
    assert!(p.paused && p.claimed == 0 && p.stored == 0 && p.failed == 0);
    // canonical writes proceed while the worker is paused (and do not call the governor)
    let started = std::time::Instant::now();
    v.add("written while paused", "lantern harbour compass");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));

    // shrunk: a batch is a quarter of the configured one
    *dial.0.lock().unwrap() = Pace::Shrink;
    let p = worker.run_once().unwrap();
    assert!(p.shrunk && !p.paused);
    assert!(p.claimed >= 1 && p.claimed <= shrunk_batch(WorkerConfig::default().batch));
    assert_eq!(p.stored, p.claimed);

    // running: the rest, including the record written while paused
    *dial.0.lock().unwrap() = Pace::Run;
    let rest = worker.run_until_idle().unwrap();
    assert!(!rest.paused && !rest.shrunk);
    assert_eq!(p.stored + rest.stored, 13, "every job ran exactly once");
    assert_eq!(rest.failed, 0);
    // pressure never changed the embedding space
    assert_eq!(v.space_id(), before);
}

#[test]
fn a_governor_that_flips_during_a_run_stops_between_batches_not_inside_one() {
    let v = Vault::new();
    for i in 0..40 {
        v.add(&format!("r{i}"), &format!("lantern harbour {i}"));
    }
    let space = Embedder::space(&*v.embedder).clone();
    v.svc.index_create_space(&v.owner, &v.ws, &space).unwrap();
    struct Once(Mutex<u32>);
    impl Governor for Once {
        fn pace(&self) -> Schedule {
            let mut n = self.0.lock().unwrap();
            *n += 1;
            Schedule {
                pace: if *n <= 2 { Pace::Run } else { Pace::Pause },
                reasons: Reasons::new(),
            }
        }
    }
    let worker = IndexWorker::new(
        v.store.clone(),
        v.embedder.clone(),
        "flip",
        WorkerConfig {
            batch: 5,
            ..WorkerConfig::default()
        },
    )
    .with_governor(Arc::new(Once(Mutex::new(0))));
    let p = worker.run_until_idle().unwrap();
    assert!(p.paused);
    assert_eq!(p.claimed, 10, "two whole batches ran, then it paused");
    assert_eq!(p.stored, 10);
    // the remainder is still queued and finishes later
    let rest = IndexWorker::new(
        v.store.clone(),
        v.embedder.clone(),
        "later",
        WorkerConfig::default(),
    )
    .run_until_idle()
    .unwrap();
    assert_eq!(rest.stored, 30);
}
