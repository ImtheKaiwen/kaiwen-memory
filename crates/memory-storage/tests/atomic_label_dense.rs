//! ADR-0052 part A, dense retrieval: records created with their initial label inside the creation
//! commit are received by exactly the callers the label allows, in the eligibility snapshot and in
//! the segment engine, and withheld records change nothing a caller can observe (order, scores,
//! identifiers, completeness, counts). Small synthetic fixtures and the synthetic embedder only.

mod dense_common;

use dense_common::*;
use memory_core::NewMemory;
use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::store::{
    CommitOp, CommitRequest, InitialLabel, MemoryChange, Store, WriteCommand,
};

const TEXT: &str = "lantern harbour compass";

/// A record created by the agent through the service: the default label is applied in the commit.
fn by_agent(v: &Vault, title: &str, body: &str) -> String {
    v.svc
        .create_memory(
            &v.agent,
            &v.ws,
            NewMemory {
                title: title.into(),
                content: body.into(),
                project_id: Some(v.project.clone()),
                ..Default::default()
            },
            None,
        )
        .unwrap_or_else(|e| panic!("create_memory: {e:?}: {:?}", v.store.last_timeout()))
        .value
        .id
}

/// A creation whose originating operation restricts it (cap `local_only`) although the agent's
/// default is permissive, as the service issues it for a held conversation.
fn restricted(v: &Vault, title: &str) -> String {
    use memory_core::inbox::InboxReads;
    let id = memory_core::ids::new_id("mem");
    let body = RevisionBody {
        project_id: Some(v.project.clone()),
        kind: MemoryKind::Observation,
        title: title.into(),
        content: format!("{TEXT} {title}"),
        status: Status::Active,
        importance: 50,
        pinned: false,
        verification: Verification::Unverified,
        source_kind: SourceKind::Agent,
        evidence: Vec::new(),
        valid_from: None,
        valid_to: None,
    };
    let gate = v.store.policy_gate(&v.ws, &v.agent.id).unwrap();
    v.store
        .submit(WriteCommand::Commit(CommitRequest {
            workspace_id: v.ws.clone(),
            principal_id: v.agent.id.clone(),
            idempotency_key: Some(format!("restricted-{title}")),
            request_digest: format!("digest-{title}"),
            message: "restricted".into(),
            now_us: memory_core::time::now_us(),
            ops: vec![CommitOp::Memory(MemoryChange::Create {
                memory_id: id.clone(),
                body,
            })],
            expect_impact: None,
            limits: Default::default(),
            initial_label: Some(InitialLabel {
                cap: Privacy::LocalOnly,
                gate,
                needs_read: false,
            }),
            operation: None,
        }))
        .unwrap();
    id
}

fn privacy(v: &Vault, id: &str) -> i64 {
    v.sql_scalar(&format!(
        "SELECT privacy FROM current_state WHERE memory_id = '{id}'"
    ))
}

/// What a caller can observe of one dense request.
#[derive(Debug, PartialEq)]
struct Seen {
    titles: Vec<String>,
    scores: Vec<f64>,
    complete: bool,
    unusable: u64,
    more: bool,
}

fn seen(v: &Vault, who: &Principal, limit: usize) -> Seen {
    let r = v.dense(who, Some(&v.project.clone()), limit, None);
    Seen {
        titles: titles(&r),
        scores: scores(&r),
        complete: r.complete,
        unusable: r.unusable_vectors,
        more: r.page.next_cursor.is_some(),
    }
}

fn eligible(v: &Vault) {
    for (t, b) in [
        ("eligible one", format!("{TEXT} first")),
        ("eligible two", format!("{TEXT} second")),
        ("eligible three", format!("{TEXT} third notes")),
    ] {
        v.add(t, &b);
    }
}

fn scenario(warm: bool) {
    let v = Vault::new();
    v.warm.store(warm, std::sync::atomic::Ordering::Relaxed);
    let reference = Vault::new();
    reference
        .warm
        .store(warm, std::sync::atomic::Ordering::Relaxed);
    eligible(&v);
    eligible(&reference);

    // 1. atomic creation with a permitted label
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::Shareable)
        .unwrap();
    let permitted = by_agent(&v, "permitted by agent", &format!("{TEXT} permitted"));
    assert_eq!(privacy(&v, &permitted), 2, "effective privacy metadata");

    // 2. a local_only default, and 3. a permissive default overridden by a restriction
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::LocalOnly)
        .unwrap();
    let local = by_agent(&v, "local by default", &format!("{TEXT} {TEXT} local"));
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, Privacy::Shareable)
        .unwrap();
    let capped = restricted(&v, "capped by restriction");
    assert_eq!((privacy(&v, &local), privacy(&v, &capped)), (0, 0));

    v.index();
    reference.index();

    let agent = |v: &Vault| v.agent.clone();
    let mine = seen(&v, &agent(&v), 10);
    assert!(
        mine.titles.contains(&"permitted by agent".to_string()),
        "{mine:?}"
    );
    for hidden in ["local by default", "capped by restriction"] {
        assert!(
            !mine.titles.contains(&hidden.to_string()),
            "{hidden} leaked: {mine:?}"
        );
    }
    assert!(mine.complete && mine.unusable == 0);
    // the owner receives everything
    let owner = titles(&v.dense(&v.owner, Some(&v.project.clone()), 20, None));
    for t in [
        "local by default",
        "capped by restriction",
        "permitted by agent",
    ] {
        assert!(
            owner.contains(&t.to_string()),
            "{t} missing for the owner: {owner:?}"
        );
    }

    // 4. a later owner narrowing removes the permitted record from the agent's results
    v.svc
        .set_sharing(&v.owner, &v.ws, &permitted, Privacy::LocalOnly)
        .unwrap();
    assert_eq!(privacy(&v, &permitted), 0);
    v.index();

    // 5. withheld records change nothing observable: compare with a vault that never had them
    for limit in [10, 2] {
        assert_eq!(
            seen(&v, &agent(&v), limit),
            seen(&reference, &agent(&reference), limit),
            "limit {limit}, warm {warm}"
        );
    }
}

#[test]
fn creation_labels_decide_dense_visibility_in_the_snapshot_path() {
    scenario(false);
}

#[test]
fn creation_labels_decide_dense_visibility_in_the_segment_path() {
    scenario(true);
}
