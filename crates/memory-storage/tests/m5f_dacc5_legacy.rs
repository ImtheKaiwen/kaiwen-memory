//! WP-01: receipts written by the AUTHENTIC pre-PR-51 compiler (`dacc-5`, schema 16) replayed by
//! the current code. The fixture in `tests/data/dacc5/` was generated at
//! 831efe4dde64281f64604a9cb8735f3d093e2901 (see its README). Each test opens its own copy, so the
//! upgrade (migration 16 to 17) runs on every copy and the fixture itself is never changed.
//! No production trigger is touched.

use memory_core::context::{DeliveryState, PackKind, Profile};
use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::{CompileInput, Limits, MemoryService};
use memory_storage::{SqliteStore, StoreOptions, VaultConfig};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

struct Legacy {
    dir: TempDir,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    m: Value,
    owner: Principal,
    agent: Principal,
    ws: String,
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dacc5")
}

fn open() -> Legacy {
    let dir = TempDir::new().unwrap();
    for f in ["vault.db", "config.json"] {
        std::fs::copy(data().join(f), dir.path().join(f)).unwrap();
    }
    for d in ["backups", "credentials", "logs"] {
        std::fs::create_dir_all(dir.path().join(d)).unwrap();
    }
    let m: Value =
        serde_json::from_str(&std::fs::read_to_string(data().join("fixture.json")).unwrap())
            .unwrap();
    assert_eq!(
        m["compiler_version"], "dacc-5",
        "an authentic pre-PR-51 receipt"
    );
    assert_eq!(m["schema_version"], 16);
    assert_eq!(
        schema(dir.path()),
        16,
        "the copy is the old schema before it is opened"
    );
    let cfg = VaultConfig::default();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    // principals as stored: the synthetic vault's tokens are not part of the fixture
    let owner = Principal {
        id: m["owner"]["id"].as_str().unwrap().into(),
        name: m["owner"]["name"].as_str().unwrap().into(),
        kind: PrincipalKind::User,
        is_admin: true,
    };
    let agent = Principal {
        id: m["agent"]["id"].as_str().unwrap().into(),
        name: m["agent"]["name"].as_str().unwrap().into(),
        kind: PrincipalKind::Agent,
        is_admin: false,
    };
    let ws = m["workspace"].as_str().unwrap().to_string();
    Legacy {
        dir,
        store,
        svc,
        m,
        owner,
        agent,
        ws,
    }
}

fn schema(dir: &Path) -> u32 {
    rusqlite::Connection::open(dir.join("vault.db"))
        .unwrap()
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .unwrap()
}

impl Legacy {
    fn s(&self, path: &[&str]) -> String {
        let mut v = &self.m;
        for p in path {
            v = &v[*p];
        }
        v.as_str().unwrap().to_string()
    }
    fn receipt_text(&self, which: &str) -> String {
        self.s(&[which, "text"])
    }
    fn replay(&self, p: &Principal, which: &str) -> memory_core::Replay {
        self.svc
            .replay_context(p, &self.ws, &self.s(&[which, "id"]))
            .unwrap()
    }
    fn content(&self, record: &str) -> String {
        // the content marker of a record as rendered in the receipts
        match record {
            "narrowed" => "the compass lantern was repaired".into(),
            "redacted" => "zebra-marker".into(),
            "local" => "local-marker".into(),
            _ => unreachable!(),
        }
    }
}

#[test]
fn the_upgraded_legacy_receipts_replay_exactly_without_inference_search_or_ranking() {
    let l = open();
    assert_eq!(schema(l.dir.path()), memory_storage::migrate::latest());
    let r = l
        .svc
        .inspect_receipt(&l.owner, &l.ws, &l.s(&["owner_receipt", "id"]))
        .unwrap();
    assert_eq!(r.receipt.compiler_version, "dacc-5");
    assert!(
        r.receipt.retrieval.is_none(),
        "a dacc-5 receipt has no retrieval block"
    );
    assert!(r.receipt.items.iter().all(|i| i.provenance.is_none()));
    // replay reads no candidate, runs no snapshot and walks no graph: the store's read seam (which
    // fires on the hybrid read, the compiler snapshot and as-of edges) is never reached; and the
    // replay API takes no embedder at all, so no model can run
    let reads = Arc::new(AtomicUsize::new(0));
    let seen = reads.clone();
    l.store.read_hook().set(Some(Box::new(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    })));
    for (p, which) in [(&l.owner, "owner_receipt"), (&l.agent, "agent_receipt")] {
        let rp = l.replay(p, which);
        assert_eq!(rp.fidelity, "exact", "{which}: {:?}", rp.reasons);
        assert_eq!(rp.text, l.receipt_text(which), "{which}");
        assert!(rp.reasons.is_empty() && rp.now_invalid.is_empty());
    }
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "no search or ranking read ran"
    );
    // the seam is live: a compilation (which does rank) reaches it
    l.svc
        .compile_context(
            &l.owner,
            &l.ws,
            CompileInput {
                session_id: l.s(&["owner_receipt", "session"]),
                query: Some(l.s(&["query"])),
                project_id: Some(l.s(&["project"])),
                profile: Profile::Task,
                budget_tokens: None,
                max_bytes: None,
                destination: None,
                include_historical: false,
                base_context_id: None,
            },
        )
        .unwrap();
    assert!(
        reads.load(Ordering::SeqCst) > 0,
        "the read seam fires on a compilation"
    );
    l.store.read_hook().set(None);
    // the agent's legacy receipt never held the local_only record, and its replay does not either
    assert!(
        !l.replay(&l.agent, "agent_receipt")
            .text
            .contains(&l.content("local"))
    );
}

#[test]
fn narrowed_authorization_of_the_compiling_principal_withholds_what_it_may_no_longer_receive() {
    let l = open();
    let narrowed = l.s(&["records", "narrowed"]);
    assert!(
        l.receipt_text("agent_receipt")
            .contains(&l.content("narrowed"))
    );
    // the SAME principal that compiled the receipt loses access to one of its records
    l.svc
        .set_sharing(&l.owner, &l.ws, &narrowed, Privacy::LocalOnly)
        .unwrap();
    let rp = l.replay(&l.agent, "agent_receipt");
    assert_eq!(rp.fidelity, "partial");
    assert!(!rp.text.contains(&l.content("narrowed")), "{}", rp.text);
    assert!(!rp.text.contains(&narrowed), "not even its id");
    assert!(
        rp.reasons.iter().any(|r| r.contains("withheld")),
        "{:?}",
        rp.reasons
    );
    // what it may still receive is still replayed
    assert!(rp.text.contains(&l.s(&["records", "a"])));
    // the owner's destination is local: its replay is unaffected
    assert_eq!(l.replay(&l.owner, "owner_receipt").fidelity, "exact");
    // the provider drops from trusted to external: every trusted_agents record is withheld
    l.svc
        .set_provider(&l.owner, &l.ws, "vendor-a", "external")
        .unwrap();
    let rp = l.replay(&l.agent, "agent_receipt");
    assert_eq!(rp.fidelity, "partial");
    for id in ["a", "b", "support", "redacted"] {
        assert!(
            !rp.text.contains(&l.s(&["records", id])),
            "{id}: {}",
            rp.text
        );
    }
    // read access to the workspace revoked: no replay at all
    l.svc
        .set_grant(&l.owner, &l.ws, &l.agent.id, Grant::default())
        .unwrap();
    assert!(
        l.svc
            .replay_context(&l.agent, &l.ws, &l.s(&["agent_receipt", "id"]))
            .is_err()
    );
}

#[test]
fn a_redacted_record_never_comes_back_through_a_legacy_replay() {
    let l = open();
    let redacted = l.s(&["records", "redacted"]);
    for which in ["owner_receipt", "agent_receipt"] {
        assert!(l.receipt_text(which).contains(&l.content("redacted")));
    }
    let request = RedactionRequest {
        memory_ids: vec![redacted.clone()],
        ..Default::default()
    };
    let (plan, _) = l
        .svc
        .redact(&l.owner, &l.ws, request.clone(), None)
        .unwrap();
    l.svc
        .redact(&l.owner, &l.ws, request, Some(&plan.token))
        .unwrap();
    for (p, which) in [(&l.owner, "owner_receipt"), (&l.agent, "agent_receipt")] {
        let rp = l.replay(p, which);
        assert_ne!(rp.fidelity, "exact", "{which}");
        assert!(
            !rp.text.contains(&l.content("redacted")),
            "{which}: {}",
            rp.text
        );
        assert!(
            !rp.text.contains("secret:"),
            "{which}: the title is gone too"
        );
    }
}

#[test]
fn a_confirmed_legacy_baseline_gives_a_full_package_with_compiler_changed() {
    let l = open();
    let base = l
        .svc
        .inspect_receipt(&l.owner, &l.ws, &l.s(&["owner_receipt", "id"]))
        .unwrap()
        .receipt;
    assert_eq!(base.state, DeliveryState::Confirmed);
    let c = l
        .svc
        .compile_context(
            &l.owner,
            &l.ws,
            CompileInput {
                session_id: l.s(&["owner_receipt", "session"]),
                query: Some(l.s(&["query"])),
                project_id: Some(l.s(&["project"])),
                profile: Profile::Task,
                budget_tokens: None,
                max_bytes: None,
                destination: None,
                include_historical: false,
                base_context_id: Some(base.id.clone()),
            },
        )
        .unwrap();
    assert_eq!(c.receipt.kind, PackKind::Full);
    assert_eq!(
        c.receipt.fallback_reason.as_deref(),
        Some("compiler_changed")
    );
    assert!(c.receipt.delta.is_none());
    // the new package is the current compiler's, and the legacy receipt still replays exactly
    assert_eq!(
        c.receipt.compiler_version,
        memory_core::context::COMPILER_VERSION
    );
    assert_eq!(l.replay(&l.owner, "owner_receipt").fidelity, "exact");
}
