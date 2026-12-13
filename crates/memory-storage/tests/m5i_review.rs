//! WP-04: regression tests for the findings of the independent review. Each failed, or would have
//! failed, before its correction. Synthetic data only.

mod branch_common;
mod dense_common;
use branch_common::*;
use dense_common::*;

use memory_core::event::{EventType, PROTOCOL, Privacy};
use memory_core::inbox::RedactionRequest;
use memory_core::merge::{Conflict, Side, Subject};
use memory_core::model::*;
use memory_core::store::Store;
use memory_core::validity::{RelationKind, Validity};
use memory_core::*;

fn by_field<'a>(p: &'a MergePreview, f: &str) -> &'a Conflict {
    p.conflicts
        .iter()
        .find(|c| matches!(&c.subject, Subject::Field { field, .. } if field == f))
        .unwrap_or_else(|| panic!("no {f} conflict: {:?}", p.conflicts))
}

fn prepare(v: &Vault, b: &str) -> MergePreview {
    v.svc.prepare_merge(&v.owner, &v.ws, b, None).unwrap()
}

#[test]
fn history_on_a_branch_blanks_the_messages_of_commits_the_reader_may_not_see() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let hidden = v.add_to(&v.ws, None, "hidden", "two", false);
    // one main commit changes both, and its message speaks about the hidden one
    let op = |id: &str, rev: u64| {
        let mut body = v.svc.get_memory(&v.owner, &v.ws, id).unwrap().body;
        body.content.push_str(" more");
        CommitOp::Memory(MemoryChange::Update {
            memory_id: id.into(),
            expected_rev: rev,
            op: ChangeOp::Update,
            body,
        })
    };
    v.store
        .submit(WriteCommand::Commit(CommitRequest {
            workspace_id: v.ws.clone(),
            principal_id: v.owner.id.clone(),
            idempotency_key: None,
            request_digest: "synthetic".into(),
            message: "zebra about the hidden one".into(),
            now_us: memory_core::time::now_us(),
            ops: vec![op(&a, 1), op(&hidden, 1)],
            expect_impact: None,
            limits: Default::default(),
            initial_label: None,
            operation: None,
        }))
        .unwrap();
    let b = w.fork(&v.owner, "b");
    v.svc
        .grant_branch(&v.owner, &v.ws, &b, &v.agent.id)
        .unwrap();
    // and one branch commit names it
    v.svc
        .branch_update_memory(
            &v.owner,
            &v.ws,
            &b,
            &a,
            MemoryPatch {
                message: Some(format!("zebra, see {hidden}")),
                ..patch(2, "three")
            },
            None,
        )
        .unwrap();
    let owner = v.svc.branch_history(&v.owner, &v.ws, &b, &a).unwrap();
    assert_eq!(
        owner
            .iter()
            .filter(|e| e.commit.message.contains("zebra"))
            .count(),
        2
    );
    let agent = v.svc.branch_history(&v.agent, &v.ws, &b, &a).unwrap();
    assert_eq!(agent.len(), 3);
    assert!(agent.iter().all(|e| !e.commit.message.contains("zebra")));
    assert_eq!(agent[2].body.content, "three");
}

#[test]
fn a_decision_that_makes_the_whole_record_conflict_is_itself_decided_and_applied() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "original");
    let b = w.fork(&v.owner, "b");
    let change = |rev, kind, content: &str, confirmed: bool| MemoryPatch {
        expected_revision: rev,
        kind: Some(kind),
        content: Some(content.into()),
        verification: confirmed.then_some(Verification::UserConfirmed),
        evidence: confirmed.then(|| {
            vec![Evidence {
                kind: "url".into(),
                reference: "synthetic://proof".into(),
                note: None,
            }]
        }),
        ..Default::default()
    };
    v.svc
        .update_memory(
            &v.owner,
            &v.ws,
            &a,
            change(1, MemoryKind::Reference, "main text", false),
            None,
        )
        .unwrap();
    v.svc
        .branch_update_memory(
            &v.owner,
            &v.ws,
            &b,
            &a,
            change(1, MemoryKind::VerifiedResult, "branch text", true),
            None,
        )
        .unwrap();
    let p = prepare(&v, &b);
    decide(&v, &b, by_field(&p, "kind"), Side::Theirs, None);
    decide(&v, &b, by_field(&p, "content"), Side::Ours, None);
    // a verified result with a text nobody confirmed: the record as a whole must be decided
    let p = prepare(&v, &b);
    assert!(!p.ready);
    decide(&v, &b, by_field(&p, "record"), Side::Theirs, None);
    let p = prepare(&v, &b);
    assert!(p.ready);
    assert_eq!(p.changes.len(), 1, "the decision is applied, not dropped");
    merge(&v, &b);
    let r = v.svc.get_memory(&v.owner, &v.ws, &a).unwrap().body;
    assert_eq!(
        (r.kind, r.content.as_str(), r.verification),
        (
            MemoryKind::VerifiedResult,
            "branch text",
            Verification::UserConfirmed
        )
    );
}

#[test]
fn a_redacted_end_never_leaves_a_conflict_nobody_can_decide() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (a, z, other) = (
        shared(&v, "a", "a"),
        shared(&v, "z", "z"),
        shared(&v, "other", "other"),
    );
    v.relate(RelationKind::DependsOn, &a, &z);
    let b = w.fork(&v.owner, "b");
    let rel = v
        .svc
        .branch_relations(&v.owner, &v.ws, &b, None)
        .unwrap()
        .remove(0)
        .id;
    v.svc
        .branch_remove_relation(&v.owner, &v.ws, &b, &rel, None)
        .unwrap();
    w.update(&v.owner, &b, &other, 1, "changed");
    // main replaces the relation meanwhile
    v.svc.remove_relation(&v.owner, &v.ws, &rel, None).unwrap();
    v.relate(RelationKind::DependsOn, &a, &z);
    assert_eq!(prepare(&v, &b).conflicts.len(), 1);
    redact(&v, &[&z]);
    let p = prepare(&v, &b);
    assert!(p.ready && p.conflicts.is_empty(), "{:?}", p.conflicts);
    assert_eq!(p.skipped[0].memory_id, z);
    assert_eq!(merge(&v, &b).changed, [other]);
}

#[test]
fn a_relation_main_removed_stays_removed_when_the_branch_only_put_it_back() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (a, z) = (shared(&v, "a", "a"), shared(&v, "z", "z"));
    v.relate(RelationKind::RelatedTo, &a, &z);
    let b = w.fork(&v.owner, "b");
    let r = v
        .svc
        .branch_relations(&v.owner, &v.ws, &b, None)
        .unwrap()
        .remove(0);
    v.svc
        .branch_remove_relation(&v.owner, &v.ws, &b, &r.id, None)
        .unwrap();
    w.relate(&v.owner, &b, RelationKind::RelatedTo, &r.src, &r.dst);
    v.svc.remove_relation(&v.owner, &v.ws, &r.id, None).unwrap();
    let p = v.svc.merge_preview(&v.owner, &v.ws, &b, None).unwrap();
    assert!(p.relations.is_empty(), "{:?}", p.relations);
}

#[test]
fn evidence_of_a_session_purged_later_is_left_out_and_the_merge_still_applies() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let session = v
        .svc
        .create_session(&v.owner, &v.ws, None, "synthetic-client")
        .unwrap()
        .id;
    let b = w.fork(&v.owner, "b");
    let cites = || {
        Some(vec![
            Evidence {
                kind: "transcript".into(),
                reference: format!("session:{session}"),
                note: None,
            },
            Evidence {
                kind: "url".into(),
                reference: "synthetic://kept".into(),
                note: None,
            },
        ])
    };
    v.svc
        .branch_update_memory(
            &v.owner,
            &v.ws,
            &b,
            &a,
            MemoryPatch {
                evidence: cites(),
                ..patch(1, "two")
            },
            None,
        )
        .unwrap();
    let made = v
        .svc
        .branch_create_memory(
            &v.owner,
            &v.ws,
            &b,
            NewMemory {
                evidence: cites().unwrap(),
                ..new("n", "n")
            },
            None,
        )
        .unwrap()
        .memory_id
        .unwrap();
    let (plan, _) = v
        .svc
        .purge_session(&v.owner, &v.ws, &session, None)
        .unwrap();
    // the owner is told which branch records cite it
    assert!(plan.derived_memories.contains(&made));
    v.svc
        .purge_session(&v.owner, &v.ws, &session, Some(&plan.token))
        .unwrap();
    let p = v.svc.merge_preview(&v.owner, &v.ws, &b, None).unwrap();
    assert_eq!(p.skipped.len(), 2);
    assert!(p.skipped.iter().all(|s| s.reason.contains("purged")));
    assert_eq!(merge(&v, &b).changed.len(), 2);
    for id in [&a, &made] {
        let e = v.svc.get_memory(&v.owner, &v.ws, id).unwrap().body.evidence;
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].reference, "synthetic://kept");
    }
}

#[test]
fn a_held_conversation_changes_no_shared_branch_record_and_types_no_conflict_value() {
    // capture screening is active only with extraction switched on
    let v = Vault::new();
    let mut limits = Limits::default();
    limits.extraction.insert(
        "*".into(),
        memory_core::extract::ExtractionPolicy {
            mode: memory_core::extract::ExtractionMode::Manual,
            ..Default::default()
        },
    );
    let svc = MemoryService::new(
        v.store.clone(),
        limits,
        memory_storage::VaultConfig::default()
            .search_config()
            .unwrap(),
    );
    let w = Work::new(&v, "work");
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::Shareable)
        .unwrap();
    let a = shared(&v, "a", "one");
    let b = w.fork(&v.agent, "b");
    let own = w.create(&v.agent, &b, "own", "agent record");
    w.update(&v.agent, &b, &a, 1, "branch text");
    v.revise(&a, "main text");
    let c = v
        .svc
        .prepare_merge(&v.agent, &v.ws, &b, None)
        .unwrap()
        .conflicts
        .remove(0);
    // a user message of the agent's conversation waits for the owner's review
    let session = v
        .svc
        .create_session(&v.agent, &v.ws, None, "synthetic-client")
        .unwrap()
        .id;
    v.svc
        .submit_events(
            &v.agent,
            &v.ws,
            vec![EventInput {
                protocol: PROTOCOL.into(),
                idempotency_key: "k".into(),
                event_type: EventType::UserMessageCaptured,
                session_id: Some(session),
                project_id: None,
                client_type: "synthetic-client".into(),
                client_version: None,
                event_ts: None,
                source_kind: "test".into(),
                source_ref: "synthetic".into(),
                source_offset: None,
                privacy: None,
                payload: serde_json::json!({"text": "a synthetic statement that waits"}),
            }],
        )
        .unwrap();
    let e = svc
        .branch_update_memory(&v.agent, &v.ws, &b, &own, patch(1, "unrelated"), None)
        .unwrap_err();
    assert_eq!(code(&e), "REVIEW_REQUIRED", "{e:?}");
    let say = |value: serde_json::Value| {
        svc.decide_conflict(
            &v.agent,
            &v.ws,
            &b,
            None,
            &c.id,
            &c.basis,
            memory_core::merge::Decision {
                side: Side::Value,
                value: Some(value),
            },
        )
    };
    assert_eq!(
        code(&say("typed elsewhere".into()).unwrap_err()),
        "REVIEW_REQUIRED"
    );
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM merge_conflicts WHERE value_json IS NOT NULL"),
        0
    );
}

#[test]
fn head_means_the_newest_commit_the_reader_may_see() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let hidden = v.add_to(&v.ws, None, "hidden", "h", false);
    let b = w.fork(&v.owner, "b");
    v.svc
        .grant_branch(&v.owner, &v.ws, &b, &v.agent.id)
        .unwrap();
    w.update(&v.owner, &b, &a, 1, "two");
    let pick = |p: &Principal| {
        v.svc
            .merge_preview(p, &v.ws, &b, Some("head"))
            .unwrap()
            .pick
    };
    assert_eq!((pick(&v.agent), pick(&v.owner)), (Some(1), Some(1)));
    w.update(&v.owner, &b, &hidden, 1, "h2");
    assert_eq!((pick(&v.agent), pick(&v.owner)), (Some(1), Some(2)));
}

#[test]
fn redaction_scrubs_the_digest_of_the_merge_that_carried_the_record_and_of_no_other() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (a, z) = (shared(&v, "a", "one"), shared(&v, "z", "z"));
    for (n, id) in [("carried", &a), ("other", &z)] {
        let b = w.fork(&v.owner, n);
        w.update(&v.owner, &b, id, 1, "changed");
        let t = token(&v, &b, None);
        v.svc
            .apply_merge(&v.owner, &v.ws, &b, None, &t, None, Some(n))
            .unwrap();
    }
    redact(&v, &[&a]);
    let scrubbed = |key: &str| {
        v.sql_scalar(&format!(
            "SELECT request_digest = 'redacted' FROM branch_operations WHERE idempotency_key = '{key}'"
        ))
    };
    assert_eq!((scrubbed("carried"), scrubbed("other")), (1, 0));
}

#[test]
fn the_same_commit_can_be_picked_again_after_main_diverged_again() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let b = w.fork(&v.owner, "b");
    w.update(&v.owner, &b, &a, 1, "branch");
    for n in 0..2 {
        v.revise(&a, &format!("main {n}"));
        let p = v.svc.prepare_merge(&v.owner, &v.ws, &b, Some("1")).unwrap();
        let c = &p.conflicts[0];
        v.svc
            .decide_conflict(
                &v.owner,
                &v.ws,
                &b,
                Some("1"),
                &c.id,
                &c.basis,
                memory_core::merge::Decision {
                    side: Side::Theirs,
                    value: None,
                },
            )
            .unwrap();
        let t = token(&v, &b, Some("1"));
        v.svc
            .apply_merge(&v.owner, &v.ws, &b, Some("1"), &t, None, None)
            .unwrap();
        assert_eq!(
            v.svc.get_memory(&v.owner, &v.ws, &a).unwrap().body.content,
            "branch"
        );
    }
}

#[test]
fn a_hidden_cause_does_not_show_in_the_validity_a_restricted_reader_gets() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let hidden = v.add_to(&v.ws, None, "hidden", "h", false);
    let b = w.fork(&v.owner, "b");
    v.svc
        .grant_branch(&v.owner, &v.ws, &b, &v.agent.id)
        .unwrap();
    w.relate(&v.owner, &b, RelationKind::Contradicts, &a, &hidden);
    let seen = |p: &Principal| {
        let one = v
            .svc
            .branch_memory(p, &v.ws, &b, &a, None)
            .unwrap()
            .record
            .validity;
        let listed = items(&v, p, &b, "head")
            .into_iter()
            .find(|i| i.memory_id == a)
            .unwrap()
            .validity;
        assert_eq!(one, listed);
        one
    };
    assert_eq!(seen(&v.owner), Validity::Disputed);
    assert_eq!(seen(&v.agent), Validity::Current);
}

#[test]
fn a_redaction_plan_is_stale_once_a_branch_wrote_about_the_record() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let b = w.fork(&v.owner, "b");
    let r = RedactionRequest {
        memory_ids: vec![a.clone()],
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    w.update(&v.owner, &b, &a, 1, "two");
    let e = v
        .svc
        .redact(&v.owner, &v.ws, r, Some(&plan.token))
        .unwrap_err();
    assert_eq!(code(&e), "STALE_PLAN");
}
