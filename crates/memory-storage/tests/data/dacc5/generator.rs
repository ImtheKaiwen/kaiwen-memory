//! Generator of the authentic `dacc-5` receipt fixture (WP-01). NOT compiled in this tree: it is
//! run in a checkout of the pre-PR-51 baseline 831efe4dde64281f64604a9cb8735f3d093e2901, where the
//! compiler is `dacc-5` and the schema is 16. See README.md in this directory for the commands.
//! Synthetic data only.

use memory_core::context::{DeliveryState, Profile};
use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{CompileInput, Limits, MemoryService, NewMemory, RelationInput, Track};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;

const QUERY: &str = "lantern harbour compass";

#[test]
#[ignore = "fixture generator: run only in the 831efe4 baseline checkout"]
fn generate_dacc5_fixture() {
    let out = std::path::PathBuf::from(std::env::var("KAIWEN_DACC5_OUT").expect("output dir"));
    assert!(!out.exists(), "the output directory must not exist");
    let cfg = VaultConfig::default();
    let init = init_vault(
        &out,
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(&out, &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(store.clone(), Limits::default(), cfg.search_config().unwrap());
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic-dacc5").unwrap().id;
    let project = svc.create_project(&owner, &ws, "here").unwrap().id;
    let add = |title: &str, content: &str, pinned: bool, label: Privacy| {
        let id = svc
            .create_memory(
                &owner,
                &ws,
                NewMemory {
                    project_id: Some(project.clone()),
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
        svc.set_sharing(&owner, &ws, &id, label).unwrap();
        id
    };
    let pinned = add("pinned rule", "always cite the harbour log", true, Privacy::TrustedAgents);
    let a = add("route", "lantern harbour compass route", false, Privacy::TrustedAgents);
    let support = add("support", "tide table of the harbour", false, Privacy::TrustedAgents);
    let b = add("harbour", "lantern harbour depends on the tide table", false, Privacy::TrustedAgents);
    let narrowed = add("compass", "the compass lantern was repaired", false, Privacy::TrustedAgents);
    let redacted = add("secret", "lantern harbour compass zebra-marker", false, Privacy::TrustedAgents);
    let local = add("local", "lantern harbour compass local-marker", false, Privacy::LocalOnly);
    svc.add_relation(
        &owner,
        &ws,
        RelationInput {
            kind: RelationKind::DependsOn,
            src: b.clone(),
            dst: support.clone(),
            track: Track::Revision,
        },
        None,
    )
    .unwrap();
    // a restricted agent: may read trusted_agents records, never local_only ones
    let made = svc
        .create_principal(&owner, "external", PrincipalKind::Agent, false)
        .unwrap();
    let grant = Grant {
        read: true,
        write: true, // sessions need write access
        verify: false,
        admin: false,
    };
    svc.set_grant(&owner, &ws, &made.principal.id, grant).unwrap();
    svc.set_provider(&owner, &ws, "vendor-a", "trusted").unwrap();
    svc.set_binding(&owner, &ws, &made.principal.id, "vendor-a")
        .unwrap();
    let agent = svc.authenticate(&made.token).unwrap();
    let compile = |p: &Principal| {
        let s = svc
            .create_session(p, &ws, Some(&project), "synthetic-client")
            .unwrap();
        let c = svc
            .compile_context(
                p,
                &ws,
                CompileInput {
                    session_id: s.id.clone(),
                    query: Some(QUERY.into()),
                    project_id: Some(project.clone()),
                    profile: Profile::Task,
                    budget_tokens: None,
                    max_bytes: None,
                    destination: None,
                    include_historical: false,
                    base_context_id: None,
                },
            )
            .unwrap();
        (s.id, c)
    };
    let (owner_session, owner_ctx) = compile(&owner);
    for st in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
        svc.report_delivery(&owner, &ws, &owner_ctx.receipt.id, st)
            .unwrap();
    }
    let (agent_session, agent_ctx) = compile(&agent);
    assert_eq!(owner_ctx.receipt.compiler_version, "dacc-5");
    let manifest = serde_json::json!({
        "generated_by": "crates/memory-storage/tests/data/dacc5/generator.rs",
        "baseline_commit": "831efe4dde64281f64604a9cb8735f3d093e2901",
        "schema_version": 16,
        "compiler_version": owner_ctx.receipt.compiler_version,
        "policy_version": owner_ctx.receipt.policy_version,
        "query": QUERY,
        "workspace": ws,
        "project": project,
        "owner": {"id": owner.id, "name": owner.name},
        "agent": {"id": agent.id, "name": agent.name},
        "records": {"pinned": pinned, "a": a, "support": support, "b": b,
                    "narrowed": narrowed, "redacted": redacted, "local": local},
        "owner_receipt": {"id": owner_ctx.receipt.id, "session": owner_session, "text": owner_ctx.text},
        "agent_receipt": {"id": agent_ctx.receipt.id, "session": agent_session, "text": agent_ctx.text},
    });
    drop(svc);
    store.close();
    // the owner token is a secret of this synthetic vault: it is not part of the fixture
    std::fs::remove_file(memory_storage::VaultPaths::new(&out).owner_token()).unwrap();
    std::fs::write(
        out.join("fixture.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
