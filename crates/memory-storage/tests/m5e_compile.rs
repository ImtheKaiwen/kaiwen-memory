//! M5-E: context compilation uses the materialized eligibility metadata and lists pinned and kind
//! records through ordered indexes. The same vault compiled with SQLite deciding eligibility is
//! the reference. SYNTHETIC text only.

use memory_core::context::Profile;
use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{CompileInput, Limits, MemoryService, NewMemory, RelationInput};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

type Service = MemoryService<SqliteStore>;

fn open(dir: &TempDir, snapshot: bool) -> (Arc<SqliteStore>, Service) {
    let cfg = VaultConfig::default();
    let mut options = StoreOptions::new(dir.path(), &cfg).unwrap();
    options.eligibility = snapshot;
    options.eligibility_min_records = 0;
    let store = Arc::new(SqliteStore::open(options).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    (store, svc)
}

/// Everything a compilation decided, without identifiers of the compilation itself.
fn package(svc: &Service, who: &Principal, ws: &str, session: &str, profile: Profile) -> String {
    let input = CompileInput {
        session_id: session.into(),
        query: matches!(profile, Profile::Task | Profile::Detailed)
            .then(|| "lantern harbour".to_string()),
        project_id: None,
        profile,
        budget_tokens: Some(4000),
        max_bytes: None,
        destination: None,
        include_historical: profile == Profile::Detailed,
        base_context_id: None,
    };
    let c = svc.compile_context(who, ws, input).unwrap();
    format!(
        "{:?}\n{:?}\n{}\n{}",
        c.receipt.items, c.receipt.exclusions, c.receipt.complete, c.text
    )
}

#[test]
fn packages_equal_the_sqlite_reference_for_every_profile_and_principal() {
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

    let (ws, agent_token, sessions) = {
        let (_store, svc) = open(&dir, false);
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

        let mut ids = Vec::new();
        // more withheld pinned records than are ever listed, and every kind that is listed
        for i in 0..90 {
            let kind = [
                MemoryKind::Note,
                MemoryKind::Preference,
                MemoryKind::Decision,
                MemoryKind::VerifiedResult,
            ][i % 4];
            let new = NewMemory {
                title: format!("record {i}"),
                content: format!(
                    "{} text {i}",
                    if i % 3 == 0 { "lantern" } else { "harbour" }
                ),
                kind: (kind != MemoryKind::VerifiedResult).then_some(kind),
                pinned: Some(i % 11 == 0 || (i > 20 && i % 2 == 1)),
                ..NewMemory::default()
            };
            let id = svc.create_memory(&owner, &ws, new, None).unwrap().value.id;
            // pinned records 0, 11 are shared; the many later ones are local only
            if i % 2 == 0 || i == 11 {
                svc.set_sharing(&owner, &ws, &id, Privacy::Shareable)
                    .unwrap();
            }
            ids.push(id);
        }
        // one record resting on a local one, one chain of shared ones
        for (src, dst) in [(2, 5), (4, 6), (6, 8)] {
            let input = RelationInput {
                kind: RelationKind::DependsOn,
                src: ids[src].clone(),
                dst: ids[dst].clone(),
                track: memory_core::Track::Revision,
            };
            svc.add_relation(&owner, &ws, input, None).unwrap();
        }
        for i in [10, 22] {
            let rev = svc.get_memory(&owner, &ws, &ids[i]).unwrap().rev;
            svc.archive_memory(&owner, &ws, &ids[i], rev, None, None)
                .unwrap();
        }
        let agent = svc.authenticate(&made.token).unwrap();
        let sessions = [&owner, &agent].map(|p| {
            svc.create_session(p, &ws, None, "synthetic-client")
                .unwrap()
                .id
        });
        (ws, made.token, sessions)
    };

    let profiles = [
        Profile::Bootstrap,
        Profile::Preferences,
        Profile::Project,
        Profile::Task,
        Profile::Detailed,
    ];
    let run = |svc: &Service| -> Vec<String> {
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let agent = svc.authenticate(&agent_token).unwrap();
        let mut out = Vec::new();
        for (who, session) in [&owner, &agent].into_iter().zip(&sessions) {
            for p in profiles {
                // the owner's pinned records do not all fit: compare the refusal as well
                out.push(
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        package(svc, who, &ws, session, p)
                    }))
                    .unwrap_or_else(|_| "refused".into()),
                );
            }
        }
        out
    };

    let reference = {
        let (_store, svc) = open(&dir, false);
        run(&svc)
    };
    let (store, svc) = open(&dir, true);
    let first = run(&svc);
    assert!(store.wait_eligibility_idle(Duration::from_secs(30)));
    let before = store.eligibility_counters().hits;
    let second = run(&svc);
    assert!(
        store.eligibility_counters().hits > before,
        "the compiler did not use the snapshot"
    );
    assert_eq!(first, reference);
    assert_eq!(second, reference);
    // the comparison is not empty
    let delivered = reference.iter().filter(|r| r.contains("record ")).count();
    assert!(delivered >= 5, "{delivered} packages carried records");
}
