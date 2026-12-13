//! WP-04 (M5-I, ADR-0054): branch writes, effective branch state, structural isolation of main,
//! authorization inside the writer's transaction, atomicity, and redaction over every branch.
//! Real vaults, deterministic seams, synthetic data only.

mod branch_common;
mod dense_common;
use branch_common::*;
use dense_common::*;

use memory_core::abstention::KeepAll;
use memory_core::context::Profile;
use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::merge::{Decision, Side};
use memory_core::model::*;
use memory_core::validity::{RelationKind, Validity};
use memory_core::*;
use memory_storage::{Fault, VaultPaths};

// ------------------------------------------------------------------- writes and snapshots

#[test]
fn a_branch_holds_its_own_revisions_relations_and_validity_and_main_is_untouched() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (support, rests, other) = (
        shared(&v, "support", "tide table one"),
        shared(&v, "rests", "lantern rests on the table"),
        shared(&v, "other", "compass note"),
    );
    v.relate(RelationKind::DependsOn, &rests, &support); // revision-bound
    let b = w.fork(&v.owner, "b");
    let head = main_head(&v);
    let before = main_reads(&v);

    // a semantic change on the branch flags the dependent ON THE BRANCH
    let up = w.update(&v.owner, &b, &support, 1, "tide table two");
    assert_eq!((up.commit.seq, up.memory.unwrap().record.rev), (1, 2));
    let made = w.create(&v.owner, &b, "new", "lantern only on the branch");
    let rel = v
        .svc
        .branch_add_relation(
            &v.owner,
            &v.ws,
            &b,
            RelationInput {
                kind: RelationKind::Contradicts,
                src: other.clone(),
                dst: made.clone(),
                track: Track::Identity,
            },
            None,
        )
        .unwrap()
        .relation
        .unwrap();
    v.svc
        .branch_archive_memory(&v.owner, &v.ws, &b, &rests, 1, None, None)
        .unwrap();

    let get = |id: &str, at: &str| {
        v.svc
            .branch_memory(&v.owner, &v.ws, &b, id, Some(at))
            .unwrap()
    };
    assert_eq!(get(&support, "head").record.body.content, "tide table two");
    assert_eq!(get(&rests, "1").record.validity, Validity::NeedsReview);
    assert_eq!(get(&rests, "base").record.validity, Validity::Current);
    assert_eq!(get(&rests, "head").record.body.status, Status::Archived);
    assert_eq!(get(&made, "head").record.validity, Validity::Disputed);
    assert_eq!(get(&other, "head").record.validity, Validity::Disputed);
    // removing the relation on the branch ends the dispute there
    v.svc
        .branch_remove_relation(&v.owner, &v.ws, &b, &rel.id, None)
        .unwrap();
    assert_eq!(get(&other, "head").record.validity, Validity::Current);
    assert_eq!(get(&other, "3").record.validity, Validity::Disputed);

    // each earlier branch commit still answers what it did
    assert_eq!(get(&support, "base").record.rev, 1);
    assert!(matches!(
        v.svc.branch_memory(&v.owner, &v.ws, &b, &made, Some("1")),
        Err(ServiceError::NotFound)
    ));
    // history: the base's revisions, then the branch's
    let h = v.svc.branch_history(&v.owner, &v.ws, &b, &support).unwrap();
    assert_eq!(
        h.iter()
            .map(|e| (e.rev, e.body.content.as_str()))
            .collect::<Vec<_>>(),
        [(1, "tide table one"), (2, "tide table two")]
    );
    // log and diff
    let log = v.svc.branch_log(&v.owner, &v.ws, &b, None, None).unwrap();
    assert_eq!(
        log.iter().map(|e| e.commit.seq).collect::<Vec<_>>(),
        [5, 4, 3, 2, 1]
    );
    let (_, d) = v.svc.branch_diff(&v.owner, &v.ws, &b, "1").unwrap();
    assert_eq!((d.len(), d[0].before_rev, d[0].after_rev), (1, Some(1), 2));

    // main: nothing happened, and what exists only on the branch does not exist
    assert_eq!(main_head(&v), head);
    assert_eq!(main_reads(&v), before);
    assert!(matches!(
        v.svc.get_memory(&v.owner, &v.ws, &made),
        Err(ServiceError::NotFound)
    ));
}

#[test]
fn main_moving_on_never_changes_a_branch_snapshot() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "lantern one");
    let z = shared(&v, "z", "compass");
    let b = w.fork(&v.owner, "b");
    let mine = w.create(&v.owner, &b, "mine", "lantern mine");
    w.relate(&v.owner, &b, RelationKind::RelatedTo, &mine, &a);
    let at_base = items(&v, &v.owner, &b, "base");
    let at_head = items(&v, &v.owner, &b, "head");
    let found = search(&v, &v.owner, &b, "lantern", "head");
    v.revise(&a, "lantern rewritten on main");
    v.relate(RelationKind::Supersedes, &z, &a);
    v.archive(&z);
    shared(&v, "late", "lantern lantern lantern");
    assert_eq!(items(&v, &v.owner, &b, "base"), at_base);
    assert_eq!(items(&v, &v.owner, &b, "head"), at_head);
    assert_eq!(search(&v, &v.owner, &b, "lantern", "head"), found);
    // branch history is immutable in storage, identity and provenance included
    for q in [
        "UPDATE branch_revisions SET content = 'x'",
        "UPDATE branch_commits SET message = 'x'",
        "DELETE FROM branch_commits",
        "DELETE FROM branch_revisions",
        "UPDATE branch_memories SET branch_id = 'x'",
        "DELETE FROM branch_relations",
        "UPDATE branches SET head_seq = 0",
        "UPDATE branches SET base_seq = 0",
    ] {
        assert!(raw(&v, q).is_err(), "{q}");
    }
}

#[test]
fn branch_search_is_the_exact_reference_over_the_effective_state() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    for (t, c) in [
        ("lighthouse", "The lighthouse lantern was refilled with oil"),
        ("lantern", "lantern lantern harbour"),
        ("fener", "Fener lambası yağ ile dolduruldu"),
        ("oil", "oil storm lantern"),
    ] {
        shared(&v, t, c);
    }
    let b = w.fork(&v.owner, "b");
    // without own commits a branch ranks exactly like main at its base
    let present = v
        .svc
        .search(&v.owner, &v.ws, "lantern oil", None, Some(50), None)
        .unwrap();
    let own = search(&v, &v.owner, &b, "lantern oil", "head");
    let main: Vec<(String, f64)> = present
        .items
        .iter()
        .map(|h| (h.record.id.clone(), h.score))
        .collect();
    assert_eq!(own.len(), main.len());
    for (x, y) in own.iter().zip(&main) {
        assert_eq!(x.0, y.0);
        assert!((x.1 - y.1).abs() < 1e-9);
    }
    // a branch record is found on its branch and nowhere else; an archived one nowhere
    let id = w.create(&v.owner, &b, "zephyr", "zephyr lantern");
    assert_eq!(search(&v, &v.owner, &b, "zephyr", "head")[0].0, id);
    assert!(search(&v, &v.owner, &b, "zephyr", "base").is_empty());
    let twin = w.fork(&v.owner, "twin");
    assert!(search(&v, &v.owner, &twin, "zephyr", "head").is_empty());
    assert!(
        v.svc
            .search(&v.owner, &v.ws, "zephyr", None, None, None)
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn branch_writes_obey_the_write_contract_of_main() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "lantern one");
    let protected = decision(&v, "rule", "lantern rule");
    let b = w.fork(&v.agent, "agent work");
    let (svc, ws) = (&v.svc, v.ws.as_str());
    // expected revision, on the branch's own numbering
    w.update(&v.agent, &b, &a, 1, "two");
    let e = svc
        .branch_update_memory(&v.agent, ws, &b, &a, patch(1, "three"), None)
        .unwrap_err();
    assert!(
        matches!(
            e,
            ServiceError::Conflict {
                expected: 1,
                actual: 2,
                ..
            }
        ),
        "{e:?}"
    );
    // idempotency: the same request once, another request refused
    let first = svc
        .branch_update_memory(&v.agent, ws, &b, &a, patch(2, "three"), Some("key-1"))
        .unwrap();
    let again = svc
        .branch_update_memory(&v.agent, ws, &b, &a, patch(2, "three"), Some("key-1"))
        .unwrap();
    assert_eq!((again.replayed, again.commit.seq), (true, first.commit.seq));
    let e = svc
        .branch_update_memory(&v.agent, ws, &b, &a, patch(2, "other"), Some("key-1"))
        .unwrap_err();
    assert!(matches!(e, ServiceError::IdempotencyMismatch), "{e:?}");
    // trust: an agent creates no decision and changes none
    for r in [
        svc.branch_create_memory(
            &v.agent,
            ws,
            &b,
            NewMemory {
                title: "t".into(),
                content: "c".into(),
                kind: Some(MemoryKind::Decision),
                ..Default::default()
            },
            None,
        ),
        svc.branch_update_memory(&v.agent, ws, &b, &protected, patch(1, "x"), None),
        svc.branch_archive_memory(&v.agent, ws, &b, &protected, 1, None, None),
    ] {
        assert!(matches!(r, Err(ServiceError::Forbidden(_))), "{r:?}");
    }
    // a cycle and an unchanged record are refused, and leave no commit
    let c = w.create(&v.owner, &b, "c", "c");
    let dep = |s: &str, d: &str| {
        svc.branch_add_relation(
            &v.owner,
            ws,
            &b,
            RelationInput {
                kind: RelationKind::DependsOn,
                src: s.into(),
                dst: d.into(),
                track: Track::Identity,
            },
            None,
        )
    };
    dep(&a, &c).unwrap();
    let head = svc.get_branch(&v.owner, ws, &b).unwrap().head_seq;
    assert_eq!(code(&dep(&c, &a).unwrap_err()), "RELATION_CYCLE");
    assert!(dep(&a, &c).is_err());
    assert!(
        svc.branch_update_memory(&v.owner, ws, &b, &c, patch(1, "c"), None)
            .is_err()
    );
    assert_eq!(svc.get_branch(&v.owner, ws, &b).unwrap().head_seq, head);
    // a closed branch takes nothing more, and keeps answering
    svc.abandon_branch(&v.agent, ws, &b).unwrap();
    let e = svc
        .branch_update_memory(&v.owner, ws, &b, &c, patch(1, "late"), None)
        .unwrap_err();
    assert_eq!(code(&e), "BRANCH_NOT_OPEN");
    assert_eq!(
        svc.branch_memory(&v.owner, ws, &b, &a, None)
            .unwrap()
            .record
            .rev,
        3
    );
}

// ------------------------------------------------------------------- isolation of main

#[test]
fn every_main_read_is_the_same_with_and_without_busy_branches() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let mut ids = Vec::new();
    for i in 0..6 {
        ids.push(shared(
            &v,
            &format!("m{i}"),
            &format!("lantern harbour note {i}"),
        ));
    }
    v.relate(RelationKind::RelatedTo, &ids[0], &ids[1]);
    v.relate(RelationKind::DependsOn, &ids[2], &ids[3]);
    v.index();
    let before = main_reads(&v);
    let vectors = v.sql_scalar("SELECT COUNT(*) FROM memory_vectors");
    let jobs = v.sql_scalar("SELECT COUNT(*) FROM index_jobs");
    for n in 0..3 {
        let who = if n == 1 { &v.agent } else { &v.owner };
        let b = w.fork(who, &format!("b{n}"));
        for i in 0..8 {
            w.create(who, &b, "lantern", &format!("lantern lantern harbour {i}"));
        }
        w.update(&v.owner, &b, &ids[3], 1, "lantern replaced on a branch");
        v.svc
            .branch_archive_memory(&v.owner, &v.ws, &b, &ids[0], 1, None, None)
            .unwrap();
        v.svc.prepare_merge(&v.owner, &v.ws, &b, None).unwrap();
        if n == 2 {
            v.svc.abandon_branch(&v.owner, &v.ws, &b).unwrap();
        }
    }
    v.run_worker();
    // contents, scores, order, counts, limits, graph, compiled packages, log, dense and hybrid
    assert_eq!(main_reads(&v), before);
    // nothing of a branch entered a derived index of main
    assert_eq!(v.sql_scalar("SELECT COUNT(*) FROM memory_vectors"), vectors);
    assert_eq!(v.sql_scalar("SELECT COUNT(*) FROM index_jobs"), jobs);
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM memory_fts"),
        v.sql_scalar("SELECT COUNT(*) FROM current_state WHERE status = 'active'")
    );
}

// ------------------------------------------------------------------- access

#[test]
fn a_branch_is_private_and_a_restricted_agent_sees_only_what_its_destination_may() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let open = shared(&v, "open", "lantern open");
    let hidden = v.add_to(&v.ws, None, "hidden", "lantern zebra-hidden", false);
    let b = w.fork(&v.owner, "private");
    let own = w.create(&v.owner, &b, "own", "lantern zebra-own"); // local_only
    w.update(&v.owner, &b, &open, 1, "lantern changed on the branch");
    w.update(&v.owner, &b, &hidden, 1, "lantern zebra-changed");
    // without a grant: exactly an unknown branch, for every operation
    let unknown = "brn_00000000000000000000000000000000";
    for (x, y) in surface(&v, &v.agent, &b, &open)
        .into_iter()
        .zip(surface(&v, &v.agent, unknown, &open))
    {
        assert_eq!(x, y);
        assert!(x.1.starts_with("Err(NotFound"), "{x:?}");
    }
    assert!(v.svc.list_branches(&v.agent, &v.ws).unwrap().is_empty());
    // with a grant: current labels decide, hidden records and the commits touching them are absent
    v.svc
        .grant_branch(&v.owner, &v.ws, &b, &v.agent.id)
        .unwrap();
    for (name, text) in surface(&v, &v.agent, &b, &open) {
        assert!(!text.contains("zebra"), "{name}: {text}");
        assert!(
            !text.contains(&hidden) && !text.contains(&own),
            "{name}: {text}"
        );
    }
    let seen = items(&v, &v.agent, &b, "head");
    assert_eq!(
        seen.iter()
            .map(|i| i.memory_id.as_str())
            .collect::<Vec<_>>(),
        [open.as_str()]
    );
    let log = v.svc.branch_log(&v.agent, &v.ws, &b, None, None).unwrap();
    assert_eq!(log.iter().map(|e| e.commit.seq).collect::<Vec<_>>(), [2]);
    for hidden_ref in ["1", "3"] {
        let e = v
            .svc
            .branch_memory(&v.agent, &v.ws, &b, &open, Some(hidden_ref));
        assert!(matches!(e, Err(ServiceError::NotFound)), "{hidden_ref}");
    }
    let view = v.svc.get_branch(&v.agent, &v.ws, &b).unwrap();
    assert_eq!((view.base_seq, view.head_seq), (None, None));
    let preview = v.svc.merge_preview(&v.agent, &v.ws, &b, None).unwrap();
    assert_eq!(preview.changes.len(), 1);
    assert_eq!(
        (preview.main_head, preview.token, preview.may_apply),
        (None, None, false)
    );
    // a record narrowed on main is gone from the branch view at once
    v.svc
        .set_sharing(&v.owner, &v.ws, &open, Privacy::LocalOnly)
        .unwrap();
    assert!(items(&v, &v.agent, &b, "head").is_empty());
    // and so is everything when the grant is withdrawn
    v.svc
        .revoke_branch(&v.owner, &v.ws, &b, &v.agent.id)
        .unwrap();
    for (name, text) in surface(&v, &v.agent, &b, &open) {
        assert!(text.starts_with("Err(NotFound"), "{name}: {text}");
    }
}

#[test]
fn an_agent_with_every_workspace_permission_is_not_a_branch_administrator() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    v.svc
        .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::FULL)
        .unwrap();
    let theirs = w.fork(&v.owner, "owner's");
    assert!(matches!(
        v.svc.get_branch(&v.agent, &v.ws, &theirs),
        Err(ServiceError::NotFound)
    ));
    let mine = w.fork(&v.agent, "mine");
    w.create(&v.agent, &mine, "t", "lantern");
    for r in [
        v.svc
            .grant_branch(&v.agent, &v.ws, &mine, &v.owner.id)
            .map(drop),
        v.svc.branch_grants(&v.agent, &v.ws, &mine).map(drop),
        v.svc
            .apply_merge(&v.agent, &v.ws, &mine, None, "any", None, None)
            .map(drop),
    ] {
        assert!(matches!(r, Err(ServiceError::Forbidden(_))), "{r:?}");
    }
    assert_eq!(
        v.svc.get_branch(&v.owner, &v.ws, &mine).unwrap().state,
        memory_core::branch::BranchState::Open
    );
}

/// The service's own checks pass (the withdrawal is queued, not committed); the writer must refuse.
#[test]
fn a_queued_branch_write_never_uses_an_authorization_that_was_withdrawn_before_it() {
    for action in [
        "create", "write", "update", "relation", "prepare", "decide", "abandon",
    ] {
        for how in ["workspace", "read_only", "branch", "principal"] {
            if how == "branch" && ["create", "abandon"].contains(&action) {
                continue; // needs no branch grant (its own branch)
            }
            let v = Vault::new();
            let w = Work::new(&v, "work");
            let (a, z) = (shared(&v, "a", "lantern"), shared(&v, "z", "compass"));
            // the agent's own branch for `abandon`, the owner's (granted) one otherwise
            let b = if action == "abandon" {
                w.fork(&v.agent, "own")
            } else {
                let b = w.fork(&v.owner, "granted");
                v.svc
                    .grant_branch(&v.owner, &v.ws, &b, &v.agent.id)
                    .unwrap();
                b
            };
            w.update(&v.owner, &b, &z, 1, "compass on the branch");
            v.revise(&z, "compass on main");
            let conflict = v
                .svc
                .prepare_merge(&v.owner, &v.ws, &b, None)
                .unwrap()
                .conflicts
                .remove(0);
            let state = fingerprint(&v);
            let (s, ws, agent) = (&v.svc, v.ws.as_str(), &v.agent);
            let withdraw = || match how {
                "workspace" => s
                    .set_grant(&v.owner, ws, &agent.id, Grant::default())
                    .unwrap(),
                "read_only" => s
                    .set_grant(
                        &v.owner,
                        ws,
                        &agent.id,
                        Grant {
                            read: true,
                            ..Grant::default()
                        },
                    )
                    .unwrap(),
                "branch" => s.revoke_branch(&v.owner, ws, &b, &agent.id).unwrap(),
                _ => s.revoke_principal(&v.owner, &agent.id).unwrap(),
            };
            let act = || match action {
                "create" => s.create_branch(agent, ws, "late").map(drop),
                "write" => s
                    .branch_create_memory(agent, ws, &b, new("t", "c"), None)
                    .map(drop),
                "update" => s
                    .branch_update_memory(agent, ws, &b, &a, patch(1, "x"), None)
                    .map(drop),
                "relation" => s
                    .branch_add_relation(
                        agent,
                        ws,
                        &b,
                        RelationInput {
                            kind: RelationKind::RelatedTo,
                            src: a.clone(),
                            dst: z.clone(),
                            track: Track::Identity,
                        },
                        None,
                    )
                    .map(drop),
                "prepare" => s.prepare_merge(agent, ws, &b, None).map(drop),
                "decide" => s
                    .decide_conflict(
                        agent,
                        ws,
                        &b,
                        None,
                        &conflict.id,
                        &conflict.basis,
                        Decision {
                            side: Side::Ours,
                            value: None,
                        },
                    )
                    .map(drop),
                _ => s.abandon_branch(agent, ws, &b).map(drop),
            };
            let r = in_order(&v, withdraw, act);
            let e = r.expect_err(&format!("{action} after {how}"));
            assert!(
                matches!(e, ServiceError::NotFound) || code(&e) == "AUTHORIZATION_CHANGED",
                "{action} after {how}: {e:?}"
            );
            assert_eq!(
                fingerprint(&v),
                state,
                "{action} after {how} wrote something"
            );
        }
    }
}

// ------------------------------------------------------------------- atomicity

#[test]
fn an_interrupted_branch_write_or_merge_leaves_nothing_behind() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "lantern one");
    let rests = shared(&v, "rests", "rests");
    v.relate(RelationKind::DependsOn, &rests, &a);
    let b = w.fork(&v.owner, "b");
    let state = fingerprint(&v);
    for fault in [
        Fault::AfterCommitRow,
        Fault::AfterRevision,
        Fault::AfterDependency,
        Fault::AfterOperation,
    ] {
        v.store.faults().set(Some(fault));
        v.svc
            .branch_update_memory(&v.owner, &v.ws, &b, &a, patch(1, "two"), Some("k"))
            .unwrap_err();
        assert_eq!(fingerprint(&v), state, "{fault:?}");
    }
    // the same request succeeds afterwards: no trace kept its key
    let done = v
        .svc
        .branch_update_memory(&v.owner, &v.ws, &b, &a, patch(1, "two"), Some("k"))
        .unwrap();
    assert!(!done.replayed);
    w.create(&v.owner, &b, "n", "new");
    let token = token(&v, &b, None);
    let state = fingerprint(&v);
    for fault in [
        Fault::AfterCommitRow,
        Fault::AfterRevision,
        Fault::AfterProjection,
        Fault::AfterIndex,
        Fault::AfterDependency,
        Fault::AfterOperation,
        Fault::BeforeMergeFinish,
    ] {
        v.store.faults().set(Some(fault));
        v.svc
            .apply_merge(&v.owner, &v.ws, &b, None, &token, None, Some("m"))
            .unwrap_err();
        assert_eq!(fingerprint(&v), state, "{fault:?}");
    }
    let m = v
        .svc
        .apply_merge(&v.owner, &v.ws, &b, None, &token, None, Some("m"))
        .unwrap();
    assert_eq!(m.changed.len(), 2);
    // repeated with the same key: the same merge, not a second one
    let again = v
        .svc
        .apply_merge(&v.owner, &v.ws, &b, None, &token, None, Some("m"))
        .unwrap();
    assert_eq!((again.replayed, again.parents), (true, m.parents));
}

#[test]
fn a_restart_keeps_branches_and_an_older_schema_never_opens_them() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "lantern one");
    let b = w.fork(&v.owner, "b");
    w.update(&v.owner, &b, &a, 1, "two");
    let before = items(&v, &v.owner, &b, "head");
    let (store, svc) = reopen(&v);
    assert_eq!(
        svc.branch_memories(&v.owner, &v.ws, &b, None).unwrap(),
        before
    );
    store.close();
    // a binary that knows migrations up to 17 refuses this vault instead of ignoring branches
    let c = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
    let known: Vec<_> = memory_storage::migrate::MIGRATIONS
        .iter()
        .filter(|m| m.0 <= 17)
        .cloned()
        .collect();
    let mut c = c;
    let e = memory_storage::migrate::apply_with(&mut c, &known).unwrap_err();
    assert!(format!("{e}").contains("newer"), "{e}");
}

// ------------------------------------------------------------------- redaction

#[test]
fn a_redaction_reaches_every_branch_and_nothing_brings_the_record_back() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let secret = shared(&v, "secret", "lantern zebra main");
    let plain = shared(&v, "plain", "lantern plain");
    let backups = VaultPaths::new(v.dir.path()).backups();
    std::fs::create_dir_all(&backups).unwrap();
    let mut branches = Vec::new();
    for n in ["open", "abandoned", "merged"] {
        let b = w.fork(&v.owner, n);
        v.svc
            .branch_update_memory(
                &v.owner,
                &v.ws,
                &b,
                &secret,
                MemoryPatch {
                    expected_revision: 1,
                    title: Some(format!("zebra title {n}")),
                    content: Some(format!("lantern zebra {n}")),
                    message: Some(format!("zebra message {n}")),
                    evidence: Some(vec![Evidence {
                        kind: "url".into(),
                        reference: "zebra://source".into(),
                        note: Some("zebra note".into()),
                    }]),
                    ..Default::default()
                },
                Some(&format!("key-{n}")),
            )
            .unwrap();
        branches.push(b);
    }
    let (open, abandoned, merged) = (&branches[0], &branches[1], &branches[2]);
    // a record of a branch only, whose dependent rests on it; and one that rests on the secret
    let local = w.create(&v.owner, open, "zebra local", "lantern zebra local");
    let rests = w.create(&v.owner, open, "rests", "rests on the local record");
    let leans = w.create(&v.owner, open, "leans", "leans on the secret");
    w.depends(&v.owner, open, &rests, &local);
    w.depends(&v.owner, open, &leans, &secret);
    v.svc.abandon_branch(&v.owner, &v.ws, abandoned).unwrap();
    // merge one branch; then main and the open branch disagree, with a value typed for it
    let t = token(&v, merged, None);
    v.svc
        .apply_merge(
            &v.owner,
            &v.ws,
            merged,
            None,
            &t,
            Some("zebra merge".into()),
            None,
        )
        .unwrap();
    let conflicts = v
        .svc
        .prepare_merge(&v.owner, &v.ws, open, None)
        .unwrap()
        .conflicts;
    let content = conflicts
        .iter()
        .find(|c| format!("{:?}", c.subject).contains("content"))
        .unwrap();
    decide(&v, open, content, Side::Value, Some("zebra value".into()));
    assert!(
        v.sql_scalar("SELECT COUNT(*) FROM branch_revisions WHERE content LIKE '%zebra%'") >= 4
    );
    let old = backups.join("before.kwbackup");
    v.svc.backup(&v.owner, &old).unwrap();

    redact(&v, &[&secret, &local]);

    // no copy anywhere in the database, branches of every state included
    let left = copies(&v.dir.path().join("vault.db"), "zebra");
    assert!(left.is_empty(), "{left:?}");
    // an older branch commit gives the marker, not the text
    for b in &branches {
        for at in ["base", "1", "head"] {
            let r = v
                .svc
                .branch_memory(&v.owner, &v.ws, b, &secret, Some(at))
                .unwrap();
            assert!(r.redacted && r.record.body.content == "[redacted]", "{at}");
        }
        assert!(search(&v, &v.owner, b, "redacted", "head").is_empty());
    }
    // no write revives it, on any branch
    let e = v
        .svc
        .branch_update_memory(&v.owner, &v.ws, open, &secret, patch(2, "again"), None)
        .unwrap_err();
    assert_eq!(code(&e), "MEMORY_REDACTED");
    // neither a merge nor a pick brings it (or the local record) to main; what rested on them is
    // flagged there
    for pick in [Some("1"), Some("2")] {
        let p = v.svc.merge_preview(&v.owner, &v.ws, open, pick).unwrap();
        assert!(p.changes.is_empty() && p.conflicts.is_empty(), "{p:?}");
        assert_eq!(p.skipped[0].reason, "redacted");
        let e = v
            .svc
            .apply_merge(&v.owner, &v.ws, open, pick, &p.token.unwrap(), None, None)
            .unwrap_err();
        assert_eq!(code(&e), "NOTHING_TO_MERGE");
    }
    let secret_rev = v.svc.get_memory(&v.owner, &v.ws, &secret).unwrap().rev;
    let t = token(&v, open, None);
    let m = v
        .svc
        .apply_merge(&v.owner, &v.ws, open, None, &t, None, None)
        .unwrap();
    let mut want = vec![rests.clone(), leans.clone()];
    want.sort();
    let mut got = m.changed.clone();
    got.sort();
    assert_eq!(got, want);
    assert!(v.svc.get_memory(&v.owner, &v.ws, &local).is_err());
    assert_eq!(
        v.svc.get_memory(&v.owner, &v.ws, &secret).unwrap().rev,
        secret_rev
    );
    for id in [&rests, &leans] {
        assert_eq!(
            v.svc.get_memory(&v.owner, &v.ws, id).unwrap().validity,
            Validity::NeedsReview
        );
    }
    // provenance is identities: it survives
    assert_eq!(m.parents.branch_id, *open);
    assert!(v.svc.get_memory(&v.owner, &v.ws, &plain).is_ok());

    // an older backup still has the text: a protected restore applies the redaction to its branches
    v.store.close();
    let t = tempfile::TempDir::new().unwrap();
    let target = t.path().join("restored");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &old,
            target: &target,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .unwrap();
    let left = copies(&target.join("vault.db"), "zebra");
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn an_owed_redaction_withholds_every_branch_surface() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "lantern one");
    let b = w.fork(&v.owner, "b");
    // the covered record exists ONLY on the branch
    let local = w.create(&v.owner, &b, "zebra", "lantern zebra");
    w.update(&v.owner, &b, &a, 1, "two");
    let r = RedactionRequest {
        memory_ids: vec![local.clone()],
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    v.svc
        .redact(&v.owner, &v.ws, r.clone(), Some(&plan.token))
        .unwrap_err();
    assert_eq!(v.sql_scalar("SELECT COUNT(*) FROM redactions"), 0);
    for (name, text) in surface(&v, &v.owner, &b, &local) {
        if name != "info" {
            assert!(text.contains("REDACTION_PENDING"), "{name}: {text}");
        }
        assert!(!text.contains("zebra"), "{name}: {text}");
    }
    // content writes wait too; recovery is the same confirmation, and the text stays away
    let e = v
        .svc
        .branch_update_memory(&v.owner, &v.ws, &b, &a, patch(2, "x"), None)
        .unwrap_err();
    assert_eq!(code(&e), "REDACTION_PENDING");
    v.svc.redact(&v.owner, &v.ws, r, Some(&plan.token)).unwrap();
    for (name, text) in surface(&v, &v.owner, &b, &local) {
        assert!(!text.contains("zebra"), "{name}: {text}");
    }
    assert!(copies(&v.dir.path().join("vault.db"), "zebra").is_empty());
}

// ------------------------------------------------------------------- helpers of this file

/// Every read of main, as one comparable value (receipt identities and clocks removed).
fn main_reads(v: &Vault) -> Vec<(String, String)> {
    let (s, ws) = (&v.svc, v.ws.as_str());
    let mut out = Vec::new();
    let mut put = |n: String, t: String| out.push((n, t));
    for (who, p) in [("owner", &v.owner), ("agent", &v.agent)] {
        let list = s.list_memories(p, ws, None, None, Some(100), None).unwrap();
        put(format!("{who} list"), format!("{list:?}"));
        for r in &list.items {
            put(
                format!("{who} get"),
                format!("{:?}", s.get_memory(p, ws, &r.id)),
            );
            put(
                format!("{who} history"),
                format!("{:?}", s.history(p, ws, &r.id, false)),
            );
            put(
                format!("{who} graph"),
                format!(
                    "{:?}",
                    s.graph_as_of(p, ws, &r.id, "head", &Default::default())
                ),
            );
        }
        put(
            format!("{who} search"),
            format!(
                "{:?}",
                s.search(p, ws, "lantern harbour", None, Some(50), None)
            ),
        );
        put(
            format!("{who} historical"),
            format!(
                "{:?}",
                s.search_as_of(
                    p,
                    ws,
                    &HistoricalQuery {
                        query: "lantern".into(),
                        as_of: "head".into(),
                        project_id: None,
                        limit: 50,
                        include_historical: true,
                        limits: Default::default(),
                    }
                )
            ),
        );
        if v.sql_scalar("SELECT COUNT(*) FROM memory_vectors") > 0 {
            let d = v.dense(p, None, 20, None);
            put(
                format!("{who} dense"),
                format!("{:?} {:?}", titles(&d), scores(&d)),
            );
            let f = s
                .search_fused(p, ws, QUERY, None, Some(20), &v.query, Default::default())
                .unwrap();
            put(format!("{who} fused"), format!("{:?}", f.hits));
        }
        let session = s
            .create_session(p, ws, None, "synthetic-client")
            .unwrap()
            .id;
        let input = CompileInput {
            session_id: session,
            query: Some("lantern harbour".into()),
            project_id: None,
            profile: Profile::Detailed,
            budget_tokens: None,
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        let c = s.compile_context(p, ws, input.clone()).unwrap();
        put(
            format!("{who} context"),
            format!(
                "{} {:?} {:?}",
                c.text, c.receipt.items, c.receipt.exclusions
            ),
        );
        let h = s
            .compile_context_hybrid(
                p,
                ws,
                input,
                &HybridCompile {
                    embedder: &v.query,
                    options: FusionOptions::default(),
                    dense_only: DenseOnly::Exclude,
                    qualification: &KeepAll,
                },
            )
            .unwrap();
        put(format!("{who} hybrid context"), h.text);
        let log = s.log(p, ws, None, Some(100), None).unwrap();
        for c in &log.items {
            put(
                format!("{who} diff"),
                format!("{:?}", s.diff_commit(p, ws, &c.commit.commit_id)),
            );
        }
        put(format!("{who} log"), format!("{log:?}"));
        put(
            format!("{who} relations"),
            format!("{:?}", s.list_relations(p, ws, None, true)),
        );
    }
    let mut st = s.storage_status(&v.owner).unwrap();
    (st.database_bytes, st.wal_bytes) = (0, 0);
    put("status".into(), format!("{st:?}"));
    out
}

fn surface(v: &Vault, p: &Principal, b: &str, id: &str) -> Vec<(&'static str, String)> {
    let (s, ws) = (&v.svc, v.ws.as_str());
    let q = HistoricalQuery {
        query: "lantern".into(),
        as_of: "head".into(),
        project_id: None,
        limit: 20,
        include_historical: true,
        limits: Default::default(),
    };
    vec![
        ("info", format!("{:?}", s.get_branch(p, ws, b))),
        ("get", format!("{:?}", s.branch_memory(p, ws, b, id, None))),
        ("list", format!("{:?}", s.branch_memories(p, ws, b, None))),
        ("search", format!("{:?}", s.branch_search(p, ws, b, &q))),
        (
            "relations",
            format!("{:?}", s.branch_relations(p, ws, b, None)),
        ),
        ("history", format!("{:?}", s.branch_history(p, ws, b, id))),
        ("log", format!("{:?}", s.branch_log(p, ws, b, None, None))),
        ("diff", format!("{:?}", s.branch_diff(p, ws, b, "2"))),
        ("preview", format!("{:?}", s.merge_preview(p, ws, b, None))),
        (
            "pick",
            format!("{:?}", s.merge_preview(p, ws, b, Some("2"))),
        ),
        (
            "conflicts",
            format!("{:?}", s.merge_conflicts(p, ws, b, None)),
        ),
    ]
}
