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
use std::sync::atomic::{AtomicUsize, Ordering};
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

/// Fixtures alive in this test binary right now: the tests run in parallel on one disk, and a
/// stalled commit is only interpretable next to how many others were building a vault.
static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One fixture builds and queries at a time. Diagnostic run 4 (docs/reports/M5-WRITER-RELIABILITY.md)
/// showed that the same 810 fixture writes take about 7 s alone and about 70 s when several
/// fixtures share the Windows runner's disk, with occasional 10 s acknowledgement stalls. This is a
/// mitigation of the TEST's contention, not an explanation of the stall and not a statement about
/// a single production vault; the finding stays open. The test binary is no slower overall (the
/// serial and the parallel run both take 60 to 110 s).
/// Re-entrant for the test that already holds it: (thread of the holder, vaults it holds).
static GATE: (
    std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    std::sync::Condvar,
) = (std::sync::Mutex::new((None, 0)), std::sync::Condvar::new());

fn enter_gate() {
    let me = std::thread::current().id();
    let mut g = GATE.0.lock().unwrap_or_else(|e| e.into_inner());
    while g.1 > 0 && g.0 != Some(me) {
        g = GATE.1.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    *g = (Some(me), g.1 + 1);
}

fn leave_gate() {
    let mut g = GATE.0.lock().unwrap_or_else(|e| e.into_inner());
    g.1 = g.1.saturating_sub(1);
    if g.1 == 0 {
        g.0 = None;
        GATE.1.notify_all();
    }
}

struct Vault {
    /// Latency of every fixture write so far (step, seconds): evidence for the intermittent
    /// Windows commit stall (open finding, no cause established; see M5-WRITER-RELIABILITY.md).
    latency: std::sync::Mutex<Vec<(&'static str, f64)>>,
    started: std::time::Instant,
    store: Arc<SqliteStore>,
    _dir: TempDir,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    other_ws: String,
    project: String,
    elsewhere: String,
}

impl Drop for Vault {
    fn drop(&mut self) {
        leave_gate();
        ACTIVE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Vault {
    /// Runs one fixture write, records its latency, and on failure names what the evidence says.
    fn timed<T, E: std::fmt::Debug>(
        &self,
        step: &'static str,
        f: impl FnOnce() -> Result<T, E>,
    ) -> T {
        let t = std::time::Instant::now();
        let r = f();
        let took = t.elapsed().as_secs_f64();
        let mut l = self.latency.lock().unwrap_or_else(|e| e.into_inner());
        l.push((step, took));
        // diagnostic run 4: observation only (open Windows finding): every slow write and a size
        // sample every 100 writes, to see whether stalls follow the write ordinal or file sizes
        if took > 0.5 || l.len().is_multiple_of(100) {
            eprintln!(
                "DIAG write #{} step={step} took={took:.3}s age={:.1}s active={} files={}",
                l.len(),
                self.started.elapsed().as_secs_f64(),
                ACTIVE.load(std::sync::atomic::Ordering::SeqCst),
                self.file_sizes()
            );
        }
        match r {
            Ok(v) => v,
            Err(e) => {
                let mut sorted: Vec<f64> = l[..l.len() - 1].iter().map(|x| x.1).collect();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let q = |p: f64| {
                    sorted
                        .get(((sorted.len() as f64 - 1.0) * p).round().max(0.0) as usize)
                        .copied()
                        .unwrap_or(0.0)
                };
                panic!(
                    "{e:?}: fixture: {step}: {:?} | evidence: failed after {took:.3}s as write #{}, vault age {:.1}s, earlier writes p50 {:.4}s p99 {:.4}s max {:.4}s, fixtures active in this binary: {}, cpus: {:?}",
                    self.store.last_timeout(),
                    l.len(),
                    self.started.elapsed().as_secs_f64(),
                    q(0.5),
                    q(0.99),
                    q(1.0),
                    ACTIVE.load(std::sync::atomic::Ordering::SeqCst),
                    std::thread::available_parallelism().map(|n| n.get()),
                )
            }
        }
    }

    /// Sizes of the database files of this vault (diagnostic only).
    fn file_sizes(&self) -> String {
        let mut out = Vec::new();
        let mut stack = vec![(self._dir.path().to_path_buf(), 0)];
        while let Some((d, depth)) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if depth < 2 {
                        stack.push((p, depth + 1));
                    }
                } else if let (Some(n), Ok(m)) =
                    (p.file_name().and_then(|n| n.to_str()), e.metadata())
                    && (n.contains(".db") || n.contains("wal") || n.contains("shm"))
                {
                    out.push(format!("{n}={}", m.len()));
                }
            }
        }
        out.sort();
        out.join(",")
    }

    fn new(expansion: &str) -> Vault {
        enter_gate();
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
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config().unwrap(),
        );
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
        ACTIVE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Vault {
            latency: std::sync::Mutex::new(Vec::new()),
            started: std::time::Instant::now(),
            store,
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
        // the messages name the failing step: a bare `Timeout` was the only evidence of the
        // intermittent Windows CI failure (see docs/reports/M5-D-EXACT-DENSE-RETRIEVAL.md)
        // a `Timeout` has three origins: the store says which one, and what the writer was doing
        let id = self
            .timed("create_memory", || {
                self.svc.create_memory(&self.owner, ws, new, None)
            })
            .value
            .id;
        if share {
            self.timed("set_sharing", || {
                self.svc
                    .set_sharing(&self.owner, ws, &id, Privacy::Shareable)
            });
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
        self.timed("add_relation", || {
            self.svc.add_relation(&self.owner, &self.ws, input, None)
        });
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

/// Many delivered records whose dependants await review.
fn bases(share_dependants: bool) -> Vault {
    let v = Vault::new("off");
    for i in 0..12 {
        let base = v.add(&format!("base {i:02}"), "lantern plinth");
        let dependant = v.add_to(
            &v.ws,
            record(&format!("dependant {i:02}"), "unrelated words"),
            share_dependants,
        );
        v.relate(RelationKind::DependsOn, &dependant, &base);
        v.revise(&base, "lantern plinth revised");
    }
    v
}

impl Vault {
    fn package(&self, budget: usize) -> memory_core::Compiled {
        let session = self
            .svc
            .create_session(&self.agent, &self.ws, None, "eval")
            .unwrap()
            .id;
        let input = CompileInput {
            session_id: session,
            query: Some("lantern".into()),
            project_id: None,
            profile: Profile::Task,
            budget_tokens: Some(budget),
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        self.svc
            .compile_context(&self.agent, &self.ws, input)
            .unwrap()
    }
}

#[test]
fn review_warnings_have_their_own_allowance_and_never_change_the_selection() {
    // without the permission the dependants cause no warning at all; with it they do
    let hidden = bases(false);
    let warned = bases(true);
    let mut shortened = 0;
    for budget in [150, 250, 400, 600, 900, 2000, 8000] {
        let (a, b) = (hidden.package(budget), warned.package(budget));
        let titles = |v: &Vault, c: &memory_core::Compiled| -> Vec<String> {
            c.receipt
                .items
                .iter()
                .map(|i| v.title(&i.memory_id))
                .collect()
        };
        assert_eq!(titles(&hidden, &a), titles(&warned, &b), "budget {budget}");
        assert!(!a.text.contains("REVIEW"), "{}", a.text);
        assert!(
            b.text.len() <= budget * 4,
            "budget {budget}: {}",
            b.text.len()
        );
        assert!(b.receipt.estimated_tokens <= budget);
        // every affected entry is marked: its own line, a name in the closing line, or counted
        let own = b.text.matches("- REVIEW mem_").count();
        let items = b.receipt.items.len();
        assert!(b.receipt.items.iter().all(|i| i.review.is_some()));
        if own < items {
            shortened += 1;
            assert!(
                b.text.contains(&format!(
                    "- REVIEW INCOMPLETE: warnings for {} entries",
                    items - own
                )),
                "budget {budget}: {}",
                b.text
            );
            assert!(!b.receipt.complete);
        }
        let replay = warned
            .svc
            .replay_context(&warned.agent, &warned.ws, &b.receipt.id)
            .unwrap();
        assert_eq!(
            replay.fidelity, "exact",
            "budget {budget}: {:?}",
            replay.reasons
        );
        assert_eq!(replay.text, b.text);
    }
    assert!(shortened > 0, "the allowance was never exhausted");
    // unauthorized dependants are named nowhere
    let c = hidden.package(2000);
    assert!(!c.text.contains("dependants") && !c.text.contains("REVIEW"));
}

/// Pinned records that cannot be delivered, newer and more than the pinned limit, take no place
/// of a pinned record that can.
#[test]
fn eligibility_precedes_the_pinned_limit() {
    let v = Vault::new("off");
    let pinned = |title: &str| NewMemory {
        pinned: Some(true),
        ..record(title, "kept")
    };
    v.add_to(&v.ws, pinned("pinned eligible"), true);
    let superseder = v.add("helper superseder", "replacement text");
    for i in 0..405 {
        let id = v.add_to(&v.ws, pinned(&format!("pinned old {i}")), true);
        v.relate(RelationKind::Supersedes, &superseder, &id);
    }
    for p in [&v.owner, &v.agent] {
        let got = v.compile(p, Profile::Task, None);
        assert_eq!(got.0, ["pinned eligible"]);
        assert!(!got.1, "undeliverable pinned records make it incomplete");
    }
}

/// The policy moves between reading it and reading the records, exactly and repeatably.
#[test]
fn a_policy_change_during_a_request_is_retried_and_then_refused() {
    let v = Arc::new(Vault::new("off"));
    v.add("shared", "lantern");
    v.add_to(&v.ws, record("trusted only", "lantern"), false);
    let id = v.search(&v.owner, None);
    assert_eq!(id.len(), 2);
    let trusted_only = v
        .svc
        .search(&v.owner, &v.ws, "trusted", None, None, None)
        .unwrap()
        .items[0]
        .record
        .id
        .clone();
    v.svc
        .set_sharing(&v.owner, &v.ws, &trusted_only, Privacy::TrustedAgents)
        .unwrap();

    // `flips` times the provider changes trust just before the records are read
    let calls = Arc::new(AtomicUsize::new(0));
    let arm = |flips: usize| {
        calls.store(0, Ordering::SeqCst);
        let (inner, calls) = (v.clone(), calls.clone());
        v.store.read_hook().set(Some(Box::new(move || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            if n < flips {
                let trust = if n % 2 == 0 { "trusted" } else { "external" };
                inner
                    .svc
                    .set_provider(&inner.owner, &inner.ws, "external", trust)
                    .unwrap();
            }
        })));
    };
    let reset = || {
        v.store.read_hook().set(None);
        v.svc
            .set_provider(&v.owner, &v.ws, "external", "external")
            .unwrap();
    };

    // recall: one change is retried and answered under the new policy
    arm(1);
    assert_eq!(v.search(&v.agent, None).len(), 2);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    reset();
    // a change before every read: refused after three attempts, nothing returned
    arm(usize::MAX);
    let refused = v
        .svc
        .search(&v.agent, &v.ws, QUERY, None, None, None)
        .unwrap_err();
    assert!(
        format!("{refused:?}").contains("POLICY_CHANGING"),
        "{refused:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    reset();

    // compilation: the same
    arm(1);
    let got = v.compile(&v.agent, Profile::Task, None);
    assert_eq!(got.0.len(), 2, "{:?}", got.0);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    reset();
    arm(usize::MAX);
    let session = v
        .svc
        .create_session(&v.agent, &v.ws, None, "eval")
        .unwrap()
        .id;
    let input = CompileInput {
        session_id: session,
        query: Some(QUERY.into()),
        project_id: None,
        profile: Profile::Task,
        budget_tokens: Some(800),
        max_bytes: None,
        destination: None,
        include_historical: false,
        base_context_id: None,
    };
    let refused = v.svc.compile_context(&v.agent, &v.ws, input).unwrap_err();
    assert!(
        format!("{refused:?}").contains("POLICY_CHANGING"),
        "{refused:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    v.store.read_hook().set(None);
}
