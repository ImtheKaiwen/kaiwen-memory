//! M2 production tests: version engine, evidence registry, relations, dependency engine, impact
//! analyzer, validity-aware retrieval, migration protection. Synthetic temporary vaults only.

#![allow(clippy::bool_assert_comparison, clippy::cloned_ref_to_slice_refs)]

use memory_core::deps::DependencyLimits;
use memory_core::model::*;
use memory_core::validity::*;
use memory_core::{
    EvidenceInput, Limits, MemoryPatch, MemoryService, NewMemory, Proposal, RelationInput,
    ServiceError as E, Track,
};
use memory_storage::{Fault, InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use tempfile::TempDir;

struct Fx {
    dir: TempDir,
    store: Arc<SqliteStore>,
    svc: Arc<MemoryService<SqliteStore>>,
    owner: Principal,
}

fn fx_limits(dep: DependencyLimits) -> Fx {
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
    let limits = Limits {
        dependency: dep,
        ..Limits::default()
    };
    let svc = Arc::new(MemoryService::new(
        store.clone(),
        limits,
        cfg.search_config().unwrap(),
    ));
    let owner = svc.authenticate(&init.owner_token).unwrap();
    Fx {
        dir,
        store,
        svc,
        owner,
    }
}

fn fx() -> Fx {
    fx_limits(DependencyLimits::default())
}

const RW: Grant = Grant {
    read: true,
    write: true,
    verify: false,
    admin: false,
};
const RWV: Grant = Grant {
    read: true,
    write: true,
    verify: true,
    admin: false,
};

impl Fx {
    fn ws(&self, n: &str) -> String {
        self.svc.create_workspace(&self.owner, n).unwrap().id
    }
    fn who(&self, name: &str, kind: PrincipalKind, ws: &str, g: Grant) -> Principal {
        let c = self
            .svc
            .create_principal(&self.owner, name, kind, false)
            .unwrap();
        self.svc
            .set_grant(&self.owner, ws, &c.principal.id, g)
            .unwrap();
        if kind == PrincipalKind::Agent {
            self.svc
                .set_binding(&self.owner, ws, &c.principal.id, "local")
                .unwrap();
        }
        self.svc.authenticate(&c.token).unwrap()
    }
    fn mem(&self, ws: &str, title: &str, content: &str) -> MemoryRecord {
        self.svc
            .create_memory(
                &self.owner,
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
    }
    fn get(&self, ws: &str, id: &str) -> MemoryRecord {
        self.svc.get_memory(&self.owner, ws, id).unwrap()
    }
    fn edit(&self, ws: &str, id: &str, content: &str) -> MemoryRecord {
        let rev = self.get(ws, id).rev;
        self.svc
            .update_memory(
                &self.owner,
                ws,
                id,
                MemoryPatch {
                    expected_revision: rev,
                    content: Some(content.into()),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
    }
    /// `dependent` depends on `support` (revision-bound by default)
    fn dep(&self, ws: &str, dependent: &str, support: &str, track: Track) -> Relation {
        self.rel(ws, RelationKind::DependsOn, dependent, support, track)
    }
    fn rel(&self, ws: &str, kind: RelationKind, src: &str, dst: &str, track: Track) -> Relation {
        self.svc
            .add_relation(
                &self.owner,
                ws,
                RelationInput {
                    kind,
                    src: src.into(),
                    dst: dst.into(),
                    track,
                },
                None,
            )
            .unwrap()
            .value
    }
    fn validity(&self, ws: &str, id: &str) -> Validity {
        self.get(ws, id).validity
    }
    fn raw(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.path().join("vault.db")).unwrap()
    }
    fn counts(&self) -> Vec<i64> {
        let c = self.raw();
        [
            "commits",
            "memory_revisions",
            "relations",
            "validity_marks",
            "evidence",
            "commit_events",
            "operations",
        ]
        .iter()
        .map(|t| {
            c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap()
        })
        .collect()
    }
    /// Structural invariants that must hold after ANY sequence of operations.
    fn invariants(&self) {
        let c = self.raw();
        let q = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            q("SELECT COUNT(*) FROM commits WHERE seq > 1 AND parent_seq != seq - 1"),
            0,
            "linear chain"
        );
        assert_eq!(
            q(
                "SELECT COUNT(*) FROM current_state s WHERE s.validity <> COALESCE((SELECT CASE MIN(CASE kind WHEN 'superseded' THEN 0 WHEN 'disputed' THEN 1 ELSE 2 END) WHEN 0 THEN 'superseded' WHEN 1 THEN 'disputed' WHEN 2 THEN 'needs_review' END FROM validity_marks m WHERE m.workspace_id = s.workspace_id AND m.memory_id = s.memory_id AND m.cleared_commit_seq IS NULL), 'current')"
            ),
            0,
            "projected validity equals the strongest active mark"
        );
        assert_eq!(
            q("SELECT COUNT(*) FROM relations r JOIN current_state sup ON sup.workspace_id = r.workspace_id AND sup.memory_id = r.dst_memory_id JOIN current_state dep ON dep.workspace_id = r.workspace_id AND dep.memory_id = r.src_memory_id
               WHERE r.removed_commit_seq IS NULL AND r.kind IN ('depends_on','derived_from') AND r.bound_rev IS NOT NULL AND sup.rev > r.bound_rev AND dep.status = 'active' AND dep.validity = 'current'"),
            0,
            "no current dependent may rely on a changed revision-bound support"
        );
        assert_eq!(
            q(
                "SELECT COUNT(*) FROM relations r JOIN memories a ON a.workspace_id = r.workspace_id AND a.id = r.src_memory_id JOIN memories b ON b.workspace_id = r.workspace_id AND b.id = r.dst_memory_id"
            ),
            q("SELECT COUNT(*) FROM relations"),
            "no dangling relations"
        );
    }
}

fn ids(v: &[ImpactNodeLite]) -> Vec<String> {
    v.iter().map(|n| n.0.clone()).collect()
}
type ImpactNodeLite = (String, u32);
fn lite(v: &[memory_core::ImpactNode]) -> Vec<ImpactNodeLite> {
    v.iter().map(|n| (n.memory_id.clone(), n.depth)).collect()
}

// ----------------------------------------------------------------------------- version engine

#[test]
fn commit_log_show_and_tags() {
    let f = fx();
    let w = f.ws("w");
    let a = f.mem(&w, "A", "one");
    let b = f.mem(&w, "B", "two");
    f.edit(&w, &a.id, "one!");
    let log = f.svc.log(&f.owner, &w, None, None, None).unwrap();
    assert_eq!(
        log.items.iter().map(|c| c.commit.seq).collect::<Vec<_>>(),
        [3, 2, 1],
        "newest first"
    );
    assert_eq!(log.items[0].changes[0].op, ChangeOp::Update);
    assert_eq!(log.items[0].changes[0].title, "A");
    let only_a = f.svc.log(&f.owner, &w, Some(&a.id), None, None).unwrap();
    assert_eq!(
        only_a
            .items
            .iter()
            .map(|c| c.commit.seq)
            .collect::<Vec<_>>(),
        [3, 1]
    );
    let p1 = f.svc.log(&f.owner, &w, None, Some(2), None).unwrap();
    let p2 = f
        .svc
        .log(&f.owner, &w, None, Some(2), p1.next_cursor.as_deref())
        .unwrap();
    assert_eq!(
        (p1.items.len(), p2.items.len(), p2.next_cursor.is_none()),
        (2, 1, true)
    );
    // show by seq, id, head, tag
    let c1 = f.svc.show_commit(&f.owner, &w, "1").unwrap();
    assert_eq!(c1.changes[0].memory_id, a.id);
    assert_eq!(
        f.svc
            .show_commit(&f.owner, &w, &c1.commit.commit_id)
            .unwrap()
            .commit
            .seq,
        1
    );
    assert_eq!(
        f.svc.show_commit(&f.owner, &w, "head").unwrap().commit.seq,
        3
    );
    let tag = f
        .svc
        .create_tag(
            &f.owner,
            &w,
            "before-edit",
            Some("2"),
            Some("checkpoint".into()),
        )
        .unwrap();
    assert_eq!((tag.commit_seq, tag.message.as_str()), (2, "checkpoint"));
    assert_eq!(
        f.svc
            .show_commit(&f.owner, &w, "before-edit")
            .unwrap()
            .commit
            .seq,
        2
    );
    f.edit(&w, &b.id, "two!");
    assert_eq!(
        f.svc
            .show_commit(&f.owner, &w, "before-edit")
            .unwrap()
            .commit
            .seq,
        2,
        "tags never move"
    );
    assert!(matches!(
        f.svc.create_tag(&f.owner, &w, "before-edit", None, None),
        Err(E::AlreadyExists(_))
    ));
    for bad in ["", "12", "head", "has space", "a/b", &"x".repeat(65)] {
        assert!(
            matches!(
                f.svc.create_tag(&f.owner, &w, bad, None, None),
                Err(E::InvalidArgument { .. })
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        f.svc.show_commit(&f.owner, &w, "999"),
        Err(E::NotFound)
    ));
    assert_eq!(f.svc.list_tags(&f.owner, &w).unwrap().len(), 1);
    // another workspace sees none of it
    let w2 = f.ws("other");
    assert!(matches!(
        f.svc.show_commit(&f.owner, &w2, &c1.commit.commit_id),
        Err(E::NotFound)
    ));
    assert!(f.svc.list_tags(&f.owner, &w2).unwrap().is_empty());
    f.invariants();
}

#[test]
fn structured_diffs_and_blame() {
    let f = fx();
    let w = f.ws("w");
    let a = f.mem(&w, "Title", "line1\nline2\nline3");
    f.svc
        .update_memory(
            &f.owner,
            &w,
            &a.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("line1\nLINE2\nline3".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    f.svc
        .update_memory(
            &f.owner,
            &w,
            &a.id,
            MemoryPatch {
                expected_revision: 2,
                importance: Some(90),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let d = f
        .svc
        .diff_revisions(&f.owner, &w, &a.id, Some(1), Some(2))
        .unwrap();
    assert!(d.diff.semantic);
    assert_eq!(
        d.diff
            .fields
            .iter()
            .map(|x| x.field.as_str())
            .collect::<Vec<_>>(),
        ["content"]
    );
    let ops: Vec<(&str, &str)> = d
        .diff
        .content_lines
        .as_ref()
        .unwrap()
        .iter()
        .map(|o| (o.op.as_str(), o.text.as_str()))
        .collect();
    assert_eq!(
        ops,
        [
            ("equal", "line1"),
            ("remove", "line2"),
            ("add", "LINE2"),
            ("equal", "line3")
        ]
    );
    let d2 = f
        .svc
        .diff_revisions(&f.owner, &w, &a.id, None, None)
        .unwrap();
    assert_eq!(
        (d2.from_rev, d2.to_rev, d2.diff.semantic),
        (Some(2), 3, false),
        "metadata-only edit is not semantic"
    );
    let created = f
        .svc
        .diff_revisions(&f.owner, &w, &a.id, None, Some(1))
        .unwrap();
    assert_eq!(created.from_rev, None);
    let cd = f.svc.diff_commit(&f.owner, &w, "2").unwrap();
    assert_eq!(
        (
            cd.memories.len(),
            cd.memories[0].before_rev,
            cd.memories[0].after_rev
        ),
        (1, Some(1), 2)
    );
    let b = f.svc.blame(&f.owner, &w, &a.id).unwrap();
    let get = |x: &str| b.iter().find(|y| y.field == x).unwrap();
    assert_eq!(
        (get("title").rev, get("content").rev, get("importance").rev),
        (1, 2, 3)
    );
    assert!(matches!(
        f.svc.diff_revisions(&f.owner, &w, &a.id, Some(1), Some(9)),
        Err(E::NotFound)
    ));
}

#[test]
fn revert_creates_a_new_commit_and_never_rewrites_history() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let a = f
        .svc
        .create_memory(
            &user,
            &w,
            NewMemory {
                title: "Decision".into(),
                content: "use A".into(),
                kind: Some(MemoryKind::Decision),
                verification: Some(Verification::UserConfirmed),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    f.svc
        .update_memory(
            &user,
            &w,
            &a.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("use B".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let head_before = f
        .svc
        .log(&f.owner, &w, None, None, None)
        .unwrap()
        .items
        .len();
    let rv = f
        .svc
        .revert_memory(
            &user,
            &w,
            &a.id,
            1,
            2,
            false,
            Some("back to A".into()),
            Some("rk"),
            None,
        )
        .unwrap();
    assert_eq!((rv.value.rev, rv.value.body.content.as_str()), (3, "use A"));
    assert_eq!(
        rv.value.body.verification,
        Verification::Unverified,
        "historical confirmation does not come back by itself"
    );
    assert_eq!(
        f.svc
            .log(&f.owner, &w, None, None, None)
            .unwrap()
            .items
            .len(),
        head_before + 1
    );
    let h = f.svc.history(&f.owner, &w, &a.id, true).unwrap();
    assert_eq!(
        h.iter().map(|e| (e.rev, e.op)).collect::<Vec<_>>(),
        [
            (1, ChangeOp::Create),
            (2, ChangeOp::Update),
            (3, ChangeOp::Revert)
        ]
    );
    assert_eq!(
        h[0].body.verification,
        Verification::UserConfirmed,
        "the old revision is untouched"
    );
    assert_eq!(h[1].body.content, "use B");
    // idempotent: the retry replays even after the memory moved on
    f.svc
        .update_memory(
            &user,
            &w,
            &a.id,
            MemoryPatch {
                expected_revision: 3,
                content: Some("use C".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let again = f
        .svc
        .revert_memory(
            &user,
            &w,
            &a.id,
            1,
            2,
            false,
            Some("back to A".into()),
            Some("rk"),
            None,
        )
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.value.rev, 3);
    assert_eq!(f.svc.history(&f.owner, &w, &a.id, false).unwrap().len(), 4);
    // stale expected revision is a conflict; the same request with another key does not overwrite
    assert!(matches!(
        f.svc
            .revert_memory(&user, &w, &a.id, 1, 2, false, None, None, None),
        Err(E::Conflict {
            expected: 2,
            actual: 4,
            ..
        })
    ));
    // explicit re-confirmation is possible for a user with the verify grant
    let conf = f
        .svc
        .revert_memory(&user, &w, &a.id, 2, 4, true, None, None, None)
        .unwrap();
    assert_eq!(conf.value.body.verification, Verification::UserConfirmed);
    assert!(matches!(
        f.svc
            .revert_memory(&user, &w, &a.id, 99, 5, false, None, None, None),
        Err(E::InvalidArgument { .. })
    ));
    f.invariants();
}

#[test]
fn commit_revert_is_all_or_nothing_with_structured_conflicts() {
    let f = fx();
    let w = f.ws("w");
    let a = f.mem(&w, "A", "a1");
    let b = f.mem(&w, "B", "b1");
    // one commit touching two memories needs a multi-change commit: use revert of a single-change commit first
    f.edit(&w, &a.id, "a2");
    let c_a2 = f
        .svc
        .log(&f.owner, &w, Some(&a.id), Some(1), None)
        .unwrap()
        .items[0]
        .commit
        .commit_id
        .clone();
    // a later change to A conflicts with reverting the commit that edited A
    f.edit(&w, &a.id, "a3");
    let before = f.counts();
    let err = f
        .svc
        .revert_commit(&f.owner, &w, &c_a2, false, None, None, None)
        .unwrap_err();
    match err {
        E::Blocked { code, items, .. } => {
            assert_eq!(code, "REVERT_CONFLICT");
            assert!(
                items[0].contains(&a.id) && items[0].contains("revision 3"),
                "{items:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(f.counts(), before, "a refused revert writes nothing");
    assert_eq!(
        f.get(&w, &a.id).body.content,
        "a3",
        "newer work is never overwritten"
    );
    // an untouched memory can be reverted
    f.edit(&w, &b.id, "b2");
    let c_b2 = f
        .svc
        .log(&f.owner, &w, Some(&b.id), Some(1), None)
        .unwrap()
        .items[0]
        .commit
        .commit_id
        .clone();
    let r = f
        .svc
        .revert_commit(
            &f.owner,
            &w,
            &c_b2,
            false,
            Some("undo".into()),
            Some("k1"),
            None,
        )
        .unwrap();
    assert_eq!(r.records[0].body.content, "b1");
    assert_eq!(
        f.svc
            .history(&f.owner, &w, &b.id, false)
            .unwrap()
            .last()
            .unwrap()
            .op,
        ChangeOp::Revert
    );
    let replay = f
        .svc
        .revert_commit(
            &f.owner,
            &w,
            &c_b2,
            false,
            Some("undo".into()),
            Some("k1"),
            None,
        )
        .unwrap();
    assert!(replay.replayed && replay.commit.commit_id == r.commit.commit_id);
    // reverting the creation archives the memory (nothing is erased)
    let c_create = f
        .svc
        .log(&f.owner, &w, Some(&b.id), None, None)
        .unwrap()
        .items
        .last()
        .unwrap()
        .commit
        .commit_id
        .clone();
    f.edit(&w, &a.id, "a4"); // unrelated
    let r = f
        .svc
        .revert_commit(&f.owner, &w, &c_create, false, None, None, None);
    assert!(
        matches!(
            r,
            Err(E::Blocked {
                code: "REVERT_CONFLICT",
                ..
            })
        ),
        "B changed after its creation"
    );
    // revert commits that contain only relation changes are not revertable
    let rel = f.dep(&w, &a.id, &b.id, Track::Revision);
    let c_rel = f
        .svc
        .show_commit(&f.owner, &w, &rel.created_commit_id)
        .unwrap()
        .commit
        .commit_id;
    assert!(matches!(
        f.svc
            .revert_commit(&f.owner, &w, &c_rel, false, None, None, None),
        Err(E::InvalidArgument { .. })
    ));
    f.invariants();
}

#[test]
fn revert_obeys_the_same_rules_as_any_mutation() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("u", PrincipalKind::User, &w, RWV);
    let agent = f.who("codex", PrincipalKind::Agent, &w, RW);
    let d = f
        .svc
        .create_memory(
            &user,
            &w,
            NewMemory {
                title: "D".into(),
                content: "v1".into(),
                kind: Some(MemoryKind::Decision),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    f.svc
        .update_memory(
            &user,
            &w,
            &d.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("v2".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(
        matches!(
            f.svc
                .revert_memory(&agent, &w, &d.id, 1, 2, false, None, None, None),
            Err(E::Forbidden(_))
        ),
        "agents cannot revert a user decision"
    );
    assert!(matches!(
        f.svc
            .revert_memory(&agent, &w, &d.id, 1, 2, true, None, None, None),
        Err(E::Forbidden(_))
    ));
    let c = f
        .svc
        .log(&f.owner, &w, Some(&d.id), Some(1), None)
        .unwrap()
        .items[0]
        .commit
        .commit_id
        .clone();
    assert!(matches!(
        f.svc.revert_commit(&agent, &w, &c, false, None, None, None),
        Err(E::Forbidden(_))
    ));
    // a verified_result revision cannot silently come back unconfirmed
    let vr = f
        .svc
        .create_memory(
            &user,
            &w,
            NewMemory {
                title: "R".into(),
                content: "ok".into(),
                kind: Some(MemoryKind::VerifiedResult),
                verification: Some(Verification::UserConfirmed),
                evidence: vec![Evidence {
                    kind: "test_artifact".into(),
                    reference: "run-1".into(),
                    note: None,
                }],
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    f.svc
        .update_memory(
            &user,
            &w,
            &vr.id,
            MemoryPatch {
                expected_revision: 1,
                kind: Some(MemoryKind::Note),
                content: Some("changed".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        f.svc
            .revert_memory(&user, &w, &vr.id, 1, 2, false, None, None, None),
        Err(E::InvalidArgument { .. })
    ));
    assert!(
        f.svc
            .revert_memory(&user, &w, &vr.id, 1, 2, true, None, None, None)
            .is_ok()
    );
    // a reader cannot revert
    let reader = f.who(
        "r",
        PrincipalKind::User,
        &w,
        Grant {
            read: true,
            ..Default::default()
        },
    );
    assert!(matches!(
        f.svc
            .revert_memory(&reader, &w, &d.id, 1, 2, false, None, None, None),
        Err(E::Forbidden(_))
    ));
    f.invariants();
}

#[test]
fn revert_runs_the_dependency_engine() {
    let f = fx();
    let w = f.ws("w");
    let s = f.mem(&w, "support", "v1");
    let d = f.mem(&w, "dependent", "needs support");
    f.dep(&w, &d.id, &s.id, Track::Revision);
    f.edit(&w, &s.id, "v2");
    assert_eq!(f.validity(&w, &d.id), Validity::NeedsReview);
    f.svc
        .revalidate_memory(&f.owner, &w, &d.id, 1, None, None)
        .unwrap();
    assert_eq!(f.validity(&w, &d.id), Validity::Current);
    // reverting the support is itself a semantic change: the (rebound) dependent is flagged again
    let r = f
        .svc
        .revert_memory(&f.owner, &w, &s.id, 1, 2, false, None, None, None)
        .unwrap();
    assert!(
        r.validity
            .iter()
            .any(|v| v.memory_id == d.id && v.to == Validity::NeedsReview)
    );
    assert_eq!(f.validity(&w, &d.id), Validity::NeedsReview);
    f.invariants();
}

// ----------------------------------------------------------------------------- evidence

fn ev(kind: EvidenceKind, reference: &str) -> EvidenceInput {
    EvidenceInput {
        revision: None,
        kind,
        reference: reference.into(),
        digest_sha256: None,
        content: None,
        note: None,
    }
}

#[test]
fn evidence_states_and_verification_authority() {
    let f = fx();
    let w = f.ws("w");
    let agent = f.who("codex", PrincipalKind::Agent, &w, RWV); // even WITH a verify grant
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let plain = f.who("pat", PrincipalKind::User, &w, RW);
    let m = f.mem(&w, "claim", "tests pass");
    // an agent-supplied reference is only an assertion
    let e1 = f
        .svc
        .add_evidence(
            &agent,
            &w,
            &m.id,
            ev(EvidenceKind::TestResult, "ci-run-42"),
            None,
        )
        .unwrap()
        .value;
    assert_eq!(
        (e1.state, e1.source_kind, e1.memory_rev),
        (EvidenceState::Asserted, SourceKind::Agent, 1)
    );
    assert_eq!(f.get(&w, &m.id).evidence_summary.tool_verified, false);
    // integrity check: the supplied bytes must hash to the stated digest
    let digest = memory_core::ids::sha256_hex(b"artifact bytes");
    let ok = f
        .svc
        .add_evidence(
            &agent,
            &w,
            &m.id,
            EvidenceInput {
                digest_sha256: Some(digest.clone()),
                content: Some("artifact bytes".into()),
                ..ev(EvidenceKind::FileContent, "report.txt")
            },
            None,
        )
        .unwrap()
        .value;
    assert_eq!(
        (ok.state, ok.digest_sha256.as_deref()),
        (EvidenceState::IntegrityChecked, Some(digest.as_str()))
    );
    let bad = f.svc.add_evidence(
        &agent,
        &w,
        &m.id,
        EvidenceInput {
            digest_sha256: Some(digest),
            content: Some("other".into()),
            ..ev(EvidenceKind::FileContent, "r2")
        },
        None,
    );
    assert!(matches!(bad, Err(E::InvalidArgument { .. })));
    // a bare digest proves nothing
    let bare = f
        .svc
        .add_evidence(
            &agent,
            &w,
            &m.id,
            EvidenceInput {
                digest_sha256: Some("a".repeat(64)),
                ..ev(EvidenceKind::FileContent, "r3")
            },
            None,
        )
        .unwrap()
        .value;
    assert_eq!(bare.state, EvidenceState::Asserted);
    // agents cannot attribute a decision to the user, nor verify, approve or reject anything
    assert!(matches!(
        f.svc.add_evidence(
            &agent,
            &w,
            &m.id,
            ev(EvidenceKind::UserDecision, "I decided"),
            None
        ),
        Err(E::Forbidden(_))
    ));
    for st in [EvidenceState::Verified, EvidenceState::Rejected] {
        assert!(
            matches!(
                f.svc.verify_evidence(&agent, &w, &e1.id, st, None, None),
                Err(E::Forbidden(_))
            ),
            "{st:?}"
        );
    }
    assert!(
        matches!(
            f.svc
                .verify_evidence(&plain, &w, &e1.id, EvidenceState::Verified, None, None),
            Err(E::Forbidden(_))
        ),
        "users need the verify grant too"
    );
    // an authorised verifier attests: the memory becomes tool_verified (derived), not by writing a field
    let v = f
        .svc
        .verify_evidence(
            &user,
            &w,
            &e1.id,
            EvidenceState::Verified,
            Some("checked the CI log".into()),
            None,
        )
        .unwrap()
        .value;
    assert_eq!(
        (v.state, v.state_by.as_deref(), v.author.as_str()),
        (
            EvidenceState::Verified,
            Some(user.id.as_str()),
            agent.id.as_str()
        ),
        "supplier and verifier are different facts"
    );
    let s = f.get(&w, &m.id).evidence_summary;
    assert_eq!(
        (
            s.total,
            s.verified,
            s.asserted,
            s.integrity_checked,
            s.tool_verified
        ),
        (3, 1, 1, 1, true)
    );
    assert_eq!(
        f.get(&w, &m.id).body.verification,
        Verification::Unverified,
        "authored trust is untouched"
    );
    // a user decision approved by a user
    let ud = f
        .svc
        .add_evidence(
            &user,
            &w,
            &m.id,
            ev(EvidenceKind::UserDecision, "chat 2026-12-03"),
            None,
        )
        .unwrap()
        .value;
    assert_eq!(ud.state, EvidenceState::UserApproved);
    let weak = f
        .svc
        .add_evidence(
            &plain,
            &w,
            &m.id,
            ev(EvidenceKind::UserDecision, "I said so"),
            None,
        )
        .unwrap()
        .value;
    assert_eq!(
        weak.state,
        EvidenceState::Asserted,
        "approval needs the verify grant"
    );
    assert!(
        matches!(
            f.svc
                .verify_evidence(&user, &w, &weak.id, EvidenceState::Verified, None, None),
            Err(E::InvalidArgument { .. })
        ),
        "user_decision evidence is approved, not verified"
    );
    assert!(
        f.svc
            .verify_evidence(&user, &w, &weak.id, EvidenceState::UserApproved, None, None)
            .is_ok()
    );
    // rejected is terminal
    f.svc
        .verify_evidence(&user, &w, &e1.id, EvidenceState::Rejected, None, None)
        .unwrap();
    assert!(matches!(
        f.svc
            .verify_evidence(&user, &w, &e1.id, EvidenceState::Verified, None, None),
        Err(E::InvalidArgument { .. })
    ));
    assert!(
        f.raw()
            .execute("UPDATE evidence SET reference = 'x'", [])
            .is_err(),
        "evidence content is immutable"
    );
    assert!(f.raw().execute("DELETE FROM evidence", []).is_err());
    f.invariants();
}

#[test]
fn evidence_is_bound_to_a_revision_and_history_stays_a_true_statement() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let m = f.mem(&w, "build", "passes at r1");
    let e = f
        .svc
        .add_evidence(
            &user,
            &w,
            &m.id,
            ev(EvidenceKind::TestResult, "run-1"),
            None,
        )
        .unwrap()
        .value;
    f.svc
        .verify_evidence(&user, &w, &e.id, EvidenceState::Verified, None, None)
        .unwrap();
    assert!(f.get(&w, &m.id).evidence_summary.tool_verified);
    // a new revision: the test result is still a valid statement about revision 1, not about revision 2
    f.edit(&w, &m.id, "passes at r2?");
    let cur = f.get(&w, &m.id);
    assert_eq!(
        (
            cur.rev,
            cur.evidence_summary.total,
            cur.evidence_summary.tool_verified
        ),
        (2, 0, false)
    );
    let old = f.svc.list_evidence(&f.owner, &w, &m.id, Some(1)).unwrap();
    assert_eq!(
        (old.len(), old[0].state, old[0].memory_rev),
        (1, EvidenceState::Verified, 1)
    );
    assert!(
        f.svc
            .list_evidence(&f.owner, &w, &m.id, Some(2))
            .unwrap()
            .is_empty()
    );
    // evidence can also be attached to a past revision explicitly, but not to a future one
    assert!(
        f.svc
            .add_evidence(
                &user,
                &w,
                &m.id,
                EvidenceInput {
                    revision: Some(1),
                    ..ev(EvidenceKind::GitCommit, "abc123")
                },
                None
            )
            .is_ok()
    );
    assert!(matches!(
        f.svc.add_evidence(
            &user,
            &w,
            &m.id,
            EvidenceInput {
                revision: Some(5),
                ..ev(EvidenceKind::GitCommit, "abc")
            },
            None
        ),
        Err(E::InvalidArgument { .. })
    ));
    // references supplied with a revision are registered for THAT revision, in the same commit
    let upd = f
        .svc
        .update_memory(
            &user,
            &w,
            &m.id,
            MemoryPatch {
                expected_revision: 2,
                content: Some("passes at r3".into()),
                evidence: Some(vec![Evidence {
                    kind: "test_artifact".into(),
                    reference: "run-3".into(),
                    note: None,
                }]),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let r3 = f.svc.list_evidence(&f.owner, &w, &m.id, Some(3)).unwrap();
    assert_eq!(
        (r3.len(), r3[0].kind, r3[0].state, r3[0].commit_id.as_str()),
        (
            1,
            EvidenceKind::TestResult,
            EvidenceState::Asserted,
            upd.commit.unwrap().commit_id.as_str()
        )
    );
    // evidence is workspace scoped
    let w2 = f.ws("other");
    assert!(matches!(
        f.svc.list_evidence(&f.owner, &w2, &m.id, None),
        Err(E::NotFound)
    ));
    assert!(matches!(
        f.svc
            .verify_evidence(&f.owner, &w2, &e.id, EvidenceState::Rejected, None, None),
        Err(E::NotFound)
    ));
    f.invariants();
}

#[test]
fn losing_the_only_authorised_evidence_flags_the_memory_and_its_dependents_but_independent_support_is_preserved()
 {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let base = f.mem(&w, "benchmark result", "fast");
    let dependent = f.mem(&w, "conclusion", "ship it");
    f.dep(&w, &dependent.id, &base.id, Track::Revision);
    let e1 = f
        .svc
        .add_evidence(
            &user,
            &w,
            &base.id,
            ev(EvidenceKind::TestResult, "run-1"),
            None,
        )
        .unwrap()
        .value;
    let e2 = f
        .svc
        .add_evidence(
            &user,
            &w,
            &base.id,
            ev(EvidenceKind::TestResult, "run-2"),
            None,
        )
        .unwrap()
        .value;
    for e in [&e1, &e2] {
        f.svc
            .verify_evidence(&user, &w, &e.id, EvidenceState::Verified, None, None)
            .unwrap();
    }
    // rejecting one of two independent verified items changes nothing
    f.svc
        .verify_evidence(&user, &w, &e1.id, EvidenceState::Rejected, None, None)
        .unwrap();
    assert_eq!(
        (f.validity(&w, &base.id), f.validity(&w, &dependent.id)),
        (Validity::Current, Validity::Current)
    );
    assert!(f.get(&w, &base.id).evidence_summary.tool_verified);
    // rejecting the last one flags the memory and, transitively, its dependent
    let r = f
        .svc
        .verify_evidence(&user, &w, &e2.id, EvidenceState::Rejected, None, None)
        .unwrap();
    assert_eq!(
        (f.validity(&w, &base.id), f.validity(&w, &dependent.id)),
        (Validity::NeedsReview, Validity::NeedsReview)
    );
    assert!(
        r.validity
            .iter()
            .any(|v| v.memory_id == base.id && v.reason == "evidence_rejected")
    );
    assert!(!f.get(&w, &base.id).evidence_summary.tool_verified);
    // history and evidence are preserved
    assert_eq!(
        f.svc
            .list_evidence(&f.owner, &w, &base.id, None)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(f.get(&w, &dependent.id).body.content, "ship it");
    // rejecting a bare assertion never flags anything
    let m2 = f.mem(&w, "other", "x");
    let weak = f
        .svc
        .add_evidence(
            &user,
            &w,
            &m2.id,
            ev(EvidenceKind::ExternalSource, "https://example.org/a"),
            None,
        )
        .unwrap()
        .value;
    f.svc
        .verify_evidence(&user, &w, &weak.id, EvidenceState::Rejected, None, None)
        .unwrap();
    assert_eq!(f.validity(&w, &m2.id), Validity::Current);
    f.invariants();
}

// ----------------------------------------------------------------------------- relations

#[test]
fn relation_lifecycle_versioning_and_isolation() {
    let f = fx();
    let (w, w2) = (f.ws("w"), f.ws("w2"));
    let a = f.mem(&w, "A", "a");
    let b = f.mem(&w, "B", "b");
    let foreign = f.mem(&w2, "F", "f");
    let r = f.rel(&w, RelationKind::RelatedTo, &b.id, &a.id, Track::Revision);
    assert!(
        r.src < r.dst,
        "symmetric relations are stored once in canonical order"
    );
    assert_eq!(r.bound_rev, None, "only dependencies bind a revision");
    // related_to never invalidates anything
    f.edit(&w, &a.id, "a2");
    assert_eq!(f.validity(&w, &b.id), Validity::Current);
    assert!(
        matches!(
            f.svc.add_relation(
                &f.owner,
                &w,
                RelationInput {
                    kind: RelationKind::RelatedTo,
                    src: a.id.clone(),
                    dst: b.id.clone(),
                    track: Track::Revision
                },
                None
            ),
            Err(E::AlreadyExists(_))
        ),
        "duplicates (either direction) are refused"
    );
    // no cross-workspace edge, no dangling target, no self edge
    for (s, d) in [
        (&a.id, &foreign.id),
        (&foreign.id, &a.id),
        (&a.id, &"mem_00000000000000000000000000000000".to_string()),
    ] {
        let e = f.svc.add_relation(
            &f.owner,
            &w,
            RelationInput {
                kind: RelationKind::DependsOn,
                src: s.clone(),
                dst: d.clone(),
                track: Track::Revision,
            },
            None,
        );
        assert!(matches!(e, Err(E::InvalidArgument { .. })), "{e:?}");
    }
    assert!(matches!(
        f.svc.add_relation(
            &f.owner,
            &w,
            RelationInput {
                kind: RelationKind::Supports,
                src: a.id.clone(),
                dst: a.id.clone(),
                track: Track::Revision
            },
            None
        ),
        Err(E::InvalidArgument { .. })
    ));
    // listing is scoped, removal is recorded, not erased
    let listed = f
        .svc
        .list_relations(&f.owner, &w, Some(&a.id), false)
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(
        f.svc
            .list_relations(&f.owner, &w2, Some(&a.id), false)
            .is_err()
    );
    let removed = f.svc.remove_relation(&f.owner, &w, &r.id, None).unwrap();
    assert!(removed.value.removed_commit_id.is_some());
    assert!(
        f.svc
            .list_relations(&f.owner, &w, Some(&a.id), false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        f.svc
            .list_relations(&f.owner, &w, Some(&a.id), true)
            .unwrap()
            .len(),
        1
    );
    assert!(matches!(
        f.svc.remove_relation(&f.owner, &w, &r.id, None),
        Err(E::NotFound)
    ));
    // relation commits appear in the log and carry events
    let c = f
        .svc
        .show_commit(&f.owner, &w, &removed.commit.unwrap().commit_id)
        .unwrap();
    assert_eq!(c.events[0].kind, "relation_removed");
    assert!(f.raw().execute("DELETE FROM relations", []).is_err());
    assert!(
        f.raw()
            .execute("UPDATE relations SET kind = 'supports'", [])
            .is_err()
    );
    // re-adding after removal works
    f.rel(&w, RelationKind::RelatedTo, &a.id, &b.id, Track::Revision);
    // idempotent add
    let k = RelationInput {
        kind: RelationKind::Supports,
        src: a.id.clone(),
        dst: b.id.clone(),
        track: Track::Revision,
    };
    let first = f
        .svc
        .add_relation(&f.owner, &w, k.clone(), Some("rk"))
        .unwrap();
    let second = f.svc.add_relation(&f.owner, &w, k, Some("rk")).unwrap();
    assert!(second.replayed && second.value.id == first.value.id);
    f.invariants();
}

#[test]
fn supersedes_and_contradicts_set_validity_and_resolve_when_the_relation_is_removed() {
    let f = fx();
    let w = f.ws("w");
    let old = f.mem(&w, "old plan", "plan A");
    let new = f.mem(&w, "new plan", "plan B");
    let user_of_old = f.mem(&w, "built on old", "uses plan A");
    f.dep(&w, &user_of_old.id, &old.id, Track::Identity);
    let sup = f.rel(
        &w,
        RelationKind::Supersedes,
        &new.id,
        &old.id,
        Track::Revision,
    );
    let o = f.get(&w, &old.id);
    assert_eq!(o.validity, Validity::Superseded);
    assert_eq!(o.marks[0].reason, "superseded_by");
    assert_eq!(
        o.marks[0].trigger_memory_id.as_deref(),
        Some(new.id.as_str())
    );
    assert_eq!(f.validity(&w, &new.id), Validity::Current);
    assert_eq!(
        f.validity(&w, &user_of_old.id),
        Validity::NeedsReview,
        "dependents of a superseded memory need review even for identity-level dependencies"
    );
    // history is preserved: superseded memories remain readable and searchable on request
    assert_eq!(f.get(&w, &old.id).body.content, "plan A");
    f.svc.remove_relation(&f.owner, &w, &sup.id, None).unwrap();
    assert_eq!(f.validity(&w, &old.id), Validity::Current);
    assert_eq!(
        f.validity(&w, &user_of_old.id),
        Validity::NeedsReview,
        "review flags on dependents persist until revalidated"
    );
    // contradiction disputes both sides
    let (x, y) = (f.mem(&w, "x", "claim x"), f.mem(&w, "y", "claim y"));
    let con = f.rel(&w, RelationKind::Contradicts, &x.id, &y.id, Track::Revision);
    assert_eq!(
        (f.validity(&w, &x.id), f.validity(&w, &y.id)),
        (Validity::Disputed, Validity::Disputed)
    );
    f.svc.remove_relation(&f.owner, &w, &con.id, None).unwrap();
    assert_eq!(
        (f.validity(&w, &x.id), f.validity(&w, &y.id)),
        (Validity::Current, Validity::Current)
    );
    f.invariants();
}

#[test]
fn agents_cannot_use_relations_to_alter_user_decisions() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let agent = f.who("codex", PrincipalKind::Agent, &w, RW);
    let decision = f
        .svc
        .create_memory(
            &user,
            &w,
            NewMemory {
                title: "Decision".into(),
                content: "d".into(),
                kind: Some(MemoryKind::Decision),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    let obs = f
        .svc
        .create_memory(
            &agent,
            &w,
            NewMemory {
                title: "obs".into(),
                content: "o".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    let add = |kind, s: &str, d: &str| {
        f.svc.add_relation(
            &agent,
            &w,
            RelationInput {
                kind,
                src: s.into(),
                dst: d.into(),
                track: Track::Revision,
            },
            None,
        )
    };
    assert!(matches!(
        add(RelationKind::Contradicts, &obs.id, &decision.id),
        Err(E::Forbidden(_))
    ));
    assert!(matches!(
        add(RelationKind::Supersedes, &obs.id, &decision.id),
        Err(E::Forbidden(_))
    ));
    assert!(
        matches!(
            add(RelationKind::DependsOn, &decision.id, &obs.id),
            Err(E::Forbidden(_))
        ),
        "an agent cannot add dependencies to a decision"
    );
    assert_eq!(f.validity(&w, &decision.id), Validity::Current);
    // informational and downward relations are fine, and a user may link anything
    assert!(add(RelationKind::Supports, &obs.id, &decision.id).is_ok());
    assert!(add(RelationKind::DependsOn, &obs.id, &decision.id).is_ok());
    let rel = f.svc.add_relation(
        &user,
        &w,
        RelationInput {
            kind: RelationKind::DependsOn,
            src: decision.id.clone(),
            dst: obs.id.clone(),
            track: Track::Identity,
        },
        None,
    );
    assert!(
        matches!(
            rel,
            Err(E::Blocked {
                code: "RELATION_CYCLE",
                ..
            })
        ),
        "{rel:?}"
    );
    let sup = f
        .svc
        .list_relations(&user, &w, Some(&decision.id), false)
        .unwrap()
        .into_iter()
        .find(|r| r.kind == RelationKind::Supports)
        .unwrap();
    assert!(
        matches!(
            f.svc.remove_relation(&agent, &w, &sup.id, None),
            Err(E::Forbidden(_))
        ),
        "agents cannot remove relations touching a decision"
    );
    // changing an agent observation flags the user's dependent decision but never rewrites it
    let dep = f
        .svc
        .add_relation(
            &user,
            &w,
            RelationInput {
                kind: RelationKind::DependsOn,
                src: decision.id.clone(),
                dst: f.mem(&w, "fact", "f1").id,
                track: Track::Revision,
            },
            None,
        )
        .unwrap()
        .value;
    let fact = dep.dst.clone();
    let rev = f.get(&w, &fact).rev;
    f.svc
        .update_memory(
            &agent,
            &w,
            &fact,
            MemoryPatch {
                expected_revision: rev,
                content: Some("f2".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let d = f.get(&w, &decision.id);
    assert_eq!(
        (d.validity, d.rev, d.body.content.as_str()),
        (Validity::NeedsReview, 1, "d")
    );
    assert!(
        matches!(
            f.svc
                .revalidate_memory(&agent, &w, &decision.id, 1, None, None),
            Err(E::Forbidden(_))
        ),
        "an agent cannot re-approve a user decision"
    );
    f.invariants();
}

// ----------------------------------------------------------------------------- dependency engine

#[test]
fn direct_and_transitive_invalidation_touch_only_the_dependents() {
    let f = fx();
    let w = f.ws("w");
    let codec = f.mem(&w, "codec decision", "use X");
    let token = f.mem(&w, "token format", "depends on codec");
    let bench = f.mem(&w, "benchmark", "depends on token format");
    let report = f.mem(&w, "report", "depends on benchmark");
    let unrelated = f.mem(&w, "hardware fact", "gpu");
    let related = f.mem(&w, "neighbour", "just related");
    f.dep(&w, &token.id, &codec.id, Track::Revision);
    f.dep(&w, &bench.id, &token.id, Track::Revision);
    f.dep(&w, &report.id, &bench.id, Track::Identity);
    f.rel(
        &w,
        RelationKind::RelatedTo,
        &related.id,
        &codec.id,
        Track::Revision,
    );
    f.rel(
        &w,
        RelationKind::Supports,
        &unrelated.id,
        &codec.id,
        Track::Revision,
    );
    let upd = f
        .svc
        .update_memory(
            &f.owner,
            &w,
            &codec.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("use Y".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let flagged: Vec<(String, u32)> = upd
        .validity
        .iter()
        .map(|v| (v.memory_id.clone(), v.depth))
        .collect();
    assert_eq!(
        flagged,
        [
            (token.id.clone(), 1),
            (bench.id.clone(), 2),
            (report.id.clone(), 3)
        ]
    );
    for id in [&token.id, &bench.id, &report.id] {
        assert_eq!(f.validity(&w, id), Validity::NeedsReview, "{id}");
    }
    for id in [&codec.id, &unrelated.id, &related.id] {
        assert_eq!(f.validity(&w, id), Validity::Current, "{id}");
    }
    let r = f.get(&w, &report.id);
    assert_eq!(r.marks[0].reason, "support_needs_review");
    assert_eq!(
        r.marks[0].path,
        [
            codec.id.clone(),
            token.id.clone(),
            bench.id.clone(),
            report.id.clone()
        ]
    );
    assert_eq!(f.get(&w, &token.id).marks[0].reason, "support_changed");
    assert_eq!(f.get(&w, &token.id).marks[0].trigger_rev, Some(2));
    // flagged records keep their content and history: nothing is rewritten
    assert_eq!(f.get(&w, &report.id).rev, 1);
    // the commit records the reasons
    let c = f
        .svc
        .show_commit(&f.owner, &w, &upd.commit.unwrap().commit_id)
        .unwrap();
    assert_eq!(
        c.events
            .iter()
            .filter(|e| e.kind == "validity_marked")
            .count(),
        3
    );
    f.invariants();
}

#[test]
fn identity_level_and_metadata_changes_do_not_over_invalidate() {
    let f = fx();
    let w = f.ws("w");
    let s = f.mem(&w, "support", "v1");
    let bound = f.mem(&w, "bound dep", "x");
    let ident = f.mem(&w, "identity dep", "y");
    f.dep(&w, &bound.id, &s.id, Track::Revision);
    f.dep(&w, &ident.id, &s.id, Track::Identity);
    // metadata-only: importance, pinned, confirmation
    f.svc
        .update_memory(
            &f.owner,
            &w,
            &s.id,
            MemoryPatch {
                expected_revision: 1,
                importance: Some(99),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(
        (f.validity(&w, &bound.id), f.validity(&w, &ident.id)),
        (Validity::Current, Validity::Current)
    );
    // content edit: only the revision-bound edge
    f.edit(&w, &s.id, "v2");
    assert_eq!(
        (f.validity(&w, &bound.id), f.validity(&w, &ident.id)),
        (Validity::NeedsReview, Validity::Current)
    );
    // archiving the support removes it for every dependent
    f.svc
        .archive_memory(&f.owner, &w, &s.id, 3, None, None)
        .unwrap();
    assert_eq!(f.validity(&w, &ident.id), Validity::NeedsReview);
    assert_eq!(f.get(&w, &ident.id).marks[0].reason, "support_archived");
    f.invariants();
}

#[test]
fn a_dependent_with_several_supports_reports_only_the_one_that_changed() {
    let f = fx();
    let w = f.ws("w");
    let (s1, s2, d) = (
        f.mem(&w, "s1", "a"),
        f.mem(&w, "s2", "b"),
        f.mem(&w, "d", "needs both"),
    );
    f.dep(&w, &d.id, &s1.id, Track::Revision);
    f.dep(&w, &d.id, &s2.id, Track::Revision);
    let rep = f
        .svc
        .impact(
            &f.owner,
            &w,
            &s1.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 1,
                content: Some("a2".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    assert_eq!(rep.unaffected_support.len(), 1);
    assert_eq!(
        (
            rep.unaffected_support[0].dependent.as_str(),
            rep.unaffected_support[0].supports.clone()
        ),
        (d.id.as_str(), vec![s2.id.clone()]),
        "s2 is independent support that this change does not touch"
    );
    f.edit(&w, &s1.id, "a2");
    let m = &f.get(&w, &d.id).marks;
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].trigger_memory_id.as_deref(), Some(s1.id.as_str()));
    // the second support changing later does not stack a second flag, and revalidation is refused
    // while any support is not valid
    f.edit(&w, &s2.id, "b2");
    assert_eq!(f.get(&w, &d.id).marks.len(), 1);
    f.invariants();
}

#[test]
fn cycles_are_rejected_and_traversal_survives_a_cycle_that_bypasses_the_checks() {
    let f = fx();
    let w = f.ws("w");
    let (a, b, c) = (
        f.mem(&w, "a", "1"),
        f.mem(&w, "b", "2"),
        f.mem(&w, "c", "3"),
    );
    f.dep(&w, &b.id, &a.id, Track::Revision);
    f.dep(&w, &c.id, &b.id, Track::Revision);
    let direct = f.svc.add_relation(
        &f.owner,
        &w,
        RelationInput {
            kind: RelationKind::DependsOn,
            src: a.id.clone(),
            dst: c.id.clone(),
            track: Track::Revision,
        },
        None,
    );
    assert!(
        matches!(
            direct,
            Err(E::Blocked {
                code: "RELATION_CYCLE",
                ..
            })
        ),
        "{direct:?}"
    );
    let own = f.svc.add_relation(
        &f.owner,
        &w,
        RelationInput {
            kind: RelationKind::DerivedFrom,
            src: a.id.clone(),
            dst: a.id.clone(),
            track: Track::Revision,
        },
        None,
    );
    assert!(matches!(own, Err(E::InvalidArgument { .. })));
    // simulate a corrupt/legacy cycle directly in SQL: the engine must still terminate and flag each node once
    f.raw()
        .execute(
            "INSERT INTO relations(workspace_id, id, kind, src_memory_id, dst_memory_id, bound_rev, created_by, created_commit_seq, created_at_us)
             SELECT workspace_id, 'rel_cycle', 'depends_on', ?2, ?3, 1, created_by, 1, 0 FROM relations LIMIT 1",
            rusqlite::params![w, a.id, c.id],
        )
        .unwrap();
    let upd = f
        .svc
        .update_memory(
            &f.owner,
            &w,
            &a.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("1b".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let flagged: Vec<&str> = upd.validity.iter().map(|v| v.memory_id.as_str()).collect();
    assert_eq!(
        flagged,
        [b.id.as_str(), c.id.as_str()],
        "every node is flagged exactly once, the origin is not flagged by itself"
    );
}

#[test]
fn traversal_limits_fail_safely_and_leave_no_false_current_state() {
    let f = fx_limits(DependencyLimits {
        max_nodes: 3,
        max_depth: 16,
    });
    let w = f.ws("w");
    let hub = f.mem(&w, "hub", "h1");
    for i in 0..5 {
        let d = f.mem(&w, &format!("d{i}"), "x");
        f.dep(&w, &d.id, &hub.id, Track::Revision);
    }
    let before = f.counts();
    let err = f
        .svc
        .update_memory(
            &f.owner,
            &w,
            &hub.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("h2".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            E::Blocked {
                code: "DEPENDENCY_LIMIT_EXCEEDED",
                ..
            }
        ),
        "{err:?}"
    );
    assert_eq!(
        f.counts(),
        before,
        "the refused change left no trace: no revision, no marks, no commit"
    );
    assert_eq!(f.get(&w, &hub.id).rev, 1);
    f.invariants();
    // the preview reports the truncation instead of failing
    let rep = f
        .svc
        .impact(
            &f.owner,
            &w,
            &hub.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 1,
                content: Some("h2".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    assert!(rep.truncated && rep.warnings.iter().any(|w| w.contains("REFUSED")));
    // a metadata-only change is not affected by the limit
    assert!(
        f.svc
            .update_memory(
                &f.owner,
                &w,
                &hub.id,
                MemoryPatch {
                    expected_revision: 1,
                    importance: Some(80),
                    ..Default::default()
                },
                None
            )
            .is_ok()
    );
    // depth limit
    let g = fx_limits(DependencyLimits {
        max_nodes: 100,
        max_depth: 2,
    });
    let w = g.ws("w");
    let mut prev = g.mem(&w, "n0", "0");
    let root = prev.id.clone();
    for i in 1..5 {
        let n = g.mem(&w, &format!("n{i}"), "x");
        g.dep(&w, &n.id, &prev.id, Track::Revision);
        prev = n;
    }
    assert!(matches!(
        g.svc.update_memory(
            &g.owner,
            &w,
            &root,
            MemoryPatch {
                expected_revision: 1,
                content: Some("0b".into()),
                ..Default::default()
            },
            None
        ),
        Err(E::Blocked {
            code: "DEPENDENCY_LIMIT_EXCEEDED",
            ..
        })
    ));
    g.invariants();
}

#[test]
fn revalidation_clears_flags_rebinds_dependencies_and_requires_valid_supports() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let (s, d, e) = (
        f.mem(&w, "support", "v1"),
        f.mem(&w, "dependent", "d"),
        f.mem(&w, "end", "e"),
    );
    f.dep(&w, &d.id, &s.id, Track::Revision);
    f.dep(&w, &e.id, &d.id, Track::Revision);
    f.edit(&w, &s.id, "v2");
    assert_eq!(
        (f.validity(&w, &d.id), f.validity(&w, &e.id)),
        (Validity::NeedsReview, Validity::NeedsReview)
    );
    assert!(
        matches!(
            f.svc.revalidate_memory(&f.owner, &w, &s.id, 2, None, None),
            Err(E::InvalidArgument { .. })
        ),
        "only flagged memories can be revalidated"
    );
    // the end of the chain cannot be revalidated before its support is valid
    let blocked = f.svc.revalidate_memory(&f.owner, &w, &e.id, 1, None, None);
    assert!(
        matches!(
            blocked,
            Err(E::Blocked {
                code: "SUPPORT_NOT_VALID",
                ..
            })
        ),
        "{blocked:?}"
    );
    let r = f
        .svc
        .revalidate_memory(&user, &w, &d.id, 1, Some("checked against v2".into()), None)
        .unwrap();
    assert_eq!((r.value.rev, r.value.validity), (2, Validity::Current));
    assert_eq!(
        f.svc
            .history(&f.owner, &w, &d.id, false)
            .unwrap()
            .last()
            .unwrap()
            .op,
        ChangeOp::Revalidate
    );
    let rels = f
        .svc
        .list_relations(&f.owner, &w, Some(&d.id), true)
        .unwrap();
    let mine: Vec<_> = rels.iter().filter(|x| x.src == d.id).collect();
    assert_eq!(
        mine.len(),
        2,
        "the old binding is closed and a new relation revision exists"
    );
    assert_eq!(
        mine.iter()
            .find(|x| x.removed_commit_id.is_none())
            .unwrap()
            .bound_rev,
        Some(2)
    );
    // a later change to the support flags it again; the rebound edge is what matters
    assert!(
        f.svc
            .revalidate_memory(&f.owner, &w, &e.id, 1, None, None)
            .is_ok()
    );
    f.edit(&w, &s.id, "v3");
    assert_eq!(
        (f.validity(&w, &d.id), f.validity(&w, &e.id)),
        (Validity::NeedsReview, Validity::NeedsReview)
    );
    f.invariants();
}

#[test]
fn historical_statements_stay_valid_and_old_revisions_never_gain_current_status() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let build = f.mem(&w, "build X", "tests pass at commit X");
    let e = f
        .svc
        .add_evidence(
            &user,
            &w,
            &build.id,
            ev(EvidenceKind::TestResult, "ci@X"),
            None,
        )
        .unwrap()
        .value;
    f.svc
        .verify_evidence(&user, &w, &e.id, EvidenceState::Verified, None, None)
        .unwrap();
    let claim = f.mem(&w, "release ok", "release is fine");
    f.dep(&w, &claim.id, &build.id, Track::Revision);
    // commit Y: the memory changes; the evidence is still a true statement about X, but the claim is flagged
    f.edit(&w, &build.id, "tests pass at commit Y?");
    assert_eq!(f.validity(&w, &claim.id), Validity::NeedsReview);
    let h = f.svc.history(&f.owner, &w, &build.id, true).unwrap();
    assert_eq!(
        h[0].body.content, "tests pass at commit X",
        "the historical revision is intact"
    );
    assert_eq!(
        f.svc
            .list_evidence(&f.owner, &w, &build.id, Some(1))
            .unwrap()[0]
            .state,
        EvidenceState::Verified
    );
    assert!(
        !f.get(&w, &build.id).evidence_summary.tool_verified,
        "revision 2 has no verified evidence"
    );
    f.invariants();
}

#[test]
fn every_failure_inside_dependency_processing_rolls_the_whole_commit_back() {
    let f = fx();
    let w = f.ws("w");
    let (s, d) = (f.mem(&w, "s", "1"), f.mem(&w, "d", "2"));
    f.dep(&w, &d.id, &s.id, Track::Revision);
    let before = f.counts();
    for fault in [
        Fault::AfterRevision,
        Fault::AfterIndex,
        Fault::AfterDependency,
        Fault::AfterOperation,
    ] {
        f.store.faults().set(Some(fault));
        let r = f.svc.update_memory(
            &f.owner,
            &w,
            &s.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("1b".into()),
                ..Default::default()
            },
            Some("k"),
        );
        assert!(matches!(r, Err(E::Internal(_))), "{fault:?}: {r:?}");
        assert_eq!(
            f.counts(),
            before,
            "{fault:?}: partial structured commit became visible"
        );
        assert_eq!(f.validity(&w, &d.id), Validity::Current, "{fault:?}");
        assert_eq!(f.get(&w, &s.id).rev, 1);
    }
    // relation and evidence commits roll back too
    let x = f.mem(&w, "x", "x");
    let before = f.counts();
    f.store.faults().set(Some(Fault::AfterDependency));
    let r = f.svc.add_relation(
        &f.owner,
        &w,
        RelationInput {
            kind: RelationKind::Supersedes,
            src: x.id.clone(),
            dst: s.id.clone(),
            track: Track::Revision,
        },
        None,
    );
    assert!(r.is_err());
    assert_eq!(f.counts(), before);
    assert_eq!(
        f.validity(&w, &s.id),
        Validity::Current,
        "no half-applied supersession"
    );
    f.invariants();
    // and the retry commits exactly once
    f.svc
        .update_memory(
            &f.owner,
            &w,
            &s.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("1b".into()),
                ..Default::default()
            },
            Some("k"),
        )
        .unwrap();
    assert_eq!(f.validity(&w, &d.id), Validity::NeedsReview);
    f.invariants();
}

#[test]
fn concurrent_dependency_changes_never_leave_a_stale_dependent_marked_current() {
    let f = fx();
    let w = f.ws("w");
    let support = f.mem(&w, "support", "v0");
    let deps: Vec<String> = (0..8)
        .map(|i| f.mem(&w, &format!("dep{i}"), "x").id)
        .collect();
    let mut handles = Vec::new();
    // writers add dependencies while another thread keeps changing the support
    for d in deps.clone() {
        let (svc, owner, w, s) = (
            f.svc.clone(),
            f.owner.clone(),
            w.clone(),
            support.id.clone(),
        );
        handles.push(std::thread::spawn(move || {
            // A Conflict means the support changed between the read and the commit. The editor
            // below stops after six updates, so a wall-clock bound (30 s) that ends in a panic (never a
            // silent return) cannot hide a dependent that never got its edge.
            let give_up = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while std::time::Instant::now() < give_up {
                match svc.add_relation(
                    &owner,
                    &w,
                    RelationInput {
                        kind: RelationKind::DependsOn,
                        src: d.clone(),
                        dst: s.clone(),
                        track: Track::Revision,
                    },
                    None,
                ) {
                    Ok(_) | Err(E::AlreadyExists(_)) => return,
                    Err(E::Conflict { .. }) | Err(E::QueueFull) => {
                        std::thread::sleep(std::time::Duration::from_millis(2))
                    }
                    Err(E::Blocked { .. }) => return, // the support became needs_review/disputed: also fine
                    Err(e) => panic!("{e:?}"),
                }
            }
            panic!("dependency edge for {d} was never added");
        }));
    }
    {
        let (svc, owner, w, s) = (
            f.svc.clone(),
            f.owner.clone(),
            w.clone(),
            support.id.clone(),
        );
        handles.push(std::thread::spawn(move || {
            for i in 1..=6 {
                loop {
                    let rev = svc.get_memory(&owner, &w, &s).unwrap().rev;
                    match svc.update_memory(
                        &owner,
                        &w,
                        &s,
                        MemoryPatch {
                            expected_revision: rev,
                            content: Some(format!("v{i}")),
                            ..Default::default()
                        },
                        None,
                    ) {
                        Ok(_) => break,
                        Err(E::Conflict { .. }) | Err(E::QueueFull) => {}
                        Err(e) => panic!("{e:?}"),
                    }
                }
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    f.invariants();
    // every dependency edge that exists is either bound to the final revision (added after the last
    // edit) or its dependent is flagged: the invariant above proves it; also check something exists
    assert!(
        !f.svc
            .list_relations(&f.owner, &w, Some(&support.id), false)
            .unwrap()
            .is_empty()
    );
}

// ----------------------------------------------------------------------------- impact analyzer

#[test]
fn impact_preview_is_read_only_and_describes_the_change() {
    let f = fx();
    let w = f.ws("w");
    let user = f.who("kaan", PrincipalKind::User, &w, RWV);
    let decision = f
        .svc
        .create_memory(
            &user,
            &w,
            NewMemory {
                title: "codec".into(),
                content: "use X".into(),
                kind: Some(MemoryKind::Decision),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value;
    let a = f.mem(&w, "token format", "a");
    let b = f.mem(&w, "benchmark", "b");
    let other = f.mem(&w, "independent", "o");
    f.dep(&w, &a.id, &decision.id, Track::Revision);
    f.dep(&w, &b.id, &a.id, Track::Revision);
    f.dep(&w, &b.id, &other.id, Track::Revision);
    let e = f
        .svc
        .add_evidence(
            &user,
            &w,
            &decision.id,
            ev(EvidenceKind::UserDecision, "chat"),
            None,
        )
        .unwrap()
        .value;
    let before = f.counts();
    let rep = f
        .svc
        .impact(
            &user,
            &w,
            &decision.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 1,
                content: Some("use Y".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    assert_eq!(f.counts(), before, "preview writes nothing");
    assert_eq!(
        (
            rep.current_revision,
            rep.proposed_revision,
            rep.semantic,
            rep.proposal.as_str()
        ),
        (1, Some(2), true, "update")
    );
    assert_eq!(lite(&rep.direct_dependents), [(a.id.clone(), 1)]);
    assert_eq!(lite(&rep.transitive_dependents), [(b.id.clone(), 2)]);
    assert_eq!(rep.proposed_validity_changes.len(), 2);
    assert!(
        rep.proposed_validity_changes
            .iter()
            .all(|c| c.to == Validity::NeedsReview && c.from == Validity::Current)
    );
    assert_eq!(
        rep.evidence
            .iter()
            .map(|x| x.id.clone())
            .collect::<Vec<_>>(),
        [e.id]
    );
    assert!(
        rep.diff
            .as_ref()
            .unwrap()
            .fields
            .iter()
            .any(|x| x.field == "content")
    );
    assert_eq!(rep.unaffected_support[0].supports, [other.id.clone()]);
    assert!(rep.conflicts.is_empty() && !rep.truncated);
    assert_eq!(ids(&lite(&rep.direct_dependents)), [a.id.clone()]);
    // metadata-only: nothing is affected
    let meta = f
        .svc
        .impact(
            &user,
            &w,
            &decision.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 1,
                importance: Some(99),
                ..Default::default()
            }),
        )
        .unwrap();
    assert!(!meta.semantic && meta.proposed_validity_changes.is_empty());
    // archive and revert previews
    let arch = f
        .svc
        .impact(
            &user,
            &w,
            &decision.id,
            Proposal::Archive {
                expected_revision: 1,
            },
        )
        .unwrap();
    assert_eq!(lite(&arch.direct_dependents).len(), 1);
    // conflicts are reported, not hidden
    let stale = f
        .svc
        .impact(
            &user,
            &w,
            &decision.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 7,
                content: Some("z".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    assert!(
        stale
            .conflicts
            .iter()
            .any(|c| c.contains("revision conflict"))
    );
    let agent = f.who("codex", PrincipalKind::Agent, &w, RW);
    let prot = f
        .svc
        .impact(
            &agent,
            &w,
            &decision.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 1,
                content: Some("z".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    assert!(prot.conflicts.iter().any(|c| c.contains("protected")));
    // unrelated workspaces cannot preview
    let w2 = f.ws("w2");
    assert!(matches!(
        f.svc.impact(
            &f.owner,
            &w2,
            &decision.id,
            Proposal::Archive {
                expected_revision: 1
            }
        ),
        Err(E::NotFound)
    ));
    f.invariants();
}

#[test]
fn a_stale_preview_cannot_authorise_a_write_but_a_fresh_one_can() {
    let f = fx();
    let w = f.ws("w");
    let (s, a, b) = (
        f.mem(&w, "s", "1"),
        f.mem(&w, "a", "2"),
        f.mem(&w, "b", "3"),
    );
    f.dep(&w, &a.id, &s.id, Track::Revision);
    let patch = |token: Option<String>| MemoryPatch {
        expected_revision: 1,
        content: Some("1b".into()),
        impact_token: token,
        ..Default::default()
    };
    let preview = f
        .svc
        .impact(&f.owner, &w, &s.id, Proposal::Update(patch(None)))
        .unwrap();
    // someone adds another dependent after the preview
    f.dep(&w, &b.id, &s.id, Track::Revision);
    let before = f.counts();
    let r = f.svc.update_memory(
        &f.owner,
        &w,
        &s.id,
        patch(Some(preview.state_token.clone())),
        None,
    );
    assert!(
        matches!(
            r,
            Err(E::Blocked {
                code: "STALE_PREVIEW",
                ..
            })
        ),
        "{r:?}"
    );
    assert_eq!(f.counts(), before);
    assert_eq!(f.get(&w, &s.id).rev, 1);
    let fresh = f
        .svc
        .impact(&f.owner, &w, &s.id, Proposal::Update(patch(None)))
        .unwrap();
    assert_ne!(fresh.state_token, preview.state_token);
    assert_eq!(fresh.direct_dependents.len(), 2);
    let ok = f
        .svc
        .update_memory(&f.owner, &w, &s.id, patch(Some(fresh.state_token)), None)
        .unwrap();
    assert_eq!(ok.value.rev, 2);
    assert_eq!(ok.validity.len(), 2);
    // a token is also bound to the kind of change
    let arch = f
        .svc
        .impact(
            &f.owner,
            &w,
            &b.id,
            Proposal::Archive {
                expected_revision: 1,
            },
        )
        .unwrap();
    let wrong =
        f.svc
            .archive_memory_checked(&f.owner, &w, &s.id, 2, None, None, Some(arch.state_token));
    assert!(matches!(
        wrong,
        Err(E::Blocked {
            code: "STALE_PREVIEW",
            ..
        })
    ));
    // revert previews work too
    let rv = f
        .svc
        .impact(
            &f.owner,
            &w,
            &s.id,
            Proposal::Revert {
                to_revision: 1,
                expected_revision: 2,
                confirm: false,
            },
        )
        .unwrap();
    assert_eq!(rv.proposal, "revert");
    let done = f
        .svc
        .revert_memory(
            &f.owner,
            &w,
            &s.id,
            1,
            2,
            false,
            None,
            None,
            Some(rv.state_token),
        )
        .unwrap();
    assert_eq!(done.value.rev, 3);
    f.invariants();
}

// ----------------------------------------------------------------------------- retrieval

#[test]
fn default_retrieval_returns_only_valid_current_records_and_history_stays_reachable() {
    let f = fx();
    let w = f.ws("w");
    let s = f.mem(&w, "zebra support", "zebra v1");
    let d = f.mem(&w, "zebra dependent", "zebra uses support");
    let old = f.mem(&w, "zebra old", "zebra legacy");
    let new = f.mem(&w, "zebra new", "zebra modern");
    f.dep(&w, &d.id, &s.id, Track::Revision);
    f.rel(
        &w,
        RelationKind::Supersedes,
        &new.id,
        &old.id,
        Track::Revision,
    );
    f.edit(&w, &s.id, "zebra v2");
    let hit_ids = |v: ValidityFilter| -> Vec<String> {
        let mut x: Vec<String> = f
            .svc
            .search_filtered(&f.owner, &w, "zebra", None, v, None, None)
            .unwrap()
            .items
            .iter()
            .map(|h| h.record.id.clone())
            .collect();
        x.sort();
        x
    };
    let mut expect_current = vec![s.id.clone(), new.id.clone()];
    expect_current.sort();
    assert_eq!(
        hit_ids(ValidityFilter::Current),
        expect_current,
        "stale dependents and superseded records are not presented as current"
    );
    assert_eq!(
        hit_ids(ValidityFilter::Only(Validity::NeedsReview)),
        [d.id.clone()]
    );
    assert_eq!(
        hit_ids(ValidityFilter::Only(Validity::Superseded)),
        [old.id.clone()]
    );
    assert_eq!(hit_ids(ValidityFilter::Any).len(), 4);
    // the default entry points agree
    assert_eq!(
        f.svc
            .search(&f.owner, &w, "zebra", None, None, None)
            .unwrap()
            .items
            .len(),
        2
    );
    assert_eq!(
        f.svc
            .list_memories(&f.owner, &w, None, None, None, None)
            .unwrap()
            .items
            .len(),
        2
    );
    let all = f
        .svc
        .list_memories_filtered(&f.owner, &w, None, None, ValidityFilter::Any, None, None)
        .unwrap();
    assert_eq!(all.items.len(), 4);
    let flagged = all.items.iter().find(|r| r.id == d.id).unwrap();
    assert_eq!(
        (flagged.validity, flagged.marks[0].reason.as_str()),
        (Validity::NeedsReview, "support_changed")
    );
    assert_eq!(
        f.get(&w, &d.id).body.content,
        "zebra uses support",
        "direct reads and history are never hidden"
    );
    // revalidation brings it back
    f.svc
        .revalidate_memory(&f.owner, &w, &d.id, 1, None, None)
        .unwrap();
    assert_eq!(hit_ids(ValidityFilter::Current).len(), 3);
    // archived stays separate from validity
    f.svc
        .archive_memory(&f.owner, &w, &s.id, 2, None, None)
        .unwrap();
    assert!(!hit_ids(ValidityFilter::Any).contains(&s.id));
    f.invariants();
}

// ----------------------------------------------------------------------------- token administration

#[test]
fn tokens_rotate_and_principals_can_be_revoked() {
    let f = fx();
    let w = f.ws("w");
    let c = f
        .svc
        .create_principal(&f.owner, "bob", PrincipalKind::User, false)
        .unwrap();
    f.svc.set_grant(&f.owner, &w, &c.principal.id, RW).unwrap();
    let bob = f.svc.authenticate(&c.token).unwrap();
    // self-rotation: the old token dies, the new one works, grants survive
    let new = f.svc.rotate_token(&bob, &bob.id).unwrap();
    assert_ne!(new.token, c.token);
    assert!(matches!(
        f.svc.authenticate(&c.token),
        Err(E::Unauthenticated)
    ));
    let bob2 = f.svc.authenticate(&new.token).unwrap();
    assert!(
        f.svc
            .create_memory(
                &bob2,
                &w,
                NewMemory {
                    title: "t".into(),
                    ..Default::default()
                },
                None
            )
            .is_ok()
    );
    // nobody rotates somebody else's token without being an administrator, and cannot tell it exists
    assert!(matches!(
        f.svc.rotate_token(&bob2, &f.owner.id),
        Err(E::NotFound)
    ));
    let other = f
        .svc
        .create_principal(&f.owner, "eve", PrincipalKind::User, false)
        .unwrap();
    assert!(matches!(
        f.svc.rotate_token(&bob2, &other.principal.id),
        Err(E::NotFound)
    ));
    // an administrator rotates anyone's, including the owner's own
    let eve2 = f.svc.rotate_token(&f.owner, &other.principal.id).unwrap();
    assert!(matches!(
        f.svc.authenticate(&other.token),
        Err(E::Unauthenticated)
    ));
    assert!(f.svc.authenticate(&eve2.token).is_ok());
    // revocation
    assert!(matches!(
        f.svc.revoke_principal(&bob2, &other.principal.id),
        Err(E::Forbidden(_))
    ));
    assert!(
        matches!(
            f.svc.revoke_principal(&f.owner, &f.owner.id),
            Err(E::InvalidArgument { .. })
        ),
        "no self-lockout"
    );
    f.svc
        .revoke_principal(&f.owner, &other.principal.id)
        .unwrap();
    assert!(matches!(
        f.svc.authenticate(&eve2.token),
        Err(E::Unauthenticated)
    ));
    assert!(
        matches!(
            f.svc.rotate_token(&f.owner, &other.principal.id),
            Err(E::NotFound)
        ),
        "a revoked principal cannot be revived by rotation"
    );
    // history by the revoked principal is preserved (provenance)
    assert!(
        f.svc
            .revoke_principal(&f.owner, &other.principal.id)
            .is_err()
    );
    // tokens are never stored
    let db = std::fs::read(f.dir.path().join("vault.db")).unwrap();
    assert!(
        !db.windows(new.token.len())
            .any(|x| x == new.token.as_bytes())
    );
}

/// Small smoke measurement (NOT a benchmark). Run with
/// `cargo test -p memory-storage --test m2 smoke -- --ignored --nocapture`.
#[test]
#[ignore = "smoke measurement; prints preliminary numbers"]
fn smoke_dependency_engine_latency() {
    let f = fx();
    let w = f.ws("w");
    let pct = |v: &mut Vec<f64>, p: f64| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
    };
    // plain updates without dependents (baseline)
    let base = f.mem(&w, "baseline", "v0");
    let mut plain = Vec::new();
    for i in 0..100 {
        let t = std::time::Instant::now();
        f.edit(&w, &base.id, &format!("w{i}"));
        plain.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    // fan-out: one support with 200 dependents, then a chain of depth 12
    let hub = f.mem(&w, "hub", "h0");
    for i in 0..200 {
        let d = f.mem(&w, &format!("dep{i}"), "x");
        f.dep(&w, &d.id, &hub.id, Track::Revision);
    }
    let t = std::time::Instant::now();
    let r = f
        .svc
        .update_memory(
            &f.owner,
            &w,
            &hub.id,
            MemoryPatch {
                expected_revision: 1,
                content: Some("h1".into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let fan_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = std::time::Instant::now();
    let rep = f
        .svc
        .impact(
            &f.owner,
            &w,
            &hub.id,
            Proposal::Update(MemoryPatch {
                expected_revision: 2,
                content: Some("h2".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    let impact_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut prev = f.mem(&w, "c0", "0");
    let root = prev.id.clone();
    for i in 1..=12 {
        let n = f.mem(&w, &format!("c{i}"), "x");
        f.dep(&w, &n.id, &prev.id, Track::Revision);
        prev = n;
    }
    let t = std::time::Instant::now();
    let chain = f.edit(&w, &root, "0b");
    let chain_ms = t.elapsed().as_secs_f64() * 1000.0;
    let _ = chain;
    println!(
        "SMOKE plain update p50={:.1}ms p95={:.1}ms | fan-out 200: {} flagged in {:.1}ms (preview {:.1}ms, {} dependents listed) | chain depth 12: {:.1}ms",
        pct(&mut plain, 0.5),
        pct(&mut plain, 0.95),
        r.validity.len(),
        fan_ms,
        impact_ms,
        rep.direct_dependents.len(),
        chain_ms
    );
}
