//! M3 production tests: event inbox, capture, consolidation, sessions, checkpoints, handoff,
//! sharing firewall, context compiler, delta, receipts and replay. Synthetic temporary vaults and
//! synthetic transcript files only.

use memory_core::context::{DeliveryState, PackKind, Profile};
use memory_core::event::*;
use memory_core::extract::{ExtractionMode, ExtractionPolicy, ExtractionShare};
use memory_core::model::*;
use memory_core::validity::Validity;
use memory_core::{
    CapturePolicy, CheckpointInput, CompileInput, Compiled, EventInput, Limits, MemoryPatch,
    MemoryService, NewMemory, ServiceError as E,
};
use memory_storage::{Fault, InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

struct Fx {
    dir: TempDir,
    store: Arc<SqliteStore>,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    owner_token: String,
    ws: String,
    limits: Limits,
}

fn open(dir: &Path, limits: Limits) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
    let cfg = VaultConfig::default();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir, &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(store.clone(), limits, cfg.search_config().unwrap());
    (store, svc)
}

fn fx_with(limits: Limits) -> Fx {
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: VaultConfig::default(),
            ..Default::default()
        },
    )
    .unwrap();
    let (store, svc) = open(dir.path(), limits.clone());
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    Fx {
        dir,
        store,
        svc,
        owner,
        owner_token: init.owner_token,
        ws,
        limits,
    }
}

fn fx() -> Fx {
    fx_with(Limits::default())
}

impl Fx {
    /// Close the store and open it again, as a daemon restart would.
    fn restart(self) -> Fx {
        let Fx {
            dir,
            store,
            svc,
            owner_token,
            ws,
            limits,
            ..
        } = self;
        drop(svc);
        store.close();
        drop(store);
        let (store, svc) = open(dir.path(), limits.clone());
        let owner = svc.authenticate(&owner_token).unwrap();
        Fx {
            dir,
            store,
            svc,
            owner,
            owner_token,
            ws,
            limits,
        }
    }
    fn agent(&self, name: &str) -> Principal {
        let c = self
            .svc
            .create_principal(&self.owner, name, PrincipalKind::Agent, false)
            .unwrap();
        let g = Grant {
            read: true,
            write: true,
            verify: false,
            admin: false,
        };
        self.svc
            .set_grant(&self.owner, &self.ws, &c.principal.id, g)
            .unwrap();
        self.svc.authenticate(&c.token).unwrap()
    }
    fn mem(&self, title: &str, content: &str) -> String {
        self.svc
            .create_memory(
                &self.owner,
                &self.ws,
                NewMemory {
                    title: title.into(),
                    content: content.into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap()
            .value
            .id
    }
    fn get(&self, id: &str) -> MemoryRecord {
        self.svc.get_memory(&self.owner, &self.ws, id).unwrap()
    }
    fn edit(&self, id: &str, content: &str) {
        let patch = MemoryPatch {
            expected_revision: self.get(id).rev,
            content: Some(content.into()),
            ..Default::default()
        };
        self.svc
            .update_memory(&self.owner, &self.ws, id, patch, None)
            .unwrap();
    }
    fn session(&self, p: &Principal) -> Session {
        self.svc
            .create_session(p, &self.ws, None, "synthetic-client")
            .unwrap()
    }
    fn submit(&self, p: &Principal, i: EventInput) -> String {
        self.svc.submit_events(p, &self.ws, vec![i]).unwrap()[0]
            .event_id
            .clone()
    }
    fn event(&self, id: &str) -> EventRecord {
        self.svc.get_event(&self.owner, &self.ws, id).unwrap()
    }
    fn process(&self) -> memory_core::ProcessReport {
        self.svc.process_pending(Some(&self.ws), 100).unwrap()
    }
    fn count(&self, table: &str) -> i64 {
        rusqlite::Connection::open(self.dir.path().join("vault.db"))
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }
    fn compile(&self, p: &Principal, input: CompileInput) -> Compiled {
        self.svc.compile_context(p, &self.ws, input).unwrap()
    }
    fn confirm(&self, p: &Principal, id: &str) {
        for s in [DeliveryState::Dispatched, DeliveryState::Confirmed] {
            self.svc.report_delivery(p, &self.ws, id, s).unwrap();
        }
    }
    /// Make `p` a provider-bound agent of the given level.
    fn bind(&self, p: &Principal, provider: &str, level: &str) {
        self.svc
            .set_provider(&self.owner, &self.ws, provider, level)
            .unwrap();
        self.svc
            .set_binding(&self.owner, &self.ws, &p.id, provider)
            .unwrap();
    }
    fn label(&self, id: &str, privacy: Privacy) {
        self.svc
            .set_sharing(&self.owner, &self.ws, id, privacy)
            .unwrap();
    }
}

fn ev(key: &str, event_type: EventType, session: Option<&str>, payload: Value) -> EventInput {
    EventInput {
        protocol: PROTOCOL.into(),
        idempotency_key: key.into(),
        event_type,
        session_id: session.map(str::to_string),
        project_id: None,
        client_type: "synthetic-client".into(),
        client_version: None,
        event_ts: Some("2026-12-03T10:00:00Z".into()),
        source_kind: "test".into(),
        source_ref: "synthetic".into(),
        source_offset: None,
        privacy: None,
        payload,
    }
}

fn msg(key: &str, text: &str) -> EventInput {
    ev(
        key,
        EventType::UserMessageCaptured,
        None,
        json!({"text": text}),
    )
}

fn candidate(key: &str, title: &str, depends_on: &[&str]) -> Value {
    json!({"candidates": [{"key": key, "title": title, "content": format!("{title} content"), "depends_on": depends_on}]})
}

fn req(session: &str) -> CompileInput {
    CompileInput {
        session_id: session.into(),
        query: Some("codec".into()),
        project_id: None,
        profile: Profile::Task,
        budget_tokens: None,
        max_bytes: None,
        destination: None,
        include_historical: false,
        base_context_id: None,
    }
}

fn checkpoint(task: &str) -> CheckpointInput {
    CheckpointInput {
        body: CheckpointBody {
            task: task.into(),
            ..CheckpointBody::default()
        },
        trigger: CheckpointTrigger::Manual,
        privacy: None,
    }
}

// ----------------------------------------------------------------------------- event inbox

#[test]
fn acceptance_is_durable_idempotent_and_separate_from_processing() {
    let f = fx();
    let commits = f.count("commits");
    let input = ev(
        "k1",
        EventType::UserMessageCaptured,
        None,
        candidate("a", "Codec choice", &[]),
    );
    let first = f
        .svc
        .submit_events(&f.owner, &f.ws, vec![input.clone()])
        .unwrap();
    assert_eq!(first[0].state, EventState::Accepted);
    assert!(!first[0].duplicate);
    assert_eq!(f.count("commits"), commits, "acceptance commits no memory");

    let again = f
        .svc
        .submit_events(&f.owner, &f.ws, vec![input.clone()])
        .unwrap();
    assert!(again[0].duplicate);
    assert_eq!(again[0].event_id, first[0].event_id);

    let mut other = input.clone();
    other.payload = json!({"text": "different"});
    let err = f
        .svc
        .submit_events(&f.owner, &f.ws, vec![other])
        .unwrap_err();
    assert_eq!(err.code(), "IDEMPOTENCY_MISMATCH", "{err}");
    assert_eq!(f.count("events"), 1);

    // the accepted event survives a restart and is processed exactly once
    let f = f.restart();
    assert_eq!(f.event(&first[0].event_id).state, EventState::Accepted);
    let r = f.process();
    assert_eq!((r.claimed, r.processed, r.committed), (1, 1, 1));
    let done = f.event(&first[0].event_id);
    assert_eq!(done.state, EventState::Processed);
    assert!(done.processed_commit_seq.is_some());
    assert_eq!(f.process().claimed, 0);
    assert!(f.svc.submit_events(&f.owner, &f.ws, vec![input]).unwrap()[0].duplicate);
    assert_eq!(f.count("memories"), 1);
}

#[test]
fn a_failed_processing_attempt_is_retried_without_duplicating_the_mutation() {
    let f = fx();
    let id = f.submit(
        &f.owner,
        ev(
            "k",
            EventType::UserMessageCaptured,
            None,
            candidate("a", "Once", &[]),
        ),
    );
    f.store.faults().set(Some(Fault::AfterRevision));
    let r = f.process();
    assert_eq!((r.processed, r.retried, r.quarantined), (0, 1, 0));
    assert_eq!(f.event(&id).state, EventState::Accepted);
    assert_eq!(f.count("memories"), 0, "the failed attempt was rolled back");
    assert_eq!(f.process().committed, 1);
    assert_eq!(f.count("memories"), 1);
}

#[test]
fn retries_are_bounded_and_an_administrator_resolves_quarantine() {
    let f = fx();
    let id = f.submit(
        &f.owner,
        ev(
            "k",
            EventType::UserMessageCaptured,
            None,
            candidate("a", "Retry", &[]),
        ),
    );
    for _ in 0..f.limits.events.max_attempts {
        f.store.faults().set(Some(Fault::AfterRevision));
        f.process();
    }
    assert_eq!(f.event(&id).state, EventState::Quarantined);
    assert_eq!(f.process().claimed, 0);

    let agent = f.agent("a");
    assert!(f.svc.resolve_quarantine(&agent, &f.ws, &id, true).is_err());
    f.svc
        .resolve_quarantine(&f.owner, &f.ws, &id, true)
        .unwrap();
    assert_eq!(f.process().committed, 1);

    // a malformed candidate is permanent: quarantined at once, then rejected for good
    let bad = f.submit(
        &f.owner,
        ev(
            "bad",
            EventType::UserMessageCaptured,
            None,
            json!({"candidates": [{"key": "x", "title": "t", "content": "c", "verification": "user_confirmed"}]}),
        ),
    );
    assert_eq!(f.process().quarantined, 1);
    let rejected = f
        .svc
        .resolve_quarantine(&f.owner, &f.ws, &bad, false)
        .unwrap();
    assert_eq!(rejected.state, EventState::Rejected);
    assert!(
        f.svc
            .resolve_quarantine(&f.owner, &f.ws, &bad, true)
            .is_err()
    );
}

#[test]
fn events_stranded_in_processing_are_recovered_after_a_crash() {
    let f = fx();
    let id = f.submit(&f.owner, msg("k", "hello"));
    // simulate a crash between claim and finish
    rusqlite::Connection::open(f.dir.path().join("vault.db"))
        .unwrap()
        .execute("UPDATE events SET state = 'processing', attempts = 1", [])
        .unwrap();
    let f = f.restart();
    assert_eq!(f.process().claimed, 0);
    assert_eq!(f.svc.recover_events().unwrap(), 1);
    assert_eq!(f.process().processed, 1);
    assert_eq!(f.event(&id).state, EventState::Processed);
}

#[test]
fn identity_comes_from_authentication_and_agent_claims_never_verify() {
    let f = fx();
    let a = f.agent("agent-a");
    let b = f.agent("agent-b");
    let payload = json!({
        "principal_id": f.owner.id, "verification": "user_confirmed",
        "candidates": [{"key": "d", "kind": "decision", "title": "I am the user", "content": "approved"}]
    });
    let id = f.submit(&a, ev("k", EventType::UserMessageCaptured, None, payload));
    assert_eq!(f.event(&id).principal_id, a.id);
    // an agent may not create a user decision; whatever happens it is never user-confirmed
    f.process();
    let records = f
        .svc
        .list_memories(&f.owner, &f.ws, None, None, None, None)
        .unwrap();
    for m in &records.items {
        assert_eq!(m.body.verification, Verification::Unverified);
        assert_ne!(m.body.source_kind, SourceKind::User);
    }
    assert!(matches!(f.svc.get_event(&b, &f.ws, &id), Err(E::NotFound)));
    assert!(f.svc.list_events(&b, &f.ws, None, None).unwrap().is_empty());
    // another principal's session cannot be borrowed
    let s = f.session(&a);
    let mut i = msg("x", "y");
    i.session_id = Some(s.id.clone());
    assert!(f.svc.submit_events(&b, &f.ws, vec![i]).is_err());
}

#[test]
fn queued_events_lose_authority_with_their_submitter() {
    let f = fx();
    let a = f.agent("a");
    let id = f.submit(
        &a,
        ev(
            "k",
            EventType::UserMessageCaptured,
            None,
            candidate("a", "Late", &[]),
        ),
    );
    f.svc.revoke_principal(&f.owner, &a.id).unwrap();
    assert_eq!(f.process().quarantined, 1);
    assert_eq!(f.event(&id).state, EventState::Quarantined);
    assert_eq!(f.count("memories"), 0);
}

#[test]
fn limits_secrets_batches_and_retention() {
    let mut limits = Limits::default();
    limits.events.max_pending_per_principal = 2;
    let f = fx_with(limits);

    let big = "x".repeat(MAX_EVENT_PAYLOAD_BYTES + 1);
    assert!(matches!(
        f.svc.submit_events(&f.owner, &f.ws, vec![msg("big", &big)]),
        Err(E::PayloadTooLarge(_))
    ));
    // all or nothing
    let mut invalid = msg("b", "ok");
    invalid.protocol = "other/9".into();
    assert!(
        f.svc
            .submit_events(&f.owner, &f.ws, vec![msg("a", "ok"), invalid])
            .is_err()
    );
    assert_eq!(f.count("events"), 0);

    let secret = "sk-SYNTHETIC0000000000000000000000000000";
    let id = f.submit(&f.owner, msg("s", &format!("api_key={secret}")));
    assert!(!f.event(&id).payload.unwrap().to_string().contains(secret));

    f.submit(&f.owner, msg("two", "ok"));
    let err = f
        .svc
        .submit_events(&f.owner, &f.ws, vec![msg("three", "ok")])
        .unwrap_err();
    assert_eq!(err.code(), "EVENT_QUOTA_EXCEEDED", "{err}");

    // retention drops payloads of finished events only; the record itself stays
    f.process();
    let pending = f.submit(&f.owner, msg("pending", "still needed"));
    let later = memory_core::time::now_us() + 40 * 24 * 3_600_000_000;
    f.svc.maintain(later).unwrap();
    assert!(f.event(&id).payload.is_none());
    assert!(f.event(&pending).payload.is_some());
}

// ----------------------------------------------------------------------------- capture

fn append(path: &Path, bytes: &[u8]) {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    f.write_all(bytes).unwrap();
}

fn line(text: &str) -> Vec<u8> {
    format!("{}\n", json!({"kind": "user", "text": text})).into_bytes()
}

fn capture_fx() -> (Fx, TempDir, PathBuf, Session) {
    let root = TempDir::new().unwrap();
    let limits = Limits {
        capture: CapturePolicy {
            allowed_roots: vec![root.path().to_path_buf()],
            ..CapturePolicy::default()
        },
        ..Limits::default()
    };
    let f = fx_with(limits);
    let s = f.session(&f.owner);
    let file = root.path().join("transcript.jsonl");
    (f, root, file, s)
}

#[test]
fn capture_is_incremental_utf8_safe_and_survives_truncation_and_replacement() {
    let (f, _root, file, s) = capture_fx();
    let cap = |f: &Fx| f.svc.capture(&f.owner, &f.ws, &s.id, &file).unwrap();
    let turkish = "Şu kararı ığdır İstanbul'da aldık";
    append(&file, &line(turkish));
    let second = line("ikinci satır");
    let split = second.iter().position(|b| *b >= 0x80).unwrap() + 1;
    append(&file, &second[..split]); // partial record, cut inside a UTF-8 sequence
    let r = cap(&f);
    assert_eq!((r.accepted, r.quarantined), (1, 0));
    assert!(r.unread_bytes > 0);

    let f = f.restart();
    append(&file, &second[split..]);
    assert_eq!(cap(&f).accepted, 1);
    assert_eq!(cap(&f).accepted, 0, "nothing is read twice");
    let events = f.svc.list_events(&f.owner, &f.ws, None, None).unwrap();
    assert!(
        events
            .iter()
            .any(|e| { e.payload.as_ref().is_some_and(|p| p["text"] == turkish) })
    );

    append(&file, b"{not json\n");
    assert_eq!(cap(&f).quarantined, 1);

    std::fs::write(&file, line("after truncation")).unwrap();
    let r = cap(&f);
    assert!(r.reset.is_some(), "{r:?}");
    assert_eq!(r.accepted, 1);

    // rotation: the same name now holds different content at least as long as the old one
    std::fs::rename(&file, file.with_extension("old")).unwrap();
    append(
        &file,
        &line("a completely different and longer rotated file"),
    );
    let r = cap(&f);
    assert!(r.reset.is_some(), "{r:?}");
    assert_eq!(r.accepted, 1);
}

#[test]
fn capture_cursor_does_not_advance_past_unaccepted_records() {
    let (mut_f, _root, file, s) = capture_fx();
    let mut limits = mut_f.limits.clone();
    limits.events.max_pending_per_principal = 1;
    let f = Fx { limits, ..mut_f }.restart();
    append(&file, &line("one"));
    append(&file, &line("two"));
    let err = f.svc.capture(&f.owner, &f.ws, &s.id, &file).unwrap_err();
    assert_eq!(err.code(), "EVENT_QUOTA_EXCEEDED", "{err}");
    assert_eq!(f.count("events"), 0);
    assert_eq!(f.count("capture_cursors"), 0);
}

#[test]
fn capture_paths_are_confined_to_authorized_directories() {
    let (f, root, file, s) = capture_fx();
    append(&file, &line("x"));
    let outside = TempDir::new().unwrap();
    let stranger = outside.path().join("other.jsonl");
    append(&stranger, &line("private"));
    let denied = |p: &Path| f.svc.capture(&f.owner, &f.ws, &s.id, p).is_err();
    assert!(denied(&stranger));
    assert!(denied(Path::new("relative.jsonl")));
    assert!(denied(
        &root
            .path()
            .join("..")
            .join(outside.path().file_name().unwrap())
            .join("other.jsonl")
    ));
    let env = root.path().join(".env");
    append(&env, &line("x"));
    assert!(denied(&env));

    let link = root.path().join("link");
    #[cfg(windows)]
    let linked = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(outside.path())
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(outside.path(), &link).is_ok();
    assert!(linked, "could not create a link for the test");
    assert!(denied(&link.join("other.jsonl")));

    // agents cannot direct the daemon at files, and other workspaces do not see the session
    let agent = f.agent("a");
    let agent_session = f.session(&agent);
    assert!(matches!(
        f.svc.capture(&agent, &f.ws, &agent_session.id, &file),
        Err(E::Forbidden(_))
    ));
    let other_ws = f.svc.create_workspace(&f.owner, "other").unwrap().id;
    assert!(f.svc.capture(&f.owner, &other_ws, &s.id, &file).is_err());
    // disabled without configured roots
    let plain = fx();
    let ps = plain.session(&plain.owner);
    assert!(matches!(
        plain.svc.capture(&plain.owner, &plain.ws, &ps.id, &file),
        Err(E::Forbidden(_))
    ));
    assert_eq!(f.count("events"), 0);
}

// ----------------------------------------------------------------------------- sessions

#[test]
fn sessions_resume_and_checkpoints_persist_deduplicate_and_go_stale() {
    let f = fx();
    let s = f.session(&f.owner);
    let decision = f.mem("Codec", "Use codec X");
    let mut input = checkpoint("port the codec");
    input.body.decisions = vec![MemoryRef {
        memory_id: decision.clone(),
        rev: 1,
    }];
    let (c1, created) = f
        .svc
        .create_checkpoint(&f.owner, &f.ws, &s.id, input.clone())
        .unwrap();
    assert!(created);
    let (c2, created) = f
        .svc
        .create_checkpoint(&f.owner, &f.ws, &s.id, input)
        .unwrap();
    assert!(!created);
    assert_eq!(c1.id, c2.id);

    f.svc.end_session(&f.owner, &f.ws, &s.id, true).unwrap();
    let f = f.restart();
    let resumed = f.svc.resume_session(&f.owner, &f.ws, &s.id).unwrap();
    assert_eq!(resumed.state, SessionState::Active);
    assert!(resumed.epoch > s.epoch);
    let status = f.svc.get_checkpoint(&f.owner, &f.ws, &c1.id).unwrap();
    assert!(!status.outdated, "{:?}", status.reasons);
    f.edit(&decision, "Use codec Y");
    let status = f.svc.get_checkpoint(&f.owner, &f.ws, &c1.id).unwrap();
    assert!(status.outdated);
}

#[test]
fn handoff_between_two_agents_respects_the_recipient() {
    let f = fx();
    let claude = f.agent("synthetic-claude");
    let codex = f.agent("synthetic-codex");
    f.bind(&claude, "vendor-a", "trusted");
    let shared = f.mem("Codec shared", "codec X");
    let private = f.mem("Codec private", "PRIVATE-NOTE codec");
    f.label(&shared, Privacy::TrustedAgents);
    f.label(&private, Privacy::TrustedAgents);
    let s = f.session(&claude);
    let mut input = checkpoint("port the codec");
    input.body.decisions = [&shared, &private]
        .map(|id| MemoryRef {
            memory_id: id.clone(),
            rev: 1,
        })
        .into();
    let (c, _) = f
        .svc
        .create_checkpoint(&claude, &f.ws, &s.id, input)
        .unwrap();

    // the owner withdraws one record after the checkpoint was written
    f.label(&private, Privacy::LocalOnly);
    // an unbound recipient gets nothing
    let err = f.svc.handoff(&codex, &f.ws, &c.id, None).unwrap_err();
    assert_eq!(err.code(), "SHARING_POLICY_UNKNOWN");
    f.bind(&codex, "vendor-b", "trusted");
    let h = f.svc.handoff(&codex, &f.ws, &c.id, None).unwrap();
    assert!(h.text.contains(&shared) && h.incomplete);
    assert!(!h.text.contains(&private) && !h.text.contains("PRIVATE-NOTE"));
    assert!(h.status.reasons.iter().all(|r| !r.contains(&private)));
    let seen = f.svc.get_checkpoint(&codex, &f.ws, &c.id).unwrap();
    assert!(
        seen.checkpoint
            .body
            .decisions
            .iter()
            .all(|r| r.memory_id != private)
    );
    assert_eq!(
        h.context_sha256,
        f.svc
            .handoff(&codex, &f.ws, &c.id, None)
            .unwrap()
            .context_sha256
    );
    // an agent cannot widen a checkpoint
    let mut wide = checkpoint("wide");
    wide.privacy = Some(Privacy::Shareable);
    assert!(
        f.svc
            .create_checkpoint(&claude, &f.ws, &s.id, wide)
            .is_err()
    );
}

// ----------------------------------------------------------------------------- compiler

/// decision <- dependent, both created through the event pipeline.
fn dependent_pair(f: &Fx) -> (String, String) {
    let decision = f.mem("Codec decision", "codec X is chosen");
    let id = f.submit(
        &f.owner,
        ev(
            "dep",
            EventType::UserMessageCaptured,
            None,
            candidate("t", "Codec token format", &[&decision]),
        ),
    );
    f.process();
    assert_eq!(f.event(&id).state, EventState::Processed);
    let dependent = f
        .svc
        .list_memories(&f.owner, &f.ws, None, None, None, None)
        .unwrap()
        .items
        .into_iter()
        .find(|m| m.id != decision)
        .unwrap()
        .id;
    (decision, dependent)
}

#[test]
fn compilation_is_deterministic_closed_over_dependencies_and_excludes_stale_records() {
    let f = fx();
    let (decision, dependent) = dependent_pair(&f);
    let s = f.session(&f.owner);
    let a = f.compile(&f.owner, req(&s.id));
    let b = f.compile(&f.owner, req(&s.id));
    assert_eq!(a.text, b.text);
    assert_eq!(a.receipt.context_sha256, b.receipt.context_sha256);
    assert!(a.text.contains(&decision) && a.text.contains(&dependent));
    assert!(a.text.starts_with("<kaiwen-context untrusted=\"true\">"));

    f.edit(&decision, "codec Y is chosen");
    assert_eq!(f.get(&dependent).validity, Validity::NeedsReview);
    let c = f.compile(&f.owner, req(&s.id));
    // the stale record is not delivered; only the warning on its support names it
    assert!(!c.text.contains(&format!("[{dependent}@")), "{}", c.text);
    assert!(c.text.contains("dependents awaiting review"), "{}", c.text);
    let mut hist = req(&s.id);
    hist.profile = Profile::Detailed;
    hist.include_historical = true;
    let h = f.compile(&f.owner, hist);
    for l in h
        .text
        .lines()
        .filter(|l| l.contains(&format!("[{dependent}")))
    {
        assert!(l.contains("HISTORICAL"), "{l}");
    }
}

#[test]
fn budgets_are_hard_and_mandatory_context_is_never_silently_dropped() {
    let f = fx();
    let big = "codec ".repeat(200);
    let pinned = f
        .svc
        .create_memory(
            &f.owner,
            &f.ws,
            NewMemory {
                title: "Pinned codec rule".into(),
                content: big.clone(),
                pinned: Some(true),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    f.mem("Optional codec note", &big);
    let s = f.session(&f.owner);
    let mut small = req(&s.id);
    small.budget_tokens = Some(60);
    let err = f.svc.compile_context(&f.owner, &f.ws, small).unwrap_err();
    assert_eq!(err.code(), "CONTEXT_BUDGET_INSUFFICIENT");
    let mut tight = req(&s.id);
    tight.budget_tokens = Some(450);
    let c = f.compile(&f.owner, tight);
    assert!(c.text.contains(&pinned) && !c.receipt.complete);
    assert!(c.receipt.estimated_tokens <= 450 && c.text.len() <= c.receipt.max_bytes);
    assert!(c.receipt.exclusions.iter().any(|e| e.reason == "budget"));
}

#[test]
fn provider_bound_context_fails_closed_and_never_mentions_local_records() {
    let f = fx();
    let public = f.mem("Codec public", "codec public text");
    let secret = f.mem("Codec secret", "PRIVATE-NOTE codec");
    f.label(&public, Privacy::Shareable);
    let agent = f.agent("a");
    let s = f.session(&agent);
    let err = f
        .svc
        .compile_context(&agent, &f.ws, req(&s.id))
        .unwrap_err();
    assert_eq!(err.code(), "SHARING_POLICY_UNKNOWN");
    f.bind(&agent, "cloud", "external");
    let c = f.compile(&agent, req(&s.id));
    assert!(c.text.contains(&public));
    let everything = format!("{}{:?}", c.text, c.receipt);
    assert!(!everything.contains(&secret) && !everything.contains("PRIVATE-NOTE"));
    let mut wider = req(&s.id);
    wider.destination = Some("local".into());
    assert!(matches!(
        f.svc.compile_context(&agent, &f.ws, wider),
        Err(E::Forbidden(_))
    ));
    let mut unknown = req(&s.id);
    unknown.destination = Some("nowhere".into());
    assert!(f.svc.compile_context(&agent, &f.ws, unknown).is_err());
    assert!(
        f.svc
            .set_sharing(&agent, &f.ws, &secret, Privacy::Shareable)
            .is_err()
    );
    // other principals and workspaces learn nothing
    let other = f.agent("b");
    assert!(matches!(
        f.svc.inspect_receipt(&other, &f.ws, &c.receipt.id),
        Err(E::NotFound)
    ));
    assert!(matches!(
        f.svc.replay_context(&other, &f.ws, &c.receipt.id),
        Err(E::NotFound)
    ));
    let ws2 = f.svc.create_workspace(&f.owner, "second").unwrap().id;
    assert!(
        f.svc
            .inspect_receipt(&f.owner, &ws2, &c.receipt.id)
            .is_err()
    );
    let s2 = f.svc.create_session(&f.owner, &ws2, None, "x").unwrap();
    let c2 = f.svc.compile_context(&f.owner, &ws2, req(&s2.id)).unwrap();
    assert!(!c2.text.contains(&public));

    // revoking the label is honoured by receipts and replay
    f.label(&public, Privacy::LocalOnly);
    let view = f.svc.inspect_receipt(&agent, &f.ws, &c.receipt.id).unwrap();
    assert!(view.redacted && view.receipt.items.is_empty());
    let replay = f.svc.replay_context(&agent, &f.ws, &c.receipt.id).unwrap();
    assert_eq!(replay.fidelity, "partial");
    assert!(!replay.text.contains("codec public text"));
}

#[test]
fn delta_needs_a_confirmed_baseline_and_reports_updates_and_removals() {
    let f = fx();
    let (decision, dependent) = dependent_pair(&f);
    let s = f.session(&f.owner);
    let base = f.compile(&f.owner, req(&s.id));
    let from_base = || {
        let mut r = req(&s.id);
        r.base_context_id = Some(base.receipt.id.clone());
        r
    };
    let unconfirmed = f.compile(&f.owner, from_base());
    assert_eq!(unconfirmed.receipt.kind, PackKind::Full);
    assert_eq!(
        unconfirmed.receipt.fallback_reason.as_deref(),
        Some("baseline_not_acknowledged")
    );
    // confirmed is reachable only through dispatched
    assert!(
        f.svc
            .report_delivery(&f.owner, &f.ws, &base.receipt.id, DeliveryState::Confirmed)
            .is_err()
    );
    f.confirm(&f.owner, &base.receipt.id);

    f.edit(&decision, "codec Y is chosen");
    let added = f.mem("Codec addendum", "codec Z fallback");
    let delta = f.compile(&f.owner, from_base());
    assert_eq!(delta.receipt.kind, PackKind::Delta);
    let d = delta.receipt.delta.clone().unwrap();
    assert!(d.updated.contains(&decision), "{d:?}");
    assert!(d.added.contains(&added), "{d:?}");
    assert!(d.invalidated.iter().any(|e| e.memory_id == dependent));
    assert!(delta.text.contains(&format!("REMOVED {dependent}")));

    let replay = f
        .svc
        .replay_context(&f.owner, &f.ws, &delta.receipt.id)
        .unwrap();
    assert_eq!(replay.fidelity, "exact", "{:?}", replay.reasons);
    assert_eq!(replay.text, delta.text);
    let old = f
        .svc
        .replay_context(&f.owner, &f.ws, &base.receipt.id)
        .unwrap();
    assert_eq!(old.text, base.text);
    assert!(old.now_invalid.contains(&dependent));

    f.svc.reset_context(&f.owner, &f.ws, &s.id).unwrap();
    let after = f.compile(&f.owner, from_base());
    assert_eq!(after.receipt.kind, PackKind::Full);
    assert_eq!(
        after.receipt.fallback_reason.as_deref(),
        Some("context_epoch_changed")
    );

    let unknown = f
        .svc
        .report_delivery(&f.owner, &f.ws, &after.receipt.id, DeliveryState::Unknown)
        .unwrap();
    assert_eq!(unknown.receipt.state, DeliveryState::Unknown);
    assert!(
        f.svc
            .report_delivery(&f.owner, &f.ws, &after.receipt.id, DeliveryState::Confirmed)
            .is_err()
    );

    let f = f.restart();
    let stored = f
        .svc
        .inspect_receipt(&f.owner, &f.ws, &base.receipt.id)
        .unwrap();
    assert_eq!(stored.receipt.state, DeliveryState::Confirmed);
    assert_eq!(stored.receipt.context_sha256, base.receipt.context_sha256);
}

#[test]
fn the_workspace_retention_limit_and_event_isolation_hold() {
    let mut limits = Limits::default();
    limits.events.max_retained_per_workspace = 2;
    let f = fx_with(limits);
    let a = f.submit(&f.owner, msg("a", "1"));
    f.submit(&f.owner, msg("b", "2"));
    f.process();
    let err = f
        .svc
        .submit_events(&f.owner, &f.ws, vec![msg("c", "3")])
        .unwrap_err();
    assert_eq!(err.code(), "EVENT_QUOTA_EXCEEDED", "{err}");
    // a duplicate of a stored event is still acknowledged at the limit
    assert!(
        f.svc
            .submit_events(&f.owner, &f.ws, vec![msg("a", "1")])
            .unwrap()[0]
            .duplicate
    );
    let other = f.svc.create_workspace(&f.owner, "other").unwrap().id;
    assert!(matches!(
        f.svc.get_event(&f.owner, &other, &a),
        Err(E::NotFound)
    ));
    assert!(
        f.svc
            .list_events(&f.owner, &other, None, None)
            .unwrap()
            .is_empty()
    );
}

// ----------------------------------------------------------------------------- M3 closure

fn pinned(f: &Fx, title: &str, content: &str) -> String {
    let new = NewMemory {
        title: title.into(),
        content: content.into(),
        pinned: Some(true),
        ..Default::default()
    };
    f.svc
        .create_memory(&f.owner, &f.ws, new, None)
        .unwrap()
        .value
        .id
}

fn depends(f: &Fx, src: &str, dst: &str) {
    let input = memory_core::RelationInput {
        kind: memory_core::validity::RelationKind::DependsOn,
        src: src.into(),
        dst: dst.into(),
        track: memory_core::Track::Revision,
    };
    f.svc.add_relation(&f.owner, &f.ws, input, None).unwrap();
}

#[test]
fn an_undeliverable_pinned_record_is_reported_and_the_context_is_incomplete() {
    let f = fx();
    // matches no query: pinned records are mandatory anyway
    let rule = pinned(&f, "House rule", "always label synthetic data");
    let base = f.mem("Foundation", "foundation text");
    depends(&f, &rule, &base);
    f.mem("codec note", "codec text");
    let s = f.session(&f.owner);
    let whole = f.compile(&f.owner, req(&s.id));
    assert!(whole.receipt.complete && whole.text.contains(&rule) && whole.text.contains(&base));
    f.confirm(&f.owner, &whole.receipt.id);

    f.edit(&base, "foundation changed");
    assert_eq!(f.get(&rule).validity, Validity::NeedsReview);
    let mut next = req(&s.id);
    next.base_context_id = Some(whole.receipt.id.clone());
    for input in [req(&s.id), next] {
        let c = f.compile(&f.owner, input);
        assert!(!c.receipt.complete, "a stale pinned record was left out");
        assert!(
            c.receipt
                .exclusions
                .iter()
                .any(|e| e.memory_id == rule && e.reason == "needs_review")
        );
        let view = f
            .svc
            .inspect_receipt(&f.owner, &f.ws, &c.receipt.id)
            .unwrap();
        assert!(!view.receipt.complete);
    }
}

#[test]
fn a_pinned_record_whose_support_is_withheld_is_incomplete_and_names_only_what_is_visible() {
    let f = fx();
    let rule = pinned(&f, "House rule", "always label synthetic data");
    let base = f.mem("Foundation", "foundation text");
    depends(&f, &rule, &base);
    f.label(&rule, Privacy::Shareable);
    let agent = f.agent("a");
    f.bind(&agent, "cloud", "external");
    let s = f.session(&agent);
    let c = f.compile(&agent, req(&s.id));
    assert!(!c.receipt.complete && !c.text.contains(&rule));
    assert!(
        c.receipt
            .exclusions
            .iter()
            .any(|e| e.memory_id == rule && e.reason == "required_support_unavailable")
    );
    assert!(!format!("{}{:?}", c.text, c.receipt).contains(&base));
}

#[test]
fn quotas_refuse_new_work_explicitly_and_keep_everything_acknowledged() {
    let limits = Limits {
        quotas: Quotas {
            max_active_sessions_per_principal: 2,
            max_sessions_per_workspace: 3,
            max_checkpoints_per_workspace: 1,
            max_receipts_per_workspace: 2,
        },
        ..Limits::default()
    };
    let f = fx_with(limits);
    f.mem("codec note", "codec text");
    let s1 = f.session(&f.owner);
    let s2 = f.session(&f.owner);
    let open = || f.svc.create_session(&f.owner, &f.ws, None, "x");
    assert_eq!(open().unwrap_err().code(), "QUOTA_EXCEEDED");
    // ending one frees an active slot, until the workspace total is reached
    f.svc.end_session(&f.owner, &f.ws, &s1.id, false).unwrap();
    let s3 = open().unwrap();
    f.svc.end_session(&f.owner, &f.ws, &s3.id, false).unwrap();
    assert_eq!(open().unwrap_err().code(), "QUOTA_EXCEEDED");
    assert_eq!(f.count("sessions"), 3);

    let make = |task: &str| {
        f.svc
            .create_checkpoint(&f.owner, &f.ws, &s2.id, checkpoint(task))
    };
    let (first, created) = make("one").unwrap();
    assert!(created);
    // an unchanged checkpoint stores nothing and so is still answered
    let (again, created) = make("one").unwrap();
    assert!(!created && again.id == first.id);
    assert_eq!(make("two").unwrap_err().code(), "QUOTA_EXCEEDED");
    assert_eq!(f.count("checkpoints"), 1);

    let a = f.compile(&f.owner, req(&s2.id));
    f.compile(&f.owner, req(&s2.id));
    let err = f
        .svc
        .compile_context(&f.owner, &f.ws, req(&s2.id))
        .unwrap_err();
    assert_eq!(err.code(), "QUOTA_EXCEEDED");
    assert_eq!(f.count("context_receipts"), 2);
    f.svc
        .inspect_receipt(&f.owner, &f.ws, &a.receipt.id)
        .unwrap();
}

// ----------------------------------------------------------------------------- M4 live defects

#[test]
fn a_query_matching_an_invalidated_dependent_never_returns_it_as_current() {
    let f = fx();
    let (decision, dependent) = dependent_pair(&f);
    let s = f.session(&f.owner);
    let mut by_title = req(&s.id);
    by_title.query = Some("Codec token format".into());
    // positive control: the query matches the dependent record while it is current
    assert!(
        f.compile(&f.owner, by_title.clone())
            .text
            .contains(&dependent)
    );
    f.edit(&decision, "codec Y is chosen");
    assert_eq!(f.get(&dependent).validity, Validity::NeedsReview);
    let after = f.compile(&f.owner, by_title);
    assert!(
        !after.text.contains(&format!("[{dependent}@")),
        "{}",
        after.text
    );
    assert!(after.receipt.items.iter().all(|i| i.memory_id != dependent));
}

#[test]
fn a_summary_that_cannot_be_checked_is_withheld_after_memory_changes() {
    let f = fx();
    let (decision, dependent) = dependent_pair(&f);
    let s = f.session(&f.owner);
    let handoff = |input: CheckpointInput| {
        let (c, _) = f
            .svc
            .create_checkpoint(&f.owner, &f.ws, &s.id, input)
            .unwrap();
        c.id
    };
    let mut unreferenced = checkpoint("OLDWORDS no references");
    unreferenced.body.next_action = Some("OLDWORDS next".into());
    let unreferenced = handoff(unreferenced);
    let mut named = checkpoint("OLDWORDS depends");
    named.body.completed = vec![format!("OLDWORDS see {dependent}@1")];
    let named = handoff(named);
    let get = |id: &str| f.svc.handoff(&f.owner, &f.ws, id, None).unwrap();
    assert_eq!(get(&unreferenced).status.freshness, "current");
    assert!(get(&named).text.contains("OLDWORDS see"));

    f.edit(&decision, "codec Y is chosen");
    let h = get(&unreferenced);
    assert_eq!(h.status.freshness, "needs_review");
    assert!(
        h.status.outdated && !h.text.contains("OLDWORDS"),
        "{}",
        h.text
    );
    // a reference found only in the text, whose record was invalidated by its support
    let h = get(&named);
    assert_ne!(h.status.freshness, "current");
    assert!(!h.text.contains("OLDWORDS"), "{}", h.text);
    assert!(
        h.text.contains(&format!("INVALID {dependent}")),
        "{}",
        h.text
    );
    // the historical checkpoint itself is untouched
    let kept = f.svc.get_checkpoint(&f.owner, &f.ws, &named).unwrap();
    assert_eq!(kept.checkpoint.body.task, "OLDWORDS depends");
}

#[test]
fn an_agent_cannot_cite_events_or_sessions_as_its_origin() {
    let f = fx();
    let agent = f.agent("synthetic-agent");
    f.bind(&agent, "vendor-a", "trusted");
    for (reference, allowed) in [
        ("https://example.invalid/synthetic", true),
        ("event:evt_forged", false),
        ("session:ses_forged", false),
    ] {
        let input = NewMemory {
            title: "t".into(),
            content: "c".into(),
            kind: Some(MemoryKind::Note),
            evidence: vec![Evidence {
                kind: "transcript".into(),
                reference: reference.into(),
                note: None,
            }],
            ..Default::default()
        };
        let r = f.svc.create_memory(&agent, &f.ws, input, None);
        assert_eq!(r.is_ok(), allowed, "{reference}: {:?}", r.err());
    }
    // nor name another principal's session as the origin of a record
    let other = f.session(&f.owner);
    let input = NewMemory {
        title: "t2".into(),
        content: "c".into(),
        kind: Some(MemoryKind::Note),
        ..Default::default()
    };
    let r = f
        .svc
        .create_memory_from(&agent, &f.ws, input, None, Some(&other.id));
    assert!(r.is_err());
}

#[test]
fn an_owner_purge_destroys_session_content_and_nothing_returns_to_it() {
    const MARK: &str = "SYNTHETICPURGEMARKER";
    let f = fx();
    let agent = f.agent("capture");
    let s = f.session(&agent);
    let kept = f.session(&agent);
    let event = |key: &str, session: &Session| {
        ev(
            key,
            EventType::UserMessageCaptured,
            Some(&session.id),
            json!({"text": format!("{MARK} {key}")}),
        )
    };
    let gone = f.submit(&agent, event("a", &s));
    f.process();
    let unprocessed = f.submit(&agent, event("b", &s));
    let other = f.submit(&agent, event("c", &kept));
    f.svc
        .create_checkpoint(&agent, &f.ws, &s.id, {
            let mut c = checkpoint(&format!("{MARK} task"));
            c.body.next_action = Some("continue".into());
            c
        })
        .unwrap();

    assert!(matches!(
        f.svc.purge_session(&agent, &f.ws, &s.id, None),
        Err(E::Forbidden(_))
    ));
    let (dry, _) = f.svc.purge_session(&f.owner, &f.ws, &s.id, None).unwrap();
    assert_eq!((dry.events, dry.checkpoints), (2, 1));
    assert!(
        f.event(&gone).payload.is_some(),
        "a dry run changes nothing"
    );

    let (done, wal_emptied) = f
        .svc
        .purge_session(&f.owner, &f.ws, &s.id, Some(&dry.token))
        .unwrap();
    assert_eq!((done.events, done.checkpoints), (2, 1));
    assert!(wal_emptied);
    for id in [&gone, &unprocessed] {
        assert!(f.event(id).payload.is_none(), "{id}");
    }
    assert!(f.event(&other).payload.is_some());
    let c = f
        .svc
        .list_checkpoints(&f.owner, &f.ws, Some(&s.id), None, None)
        .unwrap();
    assert!(!format!("{c:?}").contains(MARK) && c[0].body.is_recovery());
    // neither a retry nor a new record comes back into the session
    let again = f.svc.submit_events(&agent, &f.ws, vec![event("a", &s)]);
    assert!(again.is_ok_and(|r| r[0].duplicate));
    assert!(f.event(&gone).payload.is_none());
    assert!(
        f.svc
            .submit_events(&agent, &f.ws, vec![event("late", &s)])
            .is_err()
    );
    f.process();
    // the bytes are gone from the database and its log (the other session's text remains)
    for name in ["vault.db", "vault.db-wal"] {
        let bytes = std::fs::read(f.dir.path().join(name)).unwrap_or_default();
        for needle in [
            format!("{MARK} a"),
            format!("{MARK} b"),
            format!("{MARK} task"),
        ] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "{needle} left in {name}"
            );
        }
    }
}

#[test]
fn an_owner_revision_of_an_agent_memory_is_attributed_and_not_verified() {
    let f = fx();
    let agent = f.agent("author");
    f.bind(&agent, "synthetic-provider", "trusted");
    let id = f
        .svc
        .create_memory(
            &agent,
            &f.ws,
            NewMemory {
                title: "codec".into(),
                content: "codec ALPHA".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .value
        .id;
    let origin = |m: &MemoryRecord| (m.body.source_kind, m.author_kind);
    assert_eq!(origin(&f.get(&id)), (SourceKind::Agent, SourceKind::Agent));
    f.label(&id, Privacy::Shareable);
    f.edit(&id, "codec BETA");
    let m = f.get(&id);
    assert_eq!(origin(&m), (SourceKind::Agent, SourceKind::User));
    assert_eq!(m.body.verification, Verification::Unverified);
    let s = f.session(&f.owner);
    let compiled = f.compile(&f.owner, req(&s.id));
    assert!(format!("{compiled:?}").contains("by_agent revised_by_user"));
    let patch = MemoryPatch {
        expected_revision: 2,
        content: Some("codec GAMMA".into()),
        ..Default::default()
    };
    f.svc
        .update_memory(&agent, &f.ws, &id, patch, None)
        .unwrap();
    assert_eq!(origin(&f.get(&id)), (SourceKind::Agent, SourceKind::Agent));
    let history = f.svc.history(&f.owner, &f.ws, &id, true).unwrap();
    let kinds: Vec<_> = history.iter().map(|e| e.author_kind).collect();
    assert_eq!(
        kinds,
        [SourceKind::Agent, SourceKind::User, SourceKind::Agent]
    );
}

/// The live miss (conversation C): synthetic records and the exact prompt of the retest.
fn lantern(f: &Fx) -> (String, String) {
    let a = f.mem(
        "Lantern: retry queue — HERON-1492 halka tampon kararları",
        "Kullanıcı kararları:\n- Lantern servisinin yeniden deneme kuyruğu HERON-1492 adlı bir halka tampon (ring buffer).\n- Kapasite: 128 slot.\n- Taşma politikası: dolunca en eski girdi silinir (overwrite oldest).\n- Taşma testinin adı: TERN-2433.\nSıradaki adım: TERN-2433 testini yazmak.",
    );
    let b = f.mem(
        "Lantern: ölü mektup arşivi — OSPREY-5127, 7 gün saklama, gece 03:00 temizleme işi",
        "Kullanıcı kararı: Lantern servisinde işlenemeyen ölü mektuplar OSPREY-5127 adlı arşivde yedi gün saklanacak. Silme mekanizması TTL değil, her gece 03:00'te çalışan aktif bir temizleme işi (cron job) olacak. Sıradaki adım: bu temizleme işinin testini yazmak.",
    );
    (a, b)
}

fn selected(f: &Fx, query: &str) -> Vec<String> {
    let s = f.session(&f.owner);
    let mut r = req(&s.id);
    r.query = Some(query.into());
    r.budget_tokens = Some(800);
    f.compile(&f.owner, r)
        .receipt
        .items
        .iter()
        .map(|i| i.memory_id.clone())
        .collect()
}

#[test]
fn multi_topic_queries_select_every_topic_whose_words_match_exactly() {
    let f = fx();
    let (a, b) = lantern(&f);
    let got = selected(&f, "ölü mektuplar ve kapasite");
    assert!(got.contains(&a) && got.contains(&b), "{got:?}");
}

/// Known defect, cause established: matching is by exact token. The prompt says `kuyruk`,
/// `kapasitesi` and `Lantern'da` (searched as the phrase "lantern da"); the record says `kuyruğu`,
/// `Kapasite` and `Lantern servisinin`. Not one term matches, so it is never a candidate: ranking,
/// budget and deduplication are not involved.
#[test]
fn the_observed_miss_is_a_candidate_retrieval_miss() {
    let f = fx();
    let (a, b) = lantern(&f);
    let prompt = "Lantern'da ölü mektuplar nasıl siliniyor ve kuyruk kapasitesi kaç?";
    assert_eq!(selected(&f, prompt), [b]);
    // each suffix form alone explains it
    for term in ["kuyruk", "kapasitesi", "Lantern'da"] {
        assert!(!selected(&f, term).contains(&a), "{term}");
    }
    for term in ["kuyruğu", "kapasite", "Lantern"] {
        assert!(selected(&f, term).contains(&a), "{term}");
    }
}

// -------------------------------------------------------------- extraction (ADR-0039)

fn extracting(mode: ExtractionMode, max_pending: u64) -> (Fx, Principal, String, String) {
    let f = fx();
    let project = f
        .svc
        .create_project(&f.owner, &f.ws, "synthetic")
        .unwrap()
        .id;
    let mut limits = f.limits.clone();
    limits.extraction.insert(
        project.clone(),
        ExtractionPolicy {
            mode,
            ..Default::default()
        },
    );
    limits.max_pending_candidates = max_pending;
    let mut f = f;
    f.limits = limits;
    let f = f.restart();
    let agent = f.agent("hooked");
    let session = f
        .svc
        .create_session(&agent, &f.ws, Some(&project), "synthetic-client")
        .unwrap()
        .id;
    (f, agent, project, session)
}

fn said(f: &Fx, agent: &Principal, session: &str, key: &str, text: &str) -> String {
    let mut e = ev(
        key,
        EventType::UserMessageCaptured,
        Some(session),
        serde_json::json!({"text": text}),
    );
    e.source_kind = "hook".into();
    f.submit(agent, e)
}

#[test]
fn an_interrupted_extraction_writes_nothing_and_a_retry_writes_once() {
    let (f, agent, _, session) = extracting(ExtractionMode::Balanced, 500);
    let event = said(
        &f,
        &agent,
        &session,
        "k",
        "We decided to freeze the schema. Let's use feature flags.",
    );
    f.store.faults().set(Some(Fault::AfterRevision));
    let r = f.process();
    assert_eq!(
        (r.processed, r.retried, r.promoted, r.pending),
        (0, 1, 0, 0)
    );
    assert_eq!((f.count("memories"), f.count("memory_candidates")), (0, 0));
    // a daemon restart between the attempts changes nothing
    let f = f.restart();
    let r = f.process();
    assert_eq!((r.promoted, r.pending), (1, 1));
    assert_eq!((f.count("memories"), f.count("memory_candidates")), (1, 2));
    assert_eq!(f.process().claimed, 0);
    // a replay of the same event is acknowledged as a duplicate and adds nothing
    let again = said(
        &f,
        &agent,
        &session,
        "k",
        "We decided to freeze the schema. Let's use feature flags.",
    );
    assert_eq!(again, event);
    assert_eq!(f.process().claimed, 0);
    assert_eq!(f.count("memories"), 1);
}

#[test]
fn candidates_are_owner_only_bounded_expiring_and_final_once_decided() {
    let (f, agent, _, session) = extracting(ExtractionMode::Manual, 2);
    said(
        &f,
        &agent,
        &session,
        "k",
        "We decided to freeze the schema. We prefer small pull requests. We must support Linux.",
    );
    let r = f.process();
    assert_eq!((r.promoted, r.pending, r.committed), (0, 2, 0));
    assert_eq!(f.count("memories"), 0);
    assert!(f.svc.list_candidates(&agent, &f.ws, None, None).is_err());
    let all = f.svc.list_candidates(&f.owner, &f.ws, None, None).unwrap();
    let over: Vec<_> = all.iter().filter(|k| k.state == "rejected").collect();
    assert_eq!(over.len(), 1, "the third exceeds the quota: {all:?}");
    assert!(over[0].text.is_none());
    let pending: Vec<_> = all.iter().filter(|k| k.state == "pending").collect();
    assert!(
        f.svc
            .decide_candidate(&agent, &f.ws, &pending[0].id, true)
            .is_err()
    );
    let done = f
        .svc
        .decide_candidate(&f.owner, &f.ws, &pending[0].id, true)
        .unwrap();
    assert_eq!((done.state.as_str(), done.text), ("promoted", None));
    let m = f.get(&done.memory_id.unwrap());
    assert_eq!(m.body.verification, Verification::Unverified);
    assert_eq!(m.body.content, pending[0].text.clone().unwrap());
    assert!(
        f.svc
            .decide_candidate(&f.owner, &f.ws, &pending[0].id, true)
            .is_err()
    );
    // the other one expires: its text goes and it cannot be approved
    let later = memory_core::time::now_us() + 15 * 24 * 3_600_000_000;
    f.svc.maintain(later).unwrap();
    let k = f
        .svc
        .list_candidates(&f.owner, &f.ws, Some("expired"), None)
        .unwrap();
    assert_eq!((k.len(), &k[0].text), (1, &None));
    assert!(
        f.svc
            .decide_candidate(&f.owner, &f.ws, &k[0].id, true)
            .is_err()
    );
    assert_eq!(f.count("memories"), 1);
}

#[test]
fn the_agent_write_policy_keeps_retries_authorization_and_other_principals_intact() {
    let mut f = fx();
    let project = f.svc.create_project(&f.owner, &f.ws, "demo").unwrap().id;
    f.limits.extraction.insert(
        project.clone(),
        ExtractionPolicy {
            mode: ExtractionMode::Balanced,
            ..Default::default()
        },
    );
    let f = f.restart();
    let (a, b) = (f.agent("writer"), f.agent("other"));
    for x in [&a, &b] {
        f.bind(x, "synthetic", "trusted");
        f.svc
            .set_default_sharing(&f.owner, &f.ws, &x.id, Privacy::TrustedAgents)
            .unwrap();
    }
    let session = f
        .svc
        .create_session(&a, &f.ws, Some(&project), "synthetic-client")
        .unwrap();
    let words = "Let's ship the Gamma importer separately";
    let new = |content: &str| NewMemory {
        project_id: Some(project.clone()),
        title: "synthetic".into(),
        content: content.into(),
        ..Default::default()
    };
    let before = "The Delta queue holds nine entries";
    let items = |key: &str| {
        let mut e = ev(
            key,
            EventType::AssistantMessageCaptured,
            Some(&session.id),
            json!({"candidates": [{"key": "g", "title": "queue", "content": before}]}),
        );
        e.project_id = Some(project.clone());
        e
    };
    // accepted before anything is waiting
    let first = f
        .svc
        .create_memory(&a, &f.ws, new(before), Some("once"))
        .unwrap();
    f.submit(&a, items("batch"));
    f.process();
    let mut said = msg("said", &format!("{words}."));
    (said.session_id, said.project_id, said.source_kind) = (
        Some(session.id.clone()),
        Some(project.clone()),
        "hook".into(),
    );
    f.submit(&a, said);
    // not yet processed: already held, though nothing matches by wording
    let early = f
        .svc
        .create_memory_from(&a, &f.ws, new("The sky is teal"), None, Some(&session.id))
        .unwrap();
    assert!(
        early
            .value
            .body
            .evidence
            .iter()
            .any(|e| e.reference == "kaiwen:held-for-review")
    );
    f.process();
    // retries replay; the same words as a new write are refused
    let again = f
        .svc
        .create_memory(&a, &f.ws, new(before), Some("once"))
        .unwrap();
    assert!(again.replayed && again.value.id == first.value.id);
    assert!(
        f.svc
            .submit_events(&a, &f.ws, vec![items("batch")])
            .unwrap()[0]
            .duplicate
    );
    let refused = |e: E| {
        assert!(
            matches!(
                e,
                E::Blocked {
                    code: "REVIEW_REQUIRED" | "ALREADY_RECORDED",
                    ..
                }
            ),
            "{e:?}"
        )
    };
    refused(
        f.svc
            .create_memory(&a, &f.ws, new(words), Some("twice"))
            .unwrap_err(),
    );
    refused(
        f.svc
            .submit_events(
                &a,
                &f.ws,
                vec![{
                    let mut e = items("batch-2");
                    e.payload["candidates"][0]["content"] = json!(words);
                    e
                }],
            )
            .unwrap_err(),
    );
    // another principal learns nothing about it
    f.svc.create_memory(&b, &f.ws, new(words), None).unwrap();
    // without the write grant the answer is about authority, not about the statement
    f.svc
        .set_grant(
            &f.owner,
            &f.ws,
            &a.id,
            Grant {
                read: true,
                write: false,
                verify: false,
                admin: false,
            },
        )
        .unwrap();
    let denied = f
        .svc
        .create_memory(&a, &f.ws, new(words), None)
        .unwrap_err();
    assert!(!matches!(denied, E::Blocked { .. }), "{denied:?}");
}

#[test]
fn resuming_finds_an_old_summary_and_offers_only_what_the_recipient_may_receive() {
    let f = fx();
    let agent = f.agent("claude");
    f.bind(&agent, "anthropic", "trusted");
    let save = |task: &str, privacy: Privacy| {
        let s = f.session(&f.owner);
        let mut input = checkpoint(task);
        input.privacy = Some(privacy);
        f.svc
            .create_checkpoint(&f.owner, &f.ws, &s.id, input)
            .unwrap()
            .0
            .id
    };
    let ids = |p: &Principal| -> Vec<String> {
        f.svc
            .resumable_checkpoints(p, &f.ws, None)
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect()
    };
    assert!(ids(&agent).is_empty());
    let shared = save("a summary agents may receive", Privacy::TrustedAgents);
    let private = save("a summary only this machine may read", Privacy::LocalOnly);
    let mut recovery = Vec::new();
    for _ in 0..15 {
        recovery.push(save(
            memory_core::event::RECOVERY_CHECKPOINT_TASK,
            Privacy::TrustedAgents,
        ));
    }
    let newest = recovery.last().unwrap().clone();
    // the withheld summary is neither offered nor mentioned
    assert_eq!(ids(&agent), [newest.clone(), shared.clone()]);
    assert_eq!(ids(&f.owner), [newest, private]);
    // what is offered can be handed over
    f.svc.handoff(&agent, &f.ws, &shared, None).unwrap();
    // no access, no answer
    let stranger = f
        .svc
        .create_principal(&f.owner, "stranger", PrincipalKind::Agent, false)
        .unwrap();
    let stranger = f.svc.authenticate(&stranger.token).unwrap();
    assert!(f.svc.resumable_checkpoints(&stranger, &f.ws, None).is_err());
}

// ------------------------------------------------------------------ ADR-0052 part A: label caps

fn label_of(f: &Fx, id: &str) -> Privacy {
    f.svc.sharing_policy(&f.owner, &f.ws).unwrap().label(id)
}

fn memory_ids(f: &Fx) -> Vec<String> {
    rusqlite::Connection::open(f.dir.path().join("vault.db"))
        .unwrap()
        .prepare("SELECT memory_id FROM current_state ORDER BY rid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A project that extracts automatically under `share`, and an agent whose DEFAULT label is
/// `trusted_agents`: the record extracted from a message takes the OWNER's extraction policy,
/// never the agent's default.
fn extracted_label(share: ExtractionShare) -> Privacy {
    let mut f = fx();
    let project = f.svc.create_project(&f.owner, &f.ws, "demo").unwrap().id;
    f.limits.extraction.insert(
        project.clone(),
        ExtractionPolicy {
            mode: ExtractionMode::Balanced,
            share,
        },
    );
    let f = f.restart();
    let agent = f.agent("hooked");
    f.bind(&agent, "synthetic", "trusted");
    f.svc
        .set_default_sharing(&f.owner, &f.ws, &agent.id, Privacy::TrustedAgents)
        .unwrap();
    let session = f
        .svc
        .create_session(&agent, &f.ws, Some(&project), "synthetic-client")
        .unwrap()
        .id;
    said(
        &f,
        &agent,
        &session,
        "k",
        "We decided to freeze the schema. Let's use feature flags.",
    );
    let r = f.process();
    assert_eq!(r.promoted, 1, "{r:?}");
    let ids = memory_ids(&f);
    assert_eq!(ids.len(), 1);
    label_of(&f, &ids[0])
}

#[test]
fn an_extracted_record_takes_the_owner_extraction_share_not_the_agent_default() {
    // owner policy "local_only" (the default) is a restriction the agent's permissive default
    // cannot override; owner policy "trusted_agents" is the one explicit way to share
    assert_eq!(
        extracted_label(ExtractionShare::LocalOnly),
        Privacy::LocalOnly
    );
    assert_eq!(
        extracted_label(ExtractionShare::TrustedAgents),
        Privacy::TrustedAgents
    );
}

#[test]
fn held_and_restricted_writes_stay_local_only_whatever_the_default_says() {
    let (f, agent, project, session) = extracting(ExtractionMode::Balanced, 500);
    f.bind(&agent, "synthetic", "trusted");
    f.svc
        .set_default_sharing(&f.owner, &f.ws, &agent.id, Privacy::TrustedAgents)
        .unwrap();
    let batch = |key: &str, title: &str| {
        let mut e = ev(
            key,
            EventType::AssistantMessageCaptured,
            Some(&session),
            json!({"candidates": [{"key": "g", "title": title, "content": format!("{title} content")}]}),
        );
        e.project_id = Some(project.clone());
        e
    };
    let new = |title: &str| NewMemory {
        project_id: Some(project.clone()),
        title: title.into(),
        content: format!("{title} content"),
        ..Default::default()
    };
    // nothing is waiting: structured candidates and a direct write take the default
    f.submit(&agent, batch("free", "Delta queue"));
    assert_eq!(f.process().committed, 1);
    let free = memory_ids(&f);
    assert_eq!(label_of(&f, &free[0]), Privacy::TrustedAgents);
    let direct = f
        .svc
        .create_memory(&agent, &f.ws, new("Epsilon cache"), None)
        .unwrap()
        .value
        .id;
    assert_eq!(label_of(&f, &direct), Privacy::TrustedAgents);
    // a user statement is captured and not yet processed: the conversation is held
    let mut said = msg("said", "Let's ship the Gamma importer separately.");
    (said.session_id, said.project_id, said.source_kind) =
        (Some(session.clone()), Some(project.clone()), "hook".into());
    f.submit(&agent, said);
    let held = f
        .svc
        .create_memory_from(&agent, &f.ws, new("Zeta bus"), None, Some(&session))
        .unwrap()
        .value
        .id;
    assert_eq!(label_of(&f, &held), Privacy::LocalOnly, "direct write");
    // processing leaves a candidate waiting: structured candidates are restricted as well
    f.process();
    f.submit(&agent, batch("later", "Theta ring"));
    f.process();
    let later = memory_ids(&f).into_iter().last().unwrap();
    assert_eq!(
        label_of(&f, &later),
        Privacy::LocalOnly,
        "structured candidates"
    );
    // the owner may still share it explicitly
    f.svc
        .set_sharing(&f.owner, &f.ws, &later, Privacy::TrustedAgents)
        .unwrap();
    assert_eq!(label_of(&f, &later), Privacy::TrustedAgents);
}

#[test]
fn explicit_owner_extraction_sharing_does_not_loosen_a_restricted_agent_write() {
    // the owner shares user-text extraction explicitly; an agent-authored write in the same held
    // conversation is a different operation, restricted to local_only whatever else is configured
    let mut f = fx();
    let project = f.svc.create_project(&f.owner, &f.ws, "demo").unwrap().id;
    f.limits.extraction.insert(
        project.clone(),
        ExtractionPolicy {
            mode: ExtractionMode::Balanced,
            share: ExtractionShare::TrustedAgents,
        },
    );
    let f = f.restart();
    let agent = f.agent("hooked");
    f.bind(&agent, "synthetic", "trusted");
    f.svc
        .set_default_sharing(&f.owner, &f.ws, &agent.id, Privacy::TrustedAgents)
        .unwrap();
    let session = f
        .svc
        .create_session(&agent, &f.ws, Some(&project), "synthetic-client")
        .unwrap()
        .id;
    said(
        &f,
        &agent,
        &session,
        "k",
        "We decided to freeze the schema. Let's use feature flags.",
    );
    let held = f
        .svc
        .create_memory_from(
            &agent,
            &f.ws,
            NewMemory {
                project_id: Some(project.clone()),
                title: "Agent note".into(),
                content: "agent authored content".into(),
                ..Default::default()
            },
            None,
            Some(&session),
        )
        .unwrap()
        .value
        .id;
    assert_eq!(label_of(&f, &held), Privacy::LocalOnly, "restricted write");
    let r = f.process();
    assert_eq!(r.promoted, 1, "{r:?}");
    let extracted: Vec<_> = memory_ids(&f).into_iter().filter(|i| *i != held).collect();
    assert_eq!(extracted.len(), 1);
    assert_eq!(
        label_of(&f, &extracted[0]),
        Privacy::TrustedAgents,
        "the owner's explicit extraction policy still applies to user text"
    );
    assert_eq!(label_of(&f, &held), Privacy::LocalOnly, "unchanged");
}
