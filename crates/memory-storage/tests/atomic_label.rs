//! CHARACTERISATION OF AN EXISTING DEFECT (finding A), not desired permanent behaviour; replaced by
//! regression tests when ADR-0052 part A is implemented. Design evidence for finding A of the atomic write and retry contract: the default sharing label
//! of an agent is a SECOND commit after the record's own. These tests characterise today's
//! behaviour (docs/adr/0052-atomic-write-and-retry-contract.md); they do not assert the proposal.
//! Synthetic data only.

use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::{Limits, MemoryService, NewMemory, ServiceError};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct Vault {
    #[allow(dead_code)]
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    _dir: TempDir,
}

fn open(dir: &TempDir, tune: &dyn Fn(&mut StoreOptions)) -> Arc<SqliteStore> {
    let cfg = VaultConfig::default();
    let mut options = StoreOptions::new(dir.path(), &cfg).unwrap();
    tune(&mut options);
    Arc::new(SqliteStore::open(options).unwrap())
}

fn service(store: &Arc<SqliteStore>) -> MemoryService<SqliteStore> {
    let cfg = VaultConfig::default();
    MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    )
}

/// Set up with normal limits, then reopen with the limits of the case.
fn vault(tune: &dyn Fn(&mut StoreOptions)) -> Vault {
    let dir = TempDir::new().unwrap();
    let init = init_vault(dir.path(), &InitOptions::default()).unwrap();
    let store = open(&dir, &|_| {});
    let svc = service(&store);
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let made = svc
        .create_principal(&owner, "agent", PrincipalKind::Agent, false)
        .unwrap();
    let grant = Grant {
        read: true,
        write: true,
        verify: false,
        admin: false,
    };
    svc.set_grant(&owner, &ws, &made.principal.id, grant)
        .unwrap();
    svc.set_provider(&owner, &ws, "external", "external")
        .unwrap();
    svc.set_binding(&owner, &ws, &made.principal.id, "external")
        .unwrap();
    svc.set_default_sharing(&owner, &ws, &made.principal.id, Privacy::Shareable)
        .unwrap();
    let agent = svc.authenticate(&made.token).unwrap();
    drop(svc);
    store.close();
    let store = open(&dir, tune);
    Vault {
        svc: service(&store),
        store,
        owner,
        agent,
        ws,
        _dir: dir,
    }
}

fn label(v: &Vault, id: &str) -> Privacy {
    v.svc.sharing_policy(&v.owner, &v.ws).unwrap().label(id)
}

fn note(title: &str) -> NewMemory {
    NewMemory {
        title: title.into(),
        content: "synthetic".into(),
        ..Default::default()
    }
}

#[test]
fn a_keyed_replay_never_restores_a_more_permissive_label() {
    let v = vault(&|_| {});
    let first = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), Some("key-label-0001"))
        .unwrap();
    let id = first.value.id.clone();
    assert!(!first.replayed);
    assert_eq!(
        label(&v, &id),
        Privacy::Shareable,
        "the default label applied"
    );
    // the owner narrows the record afterwards
    v.svc
        .set_sharing(&v.owner, &v.ws, &id, Privacy::LocalOnly)
        .unwrap();
    // the narrowed record is no longer visible to the agent, so its own replay is answered
    // NotFound: nothing leaks and nothing is written, but the agent cannot learn that its write
    // succeeded (finding A, consequence 3)
    let again = v
        .svc
        .create_memory(&v.agent, &v.ws, note("a"), Some("key-label-0001"));
    assert!(matches!(again, Err(ServiceError::NotFound)), "{again:?}");
    let all = v
        .svc
        .list_memories(&v.owner, &v.ws, None, None, Some(50), None)
        .unwrap()
        .items;
    assert_eq!(all.len(), 1, "no second record");
    assert_eq!(
        label(&v, &id),
        Privacy::LocalOnly,
        "a replay does not apply the default again"
    );
}

/// The default label is written by a second commit. An owner who narrows the record between the
/// two commits is overwritten by the later, unconditional policy row. The window is a few
/// microseconds, so this is a stress characterisation, not a deterministic proof: it is `#[ignore]`d
/// and run on demand (`cargo test -p memory-storage --test atomic_label -- --ignored --nocapture`).
#[test]
#[ignore = "stress characterisation of a narrow race; run on demand"]
fn the_default_label_commit_can_overwrite_a_narrowing_made_between_the_two_commits() {
    let v = vault(&|o| o.writer_delay = Duration::from_millis(10));
    let rounds = 40;
    let narrowed = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::atomic::AtomicBool::new(false);
    let mut overwritten = 0;
    std::thread::scope(|s| {
        let narrower = s.spawn(|| {
            let mut handled = std::collections::HashSet::new();
            let mut ids = Vec::new();
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                let page = v
                    .svc
                    .list_memories(&v.owner, &v.ws, None, None, Some(200), None)
                    .unwrap()
                    .items;
                for m in page {
                    if handled.insert(m.id.clone()) {
                        v.svc
                            .set_sharing(&v.owner, &v.ws, &m.id, Privacy::LocalOnly)
                            .unwrap();
                        narrowed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        ids.push(m.id);
                    }
                }
            }
            ids
        });
        for i in 0..rounds {
            v.svc
                .create_memory(&v.agent, &v.ws, note(&format!("r{i}")), None)
                .unwrap();
        }
        // let the narrower see the last record and its own write land
        std::thread::sleep(Duration::from_millis(500));
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        for id in narrower.join().unwrap() {
            if label(&v, &id) != Privacy::LocalOnly {
                overwritten += 1;
            }
        }
    });
    eprintln!(
        "records the owner narrowed: {}; later widened by the default label: {overwritten}",
        narrowed.load(std::sync::atomic::Ordering::SeqCst)
    );
}
