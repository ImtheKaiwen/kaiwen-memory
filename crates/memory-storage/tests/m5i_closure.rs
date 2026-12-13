//! WP-04 closure: an idempotent replay on a branch discloses nothing its caller may not read NOW
//! (ADR-0052 A.6), and the accepted contract for redacted records in a merge. Synthetic data only.

mod branch_common;
mod dense_common;
use branch_common::*;
use dense_common::*;

use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::validity::{RelationKind, Validity};
use memory_core::*;
use memory_storage::Fault;

const KEY: Option<&str> = Some("the-same-key");

/// The owner's branch, granted to the agent, whose new records may be shared at `default`.
fn granted(v: &Vault, default: Privacy) -> String {
    v.svc
        .set_default_sharing(&v.owner, &v.ws, &v.agent.id, default)
        .unwrap();
    let b = v.svc.create_branch(&v.owner, &v.ws, "b").unwrap().id;
    v.svc
        .grant_branch(&v.owner, &v.ws, &b, &v.agent.id)
        .unwrap();
    b
}

fn create(v: &Vault, b: &str, message: &str) -> Result<BranchWritten, ServiceError> {
    let req = NewMemory {
        message: Some(message.into()),
        ..new("title", "text of the agent")
    };
    v.svc.branch_create_memory(&v.agent, &v.ws, b, req, KEY)
}

/// The replay is refused with nothing in the answer, and wrote nothing.
fn refused(what: &str, r: Result<BranchWritten, ServiceError>, hidden: &[&str]) {
    let text = format!("{r:?}");
    for h in hidden {
        assert!(!text.contains(h), "{what}: {text}");
    }
    // (`Forbidden` only says that the caller has no write access to the workspace)
    assert!(
        matches!(r, Err(ServiceError::NotFound | ServiceError::Forbidden(_))),
        "{what}: {text}"
    );
}

#[test]
fn a_replayed_creation_is_answered_only_while_its_record_may_be_read() {
    for how in ["label", "provider", "branch", "workspace", "principal"] {
        let v = Vault::new();
        let (s, ws, agent) = (&v.svc, v.ws.as_str(), &v.agent);
        if how == "provider" {
            s.set_provider(&v.owner, ws, "external", "trusted").unwrap();
        }
        let b = granted(
            &v,
            match how {
                "provider" => Privacy::TrustedAgents,
                _ => Privacy::Shareable,
            },
        );
        let first = create(&v, &b, "zebra message").unwrap();
        let id = first.memory_id.clone().unwrap();
        // while it may be read: the same commit and record, and no second write
        let state = fingerprint(&v);
        let again = create(&v, &b, "zebra message").unwrap();
        assert!(again.replayed && !first.replayed);
        assert_eq!(
            (&again.commit, &again.memory_id),
            (&first.commit, &first.memory_id)
        );
        assert!(again.memory.is_some());
        assert_eq!(fingerprint(&v), state);

        match how {
            // a label of a branch-only record follows its creation; on main it can be narrowed
            "label" => {
                merge(&v, &b);
                s.set_sharing(&v.owner, ws, &id, Privacy::LocalOnly)
                    .unwrap();
            }
            "provider" => {
                s.set_provider(&v.owner, ws, "external", "external")
                    .unwrap();
            }
            "branch" => s.revoke_branch(&v.owner, ws, &b, &agent.id).unwrap(),
            "workspace" => s
                .set_grant(&v.owner, ws, &agent.id, Grant::default())
                .unwrap(),
            _ => s.revoke_principal(&v.owner, &agent.id).unwrap(),
        }
        let state = fingerprint(&v);
        refused(
            how,
            create(&v, &b, "zebra message"),
            &["zebra", &id, &first.commit.commit_id],
        );
        assert_eq!(fingerprint(&v), state, "{how} wrote something");
        // the operation stays the committed one: another payload is still refused as such, or not
        // answered at all
        let other = s.branch_create_memory(agent, ws, &b, new("other", "payload"), KEY);
        assert!(
            matches!(
                other,
                Err(ServiceError::IdempotencyMismatch
                    | ServiceError::NotFound
                    | ServiceError::Forbidden(_))
            ),
            "{how}: {other:?}"
        );
        assert_eq!(fingerprint(&v), state);
        if how == "provider" {
            // withheld, not lost: the same key answers again once the caller may read it
            s.set_provider(&v.owner, ws, "external", "trusted").unwrap();
            let back = create(&v, &b, "zebra message").unwrap();
            assert_eq!((back.commit, back.replayed), (first.commit, true));
        }
    }
}

#[test]
fn a_replay_never_shows_a_message_about_a_record_that_was_hidden_since() {
    let v = Vault::new();
    let other = shared(&v, "other", "other");
    let b = granted(&v, Privacy::Shareable);
    let message = format!("zebra, instead of {other}");
    let first = create(&v, &b, &message).unwrap();
    assert_eq!(create(&v, &b, &message).unwrap().commit, first.commit);
    v.svc
        .set_sharing(&v.owner, &v.ws, &other, Privacy::LocalOnly)
        .unwrap();
    // the log hides this commit whole, and so does the replay
    assert!(
        v.svc
            .branch_log(&v.agent, &v.ws, &b, None, None)
            .unwrap()
            .is_empty()
    );
    let state = fingerprint(&v);
    refused(
        "message",
        create(&v, &b, &message),
        &["zebra", &other, &first.commit.commit_id],
    );
    assert_eq!(fingerprint(&v), state);
    // the owner of the vault reads it
    assert_eq!(
        v.svc
            .branch_log(&v.owner, &v.ws, &b, None, None)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_replayed_relation_or_revision_is_refused_once_an_end_is_hidden() {
    let v = Vault::new();
    let (s, ws) = (&v.svc, v.ws.as_str());
    let (a, z) = (shared(&v, "a", "a"), shared(&v, "z", "z"));
    let b = granted(&v, Privacy::Shareable);
    let add = || {
        s.branch_add_relation(
            &v.agent,
            ws,
            &b,
            RelationInput {
                kind: RelationKind::RelatedTo,
                src: a.clone(),
                dst: z.clone(),
                track: Track::Identity,
            },
            Some("add"),
        )
    };
    let rel = add().unwrap().relation_id_of();
    let again = add().unwrap();
    assert!(again.replayed && again.relation_id_of() == rel);
    let remove = || s.branch_remove_relation(&v.agent, ws, &b, &rel, Some("remove"));
    remove().unwrap();
    let again = remove().unwrap();
    assert!(again.replayed);
    let update = || s.branch_update_memory(&v.agent, ws, &b, &z, patch(1, "more"), Some("update"));
    update().unwrap();
    assert!(update().unwrap().replayed);
    s.set_sharing(&v.owner, ws, &z, Privacy::LocalOnly).unwrap();
    let state = fingerprint(&v);
    let commits: Vec<String> = s
        .branch_log(&v.owner, ws, &b, None, None)
        .unwrap()
        .into_iter()
        .map(|e| e.commit.commit_id)
        .collect();
    let mut hidden: Vec<&str> = commits.iter().map(String::as_str).collect();
    hidden.extend([rel.as_str(), "related_to"]);
    refused("add", add(), &hidden);
    refused("remove", remove(), &hidden);
    refused("update", update(), &hidden);
    assert_eq!(fingerprint(&v), state);
}

#[test]
fn a_replay_after_a_redaction_returns_no_text_and_writes_nothing() {
    let v = Vault::new();
    let b = granted(&v, Privacy::Shareable);
    let id = create(&v, &b, "zebra message").unwrap().memory_id.unwrap();
    redact(&v, &[&id]);
    let state = fingerprint(&v);
    // the digest went with the text: the key is taken, the request is not compared with it
    let r = create(&v, &b, "zebra message");
    assert!(matches!(r, Err(ServiceError::IdempotencyMismatch)), "{r:?}");
    assert_eq!(fingerprint(&v), state);
    assert!(copies(&v.dir.path().join("vault.db"), "zebra").is_empty());
}

/// The withdrawal commits while the replay waits for the writer, in the same writer transaction.
#[test]
fn a_replay_queued_behind_a_narrowing_answers_under_the_narrowed_policy() {
    for how in ["provider", "branch", "workspace"] {
        let v = Vault::new();
        let (s, ws) = (&v.svc, v.ws.as_str());
        s.set_provider(&v.owner, ws, "external", "trusted").unwrap();
        let b = granted(&v, Privacy::TrustedAgents);
        let first = create(&v, &b, "zebra message").unwrap();
        let narrow = || match how {
            "provider" => drop(
                s.set_provider(&v.owner, ws, "external", "external")
                    .unwrap(),
            ),
            "branch" => s.revoke_branch(&v.owner, ws, &b, &v.agent.id).unwrap(),
            _ => s
                .set_grant(&v.owner, ws, &v.agent.id, Grant::default())
                .unwrap(),
        };
        let r = in_order(&v, narrow, || create(&v, &b, "zebra message"));
        refused(
            how,
            r,
            &["zebra", &first.memory_id.unwrap(), &first.commit.commit_id],
        );
    }
}

trait RelationId {
    fn relation_id_of(&self) -> String;
}
impl RelationId for BranchWritten {
    fn relation_id_of(&self) -> String {
        self.relation.as_ref().unwrap().id.clone()
    }
}

// ------------------------------------------------------------- redacted records in a merge

/// What a merge and a pick owe the maintainer when a record of the branch was redacted.
#[test]
fn a_redacted_record_is_skipped_openly_and_what_rests_on_it_is_flagged_transitively() {
    for pick in [false, true] {
        let v = Vault::new();
        let w = Work::new(&v, "work");
        let (s, ws) = (&v.svc, v.ws.as_str());
        let x = shared(&v, "x", "support");
        let far = shared(&v, "far", "rests on mid");
        let mid = shared(&v, "mid", "rests on the support");
        v.relate(RelationKind::DependsOn, &far, &mid);
        let b = w.fork(&v.owner, "b");
        s.grant_branch(&v.owner, ws, &b, &v.agent.id).unwrap();
        w.update(&v.owner, &b, &x, 1, "support, changed on the branch");
        w.update(&v.owner, &b, &mid, 1, "rests on the support, said better");
        w.depends(&v.owner, &b, &mid, &x);
        // a pick of the relation, or the whole branch
        let at = pick.then_some("3");
        let before = token(&v, &b, at);
        redact(&v, &[&x]);
        let p = s.merge_preview(&v.owner, ws, &b, at).unwrap();
        let skipped: Vec<_> = p
            .skipped
            .iter()
            .map(|k| (k.memory_id.as_str(), k.reason.as_str()))
            .collect();
        assert_eq!(skipped, [(x.as_str(), "redacted")]);
        assert_eq!(p.reviews.len(), 1);
        assert_eq!((&p.reviews[0].memory_id, &p.reviews[0].trigger), (&mid, &x));
        assert!(p.changes.iter().all(|c| c.memory_id != x) && p.relations.is_empty());
        assert_ne!(p.token.as_deref(), Some(before.as_str()));
        // the token of the preview without the skipped record applies nothing
        let state = fingerprint(&v);
        let e = s
            .apply_merge(&v.owner, ws, &b, at, &before, None, None)
            .unwrap_err();
        assert_eq!(code(&e), "STALE_PREVIEW");
        assert_eq!(fingerprint(&v), state);
        // once the record is hidden from the agent, it learns neither of it nor of its effects
        s.set_sharing(&v.owner, ws, &x, Privacy::LocalOnly).unwrap();
        let theirs = s.merge_preview(&v.agent, ws, &b, None).unwrap();
        assert!(
            theirs.skipped.is_empty() && theirs.reviews.is_empty(),
            "{theirs:?}"
        );
        assert!(!format!("{theirs:?}").contains(&x));

        let rev = s.get_memory(&v.owner, ws, &x).unwrap().rev;
        let p = s.merge_preview(&v.owner, ws, &b, at).unwrap();
        let r = s.apply_merge(&v.owner, ws, &b, at, &p.token.unwrap(), None, None);
        if pick {
            // only the dropped relation was in that commit: main never had it, nothing to do
            assert_eq!(code(&r.unwrap_err()), "NOTHING_TO_MERGE");
        } else {
            assert_eq!(r.unwrap().changed, std::slice::from_ref(&mid));
            for id in [&mid, &far] {
                let m = s.get_memory(&v.owner, ws, id).unwrap();
                assert_eq!(m.validity, Validity::NeedsReview, "{}", m.body.title);
            }
        }
        let m = s.get_memory(&v.owner, ws, &x).unwrap();
        assert_eq!((m.rev, m.body.content.as_str()), (rev, "[redacted]"));
    }
}

/// A picked commit that changes a record and its redacted support keeps the rest, flagged.
#[test]
fn a_pick_of_a_record_whose_support_was_redacted_applies_and_flags_it() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    let x = shared(&v, "x", "support");
    let mid = shared(&v, "mid", "rests on the support");
    v.relate(RelationKind::DependsOn, &mid, &x);
    let b = w.fork(&v.owner, "b");
    w.update(&v.owner, &b, &mid, 1, "rests on the support, said better");
    redact(&v, &[&x]);
    // main already knows: the redaction flagged the dependent, and the pick keeps the flag
    let p = s.merge_preview(&v.owner, ws, &b, Some("1")).unwrap();
    assert!(p.skipped.is_empty() && p.reviews.is_empty(), "{p:?}");
    s.apply_merge(&v.owner, ws, &b, Some("1"), &p.token.unwrap(), None, None)
        .unwrap();
    let m = s.get_memory(&v.owner, ws, &mid).unwrap();
    assert_eq!(m.body.content, "rests on the support, said better");
    assert_eq!(m.validity, Validity::NeedsReview);
}

#[test]
fn an_owed_redaction_stops_a_previewed_merge_and_pick() {
    for pick in [None, Some("1")] {
        let v = Vault::new();
        let w = Work::new(&v, "work");
        let (s, ws) = (&v.svc, v.ws.as_str());
        let (a, x) = (shared(&v, "a", "a"), shared(&v, "x", "x"));
        let b = w.fork(&v.owner, "b");
        w.update(&v.owner, &b, &a, 1, "a, changed");
        w.update(&v.owner, &b, &x, 1, "x, changed");
        let t = token(&v, &b, pick);
        let r = RedactionRequest {
            memory_ids: vec![x.clone()],
            ..Default::default()
        };
        let (plan, _) = s.redact(&v.owner, ws, r.clone(), None).unwrap();
        v.store.faults().set(Some(Fault::BeforeRedactionCommit));
        s.redact(&v.owner, ws, r.clone(), Some(&plan.token))
            .unwrap_err();
        let state = fingerprint(&v);
        let e = s.merge_preview(&v.owner, ws, &b, pick).unwrap_err();
        assert_eq!(code(&e), "REDACTION_PENDING", "{e:?}");
        let e = s
            .apply_merge(&v.owner, ws, &b, pick, &t, None, None)
            .unwrap_err();
        assert_eq!(code(&e), "REDACTION_PENDING", "{e:?}");
        assert_eq!(fingerprint(&v), state);
        s.redact(&v.owner, ws, r, Some(&plan.token)).unwrap();
        // and the old token does not survive the redaction
        let e = s
            .apply_merge(&v.owner, ws, &b, pick, &t, None, None)
            .unwrap_err();
        assert_eq!(code(&e), "STALE_PREVIEW");
        let t = token(&v, &b, pick);
        s.apply_merge(&v.owner, ws, &b, pick, &t, None, None)
            .unwrap();
        assert_eq!(
            s.get_memory(&v.owner, ws, &x).unwrap().body.content,
            "[redacted]"
        );
    }
}

/// What rests on a flagged record is flagged whether or not the merge also edits that record, and
/// whatever its dependency is bound to.
#[test]
fn a_lost_support_is_passed_on_through_an_edited_dependent() {
    for (track, edited) in [
        (Track::Revision, true),
        (Track::Identity, true),
        (Track::Revision, false),
        (Track::Identity, false),
    ] {
        let v = Vault::new();
        let w = Work::new(&v, "work");
        let (s, ws) = (&v.svc, v.ws.as_str());
        let x = shared(&v, "x", "support");
        let mid = shared(&v, "mid", "rests on the support");
        let far = shared(&v, "far", "rests on mid");
        let b = w.fork(&v.owner, "b");
        if edited {
            w.update(&v.owner, &b, &mid, 1, "said better");
        }
        w.depends(&v.owner, &b, &mid, &x);
        // bound to the newest revision of mid, or to none: an edit alone does not reach it
        let input = RelationInput {
            kind: RelationKind::DependsOn,
            src: far.clone(),
            dst: mid.clone(),
            track,
        };
        s.branch_add_relation(&v.owner, ws, &b, input, None)
            .unwrap();
        redact(&v, &[&x]);
        merge(&v, &b);
        for id in [&mid, &far] {
            let m = s.get_memory(&v.owner, ws, id).unwrap();
            let name = m.body.title;
            assert_eq!(
                m.validity,
                Validity::NeedsReview,
                "{name} {track:?} {edited}"
            );
        }
    }
}

/// A merge that edits a support AND its dependent flags the dependent, as the branch did.
#[test]
fn a_dependent_edited_in_the_same_merge_as_its_support_is_flagged() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    let (x, mid) = (shared(&v, "x", "support"), shared(&v, "mid", "rests"));
    let far = shared(&v, "far", "rests on mid by identity");
    v.relate(RelationKind::DependsOn, &mid, &x);
    let input = RelationInput {
        kind: RelationKind::DependsOn,
        src: far.clone(),
        dst: mid.clone(),
        track: Track::Identity,
    };
    s.add_relation(&v.owner, ws, input, None).unwrap();
    let b = w.fork(&v.owner, "b");
    w.update(&v.owner, &b, &mid, 1, "rests, said better");
    w.update(&v.owner, &b, &x, 1, "support, changed");
    for id in [&mid, &far] {
        let m = s.branch_memory(&v.owner, ws, &b, id, None).unwrap();
        assert_eq!(m.record.validity, Validity::NeedsReview);
    }
    merge(&v, &b);
    for id in [&mid, &far] {
        let m = s.get_memory(&v.owner, ws, id).unwrap();
        assert_eq!(m.validity, Validity::NeedsReview, "{}", m.body.title);
    }
}
