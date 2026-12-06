//! ADR-0041: records a request may not receive change nothing about what it does receive: not a
//! score, not the order, not which candidates are chosen, not what the query fallback decides.
//! Every comparison is between a vault with and a vault without such records, with more of them
//! matching than any candidate limit. SYNTHETIC text only.

use memory_core::context::Profile;
use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{
    CompileInput, Limits, MemoryPatch, MemoryService, NewMemory, Proposal, RelationInput,
};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use tempfile::TempDir;

/// More than every candidate and page limit (30, 60, 50).
const NOISE: usize = 70;
/// "harbour" occurs only as a longer form in eligible records: the fallback must act the same.
const QUERY: &str = "lantern harbour";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Reason {
    OtherWorkspace,
    OtherProject,
    Archived,
    Redacted,
    Superseded,
    Disputed,
    Stale,
    LocalOnly,
    UnavailableSupport,
}

struct Vault {
    _dir: TempDir,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    other_ws: String,
    project: String,
    elsewhere: String,
}

impl Vault {
    fn new(expansion: &str) -> Vault {
        let mut cfg = VaultConfig::default();
        cfg.search.expansion = expansion.into();
        let dir = TempDir::new().unwrap();
        let options = InitOptions {
            config: cfg.clone(),
            ..Default::default()
        };
        let init = init_vault(dir.path(), &options).unwrap();
        let store =
            Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
        let svc = MemoryService::new(store, Limits::default(), cfg.search_config().unwrap());
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
        let other_ws = svc.create_workspace(&owner, "synthetic-other").unwrap().id;
        let project = svc.create_project(&owner, &ws, "here").unwrap().id;
        let elsewhere = svc.create_project(&owner, &ws, "elsewhere").unwrap().id;
        let made = svc
            .create_principal(&owner, "external", PrincipalKind::Agent, false)
            .unwrap();
        let grant = Grant {
            read: true,
            write: true,
            verify: false,
            admin: false,
        };
        svc.set_grant(&owner, &ws, &made.principal.id, grant)
            .unwrap();
        svc.set_provider(&owner, &ws, "external", "external")
            .unwrap();
        svc.set_binding(&owner, &ws, &made.principal.id, "external")
            .unwrap();
        let agent = svc.authenticate(&made.token).unwrap();
        Vault {
            _dir: dir,
            svc,
            owner,
            agent,
            ws,
            other_ws,
            project,
            elsewhere,
        }
    }

    fn add_to(&self, ws: &str, new: NewMemory, share: bool) -> String {
        let id = self
            .svc
            .create_memory(&self.owner, ws, new, None)
            .unwrap()
            .value
            .id;
        if share {
            self.svc
                .set_sharing(&self.owner, ws, &id, Privacy::Shareable)
                .unwrap();
        }
        id
    }

    fn add(&self, title: &str, content: &str) -> String {
        self.add_to(&self.ws, record(title, content), true)
    }

    fn relate(&self, kind: RelationKind, src: &str, dst: &str) {
        let input = RelationInput {
            kind,
            src: src.into(),
            dst: dst.into(),
            track: memory_core::Track::Revision,
        };
        self.svc
            .add_relation(&self.owner, &self.ws, input, None)
            .unwrap();
    }

    fn revision(&self, id: &str) -> u64 {
        self.svc.get_memory(&self.owner, &self.ws, id).unwrap().rev
    }

    fn archive(&self, id: &str) {
        let rev = self.revision(id);
        self.svc
            .archive_memory(&self.owner, &self.ws, id, rev, None, None)
            .unwrap();
    }

    fn revise(&self, id: &str, content: &str) {
        let mut patch = MemoryPatch {
            expected_revision: self.revision(id),
            content: Some(content.into()),
            ..Default::default()
        };
        let proposal = Proposal::Update(patch.clone());
        let impact = self
            .svc
            .impact(&self.owner, &self.ws, id, proposal)
            .unwrap();
        patch.impact_token = Some(impact.state_token);
        self.svc
            .update_memory(&self.owner, &self.ws, id, patch, None)
            .unwrap();
    }

    fn redact(&self, ids: Vec<String>) {
        let request = RedactionRequest {
            memory_ids: ids,
            ..Default::default()
        };
        let (plan, _) = self
            .svc
            .redact(&self.owner, &self.ws, request.clone(), None)
            .unwrap();
        self.svc
            .redact(&self.owner, &self.ws, request, Some(&plan.token))
            .unwrap();
    }

    fn title(&self, id: &str) -> String {
        self.svc
            .get_memory(&self.owner, &self.ws, id)
            .unwrap()
            .body
            .title
    }

    fn search(&self, p: &Principal, project: Option<&str>) -> Vec<(String, u64)> {
        let page = self
            .svc
            .search(p, &self.ws, QUERY, project, Some(50), None)
            .unwrap();
        page.items
            .iter()
            .map(|h| (h.record.body.title.clone(), h.score.to_bits()))
            .collect()
    }

    /// Delivered titles in order, completeness, and the receipt as text.
    fn compile(
        &self,
        p: &Principal,
        profile: Profile,
        project: Option<&str>,
    ) -> (Vec<String>, bool, String) {
        let session = self
            .svc
            .create_session(p, &self.ws, project, "eval")
            .unwrap()
            .id;
        let input = CompileInput {
            session_id: session,
            query: (profile != Profile::Preferences).then(|| QUERY.into()),
            project_id: project.map(String::from),
            profile,
            budget_tokens: Some(2000),
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        let c = self.svc.compile_context(p, &self.ws, input).unwrap();
        let titles = c
            .receipt
            .items
            .iter()
            .map(|i| self.title(&i.memory_id))
            .collect();
        (
            titles,
            c.receipt.complete,
            format!("{:?}\n{}", c.receipt, c.text),
        )
    }

    /// The records every caller may receive, and the non-matching helpers noise attaches to.
    /// Identical in every vault, so that only the noise differs.
    fn eligible(&self, in_project: bool) -> Helpers {
        let project = in_project.then(|| self.project.clone());
        let put = |title: &str, content: &str| {
            let new = NewMemory {
                project_id: project.clone(),
                ..record(title, content)
            };
            self.add_to(&self.ws, new, true)
        };
        put("a short", "lantern");
        put(
            "b long",
            "the lantern is stored in the long cupboard beside many other unrelated things",
        );
        put("c twin", "lantern oil is kept dry");
        put("d twin", "lantern oil is kept dry");
        put("e lantern title", "wick and glass");
        put("f longer form", "boats wait in the harbours");
        let support = put("g support", "plain facts about the cupboard");
        let leaning = put("h leaning", "lantern repairs rest on the cupboard");
        self.relate(RelationKind::DependsOn, &leaning, &support);

        let superseder = put("helper superseder", "replacement text");
        let base = put("helper base", "plinth first version");
        let gone = put("helper archived base", "removed plinth");
        let private = self.add_to(
            &self.ws,
            NewMemory {
                project_id: project.clone(),
                ..record("helper private base", "private plinth")
            },
            false,
        );
        Helpers {
            superseder,
            base,
            gone,
            private,
        }
    }

    fn add_noise(&self, reason: Reason, h: &Helpers, in_project: bool) -> Vec<String> {
        let project = in_project.then(|| self.project.clone());
        let ids: Vec<String> = (0..NOISE)
            .map(|i| {
                let mut new = record(
                    &format!("noise lantern {i}"),
                    &format!("lantern lantern harbour {i}"),
                );
                new.project_id = project.clone();
                match reason {
                    Reason::OtherWorkspace => {
                        new.project_id = None;
                        self.add_to(&self.other_ws, new, false)
                    }
                    Reason::OtherProject => {
                        new.project_id = Some(self.elsewhere.clone());
                        self.add_to(&self.ws, new, true)
                    }
                    Reason::LocalOnly => self.add_to(&self.ws, new, false),
                    _ => self.add_to(&self.ws, new, true),
                }
            })
            .collect();
        match reason {
            Reason::Archived => ids.iter().for_each(|id| self.archive(id)),
            Reason::Redacted => self.redact(ids.clone()),
            Reason::Superseded => ids
                .iter()
                .for_each(|id| self.relate(RelationKind::Supersedes, &h.superseder, id)),
            Reason::Disputed => ids
                .chunks(2)
                .for_each(|c| self.relate(RelationKind::Contradicts, &c[0], &c[1])),
            Reason::Stale => {
                for id in &ids {
                    self.relate(RelationKind::DependsOn, id, &h.base);
                }
            }
            Reason::UnavailableSupport => {
                for id in &ids {
                    self.relate(RelationKind::DependsOn, id, &h.private);
                }
            }
            Reason::OtherWorkspace | Reason::OtherProject | Reason::LocalOnly => {}
        }
        ids
    }
}

struct Helpers {
    superseder: String,
    base: String,
    gone: String,
    private: String,
}

fn record(title: &str, content: &str) -> NewMemory {
    NewMemory {
        title: title.into(),
        content: content.into(),
        ..Default::default()
    }
}

/// A vault with the eligible records and, if asked, the noise.
fn build(expansion: &str, reason: Reason, noisy: bool, in_project: bool) -> (Vault, Vec<String>) {
    let v = Vault::new(expansion);
    let h = v.eligible(in_project);
    let noise = if noisy {
        v.add_noise(reason, &h, in_project)
    } else {
        Vec::new()
    };
    // after the relations exist: the revision makes dependants stale, the archive is harmless
    v.revise(&h.base, "plinth second version");
    v.archive(&h.gone);
    (v, noise)
}

fn assert_no_interference(reason: Reason, expansion: &str) {
    // project-scoped recall is the only recall that excludes another project's records
    let in_project = reason == Reason::OtherProject;
    let (clean, _) = build(expansion, reason, false, in_project);
    let (noisy, noise) = build(expansion, reason, true, in_project);
    let label = format!("{reason:?}/{expansion}");

    if reason == Reason::Stale {
        let state = noisy
            .svc
            .search_filtered(
                &noisy.owner,
                &noisy.ws,
                "lantern",
                None,
                memory_core::validity::ValidityFilter::Only(
                    memory_core::validity::Validity::NeedsReview,
                ),
                Some(5),
                None,
            )
            .unwrap();
        assert!(!state.items.is_empty(), "{label}: the noise is not stale");
    }

    // which callers may not receive the noise
    let owner_excluded = !matches!(reason, Reason::LocalOnly | Reason::UnavailableSupport);
    for is_owner in [true, false] {
        if is_owner && !owner_excluded {
            continue;
        }
        let who = |v: &Vault| {
            if is_owner {
                v.owner.clone()
            } else {
                v.agent.clone()
            }
        };
        let project = |v: &Vault| in_project.then(|| v.project.clone());
        // recall does not require supports, so a record with an unavailable one is recallable
        if reason != Reason::UnavailableSupport {
            let want = clean.search(&who(&clean), project(&clean).as_deref());
            let got = noisy.search(&who(&noisy), project(&noisy).as_deref());
            assert!(want.len() >= 5, "{label}: {want:?}");
            assert_eq!(got, want, "{label} owner={is_owner}: recall");
        }
        for profile in [Profile::Task, Profile::Detailed] {
            let want = clean.compile(&who(&clean), profile, project(&clean).as_deref());
            let got = noisy.compile(&who(&noisy), profile, project(&noisy).as_deref());
            assert!(want.0.len() >= 5, "{label} {profile:?}: {:?}", want.0);
            assert_eq!(got.0, want.0, "{label} {profile:?} owner={is_owner}");
            // permitted records that are merely not current may be reported as exclusions;
            // records the caller may not know about must leave no trace at all
            if matches!(
                reason,
                Reason::OtherWorkspace
                    | Reason::OtherProject
                    | Reason::LocalOnly
                    | Reason::Archived
                    | Reason::Redacted
            ) {
                assert_eq!(got.1, want.1, "{label} {profile:?}: completeness");
                assert!(
                    noise.iter().all(|id| !got.2.contains(id)),
                    "{label} {profile:?}: an ineligible record appears in the receipt"
                );
            }
        }
    }
}

macro_rules! isolation {
    ($($name:ident: $reason:ident),* $(,)?) => {$(
        #[test]
        fn $name() {
            for expansion in ["off", "hybrid", "fallback"] {
                assert_no_interference(Reason::$reason, expansion);
            }
        }
    )*};
}

isolation!(
    another_workspace_does_not_interfere: OtherWorkspace,
    another_project_does_not_interfere: OtherProject,
    archived_records_do_not_interfere: Archived,
    redacted_records_do_not_interfere: Redacted,
    superseded_records_do_not_interfere: Superseded,
    disputed_records_do_not_interfere: Disputed,
    stale_records_do_not_interfere: Stale,
    records_the_destination_may_not_receive_do_not_interfere: LocalOnly,
    records_with_unavailable_support_do_not_interfere: UnavailableSupport,
);

#[test]
fn equal_scores_are_ordered_by_newest_revision() {
    let v = Vault::new("off");
    v.eligible(false);
    let twins = |v: &Vault| -> Vec<String> {
        v.search(&v.owner, None)
            .into_iter()
            .map(|x| x.0)
            .filter(|t| t.ends_with("twin"))
            .collect()
    };
    assert_eq!(twins(&v), ["d twin", "c twin"]);
    let compiled = v.compile(&v.owner, Profile::Task, None).0;
    let at = |t: &str| compiled.iter().position(|x| x == t).unwrap();
    assert!(at("d twin") < at("c twin"), "{compiled:?}");
}

#[test]
fn records_the_caller_may_not_receive_do_not_use_up_a_kind_limit() {
    let v = Vault::new("off");
    let preference = |title: &str, share: bool| {
        let new = NewMemory {
            kind: Some(MemoryKind::Preference),
            ..record(title, "prefers short answers")
        };
        v.add_to(&v.ws, new, share)
    };
    preference("shared preference", true);
    for i in 0..NOISE {
        preference(&format!("private preference {i}"), false);
    }
    let got = v.compile(&v.agent, Profile::Preferences, None);
    assert_eq!(got.0, ["shared preference"]);
}

#[test]
fn a_label_change_takes_effect_with_the_next_request() {
    let v = Vault::new("off");
    let id = v.add("changing", "lantern");
    assert_eq!(v.search(&v.agent, None).len(), 1);
    v.svc
        .set_sharing(&v.owner, &v.ws, &id, Privacy::LocalOnly)
        .unwrap();
    assert!(v.search(&v.agent, None).is_empty());
    assert!(v.compile(&v.agent, Profile::Task, None).0.is_empty());
    assert_eq!(v.search(&v.owner, None).len(), 1);
}

/// A delivered record warns about its dependants that await review (ADR-0022), and that warning
/// uses token budget. Only dependants the recipient may be told about count. This is the one way a
/// record that is not delivered still affects a package: with a tight budget the lowest-ranked
/// item can drop out. Ranking is unaffected.
#[test]
fn a_review_notice_comes_only_from_dependants_the_recipient_may_know() {
    let build = |share_dependant: bool| {
        let v = Vault::new("off");
        let base = v.add("base", "lantern plinth");
        v.add("other", "lantern");
        let dependant = v.add_to(
            &v.ws,
            record("dependant", "unrelated words"),
            share_dependant,
        );
        v.relate(RelationKind::DependsOn, &dependant, &base);
        v.revise(&base, "lantern plinth revised");
        v.compile(&v.agent, Profile::Task, None)
    };
    let hidden = build(false);
    let permitted = build(true);
    assert_eq!(hidden.0, permitted.0, "same records, same order");
    assert!(!hidden.2.contains("- REVIEW "), "{}", hidden.2);
    assert!(permitted.2.contains("- REVIEW "), "{}", permitted.2);
}
