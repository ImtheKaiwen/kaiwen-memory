//! WP-04 (M5-I, ADR-0054): three-way merge, the conflict inbox, provenance, labels, cherry-pick and
//! bisect on real vaults, and the complete scenario of the work package. Synthetic data only.

mod branch_common;
mod dense_common;
use branch_common::*;
use dense_common::*;

use memory_core::branch::BranchState;
use memory_core::event::Privacy;
use memory_core::merge::{Conflict, ConflictState, Decision, RelationMerge, Side, Subject};
use memory_core::model::*;
use memory_core::validity::{RelationKind, Validity};
use memory_core::*;

fn get(v: &Vault, id: &str) -> MemoryRecord {
    v.svc.get_memory(&v.owner, &v.ws, id).unwrap()
}

fn preview(v: &Vault, b: &str) -> MergePreview {
    v.svc.merge_preview(&v.owner, &v.ws, b, None).unwrap()
}

fn apply(v: &Vault, b: &str, token: &str) -> Result<MergeApplied, ServiceError> {
    v.svc
        .apply_merge(&v.owner, &v.ws, b, None, token, None, None)
}

fn retitle(v: &Vault, id: &str, rev: u64, title: &str) {
    v.svc
        .update_memory(
            &v.owner,
            &v.ws,
            id,
            MemoryPatch {
                expected_revision: rev,
                title: Some(title.into()),
                ..Default::default()
            },
            None,
        )
        .unwrap();
}

fn field_of(c: &Conflict) -> String {
    match &c.subject {
        Subject::Field { field, .. } => field.clone(),
        Subject::MissingOnMain { .. } => "missing".into(),
        Subject::Relation { issue, .. } => issue.clone(),
    }
}

// ------------------------------------------------------------------- the whole scenario

#[test]
fn the_complete_branch_and_merge_scenario() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    // 1. main memories and dependencies
    let codec = shared(&v, "codec", "codec uses format one");
    let tokens = shared(&v, "tokens", "tokens follow the codec");
    let bench = shared(&v, "bench", "bench follows the tokens");
    let note = shared(&v, "note", "an unrelated harbour note");
    v.relate(RelationKind::DependsOn, &tokens, &codec);
    v.relate(RelationKind::DependsOn, &bench, &tokens);
    // 2-3. a private branch with changes and new records
    let b = w.fork(&v.owner, "format two");
    w.update(&v.owner, &b, &codec, 1, "codec uses format two");
    let plan_id = w.create(&v.owner, &b, "migration", "migrate readers first");
    w.depends(&v.owner, &b, &plan_id, &codec);
    // 4. main retrieval is unchanged
    let found = |q: &str| -> Vec<String> {
        s.search(&v.owner, ws, q, None, None, None)
            .unwrap()
            .items
            .into_iter()
            .map(|h| h.record.id)
            .collect()
    };
    assert!(found("migrate").is_empty() && found("two").is_empty());
    // 5. main moves independently (another field of the same record, another record)
    retitle(&v, &codec, 1, "codec decision");
    v.revise(&note, "an unrelated harbour note, longer");
    // 6. branch history
    assert_eq!(s.branch_log(&v.owner, ws, &b, None, None).unwrap().len(), 3);
    // 7. a conflict-free merge is prepared: the same preview twice, main untouched
    let head = main_head(&v);
    let p = s.prepare_merge(&v.owner, ws, &b, None).unwrap();
    assert_eq!(p, preview(&v, &b));
    assert!(p.ready && p.conflicts.is_empty() && p.may_apply);
    assert_eq!((p.main_head, p.branch_head), (Some(head), Some(3)));
    assert_eq!((p.changes.len(), p.relations.len()), (2, 1));
    assert_eq!(main_head(&v), head);
    // 8. applied as ONE commit of main
    let m = apply(&v, &b, p.token.as_ref().unwrap()).unwrap();
    assert_eq!(main_head(&v), head + 1);
    let merged = get(&v, &codec);
    assert_eq!(
        (merged.body.title.as_str(), merged.body.content.as_str()),
        ("codec decision", "codec uses format two")
    );
    assert_eq!(get(&v, &plan_id).body.content, "migrate readers first");
    // 9. both parents, permanently
    assert_eq!(
        (m.parents.main_seq, m.parents.main_parent_seq),
        (head + 1, head)
    );
    let last = s
        .branch_log(&v.owner, ws, &b, Some(1), None)
        .unwrap()
        .remove(0);
    assert_eq!(
        (m.parents.branch_id.as_str(), m.parents.branch_seq),
        (b.as_str(), 3)
    );
    assert_eq!(m.parents.branch_commit_id, last.commit.commit_id);
    assert_eq!(
        s.merge_provenance(&v.owner, ws, "head").unwrap().as_ref(),
        Some(&m.parents)
    );
    assert!(raw(&v, "UPDATE merge_parents SET branch_seq = 1").is_err());
    assert!(raw(&v, "DELETE FROM merge_parents").is_err());
    assert_eq!(
        s.get_branch(&v.owner, ws, &b).unwrap().state,
        BranchState::Merged
    );
    // 15. the change reached the dependents of main through main's own engine
    for id in [&tokens, &bench] {
        assert_eq!(get(&v, id).validity, Validity::NeedsReview);
    }
    // the new record was written against the branch's wording of its support, and main ended up
    // with another one (its own title): flagged as well, not trusted silently
    assert_eq!(get(&v, &plan_id).validity, Validity::NeedsReview);
    assert_eq!(get(&v, &note).validity, Validity::Current);

    // 10. a second branch with conflicting changes
    let c = w.fork(&v.owner, "other wording");
    w.update(&v.owner, &c, &note, 2, "the branch's harbour note");
    v.revise(&note, "main's harbour note");
    // 11. the conflict is explicit
    let p = s.prepare_merge(&v.owner, ws, &c, None).unwrap();
    assert!(!p.ready && p.changes.is_empty());
    let x = p.conflicts[0].clone();
    assert_eq!(field_of(&x), "content");
    assert_eq!(
        (x.ours.as_str().unwrap(), x.theirs.as_str().unwrap()),
        ("main's harbour note", "the branch's harbour note")
    );
    let e = apply(&v, &c, p.token.as_ref().unwrap()).unwrap_err();
    assert_eq!(code(&e), "MERGE_CONFLICTS");
    // 12. decided with a replacement
    decide(
        &v,
        &c,
        &x,
        Side::Value,
        Some("one agreed harbour note".into()),
    );
    let decided = preview(&v, &c);
    assert!(decided.ready);
    // 13. the preview from before the decision is stale
    let e = apply(&v, &c, p.token.as_ref().unwrap()).unwrap_err();
    assert_eq!(code(&e), "STALE_PREVIEW");
    // 14.
    apply(&v, &c, decided.token.as_ref().unwrap()).unwrap();
    assert_eq!(get(&v, &note).body.content, "one agreed harbour note");

    // 16-17. a restricted agent on a granted branch, then without the grant
    let d = w.fork(&v.owner, "shared work");
    s.grant_branch(&v.owner, ws, &d, &v.agent.id).unwrap();
    w.update(&v.agent, &d, &note, get(&v, &note).rev, "the agent's note");
    assert!(
        s.apply_merge(&v.agent, ws, &d, None, "x", None, None)
            .is_err()
    );
    s.revoke_branch(&v.owner, ws, &d, &v.agent.id).unwrap();
    assert!(matches!(
        s.branch_memories(&v.agent, ws, &d, None),
        Err(ServiceError::NotFound)
    ));

    // 18-19. a record present on several branches is redacted: history, merge and pick cannot
    // bring it back
    let g = w.fork(&v.owner, "third");
    w.update(&v.owner, &g, &codec, get(&v, &codec).rev, "codec secret");
    w.create(&v.owner, &g, "kept", "kept");
    redact(&v, &[&codec]);
    for (br, at) in [(&b, "1"), (&g, "1"), (&g, "base")] {
        let r = s.branch_memory(&v.owner, ws, br, &codec, Some(at)).unwrap();
        assert_eq!(r.record.body.content, "[redacted]");
    }
    let pick = s.merge_preview(&v.owner, ws, &g, Some("1")).unwrap();
    assert!(pick.changes.is_empty() && pick.skipped.len() == 1);
    let m = merge(&v, &g);
    assert_eq!(m.changed.len(), 1);
    assert_eq!(get(&v, &codec).body.content, "[redacted]");

    // 20. pick one commit of a branch, and find where a record changed
    let h = w.fork(&v.owner, "picks");
    let one = w.create(&v.owner, &h, "one", "picked");
    w.create(&v.owner, &h, "two", "not picked");
    let t = token(&v, &h, Some("1"));
    let m = s
        .apply_merge(&v.owner, ws, &h, Some("1"), &t, None, None)
        .unwrap();
    assert_eq!(
        (m.parents.kind.as_str(), m.changed),
        ("cherry_pick", vec![one.clone()])
    );
    let r = s
        .bisect(
            &v.owner,
            ws,
            &BisectRequest {
                branch: None,
                good: "1".into(),
                bad: "head".into(),
                order: Order::Monotonic,
                max_evaluations: 32,
            },
            &|x: &BisectSnapshot| {
                if x.get(&one).is_some() {
                    Verdict::Bad
                } else {
                    Verdict::Good
                }
            },
        )
        .unwrap();
    assert!(
        matches!(&r.outcome, BisectOutcome::Found { seq, .. } if *seq == m.parents.main_seq),
        "{r:?}"
    );
}

// ------------------------------------------------------------------- merge cases

#[test]
fn merging_takes_each_change_once_and_keeps_what_main_did() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let ids: Vec<String> = [
        "only main",
        "only branch",
        "both same",
        "both fields",
        "untouched",
    ]
    .iter()
    .map(|t| shared(&v, t, "original"))
    .collect();
    let b = w.fork(&v.owner, "b");
    v.revise(&ids[0], "main");
    w.update(&v.owner, &b, &ids[1], 1, "branch");
    v.revise(&ids[2], "same");
    w.update(&v.owner, &b, &ids[2], 1, "same");
    retitle(&v, &ids[3], 1, "main title");
    w.update(&v.owner, &b, &ids[3], 1, "branch content");
    // changed on the branch and changed back: nothing to merge
    w.update(&v.owner, &b, &ids[4], 1, "away");
    w.update(&v.owner, &b, &ids[4], 2, "original");
    let p = preview(&v, &b);
    let mut changed: Vec<&str> = p.changes.iter().map(|c| c.memory_id.as_str()).collect();
    changed.sort();
    let mut want = [ids[1].as_str(), ids[3].as_str()];
    want.sort();
    assert_eq!((changed, p.conflicts.len()), (want.to_vec(), 0));
    merge(&v, &b);
    let now: Vec<(String, String, u64)> = ids
        .iter()
        .map(|i| {
            let r = get(&v, i);
            (r.body.title, r.body.content, r.rev)
        })
        .collect();
    let t = |a: &str, b: &str, r| (a.to_string(), b.to_string(), r);
    assert_eq!(
        now,
        [
            t("only main", "main", 2),
            t("only branch", "branch", 2),
            t("both same", "same", 2),
            t("main title", "branch content", 3),
            t("untouched", "original", 1),
        ]
    );
    // everything is on main: the merge commit is ordinary history
    assert_eq!(
        v.svc
            .history(&v.owner, &v.ws, &ids[3], false)
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn archiving_against_a_change_needs_a_decision_both_ways() {
    for archived_on_main in [true, false] {
        for side in [Side::Ours, Side::Theirs] {
            let v = Vault::new();
            let w = Work::new(&v, "work");
            let a = shared(&v, "a", "original");
            let b = w.fork(&v.owner, "b");
            if archived_on_main {
                v.archive(&a);
                w.update(&v.owner, &b, &a, 1, "changed");
            } else {
                v.revise(&a, "changed");
                v.svc
                    .branch_archive_memory(&v.owner, &v.ws, &b, &a, 1, None, None)
                    .unwrap();
            }
            let p = v.svc.prepare_merge(&v.owner, &v.ws, &b, None).unwrap();
            assert_eq!(p.conflicts.len(), 1);
            assert_eq!(field_of(&p.conflicts[0]), "record");
            // a free value cannot settle it
            let e = v.svc.decide_conflict(
                &v.owner,
                &v.ws,
                &b,
                None,
                &p.conflicts[0].id,
                &p.conflicts[0].basis,
                Decision {
                    side: Side::Value,
                    value: Some("x".into()),
                },
            );
            assert!(e.is_err());
            decide(&v, &b, &p.conflicts[0], side, None);
            let t = token(&v, &b, None);
            let r = apply(&v, &b, &t);
            let kept = side == Side::Ours;
            assert_eq!(r.is_err(), kept, "main's side means nothing to apply");
            let want = match (archived_on_main, kept) {
                (true, true) | (false, false) => Status::Archived,
                _ => Status::Active,
            };
            assert_eq!(get(&v, &a).body.status, want);
        }
    }
}

#[test]
fn relations_merge_as_a_set_and_structural_disagreements_are_conflicts() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let n = |t: &str| shared(&v, t, t);
    let (a, b1, c, d, e, f) = (n("a"), n("b"), n("c"), n("d"), n("e"), n("f"));
    v.relate(RelationKind::RelatedTo, &a, &b1);
    v.relate(RelationKind::RelatedTo, &a, &c);
    let b = w.fork(&v.owner, "b");
    let rels = v.svc.branch_relations(&v.owner, &v.ws, &b, None).unwrap();
    let id_of = |x: &str, y: &str| {
        rels.iter()
            .find(|r| {
                [&r.src, &r.dst].contains(&&x.to_string())
                    && [&r.src, &r.dst].contains(&&y.to_string())
            })
            .unwrap()
            .id
            .clone()
    };
    // removed on the branch only; added on both; added on the branch only
    v.svc
        .branch_remove_relation(&v.owner, &v.ws, &b, &id_of(&a, &b1), None)
        .unwrap();
    v.relate(RelationKind::RelatedTo, &c, &d);
    w.relate(&v.owner, &b, RelationKind::RelatedTo, &c, &d);
    w.relate(&v.owner, &b, RelationKind::RelatedTo, &d, &e);
    // each is fine alone, together they close a cycle
    v.relate(RelationKind::DependsOn, &e, &f);
    w.depends(&v.owner, &b, &f, &e);
    let p = v.svc.prepare_merge(&v.owner, &v.ws, &b, None).unwrap();
    let count = |add: bool| {
        p.relations
            .iter()
            .filter(|r| matches!(r, RelationMerge::Add { .. }) == add)
            .count()
    };
    assert_eq!((count(true), count(false)), (1, 1), "{:?}", p.relations);
    assert_eq!(
        p.conflicts.iter().map(field_of).collect::<Vec<_>>(),
        ["dependency_cycle"]
    );
    // the only possible decision is to leave the branch's relation out
    assert_eq!(p.conflicts[0].choices, [Side::Ours]);
    decide(&v, &b, &p.conflicts[0], Side::Ours, None);
    merge(&v, &b);
    let live = v.svc.list_relations(&v.owner, &v.ws, None, false).unwrap();
    let has = |k: RelationKind, x: &str, y: &str| {
        live.iter()
            .any(|r| r.kind == k && ((r.src == x && r.dst == y) || (r.src == y && r.dst == x)))
    };
    assert!(!has(RelationKind::RelatedTo, &a, &b1));
    assert!(has(RelationKind::RelatedTo, &a, &c));
    assert!(has(RelationKind::RelatedTo, &c, &d) && has(RelationKind::RelatedTo, &d, &e));
    assert_eq!(
        live.iter()
            .filter(|r| r.kind == RelationKind::DependsOn)
            .count(),
        1
    );
}

#[test]
fn a_dependency_made_against_text_main_no_longer_has_is_flagged_not_trusted() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let support = shared(&v, "support", "tide one");
    let steady = shared(&v, "steady", "steady");
    let b = w.fork(&v.owner, "b");
    let rests = w.create(&v.owner, &b, "rests", "rests on tide one");
    let fine = w.create(&v.owner, &b, "fine", "rests on steady");
    w.depends(&v.owner, &b, &rests, &support);
    w.depends(&v.owner, &b, &fine, &steady);
    v.revise(&support, "tide two");
    let p = preview(&v, &b);
    assert_eq!(p.reviews.len(), 1);
    merge(&v, &b);
    assert_eq!(get(&v, &rests).validity, Validity::NeedsReview);
    assert_eq!(get(&v, &fine).validity, Validity::Current);
}

// ------------------------------------------------------------------- staleness and authority

#[test]
fn anything_that_moves_after_the_preview_makes_it_unusable() {
    for what in ["main", "branch", "policy", "redaction", "abandoned"] {
        let v = Vault::new();
        let w = Work::new(&v, "work");
        let (a, z) = (shared(&v, "a", "one"), shared(&v, "z", "z"));
        let b = w.fork(&v.owner, "b");
        w.update(&v.owner, &b, &a, 1, "two");
        let t = token(&v, &b, None);
        match what {
            "main" => v.revise(&z, "elsewhere"),
            "branch" => drop(w.create(&v.owner, &b, "n", "n")),
            "policy" => drop(
                v.svc
                    .set_sharing(&v.owner, &v.ws, &z, Privacy::LocalOnly)
                    .unwrap(),
            ),
            "redaction" => redact(&v, &[&z]),
            _ => drop(v.svc.abandon_branch(&v.owner, &v.ws, &b).unwrap()),
        }
        let state = fingerprint(&v);
        let e = apply(&v, &b, &t).unwrap_err();
        let want = if what == "abandoned" {
            "BRANCH_NOT_OPEN"
        } else {
            "STALE_PREVIEW"
        };
        assert_eq!(code(&e), want, "{what}");
        assert_eq!(fingerprint(&v), state, "{what}");
    }
}

#[test]
fn a_write_queued_before_the_merge_is_seen_by_it() {
    // the service's checks pass; the writer finds main (or the caller) changed
    for how in ["main", "authority"] {
        let v = Vault::new();
        let w = Work::new(&v, "work");
        let a = shared(&v, "a", "one");
        let maintainer = v
            .svc
            .create_principal(&v.owner, "maintainer", PrincipalKind::User, false)
            .unwrap();
        v.svc
            .set_grant(&v.owner, &v.ws, &maintainer.principal.id, Grant::FULL)
            .unwrap();
        let p = v.svc.authenticate(&maintainer.token).unwrap();
        let b = w.fork(&v.owner, "b");
        w.update(&v.owner, &b, &a, 1, "two");
        let t = v
            .svc
            .merge_preview(&p, &v.ws, &b, None)
            .unwrap()
            .token
            .unwrap();
        let r = in_order(
            &v,
            || match how {
                "main" => {
                    v.svc
                        .create_memory(&v.owner, &v.ws, new("n", "n"), None)
                        .unwrap();
                }
                _ => v
                    .svc
                    .set_grant(
                        &v.owner,
                        &v.ws,
                        &p.id,
                        Grant {
                            admin: false,
                            ..Grant::FULL
                        },
                    )
                    .unwrap(),
            },
            || v.svc.apply_merge(&p, &v.ws, &b, None, &t, None, None),
        );
        let e = r.unwrap_err();
        let want = if how == "main" {
            "STALE_PREVIEW"
        } else {
            // no longer an administrator, so the owner's private branch does not exist for it
            ""
        };
        assert_eq!(code(&e), want, "{e:?}");
        assert_eq!(get(&v, &a).body.content, "one");
    }
}

#[test]
fn a_merge_is_alone_in_its_transaction_and_a_branch_without_commits_merges_nothing() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let a = shared(&v, "a", "one");
    let b = w.fork(&v.owner, "b");
    let empty = preview(&v, &b);
    assert!(empty.changes.is_empty() && empty.conflicts.is_empty());
    let e = apply(&v, &b, empty.token.as_ref().unwrap()).unwrap_err();
    assert_eq!(code(&e), "NOTHING_TO_MERGE");
    w.update(&v.owner, &b, &a, 1, "two");
    let t = token(&v, &b, None);
    // a later command cannot change the authority the merge is committed under
    let ((), groups) = in_order_seen(
        &v,
        || drop(apply(&v, &b, &t).unwrap()),
        || {
            v.svc
                .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::default())
                .unwrap()
        },
    );
    assert_eq!(groups[1..], [vec!["merge"], vec!["set_grant"]]);
}

#[test]
fn an_agent_proposes_and_only_a_maintainer_decides_and_merges() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    let a = shared(&v, "a", "original");
    let b = w.fork(&v.agent, "agent work");
    w.update(&v.agent, &b, &a, 1, "agent text");
    v.revise(&a, "owner text");
    let shown = s.prepare_merge(&v.agent, ws, &b, None).unwrap();
    assert_eq!((shown.conflicts.len(), shown.ready), (1, false));
    let x = &shown.conflicts[0];
    let say = |p: &Principal, side, value: Option<&str>, basis: &str| {
        s.decide_conflict(
            p,
            ws,
            &b,
            None,
            &x.id,
            basis,
            Decision {
                side,
                value: value.map(Into::into),
            },
        )
    };
    let c = say(&v.agent, Side::Value, Some("agreed text"), &x.basis).unwrap();
    assert_eq!(c.state, ConflictState::Proposed);
    // a proposal settles nothing
    let p = preview(&v, &b);
    assert!(!p.ready && p.changes.is_empty());
    let e = apply(&v, &b, p.token.as_ref().unwrap()).unwrap_err();
    assert_eq!(code(&e), "MERGE_CONFLICTS");
    // the maintainer adopts it; the agent cannot undo that
    let proposed = p.conflicts[0].decision.clone().unwrap();
    s.decide_conflict(&v.owner, ws, &b, None, &x.id, &x.basis, proposed)
        .unwrap();
    assert!(say(&v.agent, Side::Theirs, None, &x.basis).is_err());
    // main moves: the decision no longer applies, the conflict is open again, the old basis refused
    v.revise(&a, "owner text two");
    let again = s.merge_conflicts(&v.owner, ws, &b, None).unwrap();
    assert_eq!(
        (again[0].id.as_str(), again[0].state),
        (x.id.as_str(), ConflictState::Open)
    );
    assert_ne!(again[0].basis, x.basis);
    let e = say(&v.owner, Side::Ours, None, &x.basis).unwrap_err();
    assert_eq!(code(&e), "STALE_CONFLICT");
    // a value obeys the write rules
    s.prepare_merge(&v.owner, ws, &b, None).unwrap();
    let long = "x".repeat(70_000);
    assert!(say(&v.owner, Side::Value, Some(&long), &again[0].basis).is_err());
    say(&v.owner, Side::Theirs, None, &again[0].basis).unwrap();
    merge(&v, &b);
    let r = get(&v, &a);
    // what came from the agent stays attributed to it, and unconfirmed
    assert_eq!(r.body.content, "agent text");
    assert_eq!(r.body.verification, Verification::Unverified);
}

#[test]
fn conflicts_and_changes_of_hidden_records_are_neither_shown_nor_counted() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    let open = shared(&v, "open", "open");
    let hidden = v.add_to(ws, None, "hidden", "zebra", false);
    let b = w.fork(&v.owner, "b");
    s.grant_branch(&v.owner, ws, &b, &v.agent.id).unwrap();
    w.update(&v.owner, &b, &open, 1, "changed");
    let before = s.merge_preview(&v.agent, ws, &b, None).unwrap();
    w.update(&v.owner, &b, &hidden, 1, "zebra branch");
    v.revise(&hidden, "zebra main");
    s.prepare_merge(&v.owner, ws, &b, None).unwrap();
    assert_eq!(preview(&v, &b).conflicts.len(), 1);
    // the agent's view did not change in any way, `ready` included
    assert_eq!(s.merge_preview(&v.agent, ws, &b, None).unwrap(), before);
    assert!(before.ready);
    // naming the hidden conflict is naming an unknown one
    let x = &preview(&v, &b).conflicts[0];
    let d = |id: &str| {
        format!(
            "{:?}",
            s.decide_conflict(
                &v.agent,
                ws,
                &b,
                None,
                id,
                &x.basis,
                Decision {
                    side: Side::Ours,
                    value: None
                }
            )
        )
    };
    assert_eq!(d(&x.id), d("cfl_00000000000000000000000000000000"));
    // the merge commit names no branch to a reader of main who may not know it
    decide(&v, &b, x, Side::Theirs, None);
    let m = merge(&v, &b);
    s.revoke_branch(&v.owner, ws, &b, &v.agent.id).unwrap();
    assert!(matches!(
        s.merge_provenance(&v.agent, ws, &m.parents.main_commit_id),
        Err(ServiceError::NotFound)
    ));
}

// ------------------------------------------------------------------- labels

#[test]
fn a_merge_never_widens_a_label() {
    use Privacy::{LocalOnly, Shareable, TrustedAgents};
    let all = [LocalOnly, TrustedAgents, Shareable];
    for written_under in all {
        for now in all {
            let v = Vault::new();
            let w = Work::new(&v, "work");
            let a = v.add_to(&v.ws, None, "a", "one", false);
            let set = |l| v.svc.set_sharing(&v.owner, &v.ws, &a, l).unwrap();
            set(written_under);
            let b = w.fork(&v.owner, "b");
            w.update(&v.owner, &b, &a, 1, "two");
            set(now);
            merge(&v, &b);
            let label = v.svc.sharing_policy(&v.owner, &v.ws).unwrap().label(&a);
            let want = if written_under.rank() < now.rank() {
                written_under
            } else {
                now
            };
            assert_eq!(label, want, "{written_under:?} then {now:?}");
            // the external agent reads it only when both were shareable
            assert_eq!(
                v.svc.get_memory(&v.agent, &v.ws, &a).is_ok(),
                want == Shareable
            );
        }
    }
}

#[test]
fn a_created_record_gets_the_narrower_of_then_and_now() {
    use Privacy::{LocalOnly, Shareable, TrustedAgents};
    for (then, now, want) in [
        (Shareable, Shareable, Shareable),
        (Shareable, LocalOnly, LocalOnly),
        (LocalOnly, Shareable, LocalOnly),
        (Shareable, TrustedAgents, TrustedAgents),
        (TrustedAgents, Shareable, TrustedAgents),
    ] {
        let v = Vault::new();
        let w = Work::new(&v, "work");
        let default = |l| {
            v.svc
                .set_default_sharing(&v.owner, &v.ws, &v.agent.id, l)
                .unwrap()
        };
        default(then);
        let b = w.fork(&v.agent, "b");
        let id = w.create(&v.agent, &b, "t", "agent record");
        // the owner's own records stay local_only, like on main
        let own = w.create(&v.owner, &b, "o", "owner record");
        default(now);
        merge(&v, &b);
        let p = v.svc.sharing_policy(&v.owner, &v.ws).unwrap();
        assert_eq!(
            (p.label(&id), p.label(&own)),
            (want, LocalOnly),
            "{then:?} {now:?}"
        );
    }
}

// ------------------------------------------------------------------- cherry-pick

#[test]
fn a_pick_applies_one_commit_against_its_parent_and_nothing_else() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    let a = shared(&v, "a", "one");
    let b = w.fork(&v.owner, "b");
    let made = w.create(&v.owner, &b, "made", "made"); // 1
    w.update(&v.owner, &b, &made, 1, "made better"); // 2
    s.branch_update_memory(
        // 3
        &v.owner,
        ws,
        &b,
        &a,
        MemoryPatch {
            expected_revision: 1,
            title: Some("a, renamed".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    w.update(&v.owner, &b, &a, 2, "two"); // 4
    let pick = |n: &str| {
        let t = token(&v, &b, Some(n));
        s.apply_merge(
            &v.owner,
            ws,
            &b,
            Some(n),
            &t,
            None,
            Some(&format!("pick-{n}")),
        )
    };
    // commit 4 without commit 3: the content, not the title
    let m = pick("4").unwrap();
    let r = get(&v, &a);
    assert_eq!(
        (r.body.title.as_str(), r.body.content.as_str()),
        ("a", "two")
    );
    assert_eq!(
        (m.parents.kind.as_str(), m.parents.branch_seq),
        ("cherry_pick", 4)
    );
    // repeating it: the same request is answered, another one finds nothing to do
    let t = token(&v, &b, Some("4"));
    let e = s
        .apply_merge(&v.owner, ws, &b, Some("4"), &t, None, None)
        .unwrap_err();
    assert_eq!(code(&e), "NOTHING_TO_MERGE");
    // a change of a record main does not have cannot be applied, and is said to be a conflict
    let p = s.prepare_merge(&v.owner, ws, &b, Some("2")).unwrap();
    assert_eq!(
        p.conflicts.iter().map(field_of).collect::<Vec<_>>(),
        ["missing"]
    );
    let e = pick("2").unwrap_err();
    assert_eq!(code(&e), "MERGE_CONFLICTS");
    // its creation can be picked, then the change
    pick("1").unwrap();
    pick("2").unwrap();
    assert_eq!(get(&v, &made).body.content, "made better");
    // the branch stayed open; merging it brings only what is left, and the identity is one record
    assert_eq!(
        s.get_branch(&v.owner, ws, &b).unwrap().state,
        BranchState::Open
    );
    let m = merge(&v, &b);
    assert_eq!(m.changed, std::slice::from_ref(&a));
    assert_eq!(get(&v, &a).body.title, "a, renamed");
    // an agent cannot pick either
    let c = w.fork(&v.agent, "c");
    w.create(&v.agent, &c, "x", "x");
    assert!(matches!(
        s.apply_merge(&v.agent, ws, &c, Some("1"), "t", None, None),
        Err(ServiceError::Forbidden(_))
    ));
}

#[test]
fn a_branch_identity_enters_main_only_through_its_own_merge() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let b = w.fork(&v.owner, "b");
    let id = w.create(&v.owner, &b, "t", "c");
    let head = main_head(&v);
    let e = raw(
        &v,
        &format!(
            "INSERT INTO memories(workspace_id, id, project_id, created_commit_seq) VALUES ('{}', '{id}', NULL, {head})",
            v.ws
        ),
    )
    .unwrap_err();
    assert!(e.to_string().contains("belongs to a branch"), "{e}");
    let a = shared(&v, "a", "a");
    let e = raw(
        &v,
        &format!(
            "INSERT INTO branch_memories(workspace_id, memory_id, branch_id, created_seq) VALUES ('{}', '{a}', '{b}', 1)",
            v.ws
        ),
    )
    .unwrap_err();
    assert!(e.to_string().contains("exists on main"), "{e}");
}

// ------------------------------------------------------------------- bisect

fn request(branch: Option<&str>, good: &str, bad: &str, order: Order) -> BisectRequest {
    BisectRequest {
        branch: branch.map(Into::into),
        good: good.into(),
        bad: bad.into(),
        order,
        max_evaluations: 64,
    }
}

#[test]
fn bisect_finds_the_first_bad_commit_on_main_and_on_a_branch() {
    let v = Vault::new();
    let w = Work::new(&v, "work");
    let (s, ws) = (&v.svc, v.ws.as_str());
    let a = shared(&v, "a", "fine 0");
    let first = main_head(&v).to_string();
    for i in 1..20 {
        v.revise(
            &a,
            &format!("{} {i}", if i < 13 { "fine" } else { "broken" }),
        );
    }
    let want = v.sql_scalar(&format!(
        "SELECT commit_seq FROM memory_revisions WHERE memory_id = '{a}' AND rev = 14"
    )) as u64;
    let broken = |x: &BisectSnapshot| match x.get(&a) {
        Some(r) if r.content.starts_with("broken") => Verdict::Bad,
        Some(_) => Verdict::Good,
        None => Verdict::Unknown,
    };
    let mono = s
        .bisect(
            &v.owner,
            ws,
            &request(None, &first, "head", Order::Monotonic),
            &broken,
        )
        .unwrap();
    assert!(matches!(mono.outcome, BisectOutcome::Found { seq, .. } if seq == want));
    assert!(mono.evaluated.len() <= 8, "{:?}", mono.evaluated);
    let all = s
        .bisect(
            &v.owner,
            ws,
            &request(None, &first, "head", Order::Unordered),
            &broken,
        )
        .unwrap();
    assert_eq!((all.outcome, all.changes), (mono.outcome, Some(1)));
    // the bound is enforced, and nothing was written
    let head = main_head(&v);
    let mut r = request(None, &first, "head", Order::Unordered);
    r.max_evaluations = 4;
    let e = s.bisect(&v.owner, ws, &r, &broken).unwrap_err();
    assert_eq!(code(&e), "BISECT_LIMIT");
    assert_eq!(main_head(&v), head);
    // a predicate that flips: reported, and the first change is the answer
    let odd = |x: &BisectSnapshot| {
        let n: u32 = x
            .get(&a)
            .unwrap()
            .content
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        if n % 4 >= 2 || n == 19 {
            Verdict::Bad
        } else {
            Verdict::Good
        }
    };
    let f = s
        .bisect(
            &v.owner,
            ws,
            &request(None, &first, "head", Order::Unordered),
            &odd,
        )
        .unwrap();
    assert!(f.changes.unwrap() > 1);
    // ends that are not good and bad, and a snapshot that cannot be judged: no answer
    for p in [
        &(|_: &BisectSnapshot| Verdict::Good) as &dyn SnapshotPredicate,
        &|_: &BisectSnapshot| Verdict::Bad,
        &|_: &BisectSnapshot| Verdict::Unknown,
    ] {
        let r = s
            .bisect(
                &v.owner,
                ws,
                &request(None, &first, "head", Order::Monotonic),
                p,
            )
            .unwrap();
        assert!(matches!(r.outcome, BisectOutcome::Inconclusive { .. }));
    }
    // on a branch
    let b = w.fork(&v.owner, "b");
    let id = w.create(&v.owner, &b, "t", "v1");
    for (i, c) in ["v2", "v3", "bad", "bad still"].iter().enumerate() {
        w.update(&v.owner, &b, &id, i as u64 + 1, c);
    }
    let r = s
        .bisect(
            &v.owner,
            ws,
            &request(Some(&b), "1", "head", Order::Monotonic),
            &|x: &BisectSnapshot| {
                if x.get(&id).is_some_and(|r| r.content.starts_with("bad")) {
                    Verdict::Bad
                } else {
                    Verdict::Good
                }
            },
        )
        .unwrap();
    assert!(
        matches!(r.outcome, BisectOutcome::Found { seq: 4, .. }),
        "{r:?}"
    );
}

#[test]
fn a_restricted_bisect_names_no_hidden_commit_and_blames_no_visible_one_for_it() {
    let v = Vault::new();
    let (s, ws) = (&v.svc, v.ws.as_str());
    let a = shared(&v, "a", "fine");
    let start = v
        .sql_scalar(&format!(
            "SELECT commit_seq FROM memory_revisions WHERE memory_id = '{a}'"
        ))
        .to_string();
    let hidden = v.add_to(ws, None, "hidden", "zebra", false);
    v.revise(&a, "fine still");
    let content = |id: &str| {
        let id = id.to_string();
        move |x: &BisectSnapshot| {
            // a predicate is never shown a hidden record
            assert!(x.records.iter().all(|r| !r.content.contains("zebra")));
            if x.get(&id).is_some_and(|r| r.content.starts_with("broken")) {
                Verdict::Bad
            } else {
                Verdict::Good
            }
        }
    };
    v.revise(&hidden, "zebra again");
    v.revise(&a, "broken");
    v.revise(&hidden, "zebra third");
    let req = request(None, &start, "head", Order::Monotonic);
    let r = s.bisect(&v.agent, ws, &req, &content(&a)).unwrap();
    let visible: Vec<u64> = s
        .log(&v.agent, ws, None, Some(50), None)
        .unwrap()
        .items
        .iter()
        .map(|c| c.commit.seq)
        .collect();
    assert!(matches!(&r.outcome, BisectOutcome::Found { seq, .. } if visible.contains(seq)));
    assert!(
        r.evaluated.iter().all(|(s, _)| visible.contains(s)),
        "{r:?}"
    );
    // the same record turns bad in a commit that also touches a hidden one: that commit is hidden,
    // so no visible commit accounts for the change and none is named
    let hidden_rev = v.revision(&hidden);
    let ops = vec![
        (a.clone(), v.revision(&a), "fine again"),
        (hidden.clone(), hidden_rev, "zebra four"),
    ];
    commit_both(&v, &ops);
    let good = {
        v.revise(&a, "fine five");
        main_head(&v).to_string()
    };
    commit_both(
        &v,
        &[
            (a.clone(), v.revision(&a), "broken six"),
            (hidden.clone(), v.revision(&hidden), "zebra six"),
        ]
        .to_vec(),
    );
    retitle(&v, &a, v.revision(&a), "still broken");
    let r = s
        .bisect(
            &v.agent,
            ws,
            &request(None, &good, "head", Order::Monotonic),
            &content(&a),
        )
        .unwrap();
    assert!(
        matches!(r.outcome, BisectOutcome::Inconclusive { .. }),
        "{r:?}"
    );
    let owner = s
        .bisect(
            &v.owner,
            ws,
            &request(None, &good, "head", Order::Monotonic),
            &|x: &BisectSnapshot| {
                if x.get(&a).unwrap().content.starts_with("broken") {
                    Verdict::Bad
                } else {
                    Verdict::Good
                }
            },
        )
        .unwrap();
    assert!(matches!(owner.outcome, BisectOutcome::Found { .. }));
}

/// One commit of main that changes several records (through the store's own port).
fn commit_both(v: &Vault, changes: &Vec<(String, u64, &str)>) {
    use memory_core::store::Store;
    let ops = changes
        .iter()
        .map(|(id, rev, content)| {
            let mut body = get(v, id).body;
            body.content = content.to_string();
            CommitOp::Memory(MemoryChange::Update {
                memory_id: id.clone(),
                expected_rev: *rev,
                op: ChangeOp::Update,
                body,
            })
        })
        .collect();
    v.store
        .submit(WriteCommand::Commit(CommitRequest {
            workspace_id: v.ws.clone(),
            principal_id: v.owner.id.clone(),
            idempotency_key: None,
            request_digest: "synthetic".into(),
            message: "two records".into(),
            now_us: memory_core::time::now_us(),
            ops,
            expect_impact: None,
            limits: Default::default(),
            initial_label: None,
            operation: None,
        }))
        .unwrap();
}
