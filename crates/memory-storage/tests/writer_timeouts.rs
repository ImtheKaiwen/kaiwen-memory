//! The three origins of `Timeout`, each forced deterministically, and what each leaves behind.
//! An external connection holds the SQLite write lock, so the writer cannot commit until the test
//! releases it: no sleep decides an outcome. The small limits are test options only.

use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::store::Store;
use memory_core::validity::RelationKind;
use memory_core::{Limits, MemoryService, NewMemory, RelationInput, ServiceError};
use memory_storage::{
    InitOptions, SqliteStore, StoreOptions, TimeoutOrigin, VaultConfig, WriterPhase, init_vault,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Vault {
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

/// Holds the SQLite write lock until dropped.
fn lock(v: &Vault) -> rusqlite::Connection {
    let c = rusqlite::Connection::open(v.store.paths().db()).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    c
}

fn note(title: &str) -> NewMemory {
    NewMemory {
        title: title.into(),
        content: "synthetic".into(),
        ..Default::default()
    }
}

fn titles(v: &Vault) -> Vec<String> {
    let mut out: Vec<String> = v
        .svc
        .search(&v.owner, &v.ws, "synthetic", None, Some(50), None)
        .unwrap()
        .items
        .into_iter()
        .map(|h| h.record.body.title)
        .collect();
    out.sort();
    out
}

fn wait_for(v: &Vault, n: usize) {
    let until = Instant::now() + Duration::from_secs(60);
    while titles(v).len() < n {
        assert!(Instant::now() < until, "the admitted write never committed");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The writer waits long for the lock; the caller gives up first.
fn short_ack(o: &mut StoreOptions) {
    o.ack_timeout = Duration::from_millis(200);
    o.busy_timeout = Duration::from_secs(60);
}

#[test]
fn an_expired_acknowledgement_still_commits_once_and_a_keyed_retry_replays() {
    let v = vault(&short_ack);
    let held = lock(&v);
    let first = v
        .svc
        .create_memory(&v.owner, &v.ws, note("first"), Some("k1"));
    assert_eq!(first.map(drop), Err(ServiceError::Timeout));
    let r = v.store.last_timeout().unwrap();
    assert_eq!(r.origin, TimeoutOrigin::AckWait);
    assert_eq!(r.writer_phase, WriterPhase::Begin, "{r:?}");
    assert!(r.taken_after.is_some() && !r.reply_was_ready, "{r:?}");
    // a second write queues behind it: admitted, not yet taken
    let second = v
        .svc
        .create_memory(&v.owner, &v.ws, note("second"), Some("k2"));
    assert_eq!(second.map(drop), Err(ServiceError::Timeout));
    assert_eq!(v.store.last_timeout().unwrap().taken_after, None);
    assert!(titles(&v).is_empty(), "nothing is visible while locked");
    drop(held);
    wait_for(&v, 2);
    for (title, key) in [("first", "k1"), ("second", "k2")] {
        let again = v
            .svc
            .create_memory(&v.owner, &v.ws, note(title), Some(key))
            .unwrap();
        assert!(again.replayed, "{title}");
    }
    assert_eq!(titles(&v), ["first", "second"]);
}

#[test]
fn without_a_key_a_retry_after_an_unknown_outcome_duplicates() {
    // documents the contract: nothing retries automatically, and only a key makes a retry safe
    let v = vault(&short_ack);
    let held = lock(&v);
    let first = v.svc.create_memory(&v.owner, &v.ws, note("same"), None);
    assert_eq!(first.map(drop), Err(ServiceError::Timeout));
    drop(held);
    wait_for(&v, 1);
    v.svc
        .create_memory(&v.owner, &v.ws, note("same"), None)
        .unwrap();
    assert_eq!(titles(&v), ["same", "same"]);
}

#[test]
fn sqlite_busy_commits_nothing_and_the_retry_is_a_first_write() {
    let v = vault(&|o| o.busy_timeout = Duration::from_millis(100));
    let held = lock(&v);
    let first = v
        .svc
        .create_memory(&v.owner, &v.ws, note("first"), Some("k1"));
    assert_eq!(first.map(drop), Err(ServiceError::Timeout));
    let r = v.store.last_timeout().unwrap();
    assert_eq!(r.origin, TimeoutOrigin::SqliteBusy);
    assert_eq!(r.writer_phase, WriterPhase::Begin, "{r:?}");
    drop(held);
    let again = v
        .svc
        .create_memory(&v.owner, &v.ws, note("first"), Some("k1"))
        .unwrap();
    assert!(!again.replayed);
    assert_eq!(titles(&v), ["first"]);
}

#[test]
fn an_exhausted_read_pool_is_its_own_origin() {
    let v = vault(&|o| {
        o.readers = 1;
        o.busy_timeout = Duration::from_millis(100);
    });
    let mut inner = None;
    v.store
        .read_view(&v.ws, &mut |_| {
            inner = Some(v.store.workspace(&v.ws).map(drop));
            Ok(())
        })
        .unwrap();
    assert!(inner.unwrap().is_err());
    assert_eq!(
        v.store.last_timeout().unwrap().origin,
        TimeoutOrigin::ReaderLease
    );
}

#[test]
fn a_relation_with_an_unknown_outcome_is_added_once() {
    let v = vault(&short_ack);
    let add = |t: &str| {
        v.svc
            .create_memory(&v.owner, &v.ws, note(t), None)
            .unwrap()
            .value
            .id
    };
    let (new, old) = (add("new"), add("old"));
    let input = || RelationInput {
        kind: RelationKind::Supersedes,
        src: new.clone(),
        dst: old.clone(),
        track: memory_core::Track::Revision,
    };
    let held = lock(&v);
    let first = v.svc.add_relation(&v.owner, &v.ws, input(), Some("r1"));
    assert_eq!(first.map(drop), Err(ServiceError::Timeout));
    drop(held);
    wait_for(&v, 1); // the superseded record leaves current search
    let again = v
        .svc
        .add_relation(&v.owner, &v.ws, input(), Some("r1"))
        .unwrap();
    assert!(again.replayed);
}

#[test]
fn an_unknown_outcome_loses_the_default_sharing_label_towards_less_visibility() {
    // The default label of an agent is a second write after the commit. When the first one times
    // out, the second is never made, and a replay does not make it: the record stays local_only.
    let v = vault(&short_ack);
    let held = lock(&v);
    let first = v
        .svc
        .create_memory(&v.agent, &v.ws, note("mine"), Some("a1"));
    assert_eq!(first.map(drop), Err(ServiceError::Timeout));
    drop(held);
    wait_for(&v, 1);
    let again = v
        .svc
        .create_memory(&v.agent, &v.ws, note("mine"), Some("a1"));
    // the author may no longer see what it wrote, or sees it as a replay; never more than that
    if let Ok(w) = &again {
        assert!(w.replayed);
    }
    let id = v
        .svc
        .search(&v.owner, &v.ws, "synthetic", None, Some(5), None)
        .unwrap()
        .items[0]
        .record
        .id
        .clone();
    let policy = v.svc.sharing_policy(&v.owner, &v.ws).unwrap();
    assert_eq!(policy.label(&id), Privacy::LocalOnly);
}
