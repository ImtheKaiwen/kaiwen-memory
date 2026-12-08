//! M5-E: context compilation after the optimization behaves as before it.
//!
//! `data/m5e_compile_reference.txt` is the transcript of the scenario below as produced by the
//! code BEFORE the optimization (`main` at e0ea26a). The current code must reproduce it, both when
//! SQLite decides eligibility and when the materialized snapshot does. It covers pinned, kind and
//! dependency selection, typed refusals, policy revocation, receipts, replay and deltas.
//! Identifiers are replaced by names; lists whose order follows random identifiers are sorted.
//! SYNTHETIC text only.

use memory_core::context::{DeliveryState, Profile};
use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{
    CompileInput, Compiled, Limits, MemoryPatch, MemoryService, NewMemory, RelationInput,
    ServiceError,
};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

struct Run {
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    ids: Vec<String>,
    sessions: [String; 2],
    out: String,
    _dir: TempDir,
}

impl Run {
    fn new(snapshot: bool) -> Run {
        let cfg = VaultConfig::default();
        let dir = TempDir::new().unwrap();
        let init = init_vault(
            dir.path(),
            &InitOptions {
                config: cfg.clone(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut options = StoreOptions::new(dir.path(), &cfg).unwrap();
        options.eligibility = snapshot;
        options.eligibility_min_records = 0;
        let store = Arc::new(SqliteStore::open(options).unwrap());
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config().unwrap(),
        );
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
        let made = svc
            .create_principal(&owner, "agent", PrincipalKind::Agent, false)
            .unwrap();
        let grant = Grant {
            read: true,
            write: true,
            verify: false,
            admin: false,
        };
        svc.set_grant(&owner, &ws, &made.principal.id, grant)
            .unwrap();
        svc.set_provider(&owner, &ws, "cloud", "external").unwrap();
        svc.set_binding(&owner, &ws, &made.principal.id, "cloud")
            .unwrap();
        let agent = svc.authenticate(&made.token).unwrap();

        let mut ids = Vec::new();
        // more withheld pinned records than are ever listed, and every kind that is listed
        for i in 0..90 {
            let kind = [
                MemoryKind::Note,
                MemoryKind::Preference,
                MemoryKind::Decision,
                MemoryKind::Observation,
            ][i % 4];
            let new = NewMemory {
                title: format!("record {i}"),
                content: format!(
                    "{} text {i}",
                    if i % 3 == 0 { "lantern" } else { "harbour" }
                ),
                kind: Some(kind),
                pinned: Some(i % 11 == 0 || (i > 20 && i % 2 == 1)),
                ..NewMemory::default()
            };
            let id = svc.create_memory(&owner, &ws, new, None).unwrap().value.id;
            // pinned records 0 and 11 are shared; the many later ones are local only
            if i % 2 == 0 || i == 11 {
                svc.set_sharing(&owner, &ws, &id, Privacy::Shareable)
                    .unwrap();
            }
            ids.push(id);
        }
        // one record resting on a local one, one chain of shared ones
        for (src, dst) in [(2, 5), (4, 6), (6, 8)] {
            let input = RelationInput {
                kind: RelationKind::DependsOn,
                src: ids[src].clone(),
                dst: ids[dst].clone(),
                track: memory_core::Track::Revision,
            };
            svc.add_relation(&owner, &ws, input, None).unwrap();
        }
        let sessions = [&owner, &agent].map(|p| {
            svc.create_session(p, &ws, None, "synthetic-client")
                .unwrap()
                .id
        });
        let run = Run {
            store,
            svc,
            owner,
            agent,
            ws,
            ids,
            sessions,
            out: String::new(),
            _dir: dir,
        };
        for i in [10, 22] {
            run.archive(i);
        }
        run
    }

    fn rev(&self, i: usize) -> u64 {
        self.svc
            .get_memory(&self.owner, &self.ws, &self.ids[i])
            .unwrap()
            .rev
    }

    fn archive(&self, i: usize) {
        let rev = self.rev(i);
        self.svc
            .archive_memory(&self.owner, &self.ws, &self.ids[i], rev, None, None)
            .unwrap();
    }

    fn patch(&self, i: usize, content: Option<&str>, pinned: Option<bool>) {
        let patch = MemoryPatch {
            expected_revision: self.rev(i),
            content: content.map(str::to_string),
            pinned,
            ..MemoryPatch::default()
        };
        self.svc
            .update_memory(&self.owner, &self.ws, &self.ids[i], patch, None)
            .unwrap();
    }

    fn who(&self, w: usize) -> &Principal {
        [&self.owner, &self.agent][w]
    }

    fn compile(
        &self,
        w: usize,
        profile: Profile,
        budget: usize,
        base: Option<&str>,
    ) -> Result<Compiled, ServiceError> {
        let input = CompileInput {
            session_id: self.sessions[w].clone(),
            query: matches!(profile, Profile::Task | Profile::Detailed)
                .then(|| "lantern harbour".to_string()),
            project_id: None,
            profile,
            budget_tokens: Some(budget as _),
            max_bytes: None,
            destination: None,
            include_historical: profile == Profile::Detailed,
            base_context_id: base.map(str::to_string),
        };
        self.svc.compile_context(self.who(w), &self.ws, input)
    }

    /// Let the snapshot catch up with the last change, so the next request can be answered by it.
    fn settle(&self) {
        let _ = self.compile(1, Profile::Task, 4000, None);
        assert!(self.store.wait_eligibility_idle(Duration::from_secs(30)));
    }

    /// Replace record identifiers by names (identifiers have one length).
    fn names(&self, mut text: String) -> String {
        for (i, id) in self.ids.iter().enumerate() {
            text = text.replace(id, &format!("<r{i}>"));
        }
        text
    }

    /// A list whose order follows random identifiers, ordered by name instead.
    fn sorted<T: std::fmt::Debug>(&self, list: &[T]) -> Vec<String> {
        let mut out: Vec<String> = list.iter().map(|x| self.names(format!("{x:?}"))).collect();
        out.sort();
        out
    }

    fn note(&mut self, title: &str, body: String) {
        let text = self.names(body);
        self.out.push_str(&format!(
            "=== {title}
{}
",
            anonymous(&text)
        ));
    }

    fn package(&self, c: &Compiled) -> String {
        let r = &c.receipt;
        let items: Vec<String> = r.items.iter().map(|i| format!("{i:?}")).collect();
        let excluded = self.sorted(&r.exclusions);
        let delta = r.delta.as_ref().map(|d| {
            [
                self.sorted(&d.added),
                self.sorted(&d.updated),
                self.sorted(&d.invalidated),
                self.sorted(&d.no_longer_selected),
                self.sorted(&d.changed_dependencies),
            ]
        });
        format!(
            "kind {:?} fallback {:?} complete {} tokens {} bytes {} destination {:?} policy_rev {} head {}\ndelta {:?}\nitems\n{}\nexclusions\n{}\ntext\n{}",
            r.kind,
            r.fallback_reason,
            r.complete,
            r.estimated_tokens,
            r.bytes,
            r.destination,
            r.policy_revision,
            r.head_seq,
            delta,
            items.join("\n"),
            excluded.join("\n"),
            c.text
        )
    }

    /// Compile and record. A refusal must be the expected, typed one: anything else fails here.
    fn record(
        &mut self,
        title: &str,
        w: usize,
        profile: Profile,
        budget: usize,
        base: Option<&str>,
    ) -> Option<String> {
        match self.compile(w, profile, budget, base) {
            Ok(c) => {
                let body = self.package(&c);
                // names of earlier compilations differ per run
                self.note(title, body);
                Some(c.receipt.id)
            }
            Err(ServiceError::Blocked {
                code: code @ "CONTEXT_BUDGET_INSUFFICIENT",
                items,
                ..
            }) => {
                self.note(title, format!("refused {code} {items:?}"));
                None
            }
            Err(other) => panic!("{title}: unexpected {other:?}"),
        }
    }

    fn deliver(&self, w: usize, id: &str) {
        for to in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
            self.svc
                .report_delivery(self.who(w), &self.ws, id, to)
                .unwrap();
        }
    }

    fn look_back(&mut self, title: &str, w: usize, id: &str) {
        let view = self.svc.inspect_receipt(self.who(w), &self.ws, id).unwrap();
        let r = &view.receipt;
        let items: Vec<String> = r.items.iter().map(|i| format!("{i:?}")).collect();
        let excluded = self.sorted(&r.exclusions);
        let inspected = format!(
            "complete {} redacted {:?}\n{}\n{}",
            r.complete,
            view.redacted,
            items.join("\n"),
            excluded.join("\n")
        );
        self.note(&format!("{title}: inspect"), inspected);
        let replay = self.svc.replay_context(self.who(w), &self.ws, id).unwrap();
        let invalid = self.sorted(&replay.now_invalid);
        let replayed = format!(
            "{} {:?} {invalid:?}\n{}",
            replay.fidelity, replay.reasons, replay.text
        );
        self.note(&format!("{title}: replay"), replayed);
    }

    fn scenario(mut self) -> (String, u64) {
        let profiles = [
            Profile::Bootstrap,
            Profile::Preferences,
            Profile::Project,
            Profile::Task,
            Profile::Detailed,
        ];
        self.settle();
        for w in 0..2 {
            for p in profiles {
                self.record(&format!("{w} {p:?}"), w, p, 8000, None);
            }
            self.record(&format!("{w} tiny budget"), w, Profile::Task, 128, None);
        }
        // the agent receives one package, then changes arrive
        let first = self
            .record("base", 1, Profile::Task, 8000, None)
            .expect("base");
        self.deliver(1, &first);
        self.patch(4, Some("lantern revised"), None);
        self.patch(8, Some("harbour support changed"), None);
        self.patch(11, None, Some(false));
        self.settle();
        let second = self
            .record("delta after edits", 1, Profile::Task, 8000, Some(&first))
            .expect("delta");
        self.look_back("base after edits", 1, &first);
        self.deliver(1, &second);
        // revocation: one delivered record is no longer shared
        self.svc
            .set_sharing(&self.owner, &self.ws, &self.ids[0], Privacy::LocalOnly)
            .unwrap();
        self.settle();
        self.record(
            "delta after revocation",
            1,
            Profile::Task,
            8000,
            Some(&second),
        );
        self.look_back("second after revocation", 1, &second);
        self.archive(2);
        self.settle();
        self.record("agent after archive", 1, Profile::Bootstrap, 8000, None);
        let hits = self.store.eligibility_counters().hits;
        (self.out, hits)
    }
}

/// Replace every remaining `xxx_<32 hex>` identifier and every timestamp.
fn anonymous(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::new();
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let hex_run =
            b[i] == b'_' && b.len() > i + 32 && b[i + 1..i + 33].iter().all(u8::is_ascii_hexdigit);
        let stamp = b.len() > i + 19
            && b[i..i + 4].iter().all(u8::is_ascii_digit)
            && b[i + 4] == b'-'
            && b[i + 10] == b'T';
        if hex_run {
            out.push_str(&text[last..=i]);
            out.push('*');
            i += 33;
            last = i;
        } else if stamp {
            out.push_str(&text[last..i]);
            out.push_str("<time>");
            i += 19;
            while i < b.len() && (b[i].is_ascii_digit() || b".:+Z".contains(&b[i])) {
                i += 1;
            }
            last = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[last..]);
    out
}

fn reference_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/m5e_compile_reference.txt")
}

#[test]
fn compilation_reproduces_the_pre_optimization_transcript() {
    let (sqlite, _) = Run::new(false).scenario();
    if std::env::var("KAIWEN_WRITE_REFERENCE").is_ok() {
        std::fs::write(reference_path(), &sqlite).unwrap();
        return;
    }
    let want = std::fs::read_to_string(reference_path())
        .unwrap()
        .replace("\r\n", "\n");
    let first_difference = |got: &str| {
        got.lines()
            .zip(want.lines())
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map(|(n, (a, b))| format!("line {n}\n got  {a}\n want {b}"))
            .unwrap_or_else(|| format!("{} vs {} bytes", got.len(), want.len()))
    };
    assert!(sqlite == want, "SQLite: {}", first_difference(&sqlite));
    let (snapshot, hits) = Run::new(true).scenario();
    assert!(hits > 0, "the compiler did not use the snapshot");
    assert!(
        snapshot == want,
        "snapshot: {}",
        first_difference(&snapshot)
    );
}
