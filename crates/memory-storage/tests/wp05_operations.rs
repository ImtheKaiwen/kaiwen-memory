//! ADR-0052 part B in the vault: the consent registry, and the identity of a logical operation
//! checked and recorded in the transaction of its write. Synthetic data only.

mod branch_common;
mod dense_common;
use branch_common::{code, copies, in_order_seen, new, patch, redact, reopen, shared};
use dense_common::*;

use memory_core::event::{CheckpointBody, CheckpointTrigger, EventState, EventType, Privacy};
use memory_core::model::*;
use memory_core::operation::*;
use memory_core::validity::RelationKind;
use memory_core::*;
use memory_storage::Fault;

const CLIENT: &str = "claude-code";
const CONVERSATION: &str = "00112233445566778899aabbccddeeff";

struct Case {
    v: Vault,
    session: String,
}

impl Case {
    fn new() -> Self {
        let v = Vault::new();
        v.svc
            .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::Shareable)
            .unwrap();
        let session = session(&v, CONVERSATION);
        Case { v, session }
    }
    fn allow(&self) -> String {
        self.allow_in(CONVERSATION)
    }
    fn allow_in(&self, conversation: &str) -> String {
        self.v
            .svc
            .grant_consent(&self.v.owner, &self.v.ws, request(&self.v, conversation))
            .unwrap()
            .generation
    }
    fn revoke(&self) {
        let v = &self.v;
        v.svc
            .revoke_consent(&v.owner, &v.ws, &v.agent.id, CLIENT, CONVERSATION)
            .unwrap();
    }
    fn op(&self, tool: &str, n: u32, generation: &str) -> OperationContext {
        OperationContext {
            id: format!("{n:032x}"),
            tool: tool.into(),
            client: CLIENT.into(),
            conversation: CONVERSATION.into(),
            session_id: self.session.clone(),
            generation: generation.into(),
        }
    }
    fn remember(
        &self,
        text: &str,
        op: &OperationContext,
    ) -> Result<Written<MemoryRecord>, ServiceError> {
        let v = &self.v;
        let s = Some(op.session_id.as_str());
        v.svc
            .create_memory_operation(&v.agent, &v.ws, new("t", text), s, op)
    }
    fn checkpoint(
        &self,
        task: &str,
        op: &OperationContext,
    ) -> Result<(memory_core::event::Checkpoint, bool), ServiceError> {
        let v = &self.v;
        v.svc
            .create_checkpoint_operation(&v.agent, &v.ws, &op.session_id, save(task), op)
    }
    fn batch(&self, text: &str, op: &OperationContext) -> Result<Vec<EventAck>, ServiceError> {
        let v = &self.v;
        v.svc
            .submit_event_operation(&v.agent, &v.ws, batch(op, text), op)
    }
    /// Everything an operation could leave behind.
    fn state(&self) -> Vec<i64> {
        [
            "SELECT COUNT(*) FROM commits",
            "SELECT COUNT(*) FROM memory_revisions",
            "SELECT COUNT(*) FROM relations",
            "SELECT COUNT(*) FROM checkpoints",
            "SELECT COUNT(*) FROM events",
            "SELECT COUNT(*) FROM operations",
            "SELECT COUNT(*) FROM logical_operations",
        ]
        .iter()
        .map(|q| self.v.sql_scalar(q))
        .collect()
    }
}

fn session(v: &Vault, conversation: &str) -> String {
    v.svc
        .create_session_for(&v.agent, &v.ws, None, CLIENT, Some(conversation))
        .unwrap()
        .id
}

fn request(v: &Vault, conversation: &str) -> ConsentRequest {
    ConsentRequest {
        principal_id: v.agent.id.clone(),
        client: CLIENT.into(),
        conversation: conversation.into(),
        capture: true,
        read: true,
    }
}

fn save(task: &str) -> CheckpointInput {
    CheckpointInput {
        body: CheckpointBody {
            task: task.into(),
            remaining: vec!["more".into()],
            ..Default::default()
        },
        trigger: CheckpointTrigger::AgentInitiated,
        privacy: None,
    }
}

fn batch(op: &OperationContext, text: &str) -> EventInput {
    EventInput {
        protocol: memory_core::event::PROTOCOL.into(),
        idempotency_key: op.key(),
        event_type: EventType::AssistantMessageCaptured,
        session_id: Some(op.session_id.clone()),
        project_id: None,
        client_type: CLIENT.into(),
        client_version: None,
        event_ts: None,
        source_kind: "mcp".into(),
        source_ref: "memory_batch".into(),
        source_offset: None,
        privacy: None,
        payload: serde_json::json!({"candidates": [{"key": "a", "title": "t", "content": text}]}),
    }
}

/// One attempt of each write of the contract, as `(name, outcome)`.
fn every_write(c: &Case, generation: &str, base: u32, m: &str) -> Vec<(&'static str, String)> {
    let v = &c.v;
    let (s, ws, agent) = (&v.svc, v.ws.as_str(), &v.agent);
    let op = |tool: &str, n: u32| c.op(tool, base + n, generation);
    let other = shared(v, "other", "other");
    let link = RelationInput {
        kind: RelationKind::RelatedTo,
        src: m.into(),
        dst: other,
        track: Track::Identity,
    };
    let show = |r: Result<(), ServiceError>| format!("{r:?}");
    vec![
        (
            "remember",
            show(c.remember("zebra", &op("memory_remember", 1)).map(drop)),
        ),
        (
            "update",
            show(
                s.update_memory_operation(
                    agent,
                    ws,
                    m,
                    patch(1, "zebra"),
                    None,
                    &op("memory_update", 2),
                )
                .map(drop),
            ),
        ),
        (
            "link",
            show(
                s.add_relation_operation(agent, ws, link, &op("memory_link", 3))
                    .map(drop),
            ),
        ),
        (
            "checkpoint",
            show(c.checkpoint("zebra", &op("memory_checkpoint", 4)).map(drop)),
        ),
        (
            "batch",
            show(c.batch("zebra", &op("memory_batch", 5)).map(drop)),
        ),
    ]
}

// --------------------------------------------------------------------------- the registry

#[test]
fn only_the_owner_issues_a_generation_and_nothing_brings_one_back() {
    let c = Case::new();
    let (v, s) = (&c.v, &c.v.svc);
    let ws = v.ws.as_str();
    // an agent, even one that administers the workspace, neither grants, revokes nor reads
    s.set_grant(&v.owner, ws, &v.agent.id, Grant::FULL).unwrap();
    for r in [
        s.grant_consent(&v.agent, ws, request(v, CONVERSATION))
            .map(drop),
        s.revoke_consent(&v.agent, ws, &v.agent.id, CLIENT, CONVERSATION)
            .map(drop),
        s.current_consents(&v.agent, ws).map(drop),
        s.operation_status(&v.agent, ws, &v.agent.id, "x", CLIENT, CONVERSATION)
            .map(drop),
    ] {
        assert!(matches!(r, Err(ServiceError::Forbidden(_))), "{r:?}");
    }
    let g1 = c.allow();
    let g2 = c.allow(); // replaces the first in one commit
    assert_ne!(g1, g2);
    let now = s.current_consents(&v.owner, ws).unwrap();
    assert_eq!((now.len(), now[0].generation.as_str()), (1, g2.as_str()));
    // only for an agent of this vault
    let owner = ConsentRequest {
        principal_id: v.owner.id.clone(),
        ..request(v, CONVERSATION)
    };
    assert!(s.grant_consent(&v.owner, ws, owner).is_err());
    // neither a direct write nor a replay of history revives or rewrites a generation
    let db = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
    for q in [
        format!("UPDATE consent_grants SET revoked_at_us = NULL WHERE generation = '{g1}'"),
        format!("UPDATE consent_grants SET can_capture = 0 WHERE generation = '{g2}'"),
        "DELETE FROM consent_grants".into(),
    ] {
        assert!(db.execute(&q, []).is_err(), "{q}");
    }
    c.revoke();
    assert!(s.current_consents(&v.owner, ws).unwrap().is_empty());
}

#[test]
fn a_claim_the_registry_does_not_confirm_authorizes_nothing() {
    let c = Case::new();
    let v = &c.v;
    let m = shared(v, "m", "m");
    let never = "cg_00000000000000000000000000000000";
    let refuse_all = |generation: &str, why: &str| {
        let before = c.state();
        for (name, r) in every_write(&c, generation, 100, &m) {
            assert!(r.contains("CONSENT_NOT_CURRENT"), "{why} {name}: {r}");
            assert!(!r.contains("zebra"));
        }
        let mut after = c.state();
        // `every_write` makes one record of its own
        for i in [0, 1] {
            after[i] -= 1;
        }
        assert_eq!(after, before, "{why}");
    };
    refuse_all(never, "never registered");
    let g = c.allow();
    refuse_all(never, "another generation than the current one");
    // the right generation in the wrong place
    let good = c.op("memory_remember", 200, &g);
    let elsewhere = session(v, "ffeeddccbbaa99887766554433221100");
    for (why, op) in [
        (
            "another conversation",
            OperationContext {
                conversation: "ffeeddccbbaa99887766554433221100".into(),
                ..good.clone()
            },
        ),
        (
            "another client",
            OperationContext {
                client: "codex".into(),
                ..good.clone()
            },
        ),
        (
            "a session of another conversation",
            OperationContext {
                session_id: elsewhere,
                ..good.clone()
            },
        ),
        (
            "an unknown session",
            OperationContext {
                session_id: "ses_unknown".into(),
                ..good.clone()
            },
        ),
    ] {
        let r = c.checkpoint(
            "zebra",
            &OperationContext {
                tool: "memory_checkpoint".into(),
                ..op
            },
        );
        let e = r.unwrap_err();
        assert!(
            code(&e) == "CONSENT_NOT_CURRENT" || matches!(e, ServiceError::NotFound),
            "{why}: {e:?}"
        );
    }
    // read permission is not write permission
    let read_only = ConsentRequest {
        capture: false,
        ..request(v, CONVERSATION)
    };
    let g = v
        .svc
        .grant_consent(&v.owner, &v.ws, read_only)
        .unwrap()
        .generation;
    refuse_all(&g, "read only");
    let g = c.allow();
    assert!(
        c.remember("zebra", &c.op("memory_remember", 201, &g))
            .is_ok()
    );
    c.revoke();
    refuse_all(&g, "revoked");
}

// --------------------------------------------------------------------------- the identity

#[test]
fn an_operation_completes_once_and_every_repeat_gets_its_result() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let m = shared(v, "m", "m");
    // remember
    let op = c.op("memory_remember", 1, &g);
    let first = c.remember("zebra", &op).unwrap();
    let state = c.state();
    let again = c.remember("zebra", &op).unwrap();
    assert!(again.replayed && !first.replayed);
    assert_eq!(
        (again.value.id, again.commit),
        (first.value.id, first.commit)
    );
    // update and link, also after the record moved on
    let up = c.op("memory_update", 2, &g);
    let edit = || {
        v.svc
            .update_memory_operation(&v.agent, &v.ws, &m, patch(1, "more"), None, &up)
    };
    let first = edit().unwrap();
    v.revise(&m, "the owner moved on");
    let again = edit().unwrap();
    assert!(again.replayed);
    assert_eq!(again.commit, first.commit);
    // checkpoint: the operation decides, not the content
    let cp = c.op("memory_checkpoint", 3, &g);
    let (first, created) = c.checkpoint("zebra", &cp).unwrap();
    assert!(created);
    c.checkpoint("something newer", &c.op("memory_checkpoint", 4, &g))
        .unwrap();
    let before = c.state();
    let (again, created) = c.checkpoint("zebra", &cp).unwrap();
    assert!(!created);
    assert_eq!(
        again.id, first.id,
        "not a new checkpoint although a newer one exists"
    );
    // batch
    let b = c.op("memory_batch", 5, &g);
    let first = c.batch("zebra", &b).unwrap();
    let again = c.batch("zebra", &b).unwrap();
    assert!(again[0].duplicate && again[0].event_id == first[0].event_id);
    assert_eq!(c.state()[3], before[3]);
    assert_eq!(state[6] + 5 - 1, c.state()[6], "one record per operation");
    // a restart changes nothing
    let (_store, svc) = reopen(v);
    let s = Some(op.session_id.as_str());
    let r = svc.create_memory_operation(&v.agent, &v.ws, new("t", "zebra"), s, &op);
    assert!(r.unwrap().replayed);
}

#[test]
fn a_used_identity_never_becomes_another_write() {
    let c = Case::new();
    let v = &c.v;
    let g1 = c.allow();
    let op = c.op("memory_remember", 1, &g1);
    c.remember("zebra", &op).unwrap();
    let cp = c.op("memory_checkpoint", 2, &g1);
    c.checkpoint("zebra", &cp).unwrap();
    let b = c.op("memory_batch", 3, &g1);
    c.batch("zebra", &b).unwrap();
    let state = c.state();
    let refused = |want: &str,
                   op: &OperationContext,
                   cp: &OperationContext,
                   b: &OperationContext,
                   text: &str| {
        for r in [
            c.remember(text, op).map(drop),
            c.checkpoint(text, cp).map(drop),
            c.batch(text, b).map(drop),
        ] {
            assert_eq!(code(&r.unwrap_err()), want, "{want}");
        }
        assert_eq!(c.state(), state, "{want}");
    };
    // another payload
    refused("OPERATION_ID_CONFLICT", &op, &cp, &b, "other");
    // after a revocation: not even whether it exists
    c.revoke();
    refused("CONSENT_NOT_CURRENT", &op, &cp, &b, "zebra");
    // allowed again: the old claim stays dead, and the identity is not adopted by the new one
    let g2 = c.allow();
    refused("CONSENT_NOT_CURRENT", &op, &cp, &b, "zebra");
    let with = |o: &OperationContext| OperationContext {
        generation: g2.clone(),
        ..o.clone()
    };
    refused(
        "OPERATION_ID_EARLIER_AUTHORIZATION",
        &with(&op),
        &with(&cp),
        &with(&b),
        "zebra",
    );
    // another session of the same conversation, and another conversation
    let second = session(v, CONVERSATION);
    let with = |o: &OperationContext| OperationContext {
        session_id: second.clone(),
        generation: g2.clone(),
        ..o.clone()
    };
    refused(
        "OPERATION_ID_OTHER_CONVERSATION",
        &with(&op),
        &with(&cp),
        &with(&b),
        "zebra",
    );
    let there = "ffeeddccbbaa99887766554433221100";
    let (g3, s3) = (c.allow_in(there), session(v, there));
    let with = |o: &OperationContext| OperationContext {
        conversation: there.into(),
        session_id: s3.clone(),
        generation: g3.clone(),
        ..o.clone()
    };
    refused(
        "OPERATION_ID_OTHER_CONVERSATION",
        &with(&op),
        &with(&cp),
        &with(&b),
        "zebra",
    );
    // an ordinary request cannot reach the stored result through the key
    let r = v
        .svc
        .create_memory(&v.agent, &v.ws, new("t", "zebra"), Some(&op.key()));
    assert!(
        matches!(r, Err(ServiceError::InvalidArgument { .. })),
        "{r:?}"
    );
    let r = v
        .svc
        .submit_events(&v.agent, &v.ws, vec![batch(&b, "zebra")]);
    assert!(
        matches!(r, Err(ServiceError::InvalidArgument { .. })),
        "{r:?}"
    );
    // and the row itself is permanent
    let db = rusqlite::Connection::open(v.dir.path().join("vault.db")).unwrap();
    assert!(db.execute("DELETE FROM logical_operations", []).is_err());
    assert!(
        db.execute("UPDATE logical_operations SET generation = 'x'", [])
            .is_err()
    );
}

/// Identical requests that name different operations are different writes; ordinary callers are
/// not concerned by any of this, and checkpoint content deduplication is what it was.
#[test]
fn independent_operations_and_ordinary_callers_are_unaffected() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let a = c.remember("same", &c.op("memory_remember", 1, &g)).unwrap();
    let b = c.remember("same", &c.op("memory_remember", 2, &g)).unwrap();
    assert_ne!(a.value.id, b.value.id);
    let (x, made) = c
        .checkpoint("same", &c.op("memory_checkpoint", 3, &g))
        .unwrap();
    let (y, again) = c
        .checkpoint("same", &c.op("memory_checkpoint", 4, &g))
        .unwrap();
    assert!(
        made && !again && x.id == y.id,
        "unchanged content needs no second checkpoint"
    );
    let (z, again) = v
        .svc
        .create_checkpoint(&v.agent, &v.ws, &c.session, save("same"))
        .unwrap();
    assert!(!again && z.id == x.id);
    // without consent, without an operation: as before
    c.revoke();
    let key = Some("ordinary-key");
    let one = v
        .svc
        .create_memory(&v.agent, &v.ws, new("t", "plain"), key)
        .unwrap();
    let two = v
        .svc
        .create_memory(&v.agent, &v.ws, new("t", "plain"), key)
        .unwrap();
    assert!(two.replayed && one.value.id == two.value.id);
}

#[test]
fn the_record_of_an_operation_is_atomic_with_its_result() {
    for fault in [
        Fault::AfterCommitRow,
        Fault::AfterRevision,
        Fault::AfterOperation,
    ] {
        let c = Case::new();
        let g = c.allow();
        let op = c.op("memory_remember", 1, &g);
        let state = c.state();
        c.v.store.faults().set(Some(fault));
        assert!(c.remember("zebra", &op).is_err());
        c.v.store.faults().set(None);
        assert_eq!(c.state(), state, "{fault:?}");
        // nothing was written, so the same identity writes now, once
        assert!(!c.remember("zebra", &op).unwrap().replayed);
        assert!(c.remember("zebra", &op).unwrap().replayed);
    }
}

#[test]
fn concurrent_attempts_of_one_operation_write_once() {
    let c = Case::new();
    let g = c.allow();
    let (op, cp) = (
        c.op("memory_remember", 1, &g),
        c.op("memory_checkpoint", 2, &g),
    );
    let before = c.state();
    let ids = std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    (
                        c.remember("zebra", &op).unwrap().value.id,
                        c.checkpoint("zebra", &cp).unwrap().0.id,
                    )
                })
            })
            .collect();
        all.into_iter()
            .map(|h| h.join().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
    });
    assert_eq!(ids.len(), 1);
    let after = c.state();
    assert_eq!(
        (
            after[0] - before[0],
            after[3] - before[3],
            after[6] - before[6]
        ),
        (1, 1, 2)
    );
}

// --------------------------------------------------------------------- order of events

/// The service's checks pass, then the writer runs the withdrawal before the operation.
#[test]
fn an_operation_waiting_behind_a_withdrawal_is_refused_and_replays_nothing() {
    for action in [
        "write",
        "replay",
        "checkpoint",
        "checkpoint_replay",
        "batch",
    ] {
        for how in ["revoke", "allow_again", "grant"] {
            let c = Case::new();
            let g = c.allow();
            let v = &c.v;
            let (op, cp) = (
                c.op("memory_remember", 1, &g),
                c.op("memory_checkpoint", 2, &g),
            );
            c.remember("zebra", &op).unwrap();
            c.checkpoint("zebra", &cp).unwrap();
            let state = c.state();
            let withdraw = || match how {
                "revoke" => c.revoke(),
                "allow_again" => drop(c.allow()),
                _ => v
                    .svc
                    .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::default())
                    .unwrap(),
            };
            let act = || match action {
                "write" => c
                    .remember("zebra", &c.op("memory_remember", 9, &g))
                    .map(drop),
                "replay" => c.remember("zebra", &op).map(drop),
                "checkpoint" => c
                    .checkpoint("newer", &c.op("memory_checkpoint", 9, &g))
                    .map(drop),
                "checkpoint_replay" => c.checkpoint("zebra", &cp).map(drop),
                _ => c.batch("zebra", &c.op("memory_batch", 9, &g)).map(drop),
            };
            let (r, groups) = in_order_seen(v, withdraw, act);
            let e = r.expect_err(&format!("{action} after {how}"));
            let want = if how == "grant" {
                "AUTHORIZATION_CHANGED"
            } else {
                "CONSENT_NOT_CURRENT"
            };
            assert_eq!(code(&e), want, "{action} after {how}: {e:?}");
            assert!(!format!("{e:?}").contains("zebra"));
            assert_eq!(c.state(), state, "{action} after {how} wrote something");
            // alone in its transaction: nothing shares the commit that makes it final
            let names = ["commit", "checkpoint", "accept_events"];
            let group = groups
                .iter()
                .find(|g| g.iter().any(|n| names.contains(n)))
                .unwrap();
            assert_eq!(group.len(), 1, "{groups:?}");
        }
    }
}

/// And the other order: what committed before the revocation stays, and is not shown after it.
#[test]
fn an_operation_ahead_of_a_revocation_commits() {
    let c = Case::new();
    let g = c.allow();
    let op = c.op("memory_remember", 1, &g);
    let ((), groups) = in_order_seen(
        &c.v,
        || drop(c.remember("zebra", &op).unwrap()),
        || c.revoke(),
    );
    let group = groups.iter().find(|g| g.contains(&"commit")).unwrap();
    assert_eq!(group.len(), 1, "{groups:?}");
    let status =
        c.v.svc
            .operation_status(
                &c.v.owner,
                &c.v.ws,
                &c.v.agent.id,
                &op.id,
                CLIENT,
                CONVERSATION,
            )
            .unwrap();
    assert_eq!(status.record.unwrap().result, OperationResult::Commit);
    assert_eq!(status.current_generation, None);
    assert_eq!(
        code(&c.remember("zebra", &op).unwrap_err()),
        "CONSENT_NOT_CURRENT"
    );
}

/// A batch is accepted now and committed later: the consent must hold at BOTH moments.
#[test]
fn an_accepted_batch_is_not_committed_after_its_consent_ended() {
    for how in ["kept", "revoke", "allow_again"] {
        let c = Case::new();
        let g = c.allow();
        let ack = c
            .batch("zebra", &c.op("memory_batch", 1, &g))
            .unwrap()
            .remove(0);
        match how {
            "revoke" => c.revoke(),
            "allow_again" => drop(c.allow()),
            _ => {}
        }
        let commits = c.state()[0];
        c.v.svc.process_pending(None, 10).unwrap();
        let e =
            c.v.svc
                .get_event(&c.v.owner, &c.v.ws, &ack.event_id)
                .unwrap();
        let v = &c.v;
        let id = format!("{:032x}", 1);
        let status = || {
            v.svc
                .operation_status(&v.owner, &v.ws, &v.agent.id, &id, CLIENT, CONVERSATION)
                .unwrap()
                .result_state
                .unwrap()
        };
        if how == "kept" {
            assert_eq!(
                (e.state, c.state()[0]),
                (EventState::Processed, commits + 1)
            );
            assert_eq!(status(), "committed");
            continue;
        }
        // accepted is not committed: the owner is told what became of it
        assert_eq!(status(), "quarantined");
        assert_eq!(
            (e.state, c.state()[0]),
            (EventState::Quarantined, commits),
            "{how}"
        );
        assert!(e.reason.unwrap().contains("CONSENT_NOT_CURRENT"));
        // the owner's retry does not bring the consent back either
        c.v.svc
            .resolve_quarantine(&c.v.owner, &c.v.ws, &ack.event_id, true)
            .unwrap();
        c.v.svc.process_pending(None, 10).unwrap();
        assert_eq!(c.state()[0], commits);
    }
}

// --------------------------------------------------------------------------- disclosure

/// Completed, and no longer for this caller's eyes: it is told the first and nothing of the rest.
#[test]
fn a_repeat_whose_result_is_hidden_says_committed_and_nothing_else() {
    for how in ["label", "redacted"] {
        let c = Case::new();
        let g = c.allow();
        let v = &c.v;
        let op = c.op("memory_remember", 1, &g);
        let m = c.remember("zebra", &op).unwrap().value.id;
        let z = shared(v, "z", "z");
        let link = c.op("memory_link", 2, &g);
        let relate = || {
            let input = RelationInput {
                kind: RelationKind::RelatedTo,
                src: m.clone(),
                dst: z.clone(),
                track: Track::Identity,
            };
            v.svc.add_relation_operation(&v.agent, &v.ws, input, &link)
        };
        let rel = relate().unwrap().value.id;
        let up = c.op("memory_update", 3, &g);
        let edit = || {
            v.svc
                .update_memory_operation(&v.agent, &v.ws, &m, patch(1, "zebra more"), None, &up)
        };
        edit().unwrap();
        if how == "label" {
            v.svc
                .set_sharing(&v.owner, &v.ws, &m, Privacy::LocalOnly)
                .unwrap();
        } else {
            redact(v, &[&m]);
        }
        let state = c.state();
        for r in [
            c.remember("zebra", &op).map(drop),
            relate().map(drop),
            edit().map(drop),
        ] {
            let e = r.unwrap_err();
            let text = format!("{e:?}");
            assert_eq!(code(&e), ALREADY_COMMITTED, "{how}: {text}");
            for hidden in ["zebra", m.as_str(), rel.as_str()] {
                assert!(!text.contains(hidden), "{how}: {text}");
            }
        }
        assert_eq!(c.state(), state);
        if how == "redacted" {
            assert!(copies(&v.dir.path().join("vault.db"), "zebra").is_empty());
            assert_eq!(
                v.sql_scalar(
                    "SELECT COUNT(*) FROM logical_operations WHERE request_digest <> 'redacted'"
                ),
                0
            );
        }
        // a first attempt at something hidden is an ordinary refusal: nothing was committed
        let r = v.svc.update_memory_operation(
            &v.agent,
            &v.ws,
            &m,
            patch(2, "x"),
            None,
            &c.op("memory_update", 9, &g),
        );
        assert_ne!(code(&r.unwrap_err()), ALREADY_COMMITTED);
    }
}

#[test]
fn a_purged_conversation_has_no_consent_and_gets_none_again() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let (cp, b) = (
        c.op("memory_checkpoint", 1, &g),
        c.op("memory_batch", 2, &g),
    );
    c.checkpoint("zebra", &cp).unwrap();
    c.batch("zebra", &b).unwrap();
    let r = memory_core::inbox::RedactionRequest {
        session_id: Some(c.session.clone()),
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    v.svc.redact(&v.owner, &v.ws, r, Some(&plan.token)).unwrap();
    assert!(v.svc.current_consents(&v.owner, &v.ws).unwrap().is_empty());
    let e = v
        .svc
        .grant_consent(&v.owner, &v.ws, request(v, CONVERSATION))
        .unwrap_err();
    assert_eq!(code(&e), "CONVERSATION_PURGED");
    for r in [
        c.checkpoint("zebra", &cp).map(drop),
        c.batch("zebra", &b).map(drop),
    ] {
        assert_eq!(code(&r.unwrap_err()), "CONSENT_NOT_CURRENT");
    }
    assert_eq!(
        v.sql_scalar("SELECT COUNT(*) FROM logical_operations WHERE request_digest <> 'redacted'"),
        0
    );
}

#[test]
fn an_owed_redaction_withholds_a_replayed_result() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let (op, cp) = (
        c.op("memory_remember", 1, &g),
        c.op("memory_checkpoint", 2, &g),
    );
    let m = c.remember("zebra", &op).unwrap().value.id;
    c.checkpoint("zebra", &cp).unwrap();
    let r = memory_core::inbox::RedactionRequest {
        memory_ids: vec![m],
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    v.store.faults().set(Some(Fault::BeforeRedactionCommit));
    v.svc
        .redact(&v.owner, &v.ws, r, Some(&plan.token))
        .unwrap_err();
    for r in [
        c.remember("zebra", &op).map(drop),
        c.checkpoint("zebra", &cp).map(drop),
    ] {
        assert_eq!(code(&r.unwrap_err()), "REDACTION_PENDING");
    }
}

/// A restored vault starts without consent, so a generation revoked since the backup stays dead.
#[test]
fn a_restored_vault_holds_the_operations_of_its_backup_and_no_consent() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    c.remember("zebra", &c.op("memory_remember", 1, &g))
        .unwrap();
    let dir = memory_storage::VaultPaths::new(v.dir.path()).backups();
    std::fs::create_dir_all(&dir).unwrap();
    let backup = dir.join("before.kwbackup");
    v.svc.backup(&v.owner, &backup).unwrap();
    c.revoke();
    v.store.close();
    let t = tempfile::TempDir::new().unwrap();
    let target = t.path().join("restored");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &backup,
            target: &target,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .unwrap();
    let db = rusqlite::Connection::open(target.join("vault.db")).unwrap();
    let n = |q: &str| db.query_row(q, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        n("SELECT COUNT(*) FROM consent_grants WHERE revoked_at_us IS NULL"),
        0
    );
    assert_eq!(n("SELECT COUNT(*) FROM logical_operations"), 1);
}

/// A redaction made after the backup reaches the restored copy's operation records too.
#[test]
fn a_restore_applies_later_redactions_to_operation_digests() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let m = c
        .remember("zebra", &c.op("memory_remember", 1, &g))
        .unwrap()
        .value
        .id;
    let dir = memory_storage::VaultPaths::new(v.dir.path()).backups();
    std::fs::create_dir_all(&dir).unwrap();
    let backup = dir.join("before.kwbackup");
    v.svc.backup(&v.owner, &backup).unwrap();
    redact(v, &[&m]);
    v.store.close();
    let t = tempfile::TempDir::new().unwrap();
    let target = t.path().join("restored");
    memory_storage::restore_protected(
        &memory_storage::RestoreRequest {
            backup: &backup,
            target: &target,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &memory_storage::InitOptions::default(),
    )
    .unwrap();
    let db = rusqlite::Connection::open(target.join("vault.db")).unwrap();
    let digest: String = db
        .query_row("SELECT request_digest FROM logical_operations", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(digest, "redacted");
}

/// The owner sees a redacted operation as such, so that journals can drop their digest too.
#[test]
fn the_status_of_an_operation_says_whether_its_digest_was_redacted() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let m = c
        .remember("zebra", &c.op("memory_remember", 1, &g))
        .unwrap()
        .value
        .id;
    let id = format!("{:032x}", 1);
    let status = || {
        v.svc
            .operation_status(&v.owner, &v.ws, &v.agent.id, &id, CLIENT, CONVERSATION)
            .unwrap()
    };
    let s = status();
    assert_eq!(
        (s.result_state.as_deref(), s.record.unwrap().redacted),
        (Some("committed"), false)
    );
    redact(v, &[&m]);
    assert!(status().record.unwrap().redacted);
}

// ------------------------------------------------- F01: a different request is a conflict

/// The service refuses before the writer is reached (the record is hidden now). Even then the same
/// canonical request is told only that it was recorded, a different one is a conflict, an invalid
/// one keeps its own error, and a caller without current consent learns nothing.
#[test]
fn a_different_request_under_a_completed_identity_is_a_conflict_even_when_its_result_is_hidden() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let (s, ws, agent) = (&v.svc, v.ws.as_str(), &v.agent);
    let m = c
        .remember("zebra", &c.op("memory_remember", 1, &g))
        .unwrap()
        .value
        .id;
    let z = shared(v, "z", "z");
    let up = c.op("memory_update", 2, &g);
    let edit = |text: &str, rev: u64| {
        s.update_memory_operation(agent, ws, &m, patch(rev, text), None, &up)
    };
    edit("zebra more", 1).unwrap();
    let ln = c.op("memory_link", 3, &g);
    let link = |kind: RelationKind| {
        let input = RelationInput {
            kind,
            src: m.clone(),
            dst: z.clone(),
            track: Track::Identity,
        };
        s.add_relation_operation(agent, ws, input, &ln)
    };
    link(RelationKind::RelatedTo).unwrap();
    s.set_sharing(&v.owner, ws, &m, Privacy::LocalOnly).unwrap();
    let state = c.state();
    let answer = |r: Result<(), ServiceError>| match r.unwrap_err() {
        ServiceError::Blocked { code, .. } => code.to_string(),
        e => format!("{e:?}"),
    };
    // update: refused by the service (hidden), never reaching the writer
    assert_eq!(answer(edit("zebra more", 1).map(drop)), ALREADY_COMMITTED);
    assert_eq!(
        answer(edit("something else", 1).map(drop)),
        "OPERATION_ID_CONFLICT"
    );
    // another expected revision is another request
    assert_eq!(
        answer(edit("zebra more", 0).map(drop)),
        "OPERATION_ID_CONFLICT"
    );
    // an invalid request is a different request too: it is never mistaken for the recorded one
    let first = c.op("memory_remember", 1, &g);
    let r = s.create_memory_operation(agent, ws, new("", "zebra"), Some(&c.session), &first);
    assert_eq!(answer(r.map(drop)), "OPERATION_ID_CONFLICT");
    // relation: the same, with an end hidden
    assert_eq!(
        answer(link(RelationKind::RelatedTo).map(drop)),
        ALREADY_COMMITTED
    );
    assert_eq!(
        answer(link(RelationKind::Supports).map(drop)),
        "OPERATION_ID_CONFLICT"
    );
    // a caller without current consent learns nothing of either
    c.revoke();
    for r in [
        edit("zebra more", 1).map(drop),
        edit("something else", 1).map(drop),
    ] {
        let a = answer(r);
        assert!(!a.starts_with("OPERATION_"), "{a}");
    }
    let g2 = c.allow();
    let up2 = OperationContext {
        generation: g2,
        ..up.clone()
    };
    let r = s.update_memory_operation(agent, ws, &m, patch(1, "something else"), None, &up2);
    assert_eq!(
        answer(r.map(drop)),
        "NotFound",
        "another authorization: nothing about it either"
    );
    assert_eq!(c.state(), state, "nothing was written");
}

/// Once the stored digest is redacted nothing can be compared, and nothing is rebuilt.
#[test]
fn a_redacted_digest_is_never_compared() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let (s, ws, agent) = (&v.svc, v.ws.as_str(), &v.agent);
    let m = c
        .remember("zebra", &c.op("memory_remember", 1, &g))
        .unwrap()
        .value
        .id;
    let up = c.op("memory_update", 2, &g);
    s.update_memory_operation(agent, ws, &m, patch(1, "zebra more"), None, &up)
        .unwrap();
    redact(v, &[&m]);
    let state = c.state();
    for text in ["zebra more", "something else"] {
        let e = s
            .update_memory_operation(agent, ws, &m, patch(1, text), None, &up)
            .unwrap_err();
        assert_eq!(code(&e), ALREADY_COMMITTED, "{text}");
    }
    assert_eq!(c.state(), state);
}

// -------------------------------------------------- F02: the tool is part of the identity

/// The adapter derives the identity from tool and caller id, so one caller id under two tools is
/// two identities. The vault holds an identity to its tool: a claim naming it with another tool
/// (only a forged one can) is a conflict.
#[test]
fn an_identity_belongs_to_one_tool() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let op = c.op("memory_remember", 1, &g);
    c.remember("zebra", &op).unwrap();
    let forged = OperationContext {
        tool: "memory_checkpoint".into(),
        ..op.clone()
    };
    let state = c.state();
    let e = c.checkpoint("zebra", &forged).unwrap_err();
    assert_eq!(code(&e), "OPERATION_ID_CONFLICT");
    assert_eq!(c.state(), state);
    // and a request that does not fit the tool it claims is refused before anything else
    let r = v
        .svc
        .create_memory_operation(&v.agent, &v.ws, new("t", "x"), None, &forged);
    assert!(
        matches!(r, Err(ServiceError::InvalidArgument { .. })),
        "{r:?}"
    );
}

/// The digest of a repeat is computed from the request alone: a create with a project, evidence
/// and defaults is recognised after its record was hidden, and another one is a conflict.
#[test]
fn a_repeated_create_is_recognised_from_its_request_alone() {
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let op = c.op("memory_remember", 1, &g);
    let req = |text: &str| NewMemory {
        project_id: Some(v.project.clone()),
        evidence: vec![Evidence {
            kind: "url".into(),
            reference: "https://example.invalid/x".into(),
            note: None,
        }],
        ..new("  t  ", text)
    };
    let s = Some(op.session_id.as_str());
    let first = v
        .svc
        .create_memory_operation(&v.agent, &v.ws, req("zebra"), s, &op)
        .unwrap();
    v.svc
        .set_sharing(&v.owner, &v.ws, &first.value.id, Privacy::LocalOnly)
        .unwrap();
    let state = c.state();
    let again = v
        .svc
        .create_memory_operation(&v.agent, &v.ws, req("zebra"), s, &op)
        .unwrap_err();
    assert_eq!(code(&again), ALREADY_COMMITTED);
    let other = v
        .svc
        .create_memory_operation(&v.agent, &v.ws, req("other"), s, &op)
        .unwrap_err();
    assert_eq!(code(&other), "OPERATION_ID_CONFLICT");
    assert_eq!(c.state(), state);
}

/// WP-05B (ADR-0053): a restore starts without consent, an earlier generation stays refused, and
/// every identity the reference completed (before or after the backup) is never a fresh write in
/// the restored vault, including a checkpoint's.
#[test]
fn a_restored_vault_never_writes_an_identity_its_reference_completed() {
    use memory_storage::{InitOptions, RestoreRequest, VaultPaths, backup_database};
    let c = Case::new();
    let g = c.allow();
    let v = &c.v;
    let in_backup = c.op("memory_remember", 1, &g);
    c.remember("one", &in_backup).unwrap();
    let bk = VaultPaths::new(v.dir.path()).backups().join("b1");
    backup_database(
        &VaultPaths::new(v.dir.path()).db(),
        &bk,
        std::time::Duration::from_secs(5),
    )
    .unwrap();
    let after = c.op("memory_remember", 2, &g);
    c.remember("two", &after).unwrap();
    let cp = c.op("memory_checkpoint", 3, &g);
    c.checkpoint("task", &cp).unwrap();
    let t = tempfile::TempDir::new().unwrap();
    let target = t.path().join("restored");
    let (r, p) = memory_storage::restore_protected(
        &RestoreRequest {
            backup: &bk,
            target: &target,
            live_vault: v.dir.path(),
            ledger: None,
        },
        &InitOptions::default(),
    )
    .unwrap();
    assert!(p.retired_operations >= 2, "{}", p.retired_operations);
    let cfg = memory_storage::VaultConfig::default();
    let store = std::sync::Arc::new(
        memory_storage::SqliteStore::open(
            memory_storage::StoreOptions::new(&r.paths.dir, &cfg).unwrap(),
        )
        .unwrap(),
    );
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    let owner = svc.authenticate(&r.owner_token).unwrap();
    let count = || {
        rusqlite::Connection::open(r.paths.db())
            .unwrap()
            .query_row("SELECT COUNT(*) FROM logical_operations", [], |x| {
                x.get::<_, i64>(0)
            })
            .unwrap()
    };
    // the restored consent is not current: the earlier generation authorizes nothing
    let e = svc
        .create_memory_operation(
            &v.agent,
            &v.ws,
            new("t", "x"),
            Some(&c.session),
            &c.op("memory_remember", 9, &g),
        )
        .unwrap_err();
    assert_eq!(code(&e), "CONSENT_NOT_CURRENT");
    // a new generation, granted by the owner of the restored vault
    let g2 = svc
        .grant_consent(&owner, &v.ws, request(v, CONVERSATION))
        .unwrap()
        .generation;
    let before = count();
    for (tool, n) in [
        ("memory_remember", 1),
        ("memory_remember", 2),
        ("memory_checkpoint", 3),
    ] {
        let op = c.op(tool, n, &g2);
        let e = if tool == "memory_checkpoint" {
            svc.create_checkpoint_operation(&v.agent, &v.ws, &c.session, save("task"), &op)
                .map(|_| ())
                .unwrap_err()
        } else {
            svc.create_memory_operation(&v.agent, &v.ws, new("t", "x"), Some(&c.session), &op)
                .map(|_| ())
                .unwrap_err()
        };
        assert_eq!(code(&e), "OPERATION_ID_EARLIER_AUTHORIZATION", "{tool} {n}");
    }
    assert_eq!(count(), before, "nothing was written");
    // an identity nobody used is an ordinary write
    svc.create_memory_operation(
        &v.agent,
        &v.ws,
        new("t", "x"),
        Some(&c.session),
        &c.op("memory_remember", 4, &g2),
    )
    .unwrap();
    store.close();
}

/// WP-05B: a SETTLED redaction (its completion recorded in the purge ledger) that is missing from
/// the database shows that the database was rolled back while the ledger stayed current. Start-up
/// applies it again and revokes every consent: the rolled-back registry could hold a generation
/// the owner had revoked, so an earlier authorization neither authorizes a new operation nor
/// discloses anything. (Only a rollback the ledger can establish is detected: a rolled-back
/// database with no settled redaction missing is not.)
#[test]
fn a_database_rollback_the_ledger_detects_revokes_every_consent() {
    use memory_storage::{SqliteStore, StoreOptions, VaultConfig};
    let mut c = Case::new();
    let g = c.allow();
    let secret = c
        .remember("the secret text", &c.op("memory_remember", 1, &g))
        .unwrap()
        .value
        .id;
    c.v.store.close();
    let files = ["vault.db", "vault.db-wal", "vault.db-shm"];
    let old = tempfile::TempDir::new().unwrap();
    for f in files {
        let _ = std::fs::copy(c.v.dir.path().join(f), old.path().join(f));
    }
    let (store, svc) = reopen(&c.v);
    c.v.store = store;
    c.v.svc = svc;
    redact(&c.v, &[&secret]);
    c.revoke();
    c.v.store.close();
    // the directory with the older database put back (a copy: on Windows this process keeps the
    // live files mapped); the ledger stays current
    let t = tempfile::TempDir::new().unwrap();
    let rolled = t.path().join("rolled");
    copy_tree(c.v.dir.path(), &rolled);
    for f in files {
        let _ = std::fs::remove_file(rolled.join(f));
        if old.path().join(f).exists() {
            std::fs::copy(old.path().join(f), rolled.join(f)).unwrap();
        }
    }
    let unrevoked = |db: &std::path::Path| -> i64 {
        rusqlite::Connection::open(db)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM consent_grants WHERE revoked_at_us IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(
        unrevoked(&rolled.join("vault.db")),
        1,
        "the rolled-back grant"
    );
    let cfg = VaultConfig::default();
    let store =
        std::sync::Arc::new(SqliteStore::open(StoreOptions::new(&rolled, &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    assert_eq!(unrevoked(&rolled.join("vault.db")), 0);
    assert!(copies(&rolled.join("vault.db"), "secret text").is_empty());
    let v = &c.v;
    // the earlier generation authorizes no new operation and discloses nothing
    let e = svc
        .create_memory_operation(
            &v.agent,
            &v.ws,
            new("t", "x"),
            Some(&c.session),
            &c.op("memory_remember", 2, &g),
        )
        .unwrap_err();
    assert_eq!(code(&e), "CONSENT_NOT_CURRENT");
    assert!(svc.current_consents(&v.owner, &v.ws).unwrap().is_empty());
    store.close();
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_tree(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}
