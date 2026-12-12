//! WP-03 corrections: the destination of a historical compilation, the authorization of a package
//! at the moment its receipt is recorded, commit metadata of restricted callers, and the work
//! bounds of a historical read. Real vaults, deterministic seams, synthetic data only.

mod dense_common;
use dense_common::*;

use memory_core::context::{Destination, Profile};
use memory_core::event::Privacy;
use memory_core::history::{Expansion, HistoricalRead, HistoryCaps, HistoryLimits};
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::store::Store;
use memory_core::validity::RelationKind;
use memory_core::{
    CompileInput, Compiled, HistoricalQuery, Limits, MemoryPatch, MemoryService, ServiceError,
};
use memory_storage::{Fault, SqliteStore, VaultConfig};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn input(v: &Vault, p: &Principal, destination: Option<&str>) -> CompileInput {
    let s = v
        .svc
        .create_session(p, &v.ws, None, "synthetic-client")
        .unwrap();
    CompileInput {
        session_id: s.id,
        query: Some("lantern".into()),
        project_id: None,
        profile: Profile::Detailed,
        budget_tokens: None,
        max_bytes: None,
        destination: destination.map(Into::into),
        include_historical: false,
        base_context_id: None,
    }
}

fn as_of(v: &Vault, p: &Principal, i: CompileInput) -> Result<Compiled, ServiceError> {
    let x = Expansion {
        depth: 2,
        ..Expansion::default()
    };
    v.svc
        .compile_context_as_of(p, &v.ws, i, "head", Some(&x), &HistoryLimits::default())
}

/// A workspace-wide record (the compiler's shared scope), shareable or local_only.
fn add(v: &Vault, title: &str, body: &str, shareable: bool) -> String {
    v.add_to(&v.ws, None, title, body, shareable)
}

fn pin(v: &Vault, id: &str) {
    v.svc
        .update_memory(
            &v.owner,
            &v.ws,
            id,
            MemoryPatch {
                expected_revision: v.revision(id),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap();
}

fn code(e: &ServiceError) -> &'static str {
    match e {
        ServiceError::Blocked { code, .. } => code,
        _ => "",
    }
}

fn items(c: &Compiled) -> Vec<String> {
    c.receipt
        .items
        .iter()
        .map(|i| i.memory_id.clone())
        .collect()
}

// ---------------------------------------------------------------- destination

#[test]
fn a_user_compiling_for_an_external_destination_gets_what_that_destination_may_receive() {
    let v = Vault::new();
    let open = add(&v, "open", "lantern open", true);
    let near = add(&v, "near", "compass near", true);
    let far = add(&v, "far", "tide far", true);
    // everything below must stay out of a package for `external`
    let secret = add(&v, "secret", "lantern lantern lantern zebra-ranked", false);
    let pinned = add(&v, "pinned", "zebra-pinned rule", false);
    let bridge = add(&v, "bridge", "zebra-bridge", false);
    let support = add(&v, "support", "zebra-support", false);
    let rests = add(&v, "rests", "lantern rests on a hidden support", true);
    pin(&v, &pinned);
    v.relate(RelationKind::RelatedTo, &open, &near);
    v.relate(RelationKind::RelatedTo, &open, &bridge);
    v.relate(RelationKind::RelatedTo, &bridge, &far); // reachable only through a hidden node
    v.relate(RelationKind::DependsOn, &rests, &support);

    let owner_local = as_of(&v, &v.owner, input(&v, &v.owner, None)).unwrap();
    assert_eq!(owner_local.receipt.destination, Destination::Local);
    for id in [&open, &secret, &pinned, &rests, &support, &bridge, &far] {
        assert!(items(&owner_local).contains(id), "{id}");
    }
    let agent = as_of(&v, &v.agent, input(&v, &v.agent, None)).unwrap();
    let external = Destination::External("external".into());
    for destination in [Some("external")] {
        let c = as_of(&v, &v.owner, input(&v, &v.owner, destination)).unwrap();
        assert_eq!(c.receipt.destination, external);
        assert!(!c.text.contains("zebra"), "{}", c.text);
        let receipt = serde_json::to_string(&c.receipt).unwrap();
        for id in [&secret, &pinned, &bridge, &support, &far] {
            assert!(!receipt.contains(id.as_str()) && !c.text.contains(id.as_str()));
        }
        assert!(items(&c).contains(&open) && items(&c).contains(&near));
        // exactly the package of a principal bound to that destination: same ranking, same
        // expansion, same exclusions, same completeness
        assert_eq!(c.text, agent.text);
        assert_eq!(c.receipt.items, agent.receipt.items);
        assert_eq!(c.receipt.exclusions, agent.receipt.exclusions);
        assert_eq!(c.receipt.complete, agent.receipt.complete);
        // the present compiler decides the destination in the same way
        let now = v
            .svc
            .compile_context(&v.owner, &v.ws, input(&v, &v.owner, destination))
            .unwrap();
        assert_eq!(now.receipt.destination, external);
        // the owner still inspects the receipt with its exact commit
        let seen = v
            .svc
            .inspect_receipt(&v.owner, &v.ws, &c.receipt.id)
            .unwrap();
        assert_eq!(seen.receipt.destination, external);
        assert_eq!(seen.commit_seq, Some(c.receipt.head_seq));
    }
    // ordinary historical search has no destination: the owner still finds everything
    let s = v
        .svc
        .search_as_of(
            &v.owner,
            &v.ws,
            &HistoricalQuery {
                query: "zebra".into(),
                as_of: "head".into(),
                project_id: None,
                limit: 10,
                include_historical: false,
                limits: HistoryLimits::default(),
            },
        )
        .unwrap();
    assert_eq!(s.hits.len(), 4);
}

#[test]
fn a_wider_or_unknown_destination_is_refused_and_a_narrower_one_is_honoured() {
    let v = Vault::new();
    add(&v, "open", "lantern open", true);
    v.svc
        .set_provider(&v.owner, &v.ws, "house", "trusted")
        .unwrap();
    let receipts = || v.sql_scalar("SELECT COUNT(*) FROM context_receipts");
    for wider in ["local", "house"] {
        let e = as_of(&v, &v.agent, input(&v, &v.agent, Some(wider))).unwrap_err();
        assert!(matches!(e, ServiceError::Forbidden(_)), "{wider}: {e:?}");
    }
    for p in [&v.owner, &v.agent] {
        let e = as_of(&v, p, input(&v, p, Some("nowhere"))).unwrap_err();
        let present = v
            .svc
            .compile_context(p, &v.ws, input(&v, p, Some("nowhere")))
            .unwrap_err();
        assert_eq!(format!("{e:?}"), format!("{present:?}"));
    }
    assert_eq!(receipts(), 0);
    // an agent bound to `trusted` may narrow itself to an external provider
    let trusted = add(&v, "trusted", "lantern zebra-trusted", false);
    v.svc
        .set_sharing(&v.owner, &v.ws, &trusted, Privacy::TrustedAgents)
        .unwrap();
    v.svc
        .set_binding(&v.owner, &v.ws, &v.agent.id, "house")
        .unwrap();
    let own = as_of(&v, &v.agent, input(&v, &v.agent, None)).unwrap();
    assert!(own.text.contains("zebra-trusted"));
    let narrow = as_of(&v, &v.agent, input(&v, &v.agent, Some("external"))).unwrap();
    assert!(!narrow.text.contains("zebra"));
    assert_eq!(
        narrow.receipt.destination,
        Destination::External("external".into())
    );
}

#[test]
fn replay_never_widens_the_destination_of_a_historical_receipt() {
    let v = Vault::new();
    let open = add(&v, "open", "lantern open", true);
    let later = add(&v, "later", "lantern zebra-later", true);
    let c = as_of(&v, &v.owner, input(&v, &v.owner, Some("external"))).unwrap();
    let full = v
        .svc
        .replay_context(&v.owner, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!((full.fidelity, full.text == c.text), ("exact", true));
    v.svc
        .set_sharing(&v.owner, &v.ws, &later, Privacy::LocalOnly)
        .unwrap();
    // the owner may read the record, but the receipt was for `external`
    let r = v
        .svc
        .replay_context(&v.owner, &v.ws, &c.receipt.id)
        .unwrap();
    assert_eq!(r.fidelity, "partial");
    assert!(!r.text.contains("zebra") && r.text.contains(&open));
}

// ---------------------------------------------------------------- receipt persistence

type Act = Box<dyn Fn(&MemoryService<SqliteStore>) + Send>;

/// Runs `act` after the compilation's last read and before its receipt is recorded, on the first
/// `times` attempts. Returns the answer and how many attempts reached that point.
fn raced(
    v: &Vault,
    p: &Principal,
    historical: bool,
    times: usize,
    act: Act,
) -> (Result<Compiled, ServiceError>, usize) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let svc = MemoryService::new(
        v.store.clone(),
        Limits::default(),
        VaultConfig::default().search_config().unwrap(),
    );
    let i = input(v, p, None);
    v.store.receipt_hook().set(Some(Box::new(move || {
        if seen.fetch_add(1, Ordering::SeqCst) < times {
            act(&svc);
        }
    })));
    let out = if historical {
        as_of(v, p, i)
    } else {
        v.svc.compile_context(p, &v.ws, i)
    };
    v.store.receipt_hook().set(None);
    (out, calls.load(Ordering::SeqCst))
}

fn receipts(v: &Vault) -> i64 {
    v.sql_scalar("SELECT COUNT(*) FROM context_receipts")
}

#[test]
fn a_label_withdrawn_before_the_receipt_is_recorded_is_respected() {
    for historical in [false, true] {
        let v = Vault::new();
        let open = add(&v, "open", "lantern open", true);
        let gone = add(&v, "gone", "lantern zebra-marker", true);
        let (owner, ws) = (v.owner.clone(), v.ws.clone());
        let id = gone.clone();
        let (c, attempts) = raced(
            &v,
            &v.agent,
            historical,
            1,
            Box::new(move |s| {
                s.set_sharing(&owner, &ws, &id, Privacy::LocalOnly).unwrap();
            }),
        );
        let c = c.unwrap();
        assert_eq!(attempts, 2);
        assert!(!c.text.contains("zebra"), "historical={historical}");
        assert_eq!(items(&c), vec![open]);
        // one receipt, of the package that was returned, under the policy that held
        assert_eq!(receipts(&v), 1);
        assert_eq!(
            c.receipt.policy_revision as i64,
            v.sql_scalar("SELECT MAX(rev) FROM sharing_policy")
        );
    }
}

#[test]
fn a_caller_that_lost_access_gets_no_package_and_leaves_no_receipt() {
    for historical in [false, true] {
        for how in ["grant", "principal"] {
            let v = Vault::new();
            add(&v, "open", "lantern zebra-marker", true);
            let (owner, ws, agent) = (v.owner.clone(), v.ws.clone(), v.agent.id.clone());
            let (c, _) = raced(
                &v,
                &v.agent,
                historical,
                1,
                Box::new(move |s| match how {
                    "grant" => {
                        s.set_grant(&owner, &ws, &agent, Grant::default()).unwrap();
                    }
                    _ => s.revoke_principal(&owner, &agent).unwrap(),
                }),
            );
            let e = c.unwrap_err();
            assert!(!format!("{e:?}").contains("zebra"));
            assert_eq!(receipts(&v), 0, "{how} historical={historical}: {e:?}");
        }
    }
}

#[test]
fn a_narrowed_grant_is_the_one_the_receipt_records() {
    for historical in [false, true] {
        let v = Vault::new();
        add(&v, "open", "lantern", true);
        let (owner, ws, agent) = (v.owner.clone(), v.ws.clone(), v.agent.id.clone());
        let (c, attempts) = raced(
            &v,
            &v.agent,
            historical,
            1,
            Box::new(move |s| {
                let read = Grant {
                    read: true,
                    ..Grant::default()
                };
                s.set_grant(&owner, &ws, &agent, read).unwrap();
            }),
        );
        assert_eq!((attempts, c.unwrap().receipt.grant.as_str()), (2, "r---"));
    }
}

#[test]
fn a_session_that_moved_gives_the_receipt_its_new_epoch() {
    for historical in [false, true] {
        let v = Vault::new();
        add(&v, "open", "lantern", true);
        let (agent, ws) = (v.agent.clone(), v.ws.clone());
        let (c, attempts) = raced(
            &v,
            &v.agent,
            historical,
            1,
            Box::new(move |s| {
                for x in s.list_sessions(&agent, &ws, None).unwrap() {
                    s.reset_context(&agent, &ws, &x.id).unwrap();
                }
            }),
        );
        let r = c.unwrap().receipt;
        assert_eq!(attempts, 2);
        let now = v.svc.get_session(&v.agent, &v.ws, &r.session_id).unwrap();
        assert_eq!(r.epoch, now.epoch, "historical={historical}");
    }
}

#[test]
fn a_redaction_before_the_receipt_is_recorded_wins() {
    for historical in [false, true] {
        for owed in [false, true] {
            let v = Vault::new();
            add(&v, "open", "lantern open", true);
            let gone = add(&v, "gone", "lantern zebra-marker", true);
            let (owner, ws) = (v.owner.clone(), v.ws.clone());
            let faults = v.store.faults().clone();
            let (c, _) = raced(
                &v,
                &v.owner,
                historical,
                1,
                Box::new(move |s| {
                    let r = RedactionRequest {
                        memory_ids: vec![gone.clone()],
                        ..Default::default()
                    };
                    let (plan, _) = s.redact(&owner, &ws, r.clone(), None).unwrap();
                    if owed {
                        faults.set(Some(Fault::BeforeRedactionCommit));
                    }
                    let done = s.redact(&owner, &ws, r, Some(&plan.token));
                    assert_eq!(done.is_err(), owed);
                }),
            );
            if owed {
                assert_eq!(code(&c.unwrap_err()), "REDACTION_PENDING");
                assert_eq!(receipts(&v), 0);
            } else {
                assert!(!c.unwrap().text.contains("zebra"));
                assert_eq!(receipts(&v), 1);
            }
        }
    }
}

#[test]
fn a_basis_that_never_settles_is_refused_after_a_bounded_number_of_attempts() {
    for historical in [false, true] {
        let v = Vault::new();
        let id = add(&v, "open", "lantern zebra-marker", true);
        let (owner, ws) = (v.owner.clone(), v.ws.clone());
        let flip = AtomicUsize::new(0);
        let (c, attempts) = raced(
            &v,
            &v.agent,
            historical,
            usize::MAX,
            Box::new(move |s| {
                let to = if flip.fetch_add(1, Ordering::SeqCst).is_multiple_of(2) {
                    Privacy::LocalOnly
                } else {
                    Privacy::Shareable
                };
                s.set_sharing(&owner, &ws, &id, to).unwrap();
            }),
        );
        assert_eq!(code(&c.unwrap_err()), "POLICY_CHANGING");
        assert_eq!((attempts, receipts(&v)), (3, 0), "historical={historical}");
    }
}

#[test]
fn an_explicit_commit_whose_visibility_changes_during_the_read_is_judged_again() {
    let v = Vault::new();
    let id = add(&v, "subject", "lantern subject", true);
    add(&v, "open", "lantern open", true);
    // a commit that touches only `subject`: visible to the agent while `subject` is
    let at = v.sql_scalar(&format!(
        "SELECT MAX(commit_seq) FROM memory_revisions WHERE memory_id = '{id}'"
    ));
    let ask = |v: &Vault| {
        v.svc.search_as_of(
            &v.agent,
            &v.ws,
            &HistoricalQuery {
                query: "lantern".into(),
                as_of: at.to_string(),
                project_id: None,
                limit: 10,
                include_historical: false,
                limits: HistoryLimits::default(),
            },
        )
    };
    let compile = |v: &Vault| {
        v.svc.compile_context_as_of(
            &v.agent,
            &v.ws,
            input(v, &v.agent, None),
            &at.to_string(),
            None,
            &HistoryLimits::default(),
        )
    };
    assert_eq!(ask(&v).unwrap().as_of_seq, Some(at as u64));
    for search in [true, false] {
        v.svc
            .set_sharing(&v.owner, &v.ws, &id, Privacy::Shareable)
            .unwrap();
        let svc = MemoryService::new(
            v.store.clone(),
            Limits::default(),
            VaultConfig::default().search_config().unwrap(),
        );
        let (owner, ws, subject) = (v.owner.clone(), v.ws.clone(), id.clone());
        // after the commit was judged visible, before the snapshot is taken
        let mut once = true;
        v.store.read_hook().set(Some(Box::new(move || {
            if std::mem::take(&mut once) {
                svc.set_sharing(&owner, &ws, &subject, Privacy::LocalOnly)
                    .unwrap();
            }
        })));
        let e = if search {
            ask(&v).unwrap_err()
        } else {
            compile(&v).unwrap_err()
        };
        v.store.read_hook().set(None);
        assert!(matches!(e, ServiceError::NotFound), "{e:?}");
    }
    assert_eq!(receipts(&v), 0);
}

// ---------------------------------------------------------------- commit metadata

#[test]
fn a_restricted_caller_is_told_no_commit_it_did_not_name() {
    let v = Vault::new();
    let id = add(&v, "open", "lantern open", true);
    let named = v.sql_scalar(&format!(
        "SELECT MAX(commit_seq) FROM memory_revisions WHERE memory_id = '{id}'"
    )) as u64;
    add(&v, "hidden", "hidden", false);
    let head = v.sql_scalar("SELECT MAX(commit_head) FROM workspaces") as u64;
    for historical in [false, true] {
        for (p, told) in [(&v.owner, Some(head)), (&v.agent, None)] {
            let i = input(&v, p, None);
            let c = if historical {
                as_of(&v, p, i)
            } else {
                v.svc.compile_context(p, &v.ws, i)
            }
            .unwrap();
            assert_eq!(c.commit_seq, told);
            // the internal identity stays exact, so replay and integrity checks are unchanged
            assert_eq!(c.receipt.head_seq, head);
            let seen = v.svc.inspect_receipt(p, &v.ws, &c.receipt.id).unwrap();
            assert_eq!((seen.commit_seq, seen.receipt.head_seq), (told, head));
            assert_eq!(
                v.svc
                    .replay_context(p, &v.ws, &c.receipt.id)
                    .unwrap()
                    .fidelity,
                "exact"
            );
            // the owner inspecting the agent's receipt is not restricted
            let by_owner = v
                .svc
                .inspect_receipt(&v.owner, &v.ws, &c.receipt.id)
                .unwrap();
            assert_eq!(by_owner.commit_seq, Some(head));
        }
    }
    // a commit the caller named itself is no secret to it
    let c = v
        .svc
        .compile_context_as_of(
            &v.agent,
            &v.ws,
            input(&v, &v.agent, None),
            &named.to_string(),
            None,
            &HistoryLimits::default(),
        )
        .unwrap();
    assert_eq!(c.commit_seq, Some(named));
}

// ---------------------------------------------------------------- resource bounds

#[test]
fn every_part_of_a_historical_read_is_bounded_and_refused_not_cut() {
    let v = Vault::new();
    let a = add(&v, "a", "lantern one", true);
    let b = add(&v, "b", "lantern two", true);
    for i in 0..6 {
        v.revise(&a, &format!("lantern rewritten {i}"));
    }
    v.relate(RelationKind::Contradicts, &a, &b);
    let head = v.sql_scalar("SELECT MAX(commit_head) FROM workspaces") as u64;
    let read = |caps: &HistoryCaps| v.store.historical_snapshot(&v.ws, head, caps).unwrap();
    assert!(matches!(
        read(&HistoryCaps::HARD),
        HistoricalRead::Snapshot(_)
    ));
    let hard = HistoryCaps::HARD;
    for (caps, want) in [
        (
            HistoryCaps {
                scanned_rows: 7, // 8 stored revisions of 2 records
                ..hard
            },
            "stored revisions",
        ),
        (HistoryCaps { records: 1, ..hard }, "records"),
        (
            HistoryCaps {
                relations: 0,
                ..hard
            },
            "relations",
        ),
        (HistoryCaps { marks: 0, ..hard }, "validity marks"),
        (
            HistoryCaps {
                text_bytes: 10,
                ..hard
            },
            "bytes of text",
        ),
    ] {
        match read(&caps) {
            HistoricalRead::TooLarge { what, .. } => assert_eq!(what, want),
            HistoricalRead::Snapshot(_) => panic!("{want}: not refused"),
        }
    }
    // the scan bound counts later revisions too: the as-of query walks them
    let early = HistoryCaps {
        scanned_rows: 7,
        ..hard
    };
    assert!(matches!(
        v.store.historical_snapshot(&v.ws, 1, &early).unwrap(),
        HistoricalRead::TooLarge { .. }
    ));
}

#[test]
fn a_handoff_into_a_session_is_revalidated_like_a_compilation() {
    let v = Vault::new();
    let s = v
        .svc
        .create_session(&v.owner, &v.ws, None, "synthetic-client")
        .unwrap();
    let (c, _) = v
        .svc
        .create_checkpoint(
            &v.owner,
            &v.ws,
            &s.id,
            memory_core::CheckpointInput {
                trigger: memory_core::event::CheckpointTrigger::Manual,
                privacy: None,
                body: memory_core::event::CheckpointBody {
                    task: "zebra task".into(),
                    ..Default::default()
                },
            },
        )
        .unwrap();
    let svc = MemoryService::new(
        v.store.clone(),
        Limits::default(),
        VaultConfig::default().search_config().unwrap(),
    );
    let (owner, ws, id) = (v.owner.clone(), v.ws.clone(), c.id.clone());
    let mut once = true;
    v.store.receipt_hook().set(Some(Box::new(move || {
        if std::mem::take(&mut once) {
            let r = RedactionRequest {
                checkpoint_ids: vec![id.clone()],
                ..Default::default()
            };
            let (plan, _) = svc.redact(&owner, &ws, r.clone(), None).unwrap();
            svc.redact(&owner, &ws, r, Some(&plan.token)).unwrap();
        }
    })));
    let h = v
        .svc
        .handoff_for(&v.owner, &v.ws, &c.id, None, Some((&s.id, "resume")));
    v.store.receipt_hook().set(None);
    assert!(!format!("{h:?}").contains("zebra"), "{h:?}");
    assert_eq!(receipts(&v), i64::from(h.is_ok()));
}

/// Command names of one transaction, and the receipts committed before it began.
type Groups = Vec<(Vec<&'static str>, i64)>;

/// The writer is held before its transaction; a receipt and then `act` are queued, in that order;
/// then the writer goes on. Returns what each transaction contained, with the number of receipts
/// that were already COMMITTED when it began.
fn grouped(
    v: &Vault,
    compile: impl FnOnce() -> Result<String, ServiceError> + Send,
    act: impl FnOnce() + Send,
) -> (Result<String, ServiceError>, Groups) {
    use std::sync::mpsc::channel;
    let (held, is_held) = channel();
    let (release, released) = channel::<()>();
    let groups = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (log, path) = (groups.clone(), v.dir.path().join("vault.db"));
    let mut first = true;
    v.store.group_hook().set(Some(Box::new(move |names| {
        let c = rusqlite::Connection::open(&path).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM context_receipts", [], |r| r.get(0))
            .unwrap();
        log.lock().unwrap().push((names.to_vec(), n));
        if std::mem::take(&mut first) {
            held.send(()).unwrap();
            released.recv().unwrap();
        }
    })));
    let queued = |n: usize| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while v.store.group_hook().queued() < n {
            if std::time::Instant::now() > until {
                // let the writer go before failing, so that no thread stays blocked
                let _ = release.send(());
                panic!("the command was never queued");
            }
            std::thread::yield_now();
        }
    };
    let out = std::thread::scope(|s| {
        let start = v.store.group_hook().queued();
        s.spawn(|| v.svc.create_project(&v.owner, &v.ws, "holds the writer"));
        is_held.recv().unwrap();
        let package = s.spawn(compile);
        queued(start + 2);
        s.spawn(act);
        queued(start + 3);
        release.send(()).unwrap();
        package.join().unwrap()
    });
    v.store.group_hook().set(None);
    let groups = groups.lock().unwrap().clone();
    (out, groups)
}

#[test]
fn nothing_shares_the_transaction_that_records_a_receipt() {
    use memory_core::abstention::KeepAll;
    use memory_core::{DenseOnly, FusionOptions, HybridCompile};
    for flow in ["lexical", "hybrid", "historical", "handoff"] {
        for how in ["grant", "policy", "session", "redaction"] {
            let v = Vault::new();
            let id = add(&v, "open", "lantern zebra-marker", true);
            v.index();
            let i = input(&v, &v.agent, None);
            let sid = i.session_id.clone();
            let own = input(&v, &v.owner, None).session_id;
            let (c, _) = v
                .svc
                .create_checkpoint(
                    &v.owner,
                    &v.ws,
                    &own,
                    memory_core::CheckpointInput {
                        trigger: memory_core::event::CheckpointTrigger::Manual,
                        privacy: Some(Privacy::Shareable),
                        body: memory_core::event::CheckpointBody {
                            task: "task".into(),
                            remaining: vec!["x".into()],
                            ..Default::default()
                        },
                    },
                )
                .unwrap();
            let plan = v
                .svc
                .redact(
                    &v.owner,
                    &v.ws,
                    RedactionRequest {
                        memory_ids: vec![id.clone()],
                        ..Default::default()
                    },
                    None,
                )
                .unwrap()
                .0;
            let compile = || match flow {
                "lexical" => v.svc.compile_context(&v.agent, &v.ws, i).map(|c| c.text),
                "historical" => as_of(&v, &v.agent, i).map(|c| c.text),
                "hybrid" => v
                    .svc
                    .compile_context_hybrid(
                        &v.agent,
                        &v.ws,
                        i,
                        &HybridCompile {
                            embedder: &v.query,
                            options: FusionOptions::default(),
                            dense_only: DenseOnly::Exclude,
                            qualification: &KeepAll,
                        },
                    )
                    .map(|c| c.text),
                _ => v
                    .svc
                    .handoff_for(&v.agent, &v.ws, &c.id, None, Some((&sid, "resume")))
                    .map(|h| h.text),
            };
            let act = || match how {
                "grant" => v
                    .svc
                    .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::default())
                    .map(drop)
                    .unwrap(),
                "policy" => v
                    .svc
                    .set_sharing(&v.owner, &v.ws, &id, Privacy::LocalOnly)
                    .map(drop)
                    .unwrap(),
                "session" => v
                    .svc
                    .reset_context(&v.agent, &v.ws, &sid)
                    .map(drop)
                    .unwrap(),
                _ => v
                    .svc
                    .redact(
                        &v.owner,
                        &v.ws,
                        RedactionRequest {
                            memory_ids: vec![id.clone()],
                            ..Default::default()
                        },
                        Some(&plan.token),
                    )
                    .map(drop)
                    .unwrap(),
            };
            let (out, groups) = grouped(&v, compile, act);
            out.unwrap_or_else(|e| panic!("{flow}/{how}: {e:?}"));
            let name = match how {
                "grant" => "set_grant",
                "policy" => "set_policy",
                "session" => "update_session",
                _ => "redact",
            };
            // order kept, and the receipt was durable before the withdrawing command began
            assert_eq!(
                groups,
                vec![
                    (vec!["create_project"], 0),
                    (vec!["save_receipt"], 0),
                    (vec![name], 1),
                ],
                "{flow}/{how}"
            );
        }
    }
}

#[test]
fn a_receipt_queued_after_a_withdrawal_is_refused_and_other_writes_still_share_a_transaction() {
    let v = Vault::new();
    add(&v, "open", "lantern zebra-marker", true);
    // the withdrawal is queued first: the receipt that follows sees it and records nothing
    let i = input(&v, &v.agent, None);
    let (out, groups) = {
        let v = &v;
        // `grouped` queues its first closure first
        let withdrawn = || {
            v.svc
                .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::default())
                .map(|()| String::new())
        };
        let late = std::sync::Mutex::new(None);
        let (r, g) = grouped(v, withdrawn, || {
            *late.lock().unwrap() = Some(v.svc.compile_context(&v.agent, &v.ws, i).map(|c| c.text));
        });
        r.unwrap();
        (late.into_inner().unwrap().unwrap(), g)
    };
    assert!(out.is_err());
    assert_eq!(groups[1].0, ["set_grant"]);
    assert_eq!(groups[2].0, ["save_receipt"]);
    assert_eq!(receipts(&v), 0);
    // two ordinary writes are still one group
    let (r, groups) = grouped(
        &v,
        || {
            v.svc
                .set_grant(&v.owner, &v.ws, &v.agent.id, Grant::default())
                .map(|()| String::new())
        },
        || {
            v.svc.create_project(&v.owner, &v.ws, "second").unwrap();
        },
    );
    r.unwrap();
    assert_eq!(groups[1].0, ["set_grant", "create_project"]);
}
