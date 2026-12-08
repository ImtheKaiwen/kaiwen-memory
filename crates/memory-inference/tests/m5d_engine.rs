//! M5-D (ADR-0044): interactive queries and background indexing share one model. A long
//! background batch must not block a query for long, a query has a deadline, and queries use the
//! query template. A slow backend wraps the deterministic reference backend; synthetic text only.

mod common;

use common::*;
use memory_core::dense::QueryEmbedder;
use memory_core::index::{EmbedError, Embedder};
use memory_inference::InferenceError;
use memory_inference::backend::{
    Backend, BackendFactory, DeviceKind, DevicePolicy, ReferenceFactory,
};
use memory_inference::engine::{LocalEmbedder, Purpose, code};
use memory_inference::package::LoadedPackage;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Slow {
    inner: Box<dyn Backend>,
    delay_ms: Arc<AtomicU64>,
    calls: Arc<AtomicUsize>,
    widest: Arc<AtomicUsize>,
    /// held by a test to keep a pass in flight for as long as it needs
    gate: Arc<Mutex<()>>,
}

impl Backend for Slow {
    fn name(&self) -> &str {
        "slow-reference"
    }
    fn device(&self) -> DeviceKind {
        DeviceKind::Cpu
    }
    fn hidden_size(&self) -> usize {
        self.inner.hidden_size()
    }
    fn max_positions(&self) -> usize {
        self.inner.max_positions()
    }
    fn forward(&self, ids: &[Vec<u32>], pad: u32) -> Result<Vec<Vec<f32>>, InferenceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.widest.fetch_max(ids.len(), Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(self.delay_ms.load(Ordering::SeqCst)));
        drop(self.gate.lock().unwrap_or_else(|e| e.into_inner()));
        self.inner.forward(ids, pad)
    }
}

/// Until the backend has been entered `n` times: whoever is in it holds the model lock.
fn entered(calls: &AtomicUsize, n: usize) {
    let until = Instant::now() + Duration::from_secs(60);
    while calls.load(Ordering::SeqCst) < n {
        assert!(Instant::now() < until, "the backend was not entered");
        std::thread::yield_now();
    }
}

struct SlowFactory {
    gate: Arc<Mutex<()>>,
    delay_ms: Arc<AtomicU64>,
    calls: Arc<AtomicUsize>,
    widest: Arc<AtomicUsize>,
}

impl BackendFactory for SlowFactory {
    fn device(&self) -> DeviceKind {
        DeviceKind::Cpu
    }
    fn probe(&self) -> Result<(), String> {
        Ok(())
    }
    fn load(&self, pkg: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError> {
        Ok(Box::new(Slow {
            inner: ReferenceFactory.load(pkg)?,
            delay_ms: self.delay_ms.clone(),
            calls: self.calls.clone(),
            widest: self.widest.clone(),
            gate: self.gate.clone(),
        }))
    }
}

struct Rig {
    _dir: TempDir,
    engine: Arc<LocalEmbedder>,
    delay_ms: Arc<AtomicU64>,
    calls: Arc<AtomicUsize>,
    widest: Arc<AtomicUsize>,
    gate: Arc<Mutex<()>>,
}

fn rig(delay_ms: u64) -> Rig {
    let dir = TempDir::new().unwrap();
    let gate = Arc::new(Mutex::new(()));
    // templates made of words the tiny test vocabulary knows, so they change the tokens
    let spec = Spec {
        document_template: "the {text}",
        query_template: "dog {text}",
        ..Spec::default()
    };
    write_package(dir.path(), &spec);
    let (d, c, w) = (
        Arc::new(AtomicU64::new(delay_ms)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let engine = LocalEmbedder::open(
        dir.path(),
        vec![Box::new(SlowFactory {
            gate: gate.clone(),
            delay_ms: d.clone(),
            calls: c.clone(),
            widest: w.clone(),
        })],
        DevicePolicy::default(),
    )
    .unwrap();
    Rig {
        gate,
        _dir: dir,
        engine: Arc::new(engine),
        delay_ms: d,
        calls: c,
        widest: w,
    }
}

fn docs(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("the cat sat {i}")).collect()
}

#[test]
fn a_query_waits_for_one_group_not_for_the_whole_background_batch() {
    let r = rig(150);
    let batch = docs(48); // six groups of eight: about 900 ms of background work
    let alone = r.engine.embed_with(Purpose::Document, &batch).unwrap();
    r.calls.store(0, Ordering::SeqCst);

    let engine = r.engine.clone();
    let background = {
        let batch = batch.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let out = engine.embed_with(Purpose::Document, &batch).unwrap();
            (out, t.elapsed())
        })
    };
    std::thread::sleep(Duration::from_millis(60));
    let started = Instant::now();
    let q = r
        .engine
        .embed_query_within("the dog sat", Duration::from_secs(5))
        .unwrap();
    let waited = started.elapsed();
    let (out, batch_time) = background.join().unwrap();

    assert_eq!(q.len(), 16);
    assert!(
        waited < Duration::from_millis(550),
        "the query waited {waited:?} behind a {batch_time:?} batch"
    );
    assert!(batch_time >= Duration::from_millis(800), "{batch_time:?}");
    // interleaving does not change a single vector
    assert_eq!(out, alone);
    assert_eq!(r.calls.load(Ordering::SeqCst), 6 + 1);
}

#[test]
fn a_query_gives_up_at_its_deadline_with_a_retryable_code_and_works_afterwards() {
    let r = rig(700);
    let engine = r.engine.clone();
    let busy = std::thread::spawn(move || engine.embed_with(Purpose::Document, &docs(1)).unwrap());
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    let err: EmbedError = r
        .engine
        .embed_query_within("the cat", Duration::from_millis(150))
        .unwrap_err();
    assert_eq!((err.code, err.retryable), (code::BUSY, true));
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    busy.join().unwrap();
    r.delay_ms.store(0, Ordering::SeqCst);
    assert_eq!(
        r.engine
            .embed_query_within("the cat", Duration::from_secs(5))
            .unwrap()
            .len(),
        16
    );
}

#[test]
fn background_groups_are_bounded_by_count_and_by_characters() {
    let r = rig(0);
    r.engine.embed_with(Purpose::Document, &docs(20)).unwrap();
    assert_eq!(
        r.calls.load(Ordering::SeqCst),
        3,
        "20 short texts: 8 + 8 + 4"
    );
    assert_eq!(r.widest.load(Ordering::SeqCst), 8);
    r.calls.store(0, Ordering::SeqCst);
    r.widest.store(0, Ordering::SeqCst);
    let full: Vec<String> = (0..5).map(|_| "cat ".repeat(250)).collect(); // 1000 characters each
    r.engine.embed_with(Purpose::Document, &full).unwrap();
    assert_eq!(
        r.widest.load(Ordering::SeqCst),
        2,
        "two full chunks per group at most"
    );
    assert_eq!(r.calls.load(Ordering::SeqCst), 3);
    // a single text longer than the budget is a group of its own, not an error
    r.calls.store(0, Ordering::SeqCst);
    r.engine
        .embed_with(Purpose::Document, &["cat ".repeat(2000)])
        .unwrap();
    assert_eq!(r.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn queries_use_the_query_template_through_the_port() {
    let r = rig(0);
    let via_port =
        QueryEmbedder::embed_query(&*r.engine, "the cat", Duration::from_secs(1)).unwrap();
    let direct = r
        .engine
        .embed_with(Purpose::Query, &["the cat".to_string()])
        .unwrap()
        .remove(0);
    let document = r.engine.embed(&["the cat".to_string()]).unwrap().remove(0);
    assert_eq!(via_port, direct);
    assert_ne!(via_port, document, "query and passage prefixes differ");
    assert_eq!(
        QueryEmbedder::space(&*r.engine),
        Embedder::space(&*r.engine),
        "one space for both purposes"
    );
}

#[test]
fn many_queries_do_not_starve_indexing_forever() {
    let r = rig(20);
    let engine = r.engine.clone();
    let background = std::thread::spawn(move || engine.embed_with(Purpose::Document, &docs(24)));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hammer = {
        let (engine, stop) = (r.engine.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let _ = engine.embed_query_within("the cat", Duration::from_secs(5));
            }
        })
    };
    let out = background.join().unwrap().unwrap();
    stop.store(true, Ordering::SeqCst);
    hammer.join().unwrap();
    assert_eq!(out.len(), 24);
}

#[test]
fn the_deadline_bounds_the_lock_wait_not_the_inference_that_follows() {
    // Documents the actual contract (no hard cancellation): with the lock free, a query whose
    // deadline is far shorter than the forward pass still completes, late.
    let r = rig(400);
    let t = Instant::now();
    let v = r
        .engine
        .embed_query_within("the cat", Duration::from_millis(50))
        .expect("the lock was free, so the deadline never applied");
    assert_eq!(v.len(), 16);
    assert!(
        t.elapsed() >= Duration::from_millis(400),
        "inference ran to completion past the deadline: {:?}",
        t.elapsed()
    );

    // Lock acquired inside the deadline, then a slow pass: still not interrupted.
    let started = Instant::now();
    let before = r.calls.load(Ordering::SeqCst);
    let engine = r.engine.clone();
    let holder =
        std::thread::spawn(move || engine.embed_with(Purpose::Document, &docs(1)).unwrap());
    entered(&r.calls, before + 1); // the holder has the lock
    let v = r
        .engine
        .embed_query_within("the cat", Duration::from_secs(30))
        .expect("lock obtained within the deadline");
    assert_eq!(v.len(), 16);
    // two 400 ms passes one after the other, whatever the scheduler did in between
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "{:?}",
        started.elapsed()
    );
    holder.join().unwrap();

    // Lock wait beyond the deadline is the only thing that returns inference_busy.
    let before = r.calls.load(Ordering::SeqCst);
    let held = r.gate.lock().unwrap();
    let engine = r.engine.clone();
    let holder =
        std::thread::spawn(move || engine.embed_with(Purpose::Document, &docs(1)).unwrap());
    entered(&r.calls, before + 1); // and it cannot leave until the gate opens
    let e = r
        .engine
        .embed_query_within("the cat", Duration::from_millis(50))
        .unwrap_err();
    assert_eq!((e.code, e.retryable), (code::BUSY, true));
    drop(held);
    holder.join().unwrap();
}
