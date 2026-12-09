//! Production tests: the application service over the real SQLite store, on temporary SYNTHETIC
//! vaults. These are production tests (not spike tests).

use memory_core::model::*;
use memory_core::search::Normalization;
use memory_core::{Limits, MemoryPatch, MemoryService, NewMemory, ServiceError as E, StoreError};
use memory_storage::{
    Fault, InitOptions, RestoreRequest, SqliteStore, StoreOptions, VaultConfig, VaultPaths,
    diagnose, init_vault, rebuild_index, restore_protected,
};
use std::sync::Arc;
use tempfile::TempDir;

struct Fx {
    dir: TempDir,
    store: Arc<SqliteStore>,
    svc: Arc<MemoryService<SqliteStore>>,
    owner: Principal,
    owner_token: String,
}

fn cfg_with(norm: &str, prefix: u8) -> VaultConfig {
    let mut c = VaultConfig::default();
    c.search.normalization = norm.into();
    c.search.prefix_len = prefix;
    c
}

fn open_in(
    dir: &std::path::Path,
    cfg: &VaultConfig,
    tweak: impl FnOnce(&mut StoreOptions),
) -> (Arc<SqliteStore>, Arc<MemoryService<SqliteStore>>) {
    let mut o = StoreOptions::new(dir, cfg).unwrap();
    tweak(&mut o);
    let store = Arc::new(SqliteStore::open(o).unwrap());
    let svc = Arc::new(MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    ));
    (store, svc)
}

fn fx_with(cfg: VaultConfig, tweak: impl FnOnce(&mut StoreOptions)) -> Fx {
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let (store, svc) = open_in(dir.path(), &cfg, tweak);
    let owner = svc.authenticate(&init.owner_token).unwrap();
    Fx {
        dir,
        store,
        svc,
        owner,
        owner_token: init.owner_token,
    }
}

fn fx() -> Fx {
    fx_with(VaultConfig::default(), |_| {})
}

impl Fx {
    fn ws(&self, name: &str) -> Workspace {
        self.svc.create_workspace(&self.owner, name).unwrap()
    }
    fn principal(
        &self,
        name: &str,
        kind: PrincipalKind,
        ws: &Workspace,
        grant: Grant,
    ) -> Principal {
        let created = self
            .svc
            .create_principal(&self.owner, name, kind, false)
            .unwrap();
        self.svc
            .set_grant(&self.owner, &ws.id, &created.principal.id, grant)
            .unwrap();
        if kind == PrincipalKind::Agent {
            // legitimate local access: the owner attests that this agent stays on the machine
            self.svc
                .set_binding(&self.owner, &ws.id, &created.principal.id, "local")
                .unwrap();
        }
        self.svc.authenticate(&created.token).unwrap()
    }
    fn mem(&self, ws: &Workspace, title: &str, content: &str) -> MemoryRecord {
        self.svc
            .create_memory(
                &self.owner,
                &ws.id,
                NewMemory {
                    title: title.into(),
                    content: content.into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
    }
}

const RW: Grant = Grant {
    read: true,
    write: true,
    verify: false,
    admin: false,
};
const RO: Grant = Grant {
    read: true,
    write: false,
    verify: false,
    admin: false,
};

fn raw(fx: &Fx) -> rusqlite::Connection {
    rusqlite::Connection::open(fx.dir.path().join("vault.db")).unwrap()
}

fn count(c: &rusqlite::Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

// ----------------------------------------------------------------------------- vault / init

#[test]
fn init_creates_a_vault_and_never_overwrites_one() {
    let d = TempDir::new().unwrap();
    let init = init_vault(d.path(), &InitOptions::default()).unwrap();
    assert!(init.owner_token.starts_with("kwn_"));
    for f in ["vault.db", "config.json", "credentials/owner.token"] {
        assert!(d.path().join(f).is_file(), "{f}");
    }
    assert_eq!(
        std::fs::read_to_string(&init.token_path).unwrap(),
        init.owner_token
    );
    // the token is not stored in the database, only its hash
    let c = rusqlite::Connection::open(d.path().join("vault.db")).unwrap();
    let hash: String = c
        .query_row("SELECT token_sha256 FROM principals", [], |r| r.get(0))
        .unwrap();
    assert_ne!(hash, init.owner_token);
    assert!(
        !std::fs::read(d.path().join("vault.db"))
            .unwrap()
            .windows(init.owner_token.len())
            .any(|w| w == init.owner_token.as_bytes()),
        "token must not appear in the database file"
    );
    assert!(matches!(
        init_vault(d.path(), &InitOptions::default()),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn vault_locations_in_synchronised_folders_or_repositories_are_refused() {
    let synced = std::path::Path::new("C:/Users/x/OneDrive/Desktop/vault");
    assert!(
        matches!(init_vault(synced, &InitOptions::default()), Err(StoreError::Invalid(m)) if m.contains("synchronised"))
    );
    assert!(!synced.exists());
    let in_repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("scratch-vault-must-not-exist");
    assert!(
        matches!(init_vault(&in_repo, &InitOptions::default()), Err(StoreError::Invalid(m)) if m.contains("source repository"))
    );
    assert!(!in_repo.exists());
}

#[test]
fn opening_without_a_vault_is_a_clear_error() {
    let d = TempDir::new().unwrap();
    let o = StoreOptions::new(d.path(), &VaultConfig::default()).unwrap();
    assert!(
        matches!(SqliteStore::open(o), Err(StoreError::Invalid(m)) if m.contains("kaiwen-memory init"))
    );
}

#[test]
fn history_tables_are_immutable() {
    let f = fx();
    let w = f.ws("w");
    let m = f.mem(&w, "t", "c");
    let c = raw(&f);
    for sql in [
        "UPDATE memory_revisions SET title = 'x'",
        "DELETE FROM memory_revisions",
        "UPDATE commits SET message = 'x'",
        "DELETE FROM commit_changes",
    ] {
        assert!(c.execute(sql, []).is_err(), "{sql}");
    }
    assert_eq!(
        f.svc.get_memory(&f.owner, &w.id, &m.id).unwrap().body.title,
        "t"
    );
}

// ----------------------------------------------------------------------------- CRUD / history

#[test]
fn memory_lifecycle_create_read_update_archive_with_a_linear_commit_history() {
    let f = fx();
    let w = f.ws("Project Alpha");
    let p = f.svc.create_project(&f.owner, &w.id, "backend").unwrap();
    assert_eq!(
        f.svc.list_projects(&f.owner, &w.id).unwrap(),
        vec![p.clone()]
    );
    let created = f
        .svc
        .create_memory(
            &f.owner,
            &w.id,
            NewMemory {
                project_id: Some(p.id.clone()),
                kind: Some(MemoryKind::Decision),
                title: "Use SQLite".into(),
                content: "WAL mode, synchronous FULL.".into(),
                importance: Some(80),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let m = created.value;
    assert_eq!(
        (m.rev, m.body.status, m.body.importance, m.body.pinned),
        (1, Status::Active, 80, true)
    );
    assert_eq!(m.body.source_kind, SourceKind::User);
    assert_eq!(
        m.body.verification,
        Verification::Unverified,
        "nothing is verified implicitly"
    );
    assert_eq!(f.svc.get_memory(&f.owner, &w.id, &m.id).unwrap(), m);
    let c1 = created.commit.unwrap();
    assert_eq!((c1.seq, c1.parent_commit_id.clone()), (1, None));

    let upd = f
        .svc
        .update_memory(
            &f.owner,
            &w.id,
            &m.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("WAL, FULL, single writer.".into()),
                importance: Some(90),
                message: Some("clarify".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!((upd.value.rev, upd.value.body.importance), (2, 90));
    let c2 = upd.commit.unwrap();
    assert_eq!(
        (c2.seq, c2.parent_commit_id.as_deref(), c2.message.as_str()),
        (2, Some(c1.commit_id.as_str()), "clarify")
    );

    let arch = f
        .svc
        .archive_memory(&f.owner, &w.id, &m.id, 2, None, None)
        .unwrap();
    assert_eq!(
        (arch.value.rev, arch.value.body.status),
        (3, Status::Archived)
    );

    let h = f.svc.history(&f.owner, &w.id, &m.id, true).unwrap();
    assert_eq!(
        h.iter()
            .map(|e| (e.rev, e.op, e.before_rev))
            .collect::<Vec<_>>(),
        [
            (1, ChangeOp::Create, None),
            (2, ChangeOp::Update, Some(1)),
            (3, ChangeOp::Archive, Some(2))
        ]
    );
    assert_eq!(
        h[0].body.content, "WAL mode, synchronous FULL.",
        "historical revisions are preserved"
    );
    assert_eq!(
        h[2].commit.parent_commit_id.as_deref(),
        Some(h[1].commit.commit_id.as_str())
    );
    assert!(
        f.svc
            .history(&f.owner, &w.id, &m.id, false)
            .unwrap()
            .iter()
            .all(|e| e.body.content.is_empty()),
        "content only on request"
    );
    // archived: hidden from ordinary retrieval, still readable and listable on request
    assert!(
        f.svc
            .list_memories(&f.owner, &w.id, None, None, None, None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        f.svc
            .list_memories(&f.owner, &w.id, None, Some(Status::Archived), None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(
        f.svc
            .search(&f.owner, &w.id, "SQLite", None, None, None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        f.svc
            .get_memory(&f.owner, &w.id, &m.id)
            .unwrap()
            .body
            .status,
        Status::Archived
    );
    assert!(
        matches!(
            f.svc.update_memory(
                &f.owner,
                &w.id,
                &m.id,
                MemoryPatch {
                    expected_revision: 3,
                    title: Some("x".into()),
                    ..Default::default()
                },
                None
            ),
            Err(E::InvalidArgument { .. })
        ),
        "archived memories are not edited"
    );
    // every commit has exactly one change; the chain is contiguous
    let c = raw(&f);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM commits"), 3);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM commit_changes"), 3);
    assert_eq!(count(&c, "SELECT commit_head FROM workspaces"), 3);
}

#[test]
fn listing_is_newest_first_deterministic_and_paginated_without_gaps_or_duplicates() {
    let f = fx();
    let w = f.ws("w");
    let ids: Vec<String> = (0..7)
        .map(|i| f.mem(&w, &format!("m{i}"), "c").id)
        .collect();
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..10 {
        let page = f
            .svc
            .list_memories(&f.owner, &w.id, None, None, Some(3), cursor.as_deref())
            .unwrap();
        seen.extend(page.items.iter().map(|r| r.id.clone()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 7);
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 7, "no duplicates");
    assert_eq!(
        sorted.iter().collect::<std::collections::HashSet<_>>(),
        ids.iter().collect::<std::collections::HashSet<_>>()
    );
    assert_eq!(
        f.svc
            .list_memories(&f.owner, &w.id, None, None, Some(3), None)
            .unwrap()
            .items
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>(),
        seen[..3],
        "stable across calls"
    );
    assert!(matches!(
        f.svc
            .list_memories(&f.owner, &w.id, None, None, Some(0), None),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        f.svc
            .list_memories(&f.owner, &w.id, None, None, Some(10_000), None),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        f.svc
            .list_memories(&f.owner, &w.id, None, None, None, Some("zz-not-a-cursor")),
        Err(E::InvalidArgument { .. })
    ));
}

#[test]
fn project_filter_and_unknown_projects() {
    let f = fx();
    let w = f.ws("w");
    let p1 = f.svc.create_project(&f.owner, &w.id, "p1").unwrap();
    let w2 = f.ws("w2");
    let foreign_project = f.svc.create_project(&f.owner, &w2.id, "p2").unwrap();
    f.svc
        .create_memory(
            &f.owner,
            &w.id,
            NewMemory {
                project_id: Some(p1.id.clone()),
                title: "in p1".into(),
                content: "alpha".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    f.mem(&w, "no project", "alpha");
    assert_eq!(
        f.svc
            .list_memories(&f.owner, &w.id, Some(&p1.id), None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        f.svc
            .search(&f.owner, &w.id, "alpha", Some(&p1.id), None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        f.svc
            .search(&f.owner, &w.id, "alpha", None, None, None)
            .unwrap()
            .items
            .len(),
        2
    );
    // a project of another workspace cannot be used
    let bad = f.svc.create_memory(
        &f.owner,
        &w.id,
        NewMemory {
            project_id: Some(foreign_project.id.clone()),
            title: "x".into(),
            ..Default::default()
        },
        None,
    );
    assert!(matches!(bad, Err(E::InvalidArgument { .. })));
    assert!(
        matches!(
            f.svc.create_project(&f.owner, &w.id, "P1"),
            Err(E::AlreadyExists(_))
        ),
        "names are unique per workspace, case-insensitively"
    );
    assert!(
        f.svc.create_project(&f.owner, &w2.id, "p1").is_ok(),
        "same name in another workspace is fine"
    );
}

// ----------------------------------------------------------------------------- isolation / authn / authz

#[test]
fn workspaces_are_isolated_and_foreign_objects_look_exactly_like_missing_ones() {
    let f = fx();
    let (w1, w2) = (f.ws("one"), f.ws("two"));
    let alice = f.principal("alice", PrincipalKind::User, &w1, RW);
    let bob = f.principal("bob", PrincipalKind::User, &w2, RW);
    let secret = f
        .svc
        .create_memory(
            &alice,
            &w1.id,
            NewMemory {
                title: "alice secret plan".into(),
                content: "launch codes zebra".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    let missing_ws = "ws_00000000000000000000000000000000";
    let missing_mem = "mem_00000000000000000000000000000000";
    // every operation bob can attempt against alice's workspace equals the same operation on a workspace that does not exist
    type Probe<'a> = (&'a str, Result<(), E>, Result<(), E>);
    let probes: Vec<Probe> = vec![
        (
            "get",
            f.svc.get_memory(&bob, &w1.id, &secret.id).map(drop),
            f.svc.get_memory(&bob, missing_ws, &secret.id).map(drop),
        ),
        (
            "list",
            f.svc
                .list_memories(&bob, &w1.id, None, None, None, None)
                .map(drop),
            f.svc
                .list_memories(&bob, missing_ws, None, None, None, None)
                .map(drop),
        ),
        (
            "search",
            f.svc
                .search(&bob, &w1.id, "zebra", None, None, None)
                .map(drop),
            f.svc
                .search(&bob, missing_ws, "zebra", None, None, None)
                .map(drop),
        ),
        (
            "history",
            f.svc.history(&bob, &w1.id, &secret.id, true).map(drop),
            f.svc.history(&bob, missing_ws, &secret.id, true).map(drop),
        ),
        (
            "update",
            f.svc
                .update_memory(
                    &bob,
                    &w1.id,
                    &secret.id,
                    MemoryPatch {
                        expected_revision: 1,
                        title: Some("pwned".into()),
                        ..Default::default()
                    },
                    None,
                )
                .map(drop),
            f.svc
                .update_memory(
                    &bob,
                    missing_ws,
                    &secret.id,
                    MemoryPatch {
                        expected_revision: 1,
                        title: Some("pwned".into()),
                        ..Default::default()
                    },
                    None,
                )
                .map(drop),
        ),
        (
            "archive",
            f.svc
                .archive_memory(&bob, &w1.id, &secret.id, 1, None, None)
                .map(drop),
            f.svc
                .archive_memory(&bob, missing_ws, &secret.id, 1, None, None)
                .map(drop),
        ),
        (
            "create",
            f.svc
                .create_memory(
                    &bob,
                    &w1.id,
                    NewMemory {
                        title: "x".into(),
                        ..Default::default()
                    },
                    None,
                )
                .map(drop),
            f.svc
                .create_memory(
                    &bob,
                    missing_ws,
                    NewMemory {
                        title: "x".into(),
                        ..Default::default()
                    },
                    None,
                )
                .map(drop),
        ),
        (
            "projects",
            f.svc.list_projects(&bob, &w1.id).map(drop),
            f.svc.list_projects(&bob, missing_ws).map(drop),
        ),
        (
            "create_project",
            f.svc.create_project(&bob, &w1.id, "p").map(drop),
            f.svc.create_project(&bob, missing_ws, "p").map(drop),
        ),
    ];
    for (name, foreign, missing) in probes {
        assert_eq!(
            foreign, missing,
            "{name}: foreign workspace must be indistinguishable from a missing one"
        );
        assert_eq!(foreign, Err(E::NotFound), "{name}");
    }
    // inside his own workspace the same memory id does not exist either, and ids never collide across workspaces
    assert_eq!(f.svc.get_memory(&bob, &w2.id, &secret.id), Err(E::NotFound));
    assert_eq!(
        f.svc.get_memory(&bob, &w2.id, missing_mem),
        Err(E::NotFound)
    );
    assert!(
        f.svc
            .search(&bob, &w2.id, "zebra", None, None, None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        f.svc
            .list_workspaces(&bob)
            .unwrap()
            .iter()
            .map(|w| w.name.as_str())
            .collect::<Vec<_>>(),
        ["two"],
        "workspace listing shows only granted workspaces"
    );
    assert_eq!(f.svc.list_workspaces(&f.owner).unwrap().len(), 2);
    assert!(
        f.svc.get_memory(&alice, &w1.id, &secret.id).is_ok(),
        "alice is unaffected"
    );
    // malformed identifiers are also just "not found"
    assert_eq!(
        f.svc.get_memory(&bob, "../etc", &secret.id),
        Err(E::NotFound)
    );
}

#[test]
fn authentication_and_permissions() {
    let f = fx();
    let w = f.ws("w");
    for bad in [
        "",
        "kwn_",
        "nope",
        &"kwn_".repeat(200),
        &format!("kwn_{}", "0".repeat(64)),
    ] {
        assert_eq!(f.svc.authenticate(bad), Err(E::Unauthenticated), "{bad:?}");
    }
    assert!(f.svc.authenticate(&f.owner_token).unwrap().is_admin);
    let reader = f.principal("reader", PrincipalKind::User, &w, RO);
    assert!(
        f.svc
            .list_memories(&reader, &w.id, None, None, None, None)
            .is_ok()
    );
    assert!(matches!(
        f.svc.create_memory(
            &reader,
            &w.id,
            NewMemory {
                title: "x".into(),
                ..Default::default()
            },
            None
        ),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc.create_workspace(&reader, "mine"),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc.create_project(&reader, &w.id, "p"),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc
            .create_principal(&reader, "x", PrincipalKind::User, false),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc.storage_status(&reader),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc.backup(&reader, &f.dir.path().join("b.db")),
        Err(E::Forbidden(_))
    ));
    assert!(
        matches!(
            f.svc.set_grant(&reader, &w.id, &reader.id, Grant::FULL),
            Err(E::Forbidden(_))
        ),
        "no self-escalation"
    );
    assert!(matches!(
        f.svc
            .create_principal(&f.owner, "agent-admin", PrincipalKind::Agent, true),
        Err(E::InvalidArgument { .. })
    ));
    assert!(
        matches!(
            f.svc
                .create_principal(&f.owner, "Reader", PrincipalKind::User, false),
            Err(E::AlreadyExists(_))
        ),
        "principal names are unique, case-insensitively"
    );
}

#[test]
fn agent_assertions_never_become_verified_or_user_decisions() {
    let f = fx();
    let w = f.ws("w");
    let agent = f.principal(
        "codex",
        PrincipalKind::Agent,
        &w,
        Grant {
            read: true,
            write: true,
            verify: true,
            admin: false,
        },
    );
    let user = f.principal(
        "kaan",
        PrincipalKind::User,
        &w,
        Grant {
            read: true,
            write: true,
            verify: true,
            admin: false,
        },
    );
    let plain_user = f.principal("pat", PrincipalKind::User, &w, RW);
    let new = |kind, ver| NewMemory {
        kind: Some(kind),
        verification: ver,
        title: "t".into(),
        content: "c".into(),
        evidence: vec![Evidence {
            kind: "test_artifact".into(),
            reference: "run-1".into(),
            note: None,
        }],
        ..Default::default()
    };
    // agents propose and observe; they do not decide, prefer or verify, even with a verify grant
    let p = f
        .svc
        .create_memory(
            &agent,
            &w.id,
            NewMemory {
                title: "maybe use WAL".into(),
                kind: Some(MemoryKind::Proposal),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    assert_eq!(
        (p.body.source_kind, p.body.verification),
        (SourceKind::Agent, Verification::Unverified)
    );
    assert_eq!(
        f.svc
            .create_memory(
                &agent,
                &w.id,
                NewMemory {
                    title: "default kind".into(),
                    ..Default::default()
                },
                None
            )
            .unwrap()
            .value
            .body
            .kind,
        MemoryKind::Observation
    );
    for k in [
        MemoryKind::Decision,
        MemoryKind::Preference,
        MemoryKind::VerifiedResult,
    ] {
        assert!(
            matches!(
                f.svc.create_memory(&agent, &w.id, new(k, None), None),
                Err(E::Forbidden(_))
            ),
            "{k:?}"
        );
    }
    assert!(matches!(
        f.svc.create_memory(
            &agent,
            &w.id,
            new(MemoryKind::Observation, Some(Verification::UserConfirmed)),
            None
        ),
        Err(E::Forbidden(_))
    ));
    // users: confirming needs the verify permission; tool verification is reserved
    assert!(matches!(
        f.svc.create_memory(
            &plain_user,
            &w.id,
            new(MemoryKind::Decision, Some(Verification::UserConfirmed)),
            None
        ),
        Err(E::Forbidden(_))
    ));
    let confirmed = f
        .svc
        .create_memory(
            &user,
            &w.id,
            new(MemoryKind::Decision, Some(Verification::UserConfirmed)),
            None,
        )
        .unwrap()
        .value;
    assert_eq!(confirmed.body.verification, Verification::UserConfirmed);
    assert!(matches!(
        f.svc.create_memory(
            &user,
            &w.id,
            new(MemoryKind::Note, Some(Verification::ToolVerified)),
            None
        ),
        Err(E::InvalidArgument { .. })
    ));
    assert!(
        matches!(
            f.svc.create_memory(
                &user,
                &w.id,
                NewMemory {
                    kind: Some(MemoryKind::VerifiedResult),
                    title: "r".into(),
                    ..Default::default()
                },
                None
            ),
            Err(E::InvalidArgument { .. })
        ),
        "a verified result needs confirmation and evidence"
    );
    assert!(
        f.svc
            .create_memory(
                &user,
                &w.id,
                new(
                    MemoryKind::VerifiedResult,
                    Some(Verification::UserConfirmed)
                ),
                None
            )
            .is_ok()
    );
    // agents cannot alter or archive user-authority or confirmed records
    assert!(matches!(
        f.svc.update_memory(
            &agent,
            &w.id,
            &confirmed.id,
            MemoryPatch {
                expected_revision: 1,
                title: Some("tampered".into()),
                ..Default::default()
            },
            None
        ),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc
            .archive_memory(&agent, &w.id, &confirmed.id, 1, None, None),
        Err(E::Forbidden(_))
    ));
    // changing the substance of a confirmed memory withdraws the confirmation
    let edited = f
        .svc
        .update_memory(
            &user,
            &w.id,
            &confirmed.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("changed".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    assert_eq!(edited.body.verification, Verification::Unverified);
    // an agent cannot promote its own proposal
    assert!(matches!(
        f.svc.update_memory(
            &agent,
            &w.id,
            &p.id,
            MemoryPatch {
                expected_revision: 1,
                verification: Some(Verification::UserConfirmed),
                ..Default::default()
            },
            None
        ),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        f.svc.update_memory(
            &agent,
            &w.id,
            &p.id,
            MemoryPatch {
                expected_revision: 1,
                kind: Some(MemoryKind::Decision),
                ..Default::default()
            },
            None
        ),
        Err(E::Forbidden(_))
    ));
}

// ----------------------------------------------------------------------------- validation

#[test]
fn invalid_input_is_rejected_before_it_reaches_storage() {
    let f = fx();
    let w = f.ws("w");
    let base = || NewMemory {
        title: "t".into(),
        content: "c".into(),
        ..Default::default()
    };
    let commits = || count(&raw(&f), "SELECT COUNT(*) FROM commits");
    let mk = |m: NewMemory| f.svc.create_memory(&f.owner, &w.id, m, None);
    assert!(matches!(
        mk(NewMemory {
            title: "".into(),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            title: "x".repeat(201),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            title: "a\u{7}b".into(),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            content: "x".repeat(64 * 1024 + 1),
            ..base()
        }),
        Err(E::PayloadTooLarge(_))
    ));
    assert!(matches!(
        mk(NewMemory {
            content: "a\u{0}b".into(),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            importance: Some(101),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            valid_from: Some("yesterday".into()),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            valid_from: Some("2026-12-03T10:00:00Z".into()),
            valid_to: Some("2026-12-01T10:00:00Z".into()),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            evidence: vec![Evidence {
                kind: "hearsay".into(),
                reference: "x".into(),
                note: None
            }],
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        mk(NewMemory {
            evidence: (0..21)
                .map(|i| Evidence {
                    kind: "url".into(),
                    reference: format!("https://e/{i}"),
                    note: None
                })
                .collect(),
            ..base()
        }),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        f.svc
            .create_memory(&f.owner, &w.id, base(), Some("bad key with spaces")),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        f.svc.create_workspace(&f.owner, "  "),
        Err(E::InvalidArgument { .. })
    ));
    assert!(matches!(
        f.svc.create_workspace(&f.owner, &"n".repeat(101)),
        Err(E::InvalidArgument { .. })
    ));
    assert_eq!(commits(), 0, "invalid requests never create commits");
    let m = mk(base()).unwrap().value;
    let upd = |p: MemoryPatch| f.svc.update_memory(&f.owner, &w.id, &m.id, p, None);
    assert!(
        matches!(
            upd(MemoryPatch {
                expected_revision: 0,
                title: Some("x".into()),
                ..Default::default()
            }),
            Err(E::InvalidArgument { .. })
        ),
        "no blind overwrite"
    );
    assert!(
        matches!(
            upd(MemoryPatch {
                expected_revision: 1,
                ..Default::default()
            }),
            Err(E::InvalidArgument { .. })
        ),
        "empty patch"
    );
    assert!(
        matches!(
            upd(MemoryPatch {
                expected_revision: 1,
                title: Some("t".into()),
                ..Default::default()
            }),
            Err(E::InvalidArgument { .. })
        ),
        "no-op patch"
    );
    assert!(matches!(
        f.svc
            .search(&f.owner, &w.id, &"q".repeat(501), None, None, None),
        Err(E::InvalidArgument { .. })
    ));
    assert_eq!(commits(), 1);
}

#[test]
fn turkish_and_unicode_content_is_preserved_exactly() {
    let f = fx();
    let w = f.ws("w");
    let text = "İstanbul'da şirketin ığdır çalışması: ÖĞRENCİ ışık üzümlü 日本語 😀\nikinci satır\t(sekme)";
    let m = f.mem(&w, "Türkçe başlık İ ı", text);
    let got = f.svc.get_memory(&f.owner, &w.id, &m.id).unwrap();
    assert_eq!(got.body.content, text);
    assert_eq!(got.body.title, "Türkçe başlık İ ı");
    assert_eq!(
        got.content_sha256,
        memory_core::ids::sha256_hex(text.as_bytes())
    );
    assert_eq!(
        f.svc.history(&f.owner, &w.id, &m.id, true).unwrap()[0]
            .body
            .content,
        text
    );
}

// ----------------------------------------------------------------------------- conflicts / idempotency / concurrency

#[test]
fn stale_updates_conflict_and_never_overwrite() {
    let f = fx();
    let w = f.ws("w");
    let m = f.mem(&w, "t", "v1");
    let up = |rev, text: &str| {
        f.svc.update_memory(
            &f.owner,
            &w.id,
            &m.id,
            MemoryPatch {
                expected_revision: rev,
                content: Some(text.into()),
                ..Default::default()
            },
            None,
        )
    };
    up(1, "from A").unwrap();
    assert_eq!(
        up(1, "from B"),
        Err(E::Conflict {
            memory_id: m.id.clone(),
            expected: 1,
            actual: 2
        })
    );
    assert_eq!(
        f.svc
            .get_memory(&f.owner, &w.id, &m.id)
            .unwrap()
            .body
            .content,
        "from A"
    );
    assert_eq!(
        f.svc.history(&f.owner, &w.id, &m.id, false).unwrap().len(),
        2
    );
    assert_eq!(
        f.svc.archive_memory(&f.owner, &w.id, &m.id, 1, None, None),
        Err(E::Conflict {
            memory_id: m.id.clone(),
            expected: 1,
            actual: 2
        })
    );
    assert_eq!(
        up(99, "future"),
        Err(E::Conflict {
            memory_id: m.id.clone(),
            expected: 99,
            actual: 2
        })
    );
}

#[test]
fn racing_writers_on_one_revision_produce_exactly_one_winner() {
    let f = fx();
    let w = f.ws("w");
    let m = f.mem(&w, "t", "v1");
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let (svc, owner, ws, id) = (f.svc.clone(), f.owner.clone(), w.id.clone(), m.id.clone());
            std::thread::spawn(move || {
                svc.update_memory(
                    &owner,
                    &ws,
                    &id,
                    MemoryPatch {
                        expected_revision: 1,
                        content: Some(format!("writer {i}")),
                        ..Default::default()
                    },
                    None,
                )
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(E::Conflict { .. })))
            .count(),
        15
    );
    let winner = results.iter().find_map(|r| r.as_ref().ok()).unwrap();
    assert_eq!(
        f.svc
            .get_memory(&f.owner, &w.id, &m.id)
            .unwrap()
            .body
            .content,
        winner.value.body.content
    );
    assert_eq!(
        f.svc.history(&f.owner, &w.id, &m.id, false).unwrap().len(),
        2
    );
}

#[test]
fn idempotent_retries_never_duplicate_commits() {
    let f = fx();
    let w = f.ws("w");
    let new = || NewMemory {
        title: "once".into(),
        content: "payload".into(),
        ..Default::default()
    };
    let first = f
        .svc
        .create_memory(&f.owner, &w.id, new(), Some("k1"))
        .unwrap();
    assert!(!first.replayed);
    let again = f
        .svc
        .create_memory(&f.owner, &w.id, new(), Some("k1"))
        .unwrap();
    assert!(again.replayed);
    assert_eq!(
        (
            again.value.id.as_str(),
            again.commit.as_ref().unwrap().commit_id.as_str()
        ),
        (
            first.value.id.as_str(),
            first.commit.as_ref().unwrap().commit_id.as_str()
        )
    );
    assert_eq!(
        f.svc.create_memory(
            &f.owner,
            &w.id,
            NewMemory {
                title: "different".into(),
                ..new()
            },
            Some("k1")
        ),
        Err(E::IdempotencyMismatch).map(|_: ()| unreachable!())
    );
    assert_eq!(count(&raw(&f), "SELECT COUNT(*) FROM commits"), 1);
    // an update retried after the record moved on still replays the ORIGINAL result
    let u = f
        .svc
        .update_memory(
            &f.owner,
            &w.id,
            &first.value.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("v2".into()),
                ..Default::default()
            },
            Some("k-upd"),
        )
        .unwrap();
    f.svc
        .update_memory(
            &f.owner,
            &w.id,
            &first.value.id,
            MemoryPatch {
                expected_revision: 2,
                content: Some("v3".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let replay = f
        .svc
        .update_memory(
            &f.owner,
            &w.id,
            &first.value.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("v2".into()),
                ..Default::default()
            },
            Some("k-upd"),
        )
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.value.rev, u.value.rev);
    assert_eq!(
        f.svc
            .get_memory(&f.owner, &w.id, &first.value.id)
            .unwrap()
            .rev,
        3
    );
    // the same key without idempotency semantics is a plain conflict
    assert!(matches!(
        f.svc.update_memory(
            &f.owner,
            &w.id,
            &first.value.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("v2".into()),
                ..Default::default()
            },
            None
        ),
        Err(E::Conflict { .. })
    ));
}

#[test]
fn idempotency_keys_are_scoped_by_workspace_and_principal() {
    let f = fx();
    let (w1, w2) = (f.ws("w1"), f.ws("w2"));
    let other = f.principal("other", PrincipalKind::User, &w1, RW);
    let new = |t: &str| NewMemory {
        title: t.into(),
        ..Default::default()
    };
    let a = f
        .svc
        .create_memory(&f.owner, &w1.id, new("a"), Some("same"))
        .unwrap();
    let b = f
        .svc
        .create_memory(&f.owner, &w2.id, new("b"), Some("same"))
        .unwrap();
    let c = f
        .svc
        .create_memory(&other, &w1.id, new("c"), Some("same"))
        .unwrap();
    assert!(
        !a.replayed && !b.replayed && !c.replayed,
        "the same key in another workspace or by another principal is independent"
    );
    assert!(matches!(
        f.svc
            .create_memory(&f.owner, &w2.id, new("changed"), Some("same")),
        Err(E::IdempotencyMismatch)
    ));
    assert_eq!(count(&raw(&f), "SELECT COUNT(*) FROM commits"), 3);
}

#[test]
fn concurrent_identical_retries_commit_once() {
    let f = fx();
    let w = f.ws("w");
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let (svc, owner, ws) = (f.svc.clone(), f.owner.clone(), w.id.clone());
            std::thread::spawn(move || {
                svc.create_memory(
                    &owner,
                    &ws,
                    NewMemory {
                        title: "dup".into(),
                        content: "x".into(),
                        ..Default::default()
                    },
                    Some("retry-key"),
                )
                .unwrap()
            })
        })
        .collect();
    let rs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(rs.iter().filter(|r| !r.replayed).count(), 1);
    assert!(rs.iter().all(|r| r.value.id == rs[0].value.id));
    assert_eq!(count(&raw(&f), "SELECT COUNT(*) FROM current_state"), 1);
    assert_eq!(count(&raw(&f), "SELECT COUNT(*) FROM commits"), 1);
}

#[test]
fn concurrent_independent_writers_lose_no_acknowledged_commit() {
    let f = fx();
    let w = f.ws("w");
    let handles: Vec<_> = (0..12)
        .map(|t| {
            let (svc, owner, ws) = (f.svc.clone(), f.owner.clone(), w.id.clone());
            std::thread::spawn(move || {
                (0..25)
                    .map(|i| {
                        svc.create_memory(
                            &owner,
                            &ws,
                            NewMemory {
                                title: format!("t{t}-{i}"),
                                content: format!("body {t} {i}"),
                                ..Default::default()
                            },
                            None,
                        )
                        .unwrap()
                        .value
                        .id
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let ids: Vec<String> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    assert_eq!(ids.len(), 300);
    for id in &ids {
        assert!(
            f.svc.get_memory(&f.owner, &w.id, id).is_ok(),
            "acknowledged memory {id} lost"
        );
    }
    let c = raw(&f);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM commits"), 300);
    assert_eq!(
        count(&c, "SELECT MAX(seq) FROM commits"),
        300,
        "one contiguous linear chain"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM commits WHERE seq > 1 AND parent_seq != seq - 1"
        ),
        0
    );
    assert_eq!(count(&c, "SELECT COUNT(*) FROM memory_fts"), 300);
}

#[test]
fn every_injected_failure_rolls_back_the_whole_transaction() {
    for fault in [
        Fault::AfterCommitRow,
        Fault::AfterRevision,
        Fault::AfterProjection,
        Fault::AfterIndex,
        Fault::AfterOperation,
    ] {
        let f = fx();
        let w = f.ws("w");
        let m = f.mem(&w, "base", "base content");
        let snapshot = |c: &rusqlite::Connection| {
            [
                "commits",
                "memories",
                "memory_revisions",
                "commit_changes",
                "current_state",
                "operations",
                "memory_fts",
            ]
            .map(|t| count(c, &format!("SELECT COUNT(*) FROM {t}")))
            .to_vec()
            .into_iter()
            .chain([count(c, "SELECT commit_head FROM workspaces")])
            .collect::<Vec<_>>()
        };
        let before = snapshot(&raw(&f));
        let head_before = f.svc.get_memory(&f.owner, &w.id, &m.id).unwrap();
        f.store.faults().set(Some(fault));
        let r = f.svc.update_memory(
            &f.owner,
            &w.id,
            &m.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("never visible".into()),
                ..Default::default()
            },
            Some("kf"),
        );
        assert!(matches!(r, Err(E::Internal(_))), "{fault:?}: {r:?}");
        assert_eq!(
            snapshot(&raw(&f)),
            before,
            "{fault:?}: partial state became visible"
        );
        assert_eq!(
            f.svc.get_memory(&f.owner, &w.id, &m.id).unwrap(),
            head_before
        );
        assert!(
            f.svc
                .search(&f.owner, &w.id, "never", None, None, None)
                .unwrap()
                .items
                .is_empty()
        );
        // a create fails the same way, and the retry with the same key then commits exactly once
        f.store.faults().set(Some(fault));
        assert!(
            f.svc
                .create_memory(
                    &f.owner,
                    &w.id,
                    NewMemory {
                        title: "new".into(),
                        ..Default::default()
                    },
                    Some("kc")
                )
                .is_err()
        );
        let retry = f
            .svc
            .create_memory(
                &f.owner,
                &w.id,
                NewMemory {
                    title: "new".into(),
                    ..Default::default()
                },
                Some("kc"),
            )
            .unwrap();
        assert!(!retry.replayed);
        assert_eq!(
            retry.commit.unwrap().seq,
            2,
            "{fault:?}: the failed attempt did not consume a sequence number"
        );
    }
}

#[test]
fn full_queue_gives_backpressure_and_never_loses_acknowledged_writes() {
    let f = fx_with(VaultConfig::default(), |o| {
        o.queue_capacity = 2;
        o.group_max = 1;
        o.writer_delay = std::time::Duration::from_millis(120);
        o.enqueue_wait = std::time::Duration::from_millis(5);
        o.ack_timeout = std::time::Duration::from_secs(30);
    });
    let w = f.ws("w");
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let (svc, owner, ws) = (f.svc.clone(), f.owner.clone(), w.id.clone());
            std::thread::spawn(move || {
                svc.create_memory(
                    &owner,
                    &ws,
                    NewMemory {
                        title: format!("m{i}"),
                        ..Default::default()
                    },
                    Some(&format!("k{i}")),
                )
            })
        })
        .collect();
    let rs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let acked: Vec<_> = rs.iter().filter_map(|r| r.as_ref().ok()).collect();
    let full = rs.iter().filter(|r| matches!(r, Err(E::QueueFull))).count();
    assert!(full > 0, "the bounded queue must push back");
    assert_eq!(
        acked.len() + full,
        16,
        "every request is either acknowledged or rejected as QueueFull"
    );
    for a in &acked {
        assert!(f.svc.get_memory(&f.owner, &w.id, &a.value.id).is_ok());
    }
    assert_eq!(
        count(&raw(&f), "SELECT COUNT(*) FROM commits") as usize,
        acked.len(),
        "rejected writes left no trace, acknowledged ones are all durable"
    );
}

// ----------------------------------------------------------------------------- search

#[test]
fn full_text_search_ranks_filters_and_breaks_ties_deterministically() {
    let f = fx();
    let w = f.ws("w");
    let body_only = f.mem(
        &w,
        "unrelated heading",
        "the codec appears here in the body",
    );
    let title_hit = f.mem(&w, "codec", "short body text");
    let a = f.mem(&w, "twin", "identical identical words");
    let b = f.mem(&w, "twin", "identical identical words");
    let hits = f
        .svc
        .search(&f.owner, &w.id, "codec", None, None, None)
        .unwrap()
        .items;
    assert_eq!(
        hits.iter().map(|h| h.record.id.clone()).collect::<Vec<_>>(),
        [title_hit.id.clone(), body_only.id.clone()],
        "title matches outrank body matches"
    );
    assert!(hits[0].score >= hits[1].score);
    let twins = f
        .svc
        .search(&f.owner, &w.id, "identical", None, None, None)
        .unwrap()
        .items;
    let expect = [b.id.clone(), a.id.clone()];
    assert_eq!(
        twins
            .iter()
            .map(|h| h.record.id.clone())
            .collect::<Vec<_>>(),
        expect,
        "equal scores list the newer revision first"
    );
    for _ in 0..5 {
        assert_eq!(
            f.svc
                .search(&f.owner, &w.id, "identical", None, None, None)
                .unwrap()
                .items,
            twins
        );
    }
    // pagination
    let p1 = f
        .svc
        .search(&f.owner, &w.id, "identical codec", None, Some(2), None)
        .unwrap();
    let p2 = f
        .svc
        .search(
            &f.owner,
            &w.id,
            "identical codec",
            None,
            Some(2),
            p1.next_cursor.as_deref(),
        )
        .unwrap();
    let all: Vec<String> = p1
        .items
        .iter()
        .chain(&p2.items)
        .map(|h| h.record.id.clone())
        .collect();
    assert_eq!(all.len(), 4);
    assert_eq!(
        all.iter().collect::<std::collections::HashSet<_>>().len(),
        4,
        "no duplicates across pages"
    );
    assert!(p2.next_cursor.is_none());
    assert!(matches!(
        f.svc
            .search(&f.owner, &w.id, "x", None, None, Some("999999")),
        Err(E::InvalidArgument { .. })
    ));
    // updates are reflected, old terms disappear
    f.svc
        .update_memory(
            &f.owner,
            &w.id,
            &title_hit.id,
            MemoryPatch {
                expected_revision: 1,
                title: Some("bigtable".into()),
                content: Some("nothing else".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(
        f.svc
            .search(&f.owner, &w.id, "codec", None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        f.svc
            .search(&f.owner, &w.id, "bigtable", None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
}

#[test]
fn search_expressions_are_data_and_cannot_break_the_query() {
    let f = fx();
    let w = f.ws("w");
    f.mem(&w, "alpha beta", "gamma delta");
    for q in [
        "AND",
        "OR NOT",
        "\"unbalanced",
        "foo:bar",
        "*",
        "(((",
        "NEAR(a b)",
        "a-b",
        "scope:other",
        "'; DROP TABLE current_state; --",
        "\"\"",
        "   ",
        "x\u{0}y",
        "title:alpha",
        "alpha AND",
        "^alpha",
        "{title}: alpha",
    ] {
        let r = f.svc.search(&f.owner, &w.id, q, None, None, None);
        assert!(r.is_ok(), "{q:?}: {r:?}");
    }
    assert_eq!(
        f.svc
            .search(&f.owner, &w.id, "alpha AND gamma", None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(count(&raw(&f), "SELECT COUNT(*) FROM current_state"), 1);
}

#[test]
fn turkish_normalisation_is_experimental_configurable_and_never_changes_stored_text() {
    // default: no normalisation
    let f = fx();
    let w = f.ws("w");
    let m = f.mem(
        &w,
        "Iğdır notu",
        "ışık ve ISPARTA saha testi: veritabanlarının izolasyonu",
    );
    assert!(
        f.svc
            .search(&f.owner, &w.id, "ISIK", None, None, None)
            .unwrap()
            .items
            .is_empty(),
        "dotless ı is not folded by default"
    );
    assert!(
        f.svc
            .search(&f.owner, &w.id, "veritabanı", None, None, None)
            .unwrap()
            .items
            .is_empty()
    );
    // experimental configuration: folding + prefix matching
    let g = fx_with(cfg_with("turkic_ascii", 5), |_| {});
    let w2 = g.ws("w");
    let m2 = g.mem(
        &w2,
        "Iğdır notu",
        "ışık ve ISPARTA saha testi: veritabanlarının izolasyonu",
    );
    for (q, hits) in [
        ("ISIK", 1),
        ("isparta", 1),
        ("veritabanı", 1),
        ("igdir", 1),
        ("tamamen yok", 0),
    ] {
        assert_eq!(
            g.svc
                .search(&g.owner, &w2.id, q, None, None, None)
                .unwrap()
                .items
                .len(),
            hits,
            "{q}"
        );
    }
    assert_eq!(
        g.svc
            .get_memory(&g.owner, &w2.id, &m2.id)
            .unwrap()
            .body
            .content,
        "ışık ve ISPARTA saha testi: veritabanlarının izolasyonu",
        "stored text is untouched"
    );
    assert_eq!(
        f.svc
            .get_memory(&f.owner, &w.id, &m.id)
            .unwrap()
            .body
            .content,
        g.svc
            .get_memory(&g.owner, &w2.id, &m2.id)
            .unwrap()
            .body
            .content
    );
}

#[test]
fn changing_the_search_configuration_requires_an_explicit_reindex() {
    let f = fx();
    let w = f.ws("w");
    f.mem(&w, "ışık", "x");
    let dir = f.dir.path().to_path_buf();
    drop(f.svc);
    f.store.close();
    drop(f.store);
    let cfg = cfg_with("turkic_ascii", 5);
    let err = SqliteStore::open(StoreOptions::new(&dir, &cfg).unwrap());
    assert!(matches!(err, Err(StoreError::Invalid(m)) if m.contains("reindex")));
    assert_eq!(
        rebuild_index(&VaultPaths::new(&dir), cfg.search_config().unwrap()).unwrap(),
        1
    );
    let (_store, svc) = open_in(&dir, &cfg, |_| {});
    let owner = svc.authenticate(&f.owner_token).unwrap();
    assert_eq!(
        svc.search(&owner, &w.id, "ISIK", None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        Normalization::parse("turkic_ascii"),
        Some(Normalization::TurkicAscii)
    );
}

// ----------------------------------------------------------------------------- restart / backup / restore / diagnose

#[test]
fn committed_data_history_and_idempotency_survive_a_restart() {
    let f = fx();
    let w = f.ws("w");
    let m = f
        .svc
        .create_memory(
            &f.owner,
            &w.id,
            NewMemory {
                title: "durable".into(),
                content: "v1".into(),
                ..Default::default()
            },
            Some("persist-key"),
        )
        .unwrap();
    f.svc
        .update_memory(
            &f.owner,
            &w.id,
            &m.value.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("v2".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let (dir, token, id, ws, ckey) = (
        f.dir.path().to_path_buf(),
        f.owner_token.clone(),
        m.value.id.clone(),
        w.id.clone(),
        m.commit.unwrap().commit_id,
    );
    drop(f.svc);
    f.store.close();
    drop(f.store);
    let (_s, svc) = open_in(&dir, &VaultConfig::default(), |_| {});
    let owner = svc.authenticate(&token).unwrap();
    let got = svc.get_memory(&owner, &ws, &id).unwrap();
    assert_eq!((got.rev, got.body.content.as_str()), (2, "v2"));
    assert_eq!(svc.history(&owner, &ws, &id, true).unwrap().len(), 2);
    assert_eq!(
        svc.search(&owner, &ws, "v2", None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
    let replay = svc
        .create_memory(
            &owner,
            &ws,
            NewMemory {
                title: "durable".into(),
                content: "v1".into(),
                ..Default::default()
            },
            Some("persist-key"),
        )
        .unwrap();
    assert!(
        replay.replayed && replay.commit.unwrap().commit_id == ckey,
        "idempotency records are durable"
    );
    let next = svc
        .update_memory(
            &owner,
            &ws,
            &id,
            MemoryPatch {
                expected_revision: 2,
                content: Some("v3".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(
        next.commit.unwrap().seq,
        3,
        "the commit chain continues after the restart"
    );
}

#[test]
fn backup_while_writing_restores_into_a_new_vault_with_fresh_credentials() {
    let f = fx();
    let w = f.ws("w");
    let p = f.svc.create_project(&f.owner, &w.id, "p").unwrap();
    for i in 0..40 {
        f.svc
            .create_memory(
                &f.owner,
                &w.id,
                NewMemory {
                    project_id: Some(p.id.clone()),
                    title: format!("m{i}"),
                    content: format!("searchable zebra {i}"),
                    ..Default::default()
                },
                Some(&format!("k{i}")),
            )
            .unwrap();
    }
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = {
        let (svc, owner, ws, stop) = (f.svc.clone(), f.owner.clone(), w.id.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut i = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = svc.create_memory(
                    &owner,
                    &ws,
                    NewMemory {
                        title: format!("late{i}"),
                        ..Default::default()
                    },
                    None,
                );
                i += 1;
            }
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    let out = TempDir::new().unwrap();
    let backup = out.path().join("vault.kwbackup");
    let info = f.svc.backup(&f.owner, &backup).unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    assert!(info.bytes > 0 && backup.is_file());
    assert!(
        matches!(f.svc.backup(&f.owner, &backup), Err(E::AlreadyExists(_))),
        "never overwrites a backup"
    );

    let target = TempDir::new().unwrap();
    let restored = restore_protected(
        &RestoreRequest {
            backup: &backup,
            target: target.path(),
            live_vault: f.dir.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .map(|r| r.0)
    .unwrap();
    assert_ne!(
        restored.owner_token, f.owner_token,
        "credentials are reissued, not restored"
    );
    let (store2, svc2) = open_in(target.path(), &VaultConfig::default(), |_| {});
    assert!(
        matches!(svc2.authenticate(&f.owner_token), Err(E::Unauthenticated)),
        "old tokens are invalid in the restored vault"
    );
    let owner2 = svc2.authenticate(&restored.owner_token).unwrap();
    assert!(owner2.is_admin);
    let listed = svc2
        .list_memories(&owner2, &w.id, Some(&p.id), None, Some(200), None)
        .unwrap();
    assert_eq!(listed.items.len(), 40);
    assert_eq!(
        svc2.search(&owner2, &w.id, "zebra", None, Some(200), None)
            .unwrap()
            .items
            .len(),
        40
    );
    assert!(
        svc2.create_memory(
            &owner2,
            &w.id,
            NewMemory {
                title: "m0".into(),
                content: "searchable zebra 0".into(),
                project_id: Some(p.id.clone()),
                ..Default::default()
            },
            Some("k0")
        )
        .unwrap()
        .replayed,
        "idempotency records were restored"
    );
    let c = rusqlite::Connection::open(target.path().join("vault.db")).unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM commits WHERE seq > 1 AND parent_seq != seq - 1"
        ),
        0
    );
    drop(svc2);
    store2.close();
    drop(store2);
    let report = diagnose(target.path());
    assert!(
        report
            .iter()
            .all(|c| c.status != memory_storage::CheckStatus::Fail),
        "{report:?}"
    );
}

#[test]
fn restore_never_overwrites_and_rejects_bad_backups() {
    let f = fx();
    let w = f.ws("w");
    f.mem(&w, "t", "c");
    let out = TempDir::new().unwrap();
    let backup = out.path().join("b.kwbackup");
    f.svc.backup(&f.owner, &backup).unwrap();
    // never into an existing vault, never into a non-empty directory
    assert!(matches!(
        restore_protected(
            &RestoreRequest {
                backup: &backup,
                target: f.dir.path(),
                live_vault: f.dir.path(),
                ledger: None
            },
            &InitOptions::default()
        )
        .map(|r| r.0),
        Err(StoreError::AlreadyExists(_))
    ));
    let busy = TempDir::new().unwrap();
    std::fs::write(busy.path().join("unrelated.txt"), "x").unwrap();
    assert!(matches!(
        restore_protected(
            &RestoreRequest {
                backup: &backup,
                target: busy.path(),
                live_vault: f.dir.path(),
                ledger: None
            },
            &InitOptions::default()
        )
        .map(|r| r.0),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(busy.path().join("unrelated.txt").is_file());
    // corrupt backup: checksum mismatch
    let bad = out.path().join("bad.kwbackup");
    std::fs::copy(&backup, &bad).unwrap();
    std::fs::copy(
        memory_storage::manifest_path(&backup),
        memory_storage::manifest_path(&bad),
    )
    .unwrap();
    let mut bytes = std::fs::read(&bad).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    std::fs::write(&bad, bytes).unwrap();
    let t = TempDir::new().unwrap();
    assert!(
        matches!(restore_protected(&RestoreRequest { backup: &bad, target: t.path(), live_vault: f.dir.path(), ledger: None }, &InitOptions::default()).map(|r| r.0), Err(StoreError::Invalid(m)) if m.contains("checksum"))
    );
    assert!(
        !t.path().join("vault.db").exists(),
        "a failed restore leaves nothing behind"
    );
    // missing manifest
    let nomf = out.path().join("nomf.kwbackup");
    std::fs::copy(&backup, &nomf).unwrap();
    assert!(matches!(
        restore_protected(
            &RestoreRequest {
                backup: &nomf,
                target: t.path(),
                live_vault: f.dir.path(),
                ledger: None
            },
            &InitOptions::default()
        )
        .map(|r| r.0),
        Err(StoreError::Invalid(_))
    ));
    // the live vault is untouched
    assert_eq!(
        f.svc
            .list_memories(&f.owner, &w.id, None, None, None, None)
            .unwrap()
            .items
            .len(),
        1
    );
}

#[test]
fn diagnose_reports_a_healthy_vault_and_detects_a_damaged_index() {
    let f = fx();
    let w = f.ws("w");
    f.mem(&w, "t", "c");
    let ok = diagnose(f.dir.path());
    assert!(
        ok.iter()
            .all(|c| c.status == memory_storage::CheckStatus::Pass
                || c.status == memory_storage::CheckStatus::Warn),
        "{ok:?}"
    );
    assert!(
        ok.iter()
            .any(|c| c.name == "integrity_check" && c.detail == "ok")
    );
    assert!(
        !ok.iter().any(|c| c.detail.contains(&f.owner_token)),
        "diagnostics never print secrets"
    );
    raw(&f).execute("DELETE FROM memory_fts", []).unwrap();
    let bad = diagnose(f.dir.path());
    assert!(
        bad.iter()
            .any(|c| c.name == "search index" && c.status == memory_storage::CheckStatus::Fail),
        "{bad:?}"
    );
    assert!(
        diagnose(&f.dir.path().join("missing"))
            .iter()
            .any(|c| c.status == memory_storage::CheckStatus::Fail)
    );
}

#[test]
fn health_and_status_report_the_storage_configuration() {
    let f = fx();
    f.ws("w");
    let h = f.svc.health().unwrap();
    assert_eq!(
        (h.status.as_str(), h.schema_version),
        ("ok", memory_storage::migrate::latest())
    );
    let s = f.svc.storage_status(&f.owner).unwrap();
    assert_eq!(
        (
            s.journal_mode.as_str(),
            s.foreign_keys,
            s.integrity.as_str(),
            s.workspaces
        ),
        ("wal", true, "ok", 1)
    );
    assert!(s.synchronous.starts_with("FULL"));
}

// ----------------------------------------------------------------------------- architecture rules

#[test]
fn production_crates_never_depend_on_spikes_and_core_stays_free_of_sqlite_and_http() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let manifest = |c: &str| std::fs::read_to_string(root.join(c).join("Cargo.toml")).unwrap();
    for c in [
        "memory-core",
        "memory-storage",
        "memory-protocol",
        "memory-daemon",
        "memory-cli",
    ] {
        let m = manifest(c);
        assert!(
            !m.contains("spike") && !m.contains("spikes/"),
            "{c} must not depend on a spike crate"
        );
    }
    let core = manifest("memory-core");
    for forbidden in [
        "rusqlite",
        "tiny_http",
        "utoipa",
        "memory-storage",
        "memory-daemon",
        "memory-cli",
    ] {
        assert!(
            !core.contains(forbidden),
            "memory-core must not depend on {forbidden}"
        );
    }
    assert!(
        !manifest("memory-protocol").contains("rusqlite")
            && !manifest("memory-protocol").contains("memory-storage")
    );
    assert!(
        !manifest("memory-cli").contains("rusqlite"),
        "the CLI never touches the database directly"
    );
}

/// SQLite 3.54 reports a false FTS5 checksum mismatch from a connection that already checked the
/// index before another connection wrote to it. `status` must not reuse such a connection.
#[test]
fn status_integrity_stays_ok_after_writes_and_still_reports_a_damaged_index() {
    use memory_core::store::Store;
    let f = fx();
    let ws = f.ws("w");
    let check = || f.store.status().unwrap().integrity;
    for n in 0..3 {
        // more calls than pooled readers, so every reader has checked before the next write
        for _ in 0..12 {
            assert_eq!(check(), "ok", "before write {n}");
        }
        f.mem(&ws, "Lantern marker", &format!("synthetic record {n}"));
        for _ in 0..12 {
            assert_eq!(check(), "ok", "after write {n}");
        }
    }
    raw(&f)
        .execute("UPDATE memory_fts_content SET c2 = 'tampered'", [])
        .unwrap();
    assert_ne!(check(), "ok");
}
