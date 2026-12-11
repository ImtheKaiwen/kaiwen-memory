//! WP-01: the experimental hybrid Context Compiler over a REAL local embedding model, end to end:
//! package verification, the real engine, indexing with the existing worker, real query vectors,
//! `compile_context_hybrid`, budget, receipt metadata, replay without the model, lexical fallback
//! and restricted-principal isolation. Functional integration only: it certifies no retrieval
//! quality and selects no model.
//!
//! Needs the installed packages (nothing is downloaded): `KAIWEN_E5_PACKAGE` (Multilingual E5
//! Small) and/or `KAIWEN_GRANITE_PACKAGE` (Granite Embedding 97M Multilingual R2). A test whose
//! variable is unset returns at once, so ordinary CI never loads a model. Synthetic Turkish and
//! English text only. Run sequentially:
//! `cargo test --release --offline -p memory-inference --features candle --test wp01_real_compile -- --test-threads=1 --nocapture`
#![cfg(feature = "candle")]

use memory_core::abstention::KeepAll;
use memory_core::context::{Profile, Receipt};
use memory_core::event::Privacy;
use memory_core::index::{Embedder, IndexWorker, WorkerConfig};
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{
    CompileInput, Compiled, DenseOnly, FusionOptions, HybridCompile, Limits, MemoryService,
    NewMemory, RelationInput, Track,
};
use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
use memory_inference::engine::LocalEmbedder;
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

const EN_QUERY: &str = "lantern oil storm";
const TR_QUERY: &str = "fener yağ fırtına";

struct Fx {
    _dir: TempDir,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    project: String,
}

impl Fx {
    fn new() -> Fx {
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
        let store =
            Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config().unwrap(),
        );
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic-wp01").unwrap().id;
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
        svc.set_provider(&owner, &ws, "vendor-a", "trusted")
            .unwrap();
        svc.set_binding(&owner, &ws, &made.principal.id, "vendor-a")
            .unwrap();
        let agent = svc.authenticate(&made.token).unwrap();
        Fx {
            _dir: dir,
            store,
            svc,
            owner,
            agent,
            ws,
            project,
        }
    }

    fn add(&self, title: &str, content: &str, pinned: bool, label: Privacy) -> String {
        let id = self
            .svc
            .create_memory(
                &self.owner,
                &self.ws,
                NewMemory {
                    project_id: Some(self.project.clone()),
                    title: title.into(),
                    content: content.into(),
                    pinned: pinned.then_some(true),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id;
        self.svc
            .set_sharing(&self.owner, &self.ws, &id, label)
            .unwrap();
        id
    }

    fn compile(
        &self,
        p: &Principal,
        query: &str,
        budget: Option<usize>,
        h: Option<&HybridCompile>,
    ) -> Result<Compiled, memory_core::ServiceError> {
        let s = self
            .svc
            .create_session(p, &self.ws, Some(&self.project), "synthetic-client")
            .unwrap();
        let input = CompileInput {
            session_id: s.id,
            query: Some(query.into()),
            project_id: Some(self.project.clone()),
            profile: Profile::Task,
            budget_tokens: budget,
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        match h {
            Some(h) => self.svc.compile_context_hybrid(p, &self.ws, input, h),
            None => self.svc.compile_context(p, &self.ws, input),
        }
    }
}

fn ids(r: &Receipt) -> Vec<String> {
    r.items.iter().map(|i| i.memory_id.clone()).collect()
}

/// (name, dimension, precision, pooling) as the package manifest declares them.
fn manifest(dir: &Path) -> (String, u64, String, String) {
    let m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("kaiwen-model.json")).unwrap()).unwrap();
    let s = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    (
        s(&m["name"]),
        m["space"]["dimension"].as_u64().unwrap(),
        s(&m["space"]["precision"]),
        s(&m["space"]["pooling"]),
    )
}

fn end_to_end(var: &str) {
    let Some(dir) = std::env::var_os(var).map(PathBuf::from) else {
        eprintln!("{var} is not set: skipped (no model is downloaded)");
        return;
    };
    // (1) the installed package verifies, and the engine's space is the manifest's
    memory_inference::package::verify_dir(&dir).expect("the package verifies");
    let (name, dimension, precision, pooling) = manifest(&dir);
    // (2) the real engine
    let engine = Arc::new(
        LocalEmbedder::open(
            &dir,
            vec![Box::new(CandleCpuFactory)],
            DevicePolicy::default(),
        )
        .expect("the engine loads"),
    );
    let space = Embedder::space(&*engine).clone();
    // the space identity is derived from the verified weights, config and tokenizer hashes (the
    // engine's composite), and its declared parameters are the manifest's
    assert_eq!(space.model, name);
    assert_eq!(u64::from(space.dimension), dimension);
    assert_eq!(
        (space.precision.as_str(), space.pooling.as_str()),
        (precision.as_str(), pooling.as_str())
    );
    assert!(space.model_sha256.len() == 64 && space.validate().is_ok());

    // (3, 4) a small synthetic Turkish/English vault with a pinned record and a dependency
    let f = Fx::new();
    let pinned = f.add(
        "kural",
        "Yanıtlarda liman kaydına atıf yap.",
        true,
        Privacy::TrustedAgents,
    );
    let en = f.add(
        "lighthouse",
        "The lighthouse lantern was refilled with oil before the storm.",
        false,
        Privacy::TrustedAgents,
    );
    let tr = f.add(
        "fener",
        "Fener lambası fırtınadan önce yağ ile dolduruldu.",
        false,
        Privacy::TrustedAgents,
    );
    let support = f.add(
        "tide table",
        "High water at 06:10, low water at 12:25.",
        false,
        Privacy::TrustedAgents,
    );
    let dependent = f.add(
        "lantern schedule",
        "The lantern schedule before a storm depends on the tide table.",
        false,
        Privacy::TrustedAgents,
    );
    f.add(
        "tea",
        "Çay demleme tarifi: su kaynayınca bekle.",
        false,
        Privacy::TrustedAgents,
    );
    let local = f.add(
        "private",
        "lantern oil storm secret-marker",
        false,
        Privacy::LocalOnly,
    );
    f.svc
        .add_relation(
            &f.owner,
            &f.ws,
            RelationInput {
                kind: RelationKind::DependsOn,
                src: dependent.clone(),
                dst: support.clone(),
                track: Track::Revision,
            },
            None,
        )
        .unwrap();

    // (5) the existing worker indexes with the real engine
    f.svc.index_create_space(&f.owner, &f.ws, &space).unwrap();
    let worker = IndexWorker::new(
        f.store.clone(),
        engine.clone(),
        "wp01",
        WorkerConfig::default(),
    );
    let p = worker.run_until_idle().unwrap();
    assert_eq!((p.stored, p.failed), (7, 0), "{p:?}");
    f.svc.index_activate(&f.owner, &f.ws, &space.id()).unwrap();

    // (6, 7) real query vectors in compile_context_hybrid
    let keep = KeepAll;
    let h = HybridCompile {
        embedder: &*engine,
        options: FusionOptions::default(),
        dense_only: DenseOnly::Exclude,
        qualification: &keep,
    };
    let c = f.compile(&f.owner, EN_QUERY, None, Some(&h)).unwrap();
    let b = c.receipt.retrieval.clone().expect("a retrieval block");
    assert_eq!((b.strategy.as_str(), b.dense.as_str()), ("fused", "used"));
    assert_eq!(b.requested_space, space.id());
    assert_eq!(b.used_space.as_deref(), Some(space.id().as_str()));
    assert_eq!(b.dense_complete, Some(true));
    assert_eq!(b.abstained, Some(false));
    assert!(b.fallback_reason.is_none());
    // (8) selection and dependency closure
    let got = ids(&c.receipt);
    let item = |id: &str| c.receipt.items.iter().find(|i| i.memory_id == id).cloned();
    let pin = item(&pinned).expect("the pinned record is mandatory");
    assert!(pin.mandatory && pin.provenance.is_none());
    assert!(got.contains(&en), "{got:?}");
    let dep = item(&dependent).expect("the dependent matches the query");
    assert!(dep.provenance.is_some());
    let sup = item(&support).expect("its support comes with it");
    assert_eq!(sup.reason, format!("dependency_of:{dependent}"));
    assert!(sup.provenance.is_none());
    for i in c.receipt.items.iter().filter(|i| i.provenance.is_some()) {
        let p = i.provenance.unwrap();
        assert!(p.lexical_counted || p.protected, "{i:?}");
        assert!(
            p.dense_rank.is_some(),
            "every indexed candidate has a dense rank: {i:?}"
        );
    }
    // nothing of the query or a vector is stored in the receipt
    let json = serde_json::to_string(&c.receipt).unwrap();
    assert!(!json.contains(EN_QUERY));

    // (9) the token budget is a hard cap: the smallest budget that holds the mandatory record
    let small = (50..=2000)
        .step_by(10)
        .find_map(|t| {
            f.compile(&f.owner, EN_QUERY, Some(t), Some(&h))
                .ok()
                .map(|c| (t, c))
        })
        .expect("some budget fits the mandatory record");
    let (budget, sc) = small;
    assert!(
        sc.receipt.estimated_tokens <= budget,
        "{} > {budget}",
        sc.receipt.estimated_tokens
    );
    assert!(sc.receipt.bytes <= sc.receipt.max_bytes);
    assert!(ids(&sc.receipt).contains(&pinned));
    assert!(sc.receipt.items.len() < c.receipt.items.len());
    assert!(!sc.receipt.complete);
    assert!(sc.receipt.exclusions.iter().any(|e| e.reason == "budget"));

    // (10) receipt metadata as the owner reads it
    let view = f
        .svc
        .inspect_receipt(&f.owner, &f.ws, &c.receipt.id)
        .unwrap();
    assert!(view.receipt.retrieval.as_ref().unwrap().withheld.is_none());

    // (11) replay with the model released: it is not loaded again and embeds nothing
    engine.unload();
    let before = engine.stats();
    let r = f
        .svc
        .replay_context(&f.owner, &f.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(r.fidelity, "exact", "{:?}", r.reasons);
    assert_eq!(r.text, c.text);
    assert!(!engine.is_loaded(), "replay never loads the model");
    assert_eq!(engine.stats(), before, "replay never embeds");

    // Turkish query (lexical match on Turkish text; the dense channel is used)
    let t = f.compile(&f.owner, TR_QUERY, None, Some(&h)).unwrap();
    assert_eq!(t.receipt.retrieval.as_ref().unwrap().dense, "used");
    assert!(ids(&t.receipt).contains(&tr), "{:?}", ids(&t.receipt));
    // the synthetic dense-only inclusion: reported, not asserted (no quality claim)
    let inc = HybridCompile {
        dense_only: DenseOnly::Include,
        ..HybridCompile {
            embedder: &*engine,
            options: FusionOptions::default(),
            dense_only: DenseOnly::Exclude,
            qualification: &keep,
        }
    };
    let ti = f.compile(&f.owner, TR_QUERY, None, Some(&inc)).unwrap();
    let en_dense_only = ti
        .receipt
        .items
        .iter()
        .find(|i| i.memory_id == en)
        .and_then(|i| i.provenance)
        .map(|p| (p.lexical_rank, p.dense_rank));

    // (13) restricted principal: the local_only record never appears, and a better-matching
    // hidden record changes nothing it receives
    let a1 = f.compile(&f.agent, EN_QUERY, None, Some(&h)).unwrap();
    let mentions = |c: &Compiled, id: &str| {
        c.text.contains(id)
            || ids(&c.receipt).iter().any(|x| x == id)
            || c.receipt.exclusions.iter().any(|e| e.memory_id == id)
    };
    assert!(!mentions(&a1, &local) && !a1.text.contains("secret-marker"));
    let hidden = f.add(
        "private two",
        "lantern oil storm lantern oil storm",
        false,
        Privacy::LocalOnly,
    );
    worker.run_until_idle().unwrap();
    let a2 = f.compile(&f.agent, EN_QUERY, None, Some(&h)).unwrap();
    assert!(!mentions(&a2, &hidden));
    let prov = |c: &Compiled| {
        c.receipt
            .items
            .iter()
            .map(|i| (i.memory_id.clone(), i.provenance))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        prov(&a1),
        prov(&a2),
        "a hidden record changes no item, order or rank"
    );
    assert_eq!(
        a1.receipt.retrieval.as_ref().map(|b| b.delta_key()),
        a2.receipt.retrieval.as_ref().map(|b| b.delta_key())
    );

    // (12) lexical fallback: a record without a vector makes the index incomplete; the default
    // policy answers lexically and says why (not an abstention)
    f.add(
        "late",
        "lantern note written after indexing",
        false,
        Privacy::TrustedAgents,
    );
    let fb = f.compile(&f.owner, EN_QUERY, None, Some(&h)).unwrap();
    let fbb = fb.receipt.retrieval.clone().unwrap();
    assert_eq!(fbb.dense, "incomplete_refused");
    assert_eq!(
        fbb.fallback_reason.as_deref(),
        Some("dense_index_incomplete")
    );
    assert_eq!(fbb.abstained, None);
    assert!(fb.receipt.items.iter().all(|i| i.provenance.is_none()));
    let lexical = f.compile(&f.owner, EN_QUERY, None, None).unwrap();
    assert_eq!(
        ids(&fb.receipt),
        ids(&lexical.receipt),
        "the fallback is the lexical package"
    );

    eprintln!(
        "WP01 {var}: space={} dim={} indexed=7 en_items={} budget_min={budget} \
         small_items={} tr_items={} dense_only_en_in_tr_query={en_dense_only:?} \
         agent_items={} latency_us={}",
        space.id(),
        space.dimension,
        c.receipt.items.len(),
        sc.receipt.items.len(),
        t.receipt.items.len(),
        a1.receipt.items.len(),
        c.receipt.latency_us
    );
}

#[test]
fn multilingual_e5_small_end_to_end() {
    end_to_end("KAIWEN_E5_PACKAGE");
}

#[test]
fn granite_97m_multilingual_r2_end_to_end() {
    end_to_end("KAIWEN_GRANITE_PACKAGE");
}
