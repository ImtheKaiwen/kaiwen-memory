//! M5-I foundation (ADR-0054, Proposed): branch identity, privacy, grants and lifecycle against
//! the real store. Synthetic data only. Branches hold no records yet: these tests pin identity,
//! the immutable base, who may see a branch, and that creating or changing one cannot affect any
//! main read.

mod dense_common;
use dense_common::*;

use memory_core::ServiceError;
use memory_core::branch::BranchState;
use memory_core::model::*;

fn principal(v: &Vault, name: &str, read: bool, write: bool) -> Principal {
    let made = v
        .svc
        .create_principal(&v.owner, name, PrincipalKind::Agent, false)
        .unwrap();
    v.svc
        .set_grant(
            &v.owner,
            &v.ws,
            &made.principal.id,
            Grant {
                read,
                write,
                verify: false,
                admin: false,
            },
        )
        .unwrap();
    v.svc.authenticate(&made.token).unwrap()
}

fn head_of(v: &Vault) -> u64 {
    v.sql_scalar(&format!(
        "SELECT commit_head FROM workspaces WHERE id = '{}'",
        v.ws
    )) as u64
}

fn sql(v: &Vault, q: &str) -> rusqlite::Result<usize> {
    rusqlite::Connection::open(v.dir.path().join("vault.db"))
        .unwrap()
        .execute(q, [])
}

#[test]
fn a_branch_has_an_exact_immutable_base_and_never_changes_a_main_read() {
    let v = Vault::new();
    v.add("one", "lantern harbour one");
    let head = head_of(&v);
    let log_before = v.svc.log(&v.owner, &v.ws, None, Some(100), None).unwrap();
    let list_before = v
        .svc
        .list_memories(&v.owner, &v.ws, None, None, Some(100), None)
        .unwrap();
    let b = v.svc.create_branch(&v.owner, &v.ws, "experiment").unwrap();
    assert_eq!(
        b.base_seq,
        Some(head),
        "forked from the head of main, exactly"
    );
    assert_eq!(b.state, BranchState::Open);
    // creating a branch is not a commit of main, and no main read changes
    assert_eq!(head_of(&v), head);
    assert_eq!(
        v.svc
            .log(&v.owner, &v.ws, None, Some(100), None)
            .unwrap()
            .items,
        log_before.items
    );
    assert_eq!(
        v.svc
            .list_memories(&v.owner, &v.ws, None, None, Some(100), None)
            .unwrap()
            .items,
        list_before.items
    );
    // main moves on; the branch's base does not
    v.add("two", "lantern harbour two");
    assert!(head_of(&v) > head);
    assert_eq!(
        v.svc.get_branch(&v.owner, &v.ws, &b.id).unwrap().base_seq,
        Some(head)
    );
    // identity is immutable in storage too, and a branch is never deleted
    for q in [
        "UPDATE branches SET base_seq = base_seq + 1",
        "UPDATE branches SET name = 'x'",
        "UPDATE branches SET created_by = 'someone'",
        "DELETE FROM branches",
    ] {
        assert!(sql(&v, q).is_err(), "{q}");
    }
}

#[test]
fn a_private_branch_is_invisible_without_a_grant_and_looks_like_an_unknown_one() {
    let v = Vault::new();
    let creator = principal(&v, "creator", true, true);
    let other = principal(&v, "other", true, true);
    let b = v.svc.create_branch(&creator, &v.ws, "mine").unwrap();
    assert_eq!(v.svc.get_branch(&creator, &v.ws, &b.id).unwrap().id, b.id);
    assert_eq!(v.svc.get_branch(&v.owner, &v.ws, &b.id).unwrap().id, b.id);
    let hidden = v.svc.get_branch(&other, &v.ws, &b.id).unwrap_err();
    let unknown = v
        .svc
        .get_branch(&other, &v.ws, "brn_00000000000000000000000000")
        .unwrap_err();
    assert!(matches!(hidden, ServiceError::NotFound), "{hidden:?}");
    assert_eq!(format!("{hidden:?}"), format!("{unknown:?}"));
    assert!(v.svc.list_branches(&other, &v.ws).unwrap().is_empty());
    assert_eq!(v.svc.list_branches(&creator, &v.ws).unwrap().len(), 1);
    // the same name by another principal neither fails nor reveals the first branch
    let b2 = v.svc.create_branch(&other, &v.ws, "mine").unwrap();
    assert_ne!(b2.id, b.id);
    // only the owner may look at who holds a grant
    assert!(v.svc.branch_grants(&creator, &v.ws, &b.id).is_err());
    assert!(
        v.svc
            .branch_grants(&v.owner, &v.ws, &b.id)
            .unwrap()
            .is_empty()
    );
    // a read-only principal cannot create one
    let reader = principal(&v, "reader", true, false);
    assert!(matches!(
        v.svc.create_branch(&reader, &v.ws, "no"),
        Err(ServiceError::Forbidden(_))
    ));
}

#[test]
fn grants_are_owner_controlled_current_and_never_replace_workspace_access() {
    let v = Vault::new();
    let creator = principal(&v, "creator", true, true);
    let friend = principal(&v, "friend", true, true);
    let b = v.svc.create_branch(&creator, &v.ws, "shared work").unwrap();
    // the creator is not the owner: it cannot hand its branch out
    assert!(matches!(
        v.svc.grant_branch(&creator, &v.ws, &b.id, &friend.id),
        Err(ServiceError::Forbidden(_))
    ));
    v.svc
        .grant_branch(&v.owner, &v.ws, &b.id, &friend.id)
        .unwrap();
    assert_eq!(v.svc.get_branch(&friend, &v.ws, &b.id).unwrap().id, b.id);
    assert_eq!(
        v.svc.branch_grants(&v.owner, &v.ws, &b.id).unwrap(),
        vec![friend.id.clone()]
    );
    // a branch grant needs workspace access to exist first
    let stranger = v
        .svc
        .create_principal(&v.owner, "stranger", PrincipalKind::Agent, false)
        .unwrap()
        .principal;
    assert!(
        v.svc
            .grant_branch(&v.owner, &v.ws, &b.id, &stranger.id)
            .is_err()
    );
    // workspace access revoked: the branch grant alone gives nothing
    v.svc
        .set_grant(&v.owner, &v.ws, &friend.id, Grant::default())
        .unwrap();
    assert!(v.svc.get_branch(&friend, &v.ws, &b.id).is_err());
    v.svc
        .set_grant(
            &v.owner,
            &v.ws,
            &friend.id,
            Grant {
                read: true,
                write: true,
                verify: false,
                admin: false,
            },
        )
        .unwrap();
    assert!(v.svc.get_branch(&friend, &v.ws, &b.id).is_ok());
    // revoking the branch grant takes effect at once
    v.svc
        .revoke_branch(&v.owner, &v.ws, &b.id, &friend.id)
        .unwrap();
    assert!(matches!(
        v.svc.get_branch(&friend, &v.ws, &b.id),
        Err(ServiceError::NotFound)
    ));
    // another workspace never sees it
    assert!(v.svc.get_branch(&v.owner, &v.other_ws, &b.id).is_err());
}

#[test]
fn abandoning_is_one_way_kept_and_closes_the_branch_to_new_grants() {
    let v = Vault::new();
    let creator = principal(&v, "creator", true, true);
    let other = principal(&v, "other", true, true);
    let b = v.svc.create_branch(&creator, &v.ws, "old idea").unwrap();
    assert!(matches!(
        v.svc.abandon_branch(&other, &v.ws, &b.id),
        Err(ServiceError::NotFound)
    ));
    let base = v.svc.get_branch(&v.owner, &v.ws, &b.id).unwrap().base_seq;
    assert!(base.is_some());
    let gone = v.svc.abandon_branch(&creator, &v.ws, &b.id).unwrap();
    assert_eq!(gone.state, BranchState::Abandoned);
    assert!(gone.abandoned_at_us.is_some());
    // kept, still listed, base unchanged
    assert_eq!(
        v.svc.get_branch(&v.owner, &v.ws, &b.id).unwrap().base_seq,
        base
    );
    assert!(v.svc.abandon_branch(&creator, &v.ws, &b.id).is_err());
    assert!(
        v.svc
            .grant_branch(&v.owner, &v.ws, &b.id, &other.id)
            .is_err()
    );
    // the state cannot move back, and nothing deletes the row
    assert!(
        sql(
            &v,
            "UPDATE branches SET state = 'open', abandoned_at_us = NULL"
        )
        .is_err()
    );
    assert!(sql(&v, "DELETE FROM branches").is_err());
    assert_eq!(memory_core::branch::ABANDONED_RETENTION_DAYS, 90);
}
