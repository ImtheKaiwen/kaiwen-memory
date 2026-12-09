//! M5-E: authorization reads the sharing policy narrowly (providers and bindings, then single
//! labels as of the same revision) instead of rebuilding it from the whole ledger. The full
//! rebuild (`sharing_policy`) is the oracle. SYNTHETIC text only.

use memory_core::context::Profile;
use memory_core::event::{Privacy, SharingPolicy};
use memory_core::inbox::InboxReads;
use memory_core::model::*;
use memory_core::validity::{RelationKind, ValidityFilter};
use memory_core::{CompileInput, Limits, MemoryService, NewMemory, RelationInput};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Vault {
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    dir: TempDir,
}

fn vault(readers: usize) -> Vault {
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
    let mut options = StoreOptions::new(dir.path(), &cfg).unwrap();
    options.readers = readers;
    let store = Arc::new(SqliteStore::open(options).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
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
    svc.set_provider(&owner, &ws, "cloud", "external").unwrap();
    svc.set_binding(&owner, &ws, &made.principal.id, "cloud")
        .unwrap();
    let agent = svc.authenticate(&made.token).unwrap();
    Vault {
        store,
        svc,
        owner,
        agent,
        ws,
        dir,
    }
}

impl Vault {
    fn add(&self, title: &str, share: Option<Privacy>) -> String {
        let new = NewMemory {
            title: title.into(),
            content: format!("{title} lantern"),
            ..NewMemory::default()
        };
        let id = self
            .svc
            .create_memory(&self.owner, &self.ws, new, None)
            .unwrap()
            .value
            .id;
        if let Some(l) = share {
            self.label(&id, l);
        }
        id
    }

    fn label(&self, id: &str, l: Privacy) {
        self.svc.set_sharing(&self.owner, &self.ws, id, l).unwrap();
    }

    fn found(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .svc
            .search(&self.agent, &self.ws, "lantern", None, Some(50), None)
            .unwrap()
            .items
            .into_iter()
            .map(|h| h.record.id)
            .collect();
        v.sort();
        v
    }

    fn session(&self) -> String {
        self.svc
            .create_session(&self.agent, &self.ws, None, "synthetic-client")
            .unwrap()
            .id
    }

    fn compiled(&self, session: &str) -> Vec<String> {
        let input = CompileInput {
            session_id: session.into(),
            query: Some("lantern".into()),
            project_id: None,
            profile: Profile::Task,
            budget_tokens: None,
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        let mut v: Vec<String> = self
            .svc
            .compile_context(&self.agent, &self.ws, input)
            .unwrap()
            .receipt
            .items
            .into_iter()
            .map(|i| i.memory_id)
            .collect();
        v.sort();
        v
    }
}

/// The narrow reads agree with the full rebuild at every revision there has ever been, also
/// when asked after later changes.
#[test]
fn narrow_reads_equal_the_full_policy_at_every_revision() {
    let v = vault(4);
    let ids: Vec<String> = (0..6).map(|i| v.add(&format!("r{i}"), None)).collect();
    let mut history: Vec<SharingPolicy> = Vec::new();
    let mut x = 0x2545_f491_u64;
    for _ in 0..120 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let pick = (x >> 8) as usize;
        match x % 4 {
            0 => {
                let lvl = ["trusted", "external", "none"][pick % 3];
                let name = ["cloud", "other"][(pick / 3) % 2];
                v.svc.set_provider(&v.owner, &v.ws, name, lvl).unwrap();
            }
            1 => {
                // refused when the target is not a registered provider
                let target = ["cloud", "other", "none"][pick % 3];
                let _ = v.svc.set_binding(&v.owner, &v.ws, &v.agent.id, target);
            }
            _ => {
                let l = [
                    Privacy::LocalOnly,
                    Privacy::TrustedAgents,
                    Privacy::Shareable,
                ][pick % 3];
                v.label(&ids[(pick / 3) % ids.len()], l);
            }
        }
        let full = v.store.sharing_policy(&v.ws).unwrap();
        let routes = v.store.sharing_routes(&v.ws).unwrap();
        assert_eq!(routes.revision, full.revision);
        assert_eq!(routes.providers, full.providers);
        assert_eq!(routes.bindings, full.bindings);
        assert!(routes.labels.is_empty());
        history.push(full);
    }
    for full in history {
        for id in ids.iter().map(String::as_str).chain(["mem_unknown"]) {
            let got = v.store.sharing_label(&v.ws, id, full.revision).unwrap();
            assert_eq!(got, full.label(id), "revision {}", full.revision);
        }
    }
}

#[test]
fn label_provider_and_binding_changes_apply_to_the_next_request() {
    let v = vault(4);
    let a = v.add("alpha", Some(Privacy::Shareable));
    let b = v.add("beta", Some(Privacy::TrustedAgents));
    let _local = v.add("gamma", None);
    let s = v.session();
    assert_eq!(v.found(), vec![a.clone()]);
    assert_eq!(v.compiled(&s), vec![a.clone()]);

    // provider change
    v.svc
        .set_provider(&v.owner, &v.ws, "cloud", "trusted")
        .unwrap();
    let mut both = vec![a.clone(), b.clone()];
    both.sort();
    assert_eq!(v.found(), both);
    assert_eq!(v.compiled(&s), both);

    // label withdrawn
    v.label(&a, Privacy::LocalOnly);
    assert_eq!(v.found(), vec![b.clone()]);
    assert_eq!(v.compiled(&s), vec![b.clone()]);
    assert!(v.svc.get_memory(&v.agent, &v.ws, &a).is_err());
    assert!(v.svc.get_memory(&v.agent, &v.ws, &b).is_ok());

    // binding removed: nothing is shared
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "none")
        .unwrap();
    assert!(v.svc.get_memory(&v.agent, &v.ws, &b).is_err());
    assert!(
        v.svc
            .search(&v.agent, &v.ws, "lantern", None, None, None)
            .is_err()
    );

    // grant removed
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "cloud")
        .unwrap();
    assert!(v.svc.get_memory(&v.agent, &v.ws, &b).is_ok());
    let none = Grant {
        read: false,
        write: false,
        verify: false,
        admin: false,
    };
    v.svc.set_grant(&v.owner, &v.ws, &v.agent.id, none).unwrap();
    assert!(v.svc.get_memory(&v.agent, &v.ws, &b).is_err());
}

/// With ONE reader, a label read that took a second reader inside a read view would wait for the
/// busy timeout and then withhold. The reviewed reads and compilation must do neither.
#[test]
fn reviewed_reads_need_no_second_reader_and_withhold_hidden_dependents() {
    let v = vault(1);
    let base = v.add("base", Some(Privacy::Shareable));
    let shown = v.add("shown", Some(Privacy::Shareable));
    let hidden = v.add("hidden", None);
    for src in [&shown, &hidden] {
        let input = RelationInput {
            kind: RelationKind::DependsOn,
            src: src.clone(),
            dst: base.clone(),
            track: memory_core::Track::Revision,
        };
        v.svc.add_relation(&v.owner, &v.ws, input, None).unwrap();
    }
    let started = Instant::now();
    let (record, review) = v.svc.get_memory_reviewed(&v.agent, &v.ws, &base).unwrap();
    assert_eq!(record.id, base);
    let text = format!("{review:?}");
    assert!(!text.contains(&hidden), "{text}");
    let page = v
        .svc
        .search_reviewed(
            &v.agent,
            &v.ws,
            "lantern",
            None,
            ValidityFilter::default(),
            None,
            None,
        )
        .unwrap();
    assert_eq!(page.items.len(), 2);
    let s = v.session();
    assert_eq!(v.compiled(&s).len(), 2);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "a request waited for a reader"
    );
}

/// A change committed while requests run is seen whole or not at all, and never after it was
/// acknowledged as withdrawn.
#[test]
fn concurrent_label_changes_never_disclose_a_withdrawn_record_afterwards() {
    let v = vault(4);
    let keep = v.add("keep", Some(Privacy::Shareable));
    let flip = v.add("flip", Some(Privacy::Shareable));
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            for i in 0..40 {
                v.label(
                    &flip,
                    if i % 2 == 0 {
                        Privacy::LocalOnly
                    } else {
                        Privacy::Shareable
                    },
                );
            }
            v.label(&flip, Privacy::LocalOnly);
        });
        while !writer.is_finished() {
            match v.svc.search(&v.agent, &v.ws, "lantern", None, None, None) {
                Ok(page) => assert!(page.items.iter().any(|h| h.record.id == keep)),
                Err(e) => assert!(format!("{e:?}").contains("POLICY_CHANGING"), "{e:?}"),
            }
        }
    });
    assert_eq!(v.found(), vec![keep]);
    assert!(v.svc.get_memory(&v.agent, &v.ws, &flip).is_err());
}

#[test]
fn a_restored_vault_answers_from_its_own_ledger() {
    let v = vault(4);
    let a = v.add("alpha", Some(Privacy::Shareable));
    let b = v.add("beta", Some(Privacy::Shareable));
    v.label(&b, Privacy::LocalOnly);
    let full = v.store.sharing_policy(&v.ws).unwrap();
    let backup = v.dir.path().join("backup.db");
    memory_storage::backup_database(&v.store.paths().db(), &backup, Duration::from_secs(5))
        .unwrap();
    // changed after the backup: the restored vault must not know
    v.label(&a, Privacy::LocalOnly);
    let target = TempDir::new().unwrap();
    let dest = target.path().join("restored");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &backup,
            target: &dest,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    let cfg = VaultConfig::default();
    let restored = SqliteStore::open(StoreOptions::new(&dest, &cfg).unwrap()).unwrap();
    let routes = restored.sharing_routes(&v.ws).unwrap();
    assert_eq!(routes.revision, full.revision);
    assert_eq!(routes.bindings, full.bindings);
    for id in [&a, &b] {
        assert_eq!(
            restored.sharing_label(&v.ws, id, routes.revision).unwrap(),
            full.label(id)
        );
    }
}
