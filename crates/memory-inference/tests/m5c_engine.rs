//! M5-C: tokenizer, pooling, the embedder lifecycle, failure handling, space compatibility and
//! the index worker. The deterministic reference backend and synthetic text only.

mod common;

use common::*;
use memory_core::index::{EmbedError, SpaceSpec};
use memory_core::index::{Embedder, IndexStore, IndexWorker, WorkerConfig};
use memory_inference::InferenceError;
use memory_inference::backend::{
    Backend, BackendFactory, DeviceKind, DevicePolicy, ReferenceBackend, ReferenceFactory, select,
};
use memory_inference::engine::{LocalEmbedder, code};
use memory_inference::package::{LoadedPackage, load_verified, verify_dir};
use memory_inference::pooling::{Sequence, normalize, pool};
use memory_inference::tokenizer::WordPiece;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;

fn open_with(d: &TempDir) -> Result<LocalEmbedder, InferenceError> {
    LocalEmbedder::open(
        d.path(),
        vec![Box::new(ReferenceFactory)],
        DevicePolicy::default(),
    )
}

fn fresh(spec: &Spec) -> (TempDir, LocalEmbedder) {
    let d = TempDir::new().unwrap();
    write_package(d.path(), spec);
    let e = open_with(&d).unwrap();
    (d, e)
}

fn texts(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// ---------------------------------------------------------------- tokenizer

#[test]
fn wordpiece_splits_pieces_unknowns_and_punctuation() {
    let t = WordPiece::from_vocab(VOCAB).unwrap();
    let id = |s: &str| VOCAB.lines().position(|l| l == s).unwrap() as u32;
    let e = t.encode("The cats, runing.", 64);
    // the cat ##s , run ##ing .   (lower-cased; "cats" = cat + ##s)
    assert_eq!(
        e.ids,
        vec![
            id("[CLS]"),
            id("the"),
            id("cat"),
            id("##s"),
            id(","),
            id("run"),
            id("##ing"),
            id("."),
            id("[SEP]")
        ]
    );
    assert!(e.mask.iter().all(|m| *m == 1) && !e.truncated);
    // a word that cannot be pieced is one unknown token
    assert_eq!(
        t.encode("zzz", 64).ids,
        vec![id("[CLS]"), id("[UNK]"), id("[SEP]")]
    );
    // CJK characters stand alone
    assert_eq!(
        t.encode("猫猫", 64).ids,
        vec![id("[CLS]"), id("猫"), id("猫"), id("[SEP]")]
    );
    // control characters and empty text
    assert_eq!(
        t.encode("\u{0}\u{7}", 64).ids,
        vec![id("[CLS]"), id("[SEP]")]
    );
    // very long word is unknown, not a hang
    let long = "a".repeat(10_000);
    assert_eq!(t.encode(&long, 64).ids.len(), 3);
}

#[test]
fn wordpiece_truncates_to_the_limit_and_keeps_special_tokens() {
    let t = WordPiece::from_vocab(VOCAB).unwrap();
    let text = "the cat ".repeat(100);
    let e = t.encode(&text, 10);
    assert_eq!(e.ids.len(), 10);
    assert!(e.truncated);
    assert_eq!(e.ids[0], 2);
    assert_eq!(*e.ids.last().unwrap(), 3);
}

#[test]
fn a_vocabulary_without_special_tokens_is_unsupported() {
    assert!(matches!(
        WordPiece::from_vocab("the\ncat\n"),
        Err(InferenceError::Unsupported(_))
    ));
    assert!(WordPiece::from_vocab("[PAD]\n\n[UNK]\n[CLS]\n[SEP]\n").is_err());
}

// ---------------------------------------------------------------- pooling

#[test]
fn pooling_respects_the_mask_and_normalisation_is_strict() {
    // 3 tokens, dim 2; the last token is padding
    let hidden = [1.0f32, 3.0, 3.0, 5.0, 100.0, 100.0];
    let mask = [1u32, 1, 0];
    let s = Sequence {
        hidden: &hidden,
        dim: 2,
        mask: &mask,
    };
    assert_eq!(pool("mean", &s).unwrap(), vec![2.0, 4.0]);
    assert_eq!(pool("cls", &s).unwrap(), vec![1.0, 3.0]);
    assert_eq!(pool("last-token", &s).unwrap(), vec![3.0, 5.0]);
    assert!(pool("max", &s).is_err());

    let bad = Sequence {
        hidden: &hidden[..4],
        dim: 2,
        mask: &mask,
    };
    assert!(pool("mean", &bad).is_err());
    let none = Sequence {
        hidden: &hidden,
        dim: 2,
        mask: &[0, 0, 0],
    };
    assert!(pool("mean", &none).is_err());

    let mut v = vec![3.0f32, 4.0];
    normalize("l2", &mut v).unwrap();
    assert!((v[0] - 0.6).abs() < 1e-6 && (v[1] - 0.8).abs() < 1e-6);
    let mut v = vec![3.0f32, 4.0];
    normalize("none", &mut v).unwrap();
    assert_eq!(v, vec![3.0, 4.0]);
    assert!(normalize("l2", &mut [0.0, 0.0]).is_err());
    assert!(normalize("l2", &mut [f32::NAN, 1.0]).is_err());
    assert!(normalize("l2", &mut [f32::INFINITY, 1.0]).is_err());
}

// ---------------------------------------------------------------- embedder and space

#[test]
fn embeddings_are_deterministic_unit_vectors_of_the_declared_dimension() {
    let (_d, e) = fresh(&Spec::default());
    let a = e
        .embed(&texts(&["the cat sat on the mat", "the dog"]))
        .unwrap();
    let b = e
        .embed(&texts(&["the cat sat on the mat", "the dog"]))
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(a.len(), 2);
    for v in &a {
        assert_eq!(v.len(), 16);
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5);
    }
    assert_ne!(a[0], a[1]);
    // batch composition does not change a text's vector
    let alone = e.embed(&texts(&["the dog"])).unwrap();
    assert_eq!(alone[0], a[1]);
    // more texts than one micro batch
    let many: Vec<String> = (0..20).map(|i| format!("the cat {i}")).collect();
    assert_eq!(e.embed(&many).unwrap().len(), 20);
    assert_eq!(e.embed(&[]).unwrap().len(), 0);
}

#[test]
fn the_space_comes_from_the_package_and_changes_with_any_model_fact() {
    let (_d, e) = fresh(&Spec::default());
    let s: &SpaceSpec = e.space();
    s.validate().unwrap();
    assert_eq!(s.dimension, 16);
    assert_eq!(s.pooling, "mean");
    assert!(
        s.prompt_template.contains("passage: {text}")
            && s.prompt_template.contains("query: {text}")
    );
    let (_d2, same) = fresh(&Spec::default());
    assert_eq!(s.id(), same.space().id());
    let (_d3, other_weights) = fresh(&Spec {
        weights: b"different".to_vec(),
        ..Spec::default()
    });
    assert_ne!(s.id(), other_weights.space().id());
    let (_d4, other_vocab) = fresh(&Spec {
        vocab: format!("{VOCAB}dog2\n"),
        ..Spec::default()
    });
    assert_ne!(s.id(), other_vocab.space().id());
    let (_d5, other_pool) = fresh(&Spec {
        pooling: "cls",
        ..Spec::default()
    });
    assert_ne!(s.id(), other_pool.space().id());
}

#[test]
fn the_prompt_template_is_part_of_the_vector() {
    let (_d, e) = fresh(&Spec::default());
    // "passage: the" and "the" must differ: the template is applied before tokenizing
    let with = e.embed(&texts(&["the"])).unwrap();
    let t = WordPiece::from_vocab(VOCAB).unwrap();
    assert_ne!(t.encode("passage: the", 64).ids, t.encode("the", 64).ids);
    assert_eq!(with.len(), 1);
}

#[test]
fn a_manifest_that_disagrees_with_the_model_is_refused_at_open() {
    let d = TempDir::new().unwrap();
    // manifest says 16, the model produces 8
    write_package(
        d.path(),
        &Spec {
            hidden: 8,
            ..Spec::default()
        },
    );
    let err = open_with(&d).err().unwrap();
    assert!(
        matches!(err, InferenceError::Manifest(ref m) if m.contains("dimension")),
        "{err}"
    );

    // max_tokens larger than the model's positions
    let d = TempDir::new().unwrap();
    write_package(
        d.path(),
        &Spec {
            max_tokens: 100,
            ..Spec::default()
        },
    );
    // the reference backend takes max_tokens from the manifest, so use a hostile factory
    struct Short;
    impl BackendFactory for Short {
        fn device(&self) -> DeviceKind {
            DeviceKind::Cpu
        }
        fn probe(&self) -> Result<(), String> {
            Ok(())
        }
        fn load(&self, _: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError> {
            Ok(Box::new(ReferenceBackend::new(16, 32)))
        }
    }
    let err = LocalEmbedder::open(d.path(), vec![Box::new(Short)], DevicePolicy::default())
        .err()
        .unwrap();
    assert!(
        matches!(err, InferenceError::Manifest(ref m) if m.contains("max_tokens")),
        "{err}"
    );
}

#[test]
fn a_package_of_another_runtime_or_a_bad_vocabulary_is_unsupported_not_a_crash() {
    let d = TempDir::new().unwrap();
    write_package(
        d.path(),
        &Spec {
            vocab: "the\ncat\n".into(),
            ..Spec::default()
        },
    );
    assert!(matches!(open_with(&d), Err(InferenceError::Unsupported(_))));
}

// ---------------------------------------------------------------- lifecycle and tampering

#[test]
fn unload_frees_the_model_and_the_next_use_verifies_and_reloads() {
    let (_d, e) = fresh(&Spec::default());
    assert!(e.is_loaded());
    assert!(e.resident_bytes() > 0);
    let before = e.embed(&texts(&["the cat"])).unwrap();
    e.unload();
    assert!(!e.is_loaded());
    assert_eq!(e.resident_bytes(), 0);
    let after = e.embed(&texts(&["the cat"])).unwrap();
    assert_eq!(before, after);
    let s = e.stats();
    assert_eq!((s.loads, s.unloads), (2, 1));
    assert_eq!(s.embedded, 2);
    e.unload();
    e.unload(); // idempotent
    assert_eq!(e.stats().unloads, 2);
}

#[test]
fn idle_unload_only_happens_after_the_idle_time() {
    let (_d, e) = fresh(&Spec::default());
    e.embed(&texts(&["the"])).unwrap();
    assert!(!e.unload_if_idle(Duration::from_secs(3600)));
    assert!(e.is_loaded());
    std::thread::sleep(Duration::from_millis(30));
    assert!(e.unload_if_idle(Duration::from_millis(10)));
    assert!(!e.is_loaded());
    assert!(!e.unload_if_idle(Duration::ZERO));
}

#[test]
fn files_changed_while_unloaded_are_refused_with_a_stable_non_retryable_code() {
    let (d, e) = fresh(&Spec::default());
    e.unload();
    let mut b = fs::read(d.path().join("model.safetensors")).unwrap();
    b[0] ^= 1;
    fs::write(d.path().join("model.safetensors"), b).unwrap();
    let err = e.embed(&texts(&["the cat"])).unwrap_err();
    assert_eq!(
        err,
        EmbedError {
            code: code::INTEGRITY,
            retryable: false
        }
    );
    assert!(!e.is_loaded());

    // restoring the original bytes makes the package usable again
    let (d2, e2) = fresh(&Spec::default());
    e2.unload();
    fs::remove_file(d2.path().join("vocab.txt")).unwrap();
    assert_eq!(e2.embed(&texts(&["x"])).unwrap_err().code, code::INTEGRITY);
    fs::write(d2.path().join("vocab.txt"), VOCAB).unwrap();
    assert!(e2.embed(&texts(&["x"])).is_ok());
}

#[test]
fn a_manifest_swapped_for_another_valid_package_is_not_accepted_as_the_same_space() {
    let (d, e) = fresh(&Spec::default());
    e.unload();
    // a different but internally valid package in the same place
    fs::remove_dir_all(d.path()).unwrap();
    write_package(
        d.path(),
        &Spec {
            weights: b"swapped-weights".to_vec(),
            ..Spec::default()
        },
    );
    assert!(verify_dir(d.path()).is_ok());
    assert_eq!(e.embed(&texts(&["the"])).unwrap_err().code, code::INTEGRITY);
}

// ---------------------------------------------------------------- failures and fallback

#[derive(Default)]
struct Flaky {
    fail: AtomicBool,
    panic: AtomicBool,
    nan: AtomicBool,
    wrong_count: AtomicBool,
    loads: AtomicUsize,
    /// Milliseconds each forward pass takes (0: immediate).
    slow_ms: std::sync::atomic::AtomicU64,
}

struct FlakyFactory(Arc<Flaky>);
struct FlakyBackend(Arc<Flaky>, ReferenceBackend);

impl Backend for FlakyBackend {
    fn name(&self) -> &str {
        "flaky"
    }
    fn device(&self) -> DeviceKind {
        DeviceKind::Cpu
    }
    fn hidden_size(&self) -> usize {
        self.1.hidden_size()
    }
    fn max_positions(&self) -> usize {
        self.1.max_positions()
    }
    fn forward(&self, ids: &[Vec<u32>], pad: u32) -> Result<Vec<Vec<f32>>, InferenceError> {
        if self.0.panic.load(Ordering::SeqCst) {
            panic!("backend bug");
        }
        if self.0.fail.load(Ordering::SeqCst) {
            return Err(InferenceError::Runtime("out of memory".into()));
        }
        let ms = self.0.slow_ms.load(Ordering::SeqCst);
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
        let mut out = self.1.forward(ids, pad)?;
        if self.0.nan.load(Ordering::SeqCst) {
            out[0][0] = f32::NAN;
        }
        if self.0.wrong_count.load(Ordering::SeqCst) {
            out.pop();
        }
        Ok(out)
    }
}

impl BackendFactory for FlakyFactory {
    fn device(&self) -> DeviceKind {
        DeviceKind::Cpu
    }
    fn probe(&self) -> Result<(), String> {
        Ok(())
    }
    fn load(&self, _: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError> {
        self.0.loads.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FlakyBackend(
            self.0.clone(),
            ReferenceBackend::new(16, 64),
        )))
    }
}

fn flaky() -> (TempDir, LocalEmbedder, Arc<Flaky>) {
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    let f = Arc::new(Flaky::default());
    let e = LocalEmbedder::open(
        d.path(),
        vec![Box::new(FlakyFactory(f.clone()))],
        DevicePolicy::default(),
    )
    .unwrap();
    (d, e, f)
}

#[test]
fn inference_failures_become_stable_codes_without_input_text() {
    let (_d, e, f) = flaky();
    let secret = texts(&["SECRET-PASSPHRASE-4711 the cat"]);

    f.fail.store(true, Ordering::SeqCst);
    let err = e.embed(&secret).unwrap_err();
    assert_eq!(
        err,
        EmbedError {
            code: code::FAILED,
            retryable: true
        }
    );
    assert!(!format!("{err:?}").contains("SECRET"));
    f.fail.store(false, Ordering::SeqCst);
    assert!(
        e.embed(&secret).is_ok(),
        "a transient failure leaves the model usable"
    );

    f.nan.store(true, Ordering::SeqCst);
    assert_eq!(e.embed(&secret).unwrap_err().code, code::BAD_OUTPUT);
    f.nan.store(false, Ordering::SeqCst);

    f.wrong_count.store(true, Ordering::SeqCst);
    assert_eq!(e.embed(&secret).unwrap_err().code, code::BAD_OUTPUT);
    f.wrong_count.store(false, Ordering::SeqCst);
    assert!(e.embed(&secret).is_ok());
}

#[test]
fn a_panicking_backend_is_contained_dropped_and_reloaded() {
    let (_d, e, f) = flaky();
    f.panic.store(true, Ordering::SeqCst);
    let err = e.embed(&texts(&["the cat"])).unwrap_err();
    assert_eq!(
        err,
        EmbedError {
            code: code::PANIC,
            retryable: false
        }
    );
    assert!(
        !e.is_loaded(),
        "a backend that panicked is not trusted again"
    );
    f.panic.store(false, Ordering::SeqCst);
    assert!(e.embed(&texts(&["the cat"])).is_ok());
    assert_eq!(f.loads.load(Ordering::SeqCst), 2);
}

#[test]
fn an_unavailable_accelerator_falls_back_to_cpu_unless_strict() {
    struct Gpu;
    impl BackendFactory for Gpu {
        fn device(&self) -> DeviceKind {
            DeviceKind::Cuda
        }
        fn probe(&self) -> Result<(), String> {
            Err("no device".into())
        }
        fn load(&self, _: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError> {
            unreachable!("probe failed")
        }
    }
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    let pkg = load_verified(d.path()).unwrap();
    let cuda_first = DevicePolicy {
        preferred: vec![DeviceKind::Cuda, DeviceKind::Cpu],
        strict: false,
    };

    let sel = select(&pkg, &[&Gpu, &ReferenceFactory], &cuda_first).unwrap();
    assert_eq!(sel.backend.device(), DeviceKind::Cpu);
    assert_eq!(sel.skipped.len(), 1);
    assert!(sel.skipped[0].contains("Cuda") && sel.skipped[0].contains("no device"));

    let strict = DevicePolicy {
        preferred: vec![DeviceKind::Cuda],
        strict: true,
    };
    assert!(matches!(
        select(&pkg, &[&Gpu, &ReferenceFactory], &strict),
        Err(InferenceError::Unsupported(_))
    ));
    // requesting a device that has no factory at all
    let metal = DevicePolicy {
        preferred: vec![DeviceKind::Metal],
        strict: false,
    };
    let sel = select(&pkg, &[&ReferenceFactory], &metal).unwrap();
    assert_eq!(sel.backend.device(), DeviceKind::Cpu);
    // nothing usable
    assert!(select(&pkg, &[], &DevicePolicy::default()).is_err());
}

#[test]
fn a_package_for_another_backend_is_not_loaded_by_the_reference_backend() {
    let d = TempDir::new().unwrap();
    write_package(
        d.path(),
        &Spec {
            kind: "candle-bert",
            ..Spec::default()
        },
    );
    let err = open_with(&d).err().unwrap();
    assert!(matches!(err, InferenceError::Unsupported(_)), "{err}");
}

// ---------------------------------------------------------------- the index worker

use memory_core::event::Privacy;
use memory_core::model::PrincipalKind;
use memory_core::search::{Eligibility, ProjectScope};
use memory_core::{Limits, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};

fn vault() -> (
    TempDir,
    Arc<SqliteStore>,
    MemoryService<SqliteStore>,
    memory_core::model::Principal,
    String,
) {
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
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let _ = PrincipalKind::Agent;
    (dir, store, svc, owner, ws)
}

fn everything() -> Eligibility {
    Eligibility {
        project: ProjectScope::All,
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    }
}

fn add(
    svc: &MemoryService<SqliteStore>,
    owner: &memory_core::model::Principal,
    ws: &str,
    title: &str,
    content: &str,
) -> String {
    let id = svc
        .create_memory(
            owner,
            ws,
            NewMemory {
                title: title.into(),
                content: content.into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    svc.set_sharing(owner, ws, &id, Privacy::Shareable).unwrap();
    id
}

#[test]
fn the_local_embedder_feeds_the_asynchronous_index_worker() {
    let (_d, e) = fresh(&Spec::default());
    let e = Arc::new(e);
    let (_v, store, svc, owner, ws) = vault();
    let a = add(&svc, &owner, &ws, "cats", "the cat sat on the mat");
    let b = add(&svc, &owner, &ws, "dogs", "the dog sat on the mat");

    let space = e.space().clone();
    let status = svc.index_create_space(&owner, &ws, &space).unwrap();
    assert!(!status.complete);

    let worker = IndexWorker::new(store.clone(), e.clone(), "m5c", WorkerConfig::default());
    let p = worker.run_until_idle().unwrap();
    assert_eq!(p.stored, 2, "{p:?}");
    assert_eq!(p.failed, 0);

    svc.index_activate(&owner, &ws, &space.id()).unwrap();
    let got = store.eligible_vectors(&ws, None, &everything()).unwrap();
    assert!(got.complete);
    let mut ids: Vec<_> = got.vectors.iter().map(|v| v.memory_id.clone()).collect();
    ids.sort();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(ids, want);
    for v in &got.vectors {
        assert_eq!(v.vector.len(), 16);
    }
}

#[test]
fn model_failures_retry_then_dead_letter_without_blocking_commits() {
    let (_d, e, f) = flaky();
    let e = Arc::new(e);
    let (_v, store, svc, owner, ws) = vault();
    add(&svc, &owner, &ws, "cats", "the cat sat on the mat");
    let space = e.space().clone();
    svc.index_create_space(&owner, &ws, &space).unwrap();

    f.fail.store(true, Ordering::SeqCst);
    let worker = IndexWorker::new(store.clone(), e.clone(), "m5c", WorkerConfig::default());
    let p = worker.run_once().unwrap();
    assert_eq!(p.failed, 1, "{p:?}");
    // canonical writes are not affected by a model that fails
    add(&svc, &owner, &ws, "more", "another record");
    let st = svc.index_status(&owner, &ws).unwrap().remove(0);
    assert!(!st.complete);
    assert_eq!(st.dead, 0, "one failure is a retry, not a dead job");
}

#[test]
fn completeness_depends_only_on_records_the_caller_may_see() {
    let (_d, e) = fresh(&Spec::default());
    let e = Arc::new(e);
    let (_v, store, svc, owner, ws) = vault();
    let project = svc.create_project(&owner, &ws, "visible").unwrap().id;
    let other = svc.create_project(&owner, &ws, "hidden").unwrap().id;
    let mk = |project: &str, t: &str, c: &str| {
        let id = svc
            .create_memory(
                &owner,
                &ws,
                NewMemory {
                    title: t.into(),
                    content: c.into(),
                    project_id: Some(project.into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id;
        svc.set_sharing(&owner, &ws, &id, Privacy::Shareable)
            .unwrap();
        id
    };
    let visible = mk(&project, "v", "the cat");
    let space = e.space().clone();
    svc.index_create_space(&owner, &ws, &space).unwrap();
    let worker = IndexWorker::new(store.clone(), e.clone(), "m5c", WorkerConfig::default());
    worker.run_until_idle().unwrap();
    svc.index_activate(&owner, &ws, &space.id()).unwrap();

    let scoped = Eligibility {
        project: ProjectScope::Only(project.clone()),
        min_privacy: 0,
        validity: None,
        deliverable_supports: false,
    };
    let before = store.eligible_vectors(&ws, None, &scoped).unwrap();
    assert!(before.complete);

    // a new record in a project the caller cannot see is not indexed yet (no worker run)
    let hidden = mk(&other, "h", "the dog");
    let after = store.eligible_vectors(&ws, None, &scoped).unwrap();
    assert!(
        after.complete,
        "an unindexed record outside the scope must not change completeness"
    );
    assert_eq!(after, before);
    // but the administrator's own view of the same workspace is incomplete
    assert!(!svc.index_status(&owner, &ws).unwrap()[0].complete);
    // and a caller who can see it is told the truth
    assert!(
        !store
            .eligible_vectors(&ws, None, &everything())
            .unwrap()
            .complete
    );

    // an unindexed record inside the scope does make it incomplete
    let _ = mk(&project, "v2", "the mat");
    assert!(!store.eligible_vectors(&ws, None, &scoped).unwrap().complete);
    let _ = (visible, hidden);
}

// ---------------------------------------------------------------- purposes and identity

use memory_inference::engine::Purpose;

#[test]
fn queries_and_documents_use_their_own_template_inside_one_space() {
    // words of the test vocabulary, so that the two templates really tokenize differently
    let (_d, e) = fresh(&Spec {
        document_template: "the {text}",
        query_template: "dog {text}",
        ..Spec::default()
    });
    let q = e.token_ids(Purpose::Query, "the cat").unwrap();
    let d = e.token_ids(Purpose::Document, "the cat").unwrap();
    assert_ne!(q, d, "the two templates produce different input");
    let qv = e.embed_with(Purpose::Query, &texts(&["the cat"])).unwrap();
    let dv = e
        .embed_with(Purpose::Document, &texts(&["the cat"]))
        .unwrap();
    assert_ne!(qv, dv);
    assert_eq!(qv[0], e.embed_query("the cat").unwrap());
    // the Embedder port (what the index worker calls) is the document purpose
    assert_eq!(dv, e.embed(&texts(&["the cat"])).unwrap());
}

#[test]
fn every_inference_fact_that_shapes_a_vector_changes_the_space() {
    let base = fresh(&Spec::default()).1.space().id();
    let id = |s: Spec| fresh(&s).1.space().id();
    // each template, the token limit, the pooling and the normalisation are part of the identity
    assert_ne!(
        base,
        id(Spec {
            document_template: "doc: {text}",
            ..Spec::default()
        })
    );
    assert_ne!(
        base,
        id(Spec {
            query_template: "search: {text}",
            ..Spec::default()
        })
    );
    assert_ne!(
        base,
        id(Spec {
            max_tokens: 32,
            ..Spec::default()
        })
    );
    assert_ne!(
        base,
        id(Spec {
            pooling: "last-token",
            ..Spec::default()
        })
    );
    assert_ne!(
        base,
        id(Spec {
            normalization: "none",
            ..Spec::default()
        })
    );
    // swapping the two templates is a different space, not the same one
    assert_ne!(
        id(Spec {
            document_template: "a: {text}",
            query_template: "b: {text}",
            ..Spec::default()
        }),
        id(Spec {
            document_template: "b: {text}",
            query_template: "a: {text}",
            ..Spec::default()
        })
    );
    // and identical packages share it
    assert_eq!(base, id(Spec::default()));
}

#[test]
fn a_manifest_edited_to_other_templates_is_not_accepted_on_reload() {
    let (d, e) = fresh(&Spec::default());
    e.unload();
    // same weight, config and vocabulary files (same digests), different query template
    write_package(
        d.path(),
        &Spec {
            query_template: "other: {text}",
            ..Spec::default()
        },
    );
    assert!(verify_dir(d.path()).is_ok());
    assert_eq!(e.embed(&texts(&["the"])).unwrap_err().code, code::INTEGRITY);
    assert_eq!(e.embed_query("the").unwrap_err().code, code::INTEGRITY);
}

#[test]
fn a_file_replaced_after_verification_is_never_loaded() {
    // load_verified returns the verified bytes themselves; there is no second read to race with
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    let pkg = load_verified(d.path()).unwrap();
    fs::write(
        d.path().join("model.safetensors"),
        b"replaced-after-verifying",
    )
    .unwrap();
    assert_eq!(pkg.weights, b"synthetic-weights-v1");
    assert!(load_verified(d.path()).is_err());
    // a file that grows is refused, not buffered
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    let mut b = fs::read(d.path().join("config.json")).unwrap();
    b.extend_from_slice(b" ");
    fs::write(d.path().join("config.json"), b).unwrap();
    assert!(load_verified(d.path()).is_err());
}

// ---------------------------------------------------------------- the scheduler's real source

#[test]
fn the_scheduler_drives_the_local_engine_lazily_and_releases_its_weights_when_idle() {
    use memory_core::index_scheduler::{IndexScheduler, SchedulerConfig};
    use memory_core::resources::Probes;
    use memory_inference::source::LocalEmbedderSource;
    use std::time::Instant;
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    // the space exists once (created from an explicit, one-time load); the source is lazy
    let expected = Embedder::space(&open_with(&d).unwrap()).clone();
    let src = Arc::new(
        LocalEmbedderSource::lazy(
            d.path(),
            vec![Box::new(ReferenceFactory)],
            DevicePolicy::default(),
            &expected,
            Some(64),
        )
        .unwrap(),
    );
    // constructing the source loaded nothing
    assert!(!src.engine().is_loaded() && !src.engine().is_resident());
    assert_eq!(src.engine().stats().loads, 0);
    let engine = src.engine().clone();
    let v = memory_vault(&engine);
    let probes = || Probes {
        cpu_threads: Some(8),
        ram_available_mb: Some(16_384),
        disk_free_mb: Some(100_000),
        load_percent: Some(5),
        on_battery: Some(false),
        ..Probes::default()
    };
    let (store, ws) = (v.0.clone(), v.1.clone());
    let s = IndexScheduler::start(
        store.clone(),
        src.clone(),
        Arc::new({
            let ws = ws.clone();
            move || Ok(vec![ws.clone()])
        }),
        Arc::new(probes),
        SchedulerConfig {
            poll: Duration::from_millis(20),
            idle_unload: Duration::from_millis(100),
            ..SchedulerConfig::default()
        },
    )
    .expect("the scheduler thread starts");
    let t = Instant::now();
    while s.status().stored < 3 {
        assert!(t.elapsed() < Duration::from_secs(20), "{:?}", s.status());
        std::thread::sleep(Duration::from_millis(10));
    }
    // no work left: the weights are freed, and the scheduler said so
    while src.engine().is_loaded() {
        assert!(t.elapsed() < Duration::from_secs(20), "never unloaded");
        std::thread::sleep(Duration::from_millis(10));
    }
    let end = s.shutdown();
    assert!(end.unloads >= 1 && end.loads >= 1, "{end:?}");
    assert_eq!(end.space_id, Embedder::space(&*engine).id());
    let pending: u64 = store
        .space_statuses(&ws)
        .unwrap()
        .iter()
        .map(|x| x.pending)
        .sum();
    assert_eq!(pending, 0);
}

/// A vault with three records and the engine's space created (building).
fn memory_vault(e: &Arc<LocalEmbedder>) -> (Arc<memory_storage::SqliteStore>, String, TempDir) {
    use memory_core::{Limits, MemoryService, NewMemory};
    use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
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
    for i in 0..3 {
        svc.create_memory(
            &owner,
            &ws,
            NewMemory {
                title: format!("cat {i}"),
                content: "the cat runs".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    }
    svc.index_create_space(&owner, &ws, Embedder::space(&**e))
        .unwrap();
    (store, ws, dir)
}

// ---------------------------------------------------------------- WP-01: bounded admission

#[test]
fn at_most_max_waiting_queries_wait_for_the_model_and_one_more_is_refused_at_once() {
    use memory_inference::engine::MAX_WAITING_QUERIES;
    let (_d, e, f) = flaky();
    let e = Arc::new(e);
    f.slow_ms.store(1500, Ordering::SeqCst);
    // a background group holds the model for the length of one slow forward pass
    let holder = {
        let e = e.clone();
        std::thread::spawn(move || e.embed_with(Purpose::Document, &texts(&["the cat"])))
    };
    std::thread::sleep(Duration::from_millis(100));
    let waiters: Vec<_> = (0..MAX_WAITING_QUERIES)
        .map(|_| {
            let e = e.clone();
            std::thread::spawn(move || e.embed_query_within("the cat", Duration::from_secs(20)))
        })
        .collect();
    let t = std::time::Instant::now();
    while e.queries_waiting() < MAX_WAITING_QUERIES {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "{}",
            e.queries_waiting()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    // the next query is not admitted: refused at once, retryable, no thread parked
    let t = std::time::Instant::now();
    let refused = e
        .embed_query_within("the cat", Duration::from_secs(20))
        .unwrap_err();
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    assert_eq!((refused.code, refused.retryable), (code::BUSY, true));
    assert_eq!(e.queries_waiting(), MAX_WAITING_QUERIES);
    f.slow_ms.store(0, Ordering::SeqCst);
    holder.join().unwrap().unwrap();
    for w in waiters {
        w.join().unwrap().unwrap();
    }
    // nothing is left waiting or running after every call returned
    assert_eq!(e.queries_waiting(), 0);
    assert!(
        e.embed_query_within("the cat", Duration::from_secs(1))
            .is_ok()
    );
}

#[test]
fn a_lazy_source_refuses_another_space_before_loading_and_reads_no_weight_without_work() {
    use memory_core::index_scheduler::EmbedderSource;
    use memory_inference::source::LocalEmbedderSource;
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    let expected = Embedder::space(&open_with(&d).unwrap()).clone();
    // another declared parameter: refused at construction, nothing loaded
    let mut other = expected.clone();
    other.dimension += 1;
    assert!(
        LocalEmbedderSource::lazy(
            d.path(),
            vec![Box::new(ReferenceFactory)],
            DevicePolicy::default(),
            &other,
            None
        )
        .is_err()
    );
    // the same declared parameters but another composite identity (another weight digest): the
    // construction cannot see it; the scheduler's load step (after its fit check) verifies the
    // package and refuses it, so no job is ever given to a wrong model
    let mut forged = expected.clone();
    forged.model_sha256 = "0".repeat(64);
    let src = LocalEmbedderSource::lazy(
        d.path(),
        vec![Box::new(ReferenceFactory)],
        DevicePolicy::default(),
        &forged,
        None,
    )
    .unwrap();
    assert_eq!(src.engine().stats().loads, 0);
    assert_eq!(
        src.space().id(),
        forged.id(),
        "it declares only what it was asked for"
    );
    assert_eq!(src.load().err(), Some(code::INTEGRITY));
    assert_eq!(src.engine().stats().loads, 0);
    assert!(!src.engine().is_resident());
    // the right space: nothing is loaded before the load step, and release frees it
    let src = LocalEmbedderSource::lazy(
        d.path(),
        vec![Box::new(ReferenceFactory)],
        DevicePolicy::default(),
        &expected,
        Some(1),
    )
    .unwrap();
    assert_eq!(src.resident(), Some(false));
    assert!(src.plan().package_mb.is_some_and(|mb| mb >= 1));
    assert!(src.plan().cpu_backend);
    assert_eq!(
        (src.engine().stats().loads, src.resident()),
        (0, Some(false))
    );
    let e = src.load().unwrap();
    assert_eq!(
        (src.engine().stats().loads, src.resident()),
        (1, Some(true))
    );
    e.embed(&texts(&["the cat"])).unwrap();
    assert_eq!(src.engine().stats().loads, 1);
    src.release();
    assert_eq!(src.resident(), Some(false));
}

#[test]
fn releasing_waits_for_an_inference_in_progress() {
    use memory_core::index_scheduler::EmbedderSource;
    use memory_inference::source::LocalEmbedderSource;
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    let f = Arc::new(Flaky::default());
    let expected = Embedder::space(&open_with(&d).unwrap()).clone();
    let src = Arc::new(
        LocalEmbedderSource::lazy(
            d.path(),
            vec![Box::new(FlakyFactory(f.clone()))],
            DevicePolicy::default(),
            &expected,
            Some(1),
        )
        .unwrap(),
    );
    let e = src.load().unwrap();
    e.embed(&texts(&["warm"])).unwrap();
    f.slow_ms.store(400, Ordering::SeqCst);
    // measured from before the inference starts: however long the sleep really takes on a busy
    // machine, a release that waited for the forward pass returns after its full duration
    let t = std::time::Instant::now();
    let busy = {
        let e = e.clone();
        std::thread::spawn(move || e.embed(&texts(&["the cat"])))
    };
    std::thread::sleep(Duration::from_millis(100));
    src.release();
    // release took the model lock only after the running forward pass ended
    assert!(
        t.elapsed() >= Duration::from_millis(400),
        "{:?}",
        t.elapsed()
    );
    busy.join()
        .unwrap()
        .expect("the running inference completed with its weights");
    assert_eq!(src.resident(), Some(false));
}
