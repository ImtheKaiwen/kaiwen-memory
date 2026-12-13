//! M3 operations: durable event inbox, transcript capture, consolidation of explicit candidates,
//! sessions, checkpoints, handoff, the sharing firewall, context compilation, receipts and replay.
//! Same rules as every other operation: access check first, validation, trust rules, atomic writes
//! through the storage port. Nothing here calls a model, a network or a tool.

use super::disclosure::{PolicyView, ViewLabels};
use super::*;
use crate::capture::{CaptureError, check_path, read_chunk, source_key};
use crate::consolidate::statements;
use crate::context::*;
use crate::event::RECOVERY_CHECKPOINT_TASK;
use crate::event::*;
use crate::extract::{
    Class, ExtractionMode, ExtractionPolicy, ExtractionShare, GENERATOR, Likeness, RULES_VERSION,
    extract, likeness,
};
use crate::inbox::*;
use crate::inbox::{RedactionReport, RedactionRequest};
use crate::operation::OperationContext;
use crate::redact::{redact, redact_json};
use crate::review::{self, DependencyReview};
use crate::search::{
    Eligibility, Expansion, ProjectScope, expansion_terms, prefix_clauses, query_clauses,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

const MAX_BATCH: usize = 100;

/// The digest an event is recognised by, and its stored (redacted) payload. No validation and no
/// state read, so that a repeat can be compared with what was recorded whatever has changed since.
pub(super) fn event_digest(i: &EventInput) -> (String, serde_json::Value) {
    let mut payload = i.payload.clone();
    redact_json(&mut payload);
    let privacy = i.privacy.unwrap_or(Privacy::LocalOnly);
    let sha = sha256_hex(
        serde_json::json!({
            "type": i.event_type.as_str(), "session": i.session_id, "project": i.project_id,
            "client": [&i.client_type, &i.client_version], "ts": i.event_ts,
            "source": [&i.source_kind, &i.source_ref, i.source_offset.map(|o| o.to_string())],
            "privacy": privacy.as_str(), "payload": payload,
        })
        .to_string()
        .as_bytes(),
    );
    (sha, payload)
}
const MAX_CHUNKS_PER_CALL: usize = 20;

#[derive(Clone, Debug)]
pub struct CapturePolicy {
    /// Only files inside these directories can be captured. Empty = capture disabled.
    pub allowed_roots: Vec<PathBuf>,
    pub assistant_messages: bool,
    pub tool_results: bool,
}

impl Default for CapturePolicy {
    fn default() -> Self {
        Self {
            allowed_roots: Vec::new(),
            assistant_messages: true,
            tool_results: true,
        }
    }
}

/// What a client submits. Identity and workspace are NOT part of it.
#[derive(Clone, Debug)]
pub struct EventInput {
    pub protocol: String,
    pub idempotency_key: String,
    pub event_type: EventType,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub client_type: String,
    pub client_version: Option<String>,
    pub event_ts: Option<String>,
    pub source_kind: String,
    pub source_ref: String,
    pub source_offset: Option<u64>,
    pub privacy: Option<Privacy>,
    pub payload: serde_json::Value,
}

/// Durable acceptance: the event is committed. It says nothing about processing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventAck {
    pub event_id: String,
    pub state: EventState,
    pub duplicate: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessReport {
    pub claimed: u32,
    pub processed: u32,
    /// Processed events that produced a structured-memory commit.
    pub committed: u32,
    pub retried: u32,
    pub quarantined: u32,
    /// Extracted statements committed as memory, waiting for the owner, or already recorded.
    pub promoted: u32,
    pub pending: u32,
    pub duplicates: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureReport {
    pub accepted: u64,
    pub duplicates: u64,
    pub quarantined: u64,
    pub skipped_by_policy: u64,
    pub offset: u64,
    pub unread_bytes: u64,
    /// `truncated` or `replaced` when reading restarted from the beginning.
    pub reset: Option<String>,
    pub more: bool,
}

#[derive(Clone, Debug)]
pub struct CheckpointInput {
    pub body: CheckpointBody,
    pub trigger: CheckpointTrigger,
    pub privacy: Option<Privacy>,
}

#[derive(Clone, Debug)]
pub struct CheckpointStatus {
    pub checkpoint: Checkpoint,
    pub outdated: bool,
    /// Why, naming only records the caller may see.
    pub reasons: Vec<String>,
    /// `current`, `stale` (a referenced record changed) or `needs_review` (nothing to check the
    /// summary against, and memory changed).
    pub freshness: &'static str,
}

#[derive(Clone, Debug)]
pub struct Handoff {
    pub status: CheckpointStatus,
    pub destination: String,
    /// Deterministic data package. It grants no permission and requests no action.
    pub text: String,
    pub context_sha256: String,
    /// Some referenced records are not available to this recipient.
    pub incomplete: bool,
    /// The receipt, when the handoff was requested for a session.
    pub context_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CompileInput {
    pub session_id: String,
    pub query: Option<String>,
    pub project_id: Option<String>,
    pub profile: Profile,
    pub budget_tokens: Option<usize>,
    pub max_bytes: Option<usize>,
    /// `local` or a registered provider name; can only narrow an agent's binding.
    pub destination: Option<String>,
    pub include_historical: bool,
    /// Ask for a delta against this previously CONFIRMED context.
    pub base_context_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Compiled {
    /// The exact internal receipt. Its `head_seq` is canonical and NOT for the caller as such:
    /// an adapter shows `commit_seq`.
    pub receipt: Receipt,
    pub text: String,
    /// The commit as the caller may be told it. `None`: withheld (a restricted caller would learn
    /// from the number that commits it may not see exist).
    pub commit_seq: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct ReceiptView {
    pub receipt: Receipt,
    /// As [`Compiled::commit_seq`], decided for the present reader.
    pub commit_seq: Option<u64>,
    /// Entries were removed because the caller may no longer see them.
    pub redacted: bool,
}

#[derive(Clone, Debug)]
pub struct Replay {
    pub context_id: String,
    /// `exact` (byte-identical, hash verified), `partial` or `unavailable`.
    pub fidelity: &'static str,
    pub text: String,
    pub reasons: Vec<String>,
    /// Replayed records that are no longer current. Historical output is not current fact.
    pub now_invalid: Vec<String>,
}

/// What extraction adds when an event is finished.
#[derive(Default)]
struct Extraction {
    commit: Option<CommitRequest>,
    candidates: Vec<MemoryCandidate>,
    labels: Vec<(String, String, String)>,
}

/// `(a record saying the same, whether a related one exists)`.
fn compare(existing: Option<&[MemoryRecord]>, text: &str) -> (Option<String>, bool) {
    let mut related = false;
    for m in existing.unwrap_or_default() {
        match likeness(&m.body.content, text) {
            Likeness::Same => return (Some(m.id.clone()), false),
            Likeness::Related => related = true,
            Likeness::Different => {}
        }
    }
    (None, related)
}

/// Why a record written from a held conversation stays `local_only` (ADR-0040).
pub(crate) fn held_note() -> Evidence {
    Evidence {
        kind: "other".into(),
        reference: "kaiwen:held-for-review".into(),
        note: Some(
            "kept local_only: a statement of this conversation is awaiting review or was not approved"
                .into(),
        ),
    }
}

/// One structured memory candidate supplied inside an event payload.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    key: String,
    kind: Option<String>,
    title: String,
    content: String,
    importance: Option<u8>,
    /// Keys of earlier candidates in the same event, or existing memory ids.
    #[serde(default)]
    depends_on: Vec<String>,
    /// Set only by this service, to derive an identity from content instead of the event.
    #[serde(skip)]
    id: Option<String>,
}

pub(super) fn printable(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| (0x21..0x7f).contains(&b))
}

fn derived(prefix: &str, parts: &[&str]) -> String {
    let joined = serde_json::to_string(parts).unwrap_or_default();
    format!("{prefix}_{}", &sha256_hex(joined.as_bytes())[..32])
}

pub(super) fn grant_label(g: Grant) -> String {
    [
        (g.read, 'r'),
        (g.write, 'w'),
        (g.verify, 'v'),
        (g.admin, 'a'),
    ]
    .iter()
    .map(|(on, c)| if *on { *c } else { '-' })
    .collect()
}

fn level(d: &Destination) -> u8 {
    match d {
        Destination::Local => 2,
        Destination::Trusted(_) => 1,
        Destination::External(_) => 0,
    }
}

fn provider(policy: &SharingPolicy, name: &str) -> Option<Destination> {
    if name == "local" {
        return Some(Destination::Local);
    }
    match policy.providers.get(name).map(String::as_str) {
        Some("trusted") => Some(Destination::Trusted(name.into())),
        Some("external") => Some(Destination::External(name.into())),
        _ => None,
    }
}

fn unknown_destination() -> E {
    E::Blocked {
        code: "SHARING_POLICY_UNKNOWN",
        message: "the destination or its sharing policy is unknown: nothing is shared until the workspace owner configures it".into(),
        items: Vec::new(),
    }
}

/// How often a compilation is taken again when its basis moves before the receipt is recorded.
const COMPILE_TRIES: usize = 3;

fn redaction_pending(e: &E) -> bool {
    matches!(
        e,
        E::Blocked {
            code: "REDACTION_PENDING",
            ..
        }
    )
}

/// The read says nothing about the record: it may exist and be readable later.
fn unreadable_now(e: &E) -> bool {
    redaction_pending(e) || matches!(e, E::Timeout | E::QueueFull | E::Internal(_))
}

pub(super) fn stale() -> E {
    E::Blocked {
        code: "COMPILATION_STALE",
        message: "the basis of the package changed while it was made".into(),
        items: Vec::new(),
    }
}

/// The destination is decided from server-side policy. Agents cannot widen their binding.
pub(super) fn destination(
    p: &Principal,
    policy: &SharingPolicy,
    requested: Option<&str>,
) -> Result<Destination, E> {
    let bound = match p.kind {
        PrincipalKind::User => Destination::Local,
        PrincipalKind::Agent => policy
            .bindings
            .get(&p.id)
            .and_then(|b| provider(policy, b))
            .ok_or_else(unknown_destination)?,
    };
    let Some(r) = requested else {
        return Ok(bound);
    };
    let wanted = provider(policy, r).ok_or_else(unknown_destination)?;
    if wanted == bound || level(&wanted) < level(&bound) {
        Ok(wanted)
    } else {
        Err(E::Forbidden(
            "the requested destination is wider than the one bound to this principal".into(),
        ))
    }
}

/// A permanent failure quarantines an event at once; anything else is retried a bounded number of
/// times.
fn permanent(e: &E) -> bool {
    !matches!(
        e,
        E::Conflict { .. }
            | E::QueueFull
            | E::Timeout
            | E::Internal(_)
            // the sharing policy moved while the event was in flight: nothing was written, and
            // the next attempt decides again under the then-current policy (ADR-0052)
            | E::Blocked {
                // an owed redaction withholds the workspace: the event is decided after it
                code: "POLICY_CHANGED" | "REDACTION_PENDING",
                ..
            }
    )
}

impl<S: Store> MemoryService<S> {
    pub(super) fn m3(&self, cmd: M3Command) -> Result<M3Outcome, E> {
        match self
            .store
            .submit(WriteCommand::M3(Box::new(cmd)))
            .map_err(map)?
        {
            WriteOutcome::M3(o) => Ok(o),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub(super) fn project_in(&self, ws: &str, project: Option<&str>) -> Result<(), E> {
        if let Some(pid) = project
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid(
                "project_id",
                "unknown project in this workspace",
            ));
        }
        Ok(())
    }

    /// Whether the caller may be told the workspace's commit head (a number that moves with every
    /// commit, hidden ones included). An adapter asks before it shows one.
    /// False whenever that cannot be established.
    pub fn head_disclosed(&self, p: &Principal, ws: &str) -> bool {
        self.visibility(p, ws).is_ok_and(|v| v.unrestricted())
    }

    /// The commit of a receipt as this reader may be told it: exact for an unrestricted reader;
    /// otherwise only a commit the caller itself was allowed to name (historical compilation).
    pub(super) fn receipt_commit(&self, p: &Principal, ws: &str, r: &Receipt) -> Option<u64> {
        if self.head_disclosed(p, ws) {
            return Some(r.head_seq);
        }
        r.retrieval.as_ref().and_then(|b| b.snapshot_seq)
    }

    /// Repeat a compilation whose basis moved before its receipt was recorded (bounded). Nothing
    /// is returned unless a receipt was recorded under the authorization it was compiled with.
    pub(super) fn settled<T>(&self, mut f: impl FnMut() -> Result<T, E>) -> Result<T, E> {
        for _ in 0..COMPILE_TRIES {
            match f() {
                Err(E::Blocked {
                    code: "COMPILATION_STALE",
                    ..
                }) => {}
                r => return r,
            }
        }
        Err(E::Blocked {
            code: "POLICY_CHANGING",
            message:
                "access, the sharing policy, the session or a redaction is changing: try again"
                    .into(),
            items: vec![],
        })
    }

    /// An answer assembled from SEVERAL reads: handed out only if no redaction of the workspace
    /// was applied, or is owed, between the first and the last of them (each read alone is
    /// protected by the store; text taken from an earlier one would not be). Otherwise the whole
    /// answer is made again (bounded).
    pub(super) fn coherent<T>(
        &self,
        p: &Principal,
        ws: &str,
        mut f: impl FnMut() -> Result<T, E>,
    ) -> Result<T, E> {
        self.access(p, ws, Need::Read)?;
        self.settled(|| {
            let before = self.store.redaction_count(ws).map_err(map)?;
            let out = f()?;
            if self.store.redaction_count(ws).map_err(map)? != before {
                return Err(stale());
            }
            Ok(out)
        })
    }

    pub(super) fn save_receipt(&self, receipt: &Receipt, basis: ReceiptBasis) -> Result<(), E> {
        self.m3(M3Command::SaveReceipt(Box::new(ReceiptSave {
            receipt: receipt.clone(),
            basis,
            quota: self.limits.quotas.max_receipts_per_workspace,
        })))?;
        Ok(())
    }

    pub(super) fn own_session(&self, p: &Principal, ws: &str, id: &str) -> Result<Session, E> {
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        self.store
            .get_session(ws, id)
            .map_err(map)?
            .filter(|s| s.principal_id == p.id)
            .ok_or(E::NotFound)
    }

    pub(super) fn user_admin(&self, p: &Principal, ws: &str) -> Result<(), E> {
        self.access(p, ws, Need::Admin)?;
        if p.kind != PrincipalKind::User {
            return Err(E::Forbidden("a user principal is required".into()));
        }
        Ok(())
    }

    // ------------------------------------------------------------------ sharing policy

    fn set_policy(
        &self,
        p: &Principal,
        ws: &str,
        subject_kind: &'static str,
        subject: &str,
        value: &str,
    ) -> Result<u64, E> {
        match self.m3(M3Command::SetPolicy {
            workspace_id: ws.into(),
            subject_kind,
            subject: subject.into(),
            value: value.into(),
            changed_by: p.id.clone(),
            now_us: now_us(),
        })? {
            M3Outcome::Policy(rev) => Ok(rev),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// Register a provider as `trusted` or `external` (or `none` to forget it).
    pub fn set_provider(&self, p: &Principal, ws: &str, name: &str, lvl: &str) -> Result<u64, E> {
        self.user_admin(p, ws)?;
        if !printable(name, 64) || name == "local" {
            return Err(E::invalid("name", "1-64 printable characters, not `local`"));
        }
        if !["trusted", "external", "none"].contains(&lvl) {
            return Err(E::invalid("level", "trusted, external or none"));
        }
        self.set_policy(p, ws, "provider", name, lvl)
    }

    /// Attest where a principal's context goes: `local`, a registered provider, or `none`.
    pub fn set_binding(
        &self,
        p: &Principal,
        ws: &str,
        principal_id: &str,
        target: &str,
    ) -> Result<u64, E> {
        self.user_admin(p, ws)?;
        if !is_valid_id(principal_id) || !self.store.principal_exists(principal_id).map_err(map)? {
            return Err(E::invalid("principal_id", "unknown principal"));
        }
        let policy = self.store.sharing_routes(ws).map_err(map)?;
        if target != "none" && provider(&policy, target).is_none() {
            return Err(E::invalid("destination", "register the provider first"));
        }
        self.set_policy(p, ws, "binding", principal_id, target)
    }

    /// Label what may leave the machine for one memory. Only a user with the verify grant.
    pub fn set_sharing(
        &self,
        p: &Principal,
        ws: &str,
        memory_id: &str,
        privacy: Privacy,
    ) -> Result<u64, E> {
        let grant = self.access(p, ws, Need::Write)?;
        if p.kind != PrincipalKind::User || !grant.verify {
            return Err(E::Forbidden(
                "only a user with the verify grant may change sharing labels".into(),
            ));
        }
        self.get_memory(p, ws, memory_id)?;
        self.set_policy(p, ws, "label", memory_id, privacy.as_str())
    }

    /// The label that records CREATED by an agent principal receive. Without one they stay
    /// `local_only`, so a provider-bound agent cannot read back what it wrote.
    pub fn set_default_sharing(
        &self,
        p: &Principal,
        ws: &str,
        principal_id: &str,
        privacy: Privacy,
    ) -> Result<u64, E> {
        let grant = self.access(p, ws, Need::Write)?;
        if p.kind != PrincipalKind::User || !grant.verify {
            return Err(E::Forbidden(
                "only a user with the verify grant may change sharing labels".into(),
            ));
        }
        if !is_valid_id(principal_id) || !self.store.principal_exists(principal_id).map_err(map)? {
            return Err(E::invalid("principal_id", "unknown principal"));
        }
        self.set_policy(
            p,
            ws,
            "label",
            &format!("default:{principal_id}"),
            privacy.as_str(),
        )
    }

    pub fn sharing_policy(&self, p: &Principal, ws: &str) -> Result<SharingPolicy, E> {
        self.user_admin(p, ws)?;
        self.store.sharing_policy(ws).map_err(map)
    }

    // ------------------------------------------------------------------ event inbox

    fn event_record(&self, p: &Principal, ws: &str, i: EventInput) -> Result<EventRecord, E> {
        if i.protocol != PROTOCOL {
            return Err(E::invalid("protocol", "unsupported event protocol"));
        }
        if !printable(&i.idempotency_key, 128) {
            return Err(E::invalid(
                "idempotency_key",
                "1-128 printable ASCII characters",
            ));
        }
        for (f, v, max) in [
            ("client.type", &i.client_type, 64),
            ("source.kind", &i.source_kind, 32),
            ("source.ref", &i.source_ref, 256),
        ] {
            if !printable(v, max) {
                return Err(E::invalid(f, "printable ASCII, bounded length"));
            }
        }
        if i.client_version.as_ref().is_some_and(|v| !printable(v, 64)) {
            return Err(E::invalid("client.version", "printable ASCII"));
        }
        if i.event_ts.as_ref().is_some_and(|t| !is_rfc3339_utc(t)) {
            return Err(E::invalid("event_ts", "RFC 3339 UTC timestamp required"));
        }
        self.project_in(ws, i.project_id.as_deref())?;
        let mut project = i.project_id.clone();
        if let Some(sid) = &i.session_id {
            let s = self
                .own_session(p, ws, sid)
                .map_err(|_| E::invalid("session_id", "unknown session of this principal"))?;
            if project.is_some() && s.project_id != project {
                return Err(E::invalid(
                    "project_id",
                    "differs from the session's project",
                ));
            }
            project = s.project_id;
        }
        if !i.payload.is_object() {
            return Err(E::invalid("payload", "must be an object"));
        }
        if i.payload.to_string().len() > MAX_EVENT_PAYLOAD_BYTES {
            return Err(E::PayloadTooLarge(format!(
                "event payload exceeds {MAX_EVENT_PAYLOAD_BYTES} bytes"
            )));
        }
        let (sha, payload) = event_digest(&i);
        let privacy = i.privacy.unwrap_or(Privacy::LocalOnly);
        let now = now_us();
        Ok(EventRecord {
            workspace_id: ws.into(),
            id: derived("evt", &[ws, &p.id, &i.idempotency_key]),
            principal_id: p.id.clone(),
            project_id: project,
            session_id: i.session_id,
            protocol: i.protocol,
            event_type: i.event_type,
            client_type: i.client_type,
            client_version: i.client_version,
            event_ts: i
                .event_ts
                .unwrap_or_else(|| crate::time::rfc3339_from_us(now)),
            ingested_at_us: now,
            source_kind: i.source_kind,
            source_ref: i.source_ref,
            source_offset: i.source_offset,
            privacy,
            idempotency_key: i.idempotency_key,
            payload_sha256: sha,
            payload: Some(payload),
            state: EventState::Accepted,
            attempts: 0,
            reason: None,
            processed_commit_seq: None,
        })
    }

    fn accept(
        &self,
        events: Vec<EventRecord>,
        cursor: Option<CursorAdvance>,
        operation: Option<&OperationContext>,
    ) -> Result<Vec<EventAck>, E> {
        match self.m3(M3Command::AcceptEvents {
            events,
            cursor,
            limits: self.limits.events,
            operation: operation.cloned(),
        })? {
            M3Outcome::Accepted(v) => Ok(v
                .into_iter()
                .map(|(event_id, state, duplicate)| EventAck {
                    event_id,
                    state,
                    duplicate,
                })
                .collect()),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// Returns only after the events are committed. The batch is all-or-nothing.
    pub fn submit_events(
        &self,
        p: &Principal,
        ws: &str,
        inputs: Vec<EventInput>,
    ) -> Result<Vec<EventAck>, E> {
        if (inputs.iter()).any(|i| i.idempotency_key.starts_with(crate::operation::KEY_PREFIX)) {
            return Err(E::invalid(
                "idempotency_key",
                "this prefix is reserved for logical operations",
            ));
        }
        self.submit_events_as(p, ws, inputs, None)
    }

    pub(super) fn submit_events_as(
        &self,
        p: &Principal,
        ws: &str,
        inputs: Vec<EventInput>,
        operation: Option<&OperationContext>,
    ) -> Result<Vec<EventAck>, E> {
        self.access(p, ws, Need::Write)?;
        if inputs.is_empty() || inputs.len() > MAX_BATCH {
            return Err(E::invalid("events", "1-100 events"));
        }
        // a batch that was accepted already is answered, not judged again
        let replay = match operation {
            Some(op) => self.store.operation_completed(ws, &p.id, op).map_err(map)?,
            None => false,
        };
        let records = inputs
            .into_iter()
            .map(|i| self.event_record(p, ws, i))
            .collect::<Result<Vec<_>, _>>()?;
        if self.screened(p) && !replay {
            for e in &records {
                self.screen_event(p, e)?;
            }
        }
        self.accept(records, None, operation)
    }

    /// Own events; a user workspace administrator sees all.
    pub fn get_event(&self, p: &Principal, ws: &str, id: &str) -> Result<EventRecord, E> {
        self.access(p, ws, Need::Read)?;
        let all = self.user_admin(p, ws).is_ok();
        self.store
            .get_event(ws, id)
            .map_err(map)?
            .filter(|e| all || e.principal_id == p.id)
            .ok_or(E::NotFound)
    }

    pub fn list_events(
        &self,
        p: &Principal,
        ws: &str,
        state: Option<EventState>,
        limit: Option<usize>,
    ) -> Result<Vec<EventRecord>, E> {
        self.access(p, ws, Need::Read)?;
        let all = self.user_admin(p, ws).is_ok();
        self.store
            .list_events(
                ws,
                (!all).then_some(p.id.as_str()),
                state,
                self.limit(limit)?,
            )
            .map_err(map)
    }

    /// Operator decision on a quarantined event: retry it or discard it for good.
    pub fn resolve_quarantine(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        retry: bool,
    ) -> Result<EventRecord, E> {
        self.user_admin(p, ws)?;
        self.get_event(p, ws, id)?;
        self.m3(M3Command::TransitionEvent {
            workspace_id: ws.into(),
            event_id: id.into(),
            from: EventState::Quarantined,
            to: if retry {
                EventState::Accepted
            } else {
                EventState::Rejected
            },
            reason: (!retry).then(|| "discarded by an administrator".into()),
            now_us: now_us(),
        })?;
        self.get_event(p, ws, id)
    }

    pub fn process_events(
        &self,
        p: &Principal,
        ws: &str,
        limit: Option<usize>,
    ) -> Result<ProcessReport, E> {
        self.access(p, ws, Need::Write)?;
        if p.kind != PrincipalKind::User {
            // the report counts other principals' events
            return Err(E::Forbidden("a user principal is required".into()));
        }
        self.process_pending(Some(ws), self.limit(limit)?)
    }

    /// Process accepted events, each under the authority its SUBMITTER has now.
    pub fn process_pending(&self, ws: Option<&str>, limit: usize) -> Result<ProcessReport, E> {
        let M3Outcome::Claimed(events) = self.m3(M3Command::ClaimEvents {
            workspace_id: ws.map(str::to_string),
            limit,
            now_us: now_us(),
        })?
        else {
            return Err(E::Internal("unexpected outcome".into()));
        };
        let mut r = ProcessReport {
            claimed: events.len() as u32,
            ..ProcessReport::default()
        };
        for e in events {
            // read BEFORE the decisions it guards; the writer compares it inside the commit
            let submitter = self.store.principal(&e.principal_id).map_err(map)?;
            let gate = match &submitter {
                Some(s) if s.kind == PrincipalKind::Agent => Some(
                    self.store
                        .policy_gate(&e.workspace_id, &s.id)
                        .map_err(map)?,
                ),
                _ => None,
            };
            // the check for an identical record and the commit must not interleave with an
            // agent's own write
            let guard = (!self.limits.extraction.is_empty()).then(|| self.extraction_guard());
            let mut restricted = false;
            // records extracted from message text may be pasted material: they stay local_only
            // until the owner shares them, whatever the principal's default label says
            let extracted = e.event_type == EventType::UserMessageCaptured
                && e.payload.as_ref().is_none_or(|p| p["candidates"].is_null());
            let mut counts = (0u32, 0u32, 0u32);
            let result =
                self.consolidate(&e, &mut restricted)
                    .and_then(|(mut commit, checkpoint)| {
                        let mut extraction = Extraction::default();
                        if commit.is_none() && checkpoint.is_none() {
                            extraction = self.extract_event(&e)?;
                            commit = extraction.commit.take();
                        }
                        for k in &extraction.candidates {
                            match k.state.as_str() {
                                "promoted" => counts.0 += 1,
                                "pending" => counts.1 += 1,
                                "duplicate" => counts.2 += 1,
                                _ => {}
                            }
                        }
                        // the default label is part of the commit (ADR-0052); text extracted
                        // from messages and restricted conversations get none
                        if let Some(c) = commit.as_mut() {
                            c.initial_label = gate.map(|gate| InitialLabel {
                                cap: if extracted || restricted {
                                    Privacy::LocalOnly
                                } else {
                                    Privacy::Shareable
                                },
                                gate,
                                needs_read: false,
                            });
                        }
                        self.m3(M3Command::FinishEvent {
                            workspace_id: e.workspace_id.clone(),
                            event_id: e.id.clone(),
                            commit,
                            checkpoint,
                            candidates: extraction.candidates,
                            labels: extraction.labels,
                            max_pending: self.limits.max_pending_candidates,
                            now_us: now_us(),
                        })
                    });
            drop(guard);
            match result {
                Ok(o) => {
                    // best effort: a refused checkpoint never turns a processed event into a failure
                    let _ = self.auto_checkpoint(&e);
                    r.processed += 1;
                    if matches!(o, M3Outcome::Finished(Some(_))) {
                        r.committed += 1;
                    }
                    r.promoted += counts.0;
                    r.pending += counts.1;
                    r.duplicates += counts.2;
                }
                Err(err) => {
                    // an owed redaction is no fault of the event, whichever attempt this was
                    let give_up = !redaction_pending(&err)
                        && (permanent(&err) || e.attempts >= self.limits.events.max_attempts);
                    let to = if give_up {
                        r.quarantined += 1;
                        EventState::Quarantined
                    } else {
                        r.retried += 1;
                        EventState::Accepted
                    };
                    let reason: String = redact(&format!("{}: {err}", err.code()))
                        .0
                        .chars()
                        .take(200)
                        .collect();
                    match self.m3(M3Command::TransitionEvent {
                        workspace_id: e.workspace_id.clone(),
                        event_id: e.id.clone(),
                        from: EventState::Processing,
                        to,
                        reason: Some(reason),
                        now_us: now_us(),
                    }) {
                        // taken away meanwhile (purged): the rest of the batch still runs
                        Ok(_)
                        | Err(E::Blocked {
                            code: "EVENT_STATE_CONFLICT",
                            ..
                        }) => {}
                        Err(other) => return Err(other),
                    }
                }
            }
        }
        Ok(r)
    }

    /// Deterministic consolidation: explicit structured candidates, and explicitly marked lines of
    /// a hook-captured user message, become memory. No text is interpreted and nothing is inferred.
    fn consolidate(
        &self,
        e: &EventRecord,
        restricted: &mut bool,
    ) -> Result<(Option<CommitRequest>, Option<CheckpointDraft>), E> {
        let Some(payload) = &e.payload else {
            return Ok((None, None));
        };
        let has_candidates = !payload["candidates"].is_null();
        let has_checkpoint =
            e.event_type == EventType::CheckpointRequested && !payload["checkpoint"].is_null();
        if !has_candidates && !has_checkpoint {
            // a project with an extraction policy is handled by `extract_event` instead
            if self.extraction_policy(e).is_some() {
                return Ok((None, None));
            }
            return Ok((self.statement_commit(e)?, None));
        }
        let p = self
            .store
            .principal(&e.principal_id)
            .map_err(map)?
            .ok_or_else(|| E::Forbidden("the submitting principal is revoked".into()))?;
        let ws = e.workspace_id.as_str();
        let grant = self.access(&p, ws, Need::Write)?;
        let commit = if has_candidates {
            let list: Vec<Candidate> = serde_json::from_value(payload["candidates"].clone())
                .map_err(|_| E::invalid("candidates", "does not match the candidate shape"))?;
            let mut held = false;
            if self.screened(&p) {
                let texts: Vec<&str> = list
                    .iter()
                    .flat_map(|c| [c.title.as_str(), c.content.as_str()])
                    .collect();
                let session = e.session_id.as_deref();
                self.refuse_recognised(&p, ws, e.project_id.as_deref(), session, &texts, true)?;
                held = self.held(&p, ws, session)?;
            }
            *restricted = held;
            Some(self.candidate_commit(&p, grant, e, list, held)?)
        } else {
            None
        };
        let checkpoint = if has_checkpoint {
            let sid = e
                .session_id
                .as_deref()
                .ok_or_else(|| E::invalid("session_id", "a checkpoint needs a session"))?;
            let body: CheckpointBody = serde_json::from_value(payload["checkpoint"].clone())
                .map_err(|_| E::invalid("checkpoint", "does not match the checkpoint shape"))?;
            let privacy = self.checkpoint_privacy(&p, ws, sid, &body, None)?;
            Some(self.draft(
                &p,
                ws,
                sid,
                CheckpointInput {
                    body,
                    trigger: CheckpointTrigger::StateChange,
                    privacy,
                },
            )?)
        } else {
            None
        };
        Ok((commit, checkpoint))
    }

    fn candidate_commit(
        &self,
        p: &Principal,
        grant: Grant,
        e: &EventRecord,
        list: Vec<Candidate>,
        held: bool,
    ) -> Result<CommitRequest, E> {
        let ws = e.workspace_id.as_str();
        if list.is_empty() || list.len() > MAX_CANDIDATES {
            return Err(E::invalid("candidates", "1-20 candidates"));
        }
        let evidence_kind = if e.event_type == EventType::ToolResultCaptured {
            "tool_result"
        } else {
            "other"
        };
        // a model call is also linked to the user message it followed
        let origin = match &e.session_id {
            Some(sid) if p.kind == PrincipalKind::Agent && e.source_kind == "mcp" => {
                Some(self.origin_before(p, ws, sid, e.ingested_at_us)?)
            }
            _ => None,
        };
        let mut ops = Vec::new();
        let mut keys: Vec<(String, String)> = Vec::new();
        for c in list {
            if !printable(&c.key, 64) || keys.iter().any(|(k, _)| *k == c.key) {
                return Err(E::invalid("candidates.key", "unique printable keys"));
            }
            let kind = match &c.kind {
                Some(k) => MemoryKind::parse(k)
                    .ok_or_else(|| E::invalid("candidates.kind", "unknown kind"))?,
                None => MemoryKind::Observation,
            };
            self.check_text(&c.title, &c.content)?;
            let importance = c.importance.unwrap_or(50);
            if importance > 100 || c.depends_on.len() > 20 {
                return Err(E::invalid("candidates", "importance or dependency bounds"));
            }
            let mut evidence = vec![Evidence {
                kind: evidence_kind.into(),
                reference: format!("event:{}", e.id),
                note: None,
            }];
            evidence.extend(origin.clone());
            if held {
                evidence.push(held_note());
            }
            // an event never confirms anything: always unverified
            self.check_trust(p, grant, kind, Verification::Unverified, &evidence)?;
            let id =
                c.id.clone()
                    .unwrap_or_else(|| derived("mem", &[&e.id, &c.key]));
            let body = RevisionBody {
                project_id: e.project_id.clone(),
                kind,
                title: c.title.trim().to_string(),
                content: c.content,
                status: Status::Active,
                importance,
                pinned: false,
                verification: Verification::Unverified,
                source_kind: Self::source(p),
                evidence,
                valid_from: None,
                valid_to: None,
            };
            ops.push(CommitOp::Memory(MemoryChange::Create {
                memory_id: id.clone(),
                body: body.clone(),
            }));
            ops.extend(self.evidence_ops(p, grant, &id, 1, &body.evidence));
            for d in &c.depends_on {
                let (dst, dst_rev) = match keys.iter().find(|(k, _)| k == d) {
                    Some((_, created)) => (created.clone(), 1),
                    None => {
                        let m = self
                            .get_memory(p, ws, d)
                            .map_err(|_| E::invalid("depends_on", "unknown dependency"))?;
                        if m.body.status != Status::Active || m.validity != Validity::Current {
                            return Err(E::invalid("depends_on", "the support is not current"));
                        }
                        (m.id, m.rev)
                    }
                };
                ops.push(CommitOp::AddRelation(NewRelation {
                    id: derived("rel", &[&id, &dst]),
                    kind: RelationKind::DependsOn,
                    src: id.clone(),
                    dst,
                    src_rev: 1,
                    dst_rev,
                    bind_revision: true,
                }));
            }
            keys.push((c.key, id));
        }
        Ok(self.commit_request(
            p,
            ws,
            Some(format!("event:{}", e.id)),
            e.payload_sha256.clone(),
            format!("consolidate event {}", e.id),
            ops,
            None,
        ))
    }

    /// Records for the marked statements not already recorded in this project. The identity comes
    /// from the wording, so repeating a statement, in either client, adds nothing.
    fn statement_commit(&self, e: &EventRecord) -> Result<Option<CommitRequest>, E> {
        let enabled = e
            .project_id
            .as_ref()
            .is_some_and(|p| self.limits.extract_statements_projects.contains(p));
        if !enabled || e.event_type != EventType::UserMessageCaptured || e.source_kind != "hook" {
            return Ok(None);
        }
        let Some(text) = e.payload.as_ref().and_then(|p| p["text"].as_str()) else {
            return Ok(None);
        };
        let ws = e.workspace_id.as_str();
        let mut list = Vec::new();
        for (n, s) in statements(text).into_iter().enumerate() {
            let id = derived(
                "mem",
                &[
                    "statement",
                    ws,
                    e.project_id.as_deref().unwrap_or_default(),
                    &s.identity(),
                ],
            );
            if self.store.get_memory(ws, &id).map_err(map)?.is_some() {
                continue;
            }
            let short: String = s.text.chars().take(60).collect();
            list.push(Candidate {
                key: format!("s{n}"),
                kind: Some(s.kind.as_str().into()),
                title: format!("{}: {short}", s.label),
                content: s.text,
                importance: Some(60),
                depends_on: Vec::new(),
                id: Some(id),
            });
        }
        if list.is_empty() {
            return Ok(None);
        }
        let Some(p) = self.store.principal(&e.principal_id).map_err(map)? else {
            return Ok(None);
        };
        let grant = self.access(&p, ws, Need::Write)?;
        self.candidate_commit(&p, grant, e, list, false).map(Some)
    }

    /// A RECOVERY checkpoint: that there was activity, how much, and where the last summary of the
    /// session is. It copies no task, progress or decisions: nothing newer has been summarised.
    fn auto_checkpoint(&self, e: &EventRecord) -> Result<(), E> {
        let (true, "hook", Some(sid)) = (
            self.limits.auto_checkpoint,
            e.source_kind.as_str(),
            &e.session_id,
        ) else {
            return Ok(());
        };
        let ws = e.workspace_id.as_str();
        let Some(session) = self.store.get_session(ws, sid).map_err(map)? else {
            return Ok(());
        };
        use EventType as T;
        let every = self.limits.auto_checkpoint_every;
        let trigger = match e.event_type {
            T::ContextCompactionStarted => CheckpointTrigger::Compaction,
            T::SessionEnded => CheckpointTrigger::SessionEnd,
            T::UserMessageCaptured | T::AssistantMessageCaptured | T::ToolResultCaptured
                if every > 0 && session.unsaved_events >= every =>
            {
                CheckpointTrigger::Periodic
            }
            _ => return Ok(()),
        };
        if session.unsaved_events == 0 {
            return Ok(());
        }
        let Some(p) = self.store.principal(&e.principal_id).map_err(map)? else {
            return Ok(());
        };
        self.access(&p, ws, Need::Write)?;
        let mut evidence = vec![format!(
            "recovery ({}): {} captured messages or tool results have not been summarised",
            trigger.as_str(),
            session.unsaved_events
        )];
        let summary = self
            .store
            .list_checkpoints(ws, Some(sid), None, 50)
            .map_err(map)?
            .into_iter()
            .find(|c| c.body.task != RECOVERY_CHECKPOINT_TASK);
        if let Some(c) = summary {
            evidence.push(format!(
                "last summary of this session, older than that activity: {}",
                c.id
            ));
        }
        let body = CheckpointBody {
            task: RECOVERY_CHECKPOINT_TASK.into(),
            evidence,
            ..CheckpointBody::default()
        };
        let privacy = None;
        let draft = self.draft(
            &p,
            ws,
            sid,
            CheckpointInput {
                body,
                trigger,
                privacy,
            },
        )?;
        self.m3(M3Command::CreateCheckpoint(draft))?;
        Ok(())
    }

    /// Startup recovery: events left in `processing` by a crash are retried (bounded).
    pub fn recover_events(&self) -> Result<u64, E> {
        match self.m3(M3Command::RecoverProcessing {
            max_attempts: self.limits.events.max_attempts,
            now_us: now_us(),
        })? {
            M3Outcome::Count(n) => Ok(n),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// Owner-only redaction (ADR-0033). Without `confirm` nothing changes and the report carries
    /// the token that confirms it. Application-level: not forensic erasure, and earlier backups and
    /// copies outside this database are not touched. The second value says whether the write-ahead
    /// log was emptied and the purge ledger written.
    pub fn redact(
        &self,
        p: &Principal,
        ws: &str,
        request: RedactionRequest,
        confirm: Option<&str>,
    ) -> Result<(RedactionReport, bool), E> {
        let grant = self.access(p, ws, Need::Write)?;
        if p.kind != PrincipalKind::User || !grant.verify {
            return Err(E::Forbidden("only the owner may redact".into()));
        }
        if request.conversations.len() > 16
            || request
                .conversations
                .iter()
                .any(|c| !(8..=64).contains(&c.len()) || !c.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(E::invalid(
                "conversations",
                "at most 16, each 8-64 hexadecimal characters",
            ));
        }
        if request == RedactionRequest::default() {
            return Err(E::invalid("request", "name what to redact"));
        }
        let M3Outcome::Redacted(report) = self.m3(M3Command::Redact {
            workspace_id: ws.into(),
            request,
            confirm: confirm.map(str::to_string),
            by: p.id.clone(),
            now_us: now_us(),
        })?
        else {
            return Err(E::Internal("unexpected outcome".into()));
        };
        // the redaction is already durable: a failure here is reported, and repeated at next start.
        // The ledger is written whether or not the log can be emptied now.
        let cleaned = !report.dry_run && {
            let recorded = self.store.write_purge_ledger().is_ok();
            let emptied = self.store.truncate_wal().unwrap_or(false);
            recorded && emptied
        };
        Ok((report, cleaned))
    }

    pub fn purge_session(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        confirm: Option<&str>,
    ) -> Result<(RedactionReport, bool), E> {
        let request = RedactionRequest {
            session_id: Some(session_id.into()),
            ..Default::default()
        };
        self.redact(p, ws, request, confirm)
    }

    /// Retention (payloads of finished events only) and idle-session marking.
    pub fn maintain(&self, now: i64) -> Result<u64, E> {
        let hour = 3_600_000_000i64;
        match self.m3(M3Command::Maintain {
            purge_before_us: now - i64::from(self.limits.events.retention_days) * 24 * hour,
            idle_before_us: now - i64::from(self.limits.idle_session_hours) * hour,
            now_us: now,
        })? {
            M3Outcome::Count(n) => Ok(n),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    // ------------------------------------------------------------------ extraction (ADR-0039)

    pub(crate) fn extraction_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        // guards no data: a poisoned lock is still a lock
        self.extraction_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn extraction_policy(&self, e: &EventRecord) -> Option<ExtractionPolicy> {
        e.project_id
            .as_ref()
            .and_then(|p| self.limits.extraction.get(p))
            .copied()
    }

    /// Active records of one project. `None`: more than can be compared.
    fn project_records(&self, ws: &str, project: &str) -> Result<Option<Vec<MemoryRecord>>, E> {
        let mut all = Vec::new();
        let mut after = None;
        for _ in 0..20 {
            let page = self
                .store
                .list_memories(
                    ws,
                    &ListQuery {
                        project_id: Some(project.into()),
                        status: Some(Status::Active),
                        validity: ValidityFilter::Any,
                        limit: 200,
                        after,
                    },
                )
                .map_err(map)?;
            after = page.last().map(|m| (m.updated_at_us, m.id.clone()));
            let last = page.len() < 200;
            all.extend(page);
            if last {
                return Ok(Some(all));
            }
        }
        Ok(None)
    }

    /// What one captured user message adds under the project's policy. Nothing is written here:
    /// the result is committed with the event's state change, or not at all.
    fn extract_event(&self, e: &EventRecord) -> Result<Extraction, E> {
        let mut out = Extraction::default();
        let (Some(policy), Some(payload), Some(project), Some(session)) = (
            self.extraction_policy(e),
            &e.payload,
            &e.project_id,
            &e.session_id,
        ) else {
            return Ok(out);
        };
        // only what a hook captured of the user's own message, in a conversation that used no
        // external source
        if policy.mode == ExtractionMode::Disabled
            || e.event_type != EventType::UserMessageCaptured
            || e.source_kind != "hook"
            || payload["external"] == serde_json::json!(true)
        {
            return Ok(out);
        }
        let Some(message) = payload["text"].as_str() else {
            return Ok(out);
        };
        let found = extract(message);
        if found.is_empty() {
            return Ok(out);
        }
        let ws = e.workspace_id.as_str();
        let Some(p) = self.store.principal(&e.principal_id).map_err(map)? else {
            return Ok(out);
        };
        let grant = self.access(&p, ws, Need::Write)?;
        let existing = self.project_records(ws, project)?;
        let now = now_us();
        let mut ops = Vec::new();
        // so that the report says what is really kept; the writer enforces the same bound
        let max_pending = self.limits.max_pending_candidates as usize;
        let mut waiting = self
            .store
            .list_candidates(ws, Some("pending"), max_pending)
            .map_err(map)?
            .len();
        for x in found {
            let mut k = MemoryCandidate {
                workspace_id: ws.into(),
                id: derived(
                    "cnd",
                    &[ws, &e.id, &x.start.to_string(), &x.end.to_string()],
                ),
                event_id: e.id.clone(),
                session_id: session.clone(),
                principal_id: p.id.clone(),
                project_id: project.clone(),
                span_start: x.start as u64,
                span_end: x.end as u64,
                text: Some(x.text.clone()),
                kind: x.kind.as_str().into(),
                label: x.label.into(),
                rule: x.rule.into(),
                generator: GENERATOR.into(),
                rules_version: RULES_VERSION.into(),
                class: x.class.as_str().into(),
                state: "pending".into(),
                reason: None,
                memory_id: None,
                created_at_us: now,
                expires_at_us: now + i64::from(self.limits.candidate_ttl_days) * 24 * 3_600_000_000,
            };
            let (same, related) = compare(existing.as_deref(), &x.text);
            if let Some(m) = same {
                (k.state, k.text, k.memory_id) = ("duplicate".into(), None, Some(m));
                k.reason = Some("already recorded".into());
            } else if existing.is_none() {
                k.reason = Some("too many records to compare".into());
            } else if related {
                k.reason = Some("may revise or contradict an existing record".into());
            } else if x.class == Class::Review {
                k.reason = Some("ambiguous".into());
            } else if policy.mode == ExtractionMode::Manual {
                k.reason = Some("manual policy".into());
            } else {
                let id = self.candidate_record(&p, grant, e, &k, &x.text, &mut ops)?;
                if policy.share == ExtractionShare::TrustedAgents {
                    out.labels.push((
                        id.clone(),
                        Privacy::TrustedAgents.as_str().into(),
                        p.id.clone(),
                    ));
                }
                (k.state, k.text, k.memory_id) = ("promoted".into(), None, Some(id));
            }
            if k.state == "pending" {
                if waiting >= max_pending {
                    (k.state, k.text) = ("rejected".into(), None);
                    k.reason = Some("pending quota reached".into());
                } else {
                    waiting += 1;
                }
            }
            out.candidates.push(k);
        }
        if !ops.is_empty() {
            out.commit = Some(self.commit_request(
                &p,
                ws,
                Some(format!("event:{}", e.id)),
                e.payload_sha256.clone(),
                format!(
                    "extract event {} ({GENERATOR}/{RULES_VERSION}; not a model tool call)",
                    e.id
                ),
                ops,
                None,
            ));
        }
        Ok(out)
    }

    /// The canonical record of one candidate: unverified, citing its source event, saying which
    /// rule selected it. Appends to `ops` and returns the id.
    fn candidate_record(
        &self,
        p: &Principal,
        grant: Grant,
        e: &EventRecord,
        k: &MemoryCandidate,
        text: &str,
        ops: &mut Vec<CommitOp>,
    ) -> Result<String, E> {
        let kind = MemoryKind::parse(&k.kind).ok_or_else(|| E::Internal("corrupt kind".into()))?;
        let short: String = text.chars().take(60).collect();
        let title = format!("{}: {short}", k.label);
        self.check_text(&title, text)?;
        let evidence = vec![Evidence {
            kind: "transcript".into(),
            reference: format!("event:{}", e.id),
            note: Some(format!(
                "selected by {}/{} rule {} at bytes {}..{} of the user's message; engine extraction, not a model tool call",
                k.generator, k.rules_version, k.rule, k.span_start, k.span_end
            )),
        }];
        self.check_trust(p, grant, kind, Verification::Unverified, &evidence)?;
        // from the event and span, never from the words: an identifier must not reveal content
        let id = derived("mem", &["extract", &k.workspace_id, &k.id]);
        let body = RevisionBody {
            project_id: Some(k.project_id.clone()),
            kind,
            title,
            content: text.to_string(),
            status: Status::Active,
            importance: 60,
            pinned: false,
            verification: Verification::Unverified,
            source_kind: Self::source(p),
            evidence,
            valid_from: None,
            valid_to: None,
        };
        ops.push(CommitOp::Memory(MemoryChange::Create {
            memory_id: id.clone(),
            body: body.clone(),
        }));
        ops.extend(self.evidence_ops(p, grant, &id, 1, &body.evidence));
        Ok(id)
    }

    // ------------------------------------------------------- agent writes (ADR-0040)

    /// Whether this writer's text is subject to the review policy.
    pub(crate) fn screened(&self, p: &Principal) -> bool {
        p.kind == PrincipalKind::Agent
            && self
                .limits
                .extraction
                .values()
                .any(|x| x.mode != ExtractionMode::Disabled)
    }

    /// Refuse a write whose wording is recognisably a recorded or a waiting statement. Refusals
    /// name no record or candidate. `new_record` adds the check against what the engine recorded
    /// in this conversation. Lexical: rewordings and translations are not recognised.
    pub(crate) fn refuse_recognised(
        &self,
        p: &Principal,
        ws: &str,
        project: Option<&str>,
        session: Option<&str>,
        texts: &[&str],
        new_record: bool,
    ) -> Result<(), E> {
        let refused = |code: &'static str, message: &str| E::Blocked {
            code,
            message: message.into(),
            items: Vec::new(),
        };
        if new_record {
            for k in self
                .store
                .list_candidates(ws, Some("promoted"), 200)
                .map_err(map)?
            {
                if k.principal_id != p.id {
                    continue;
                }
                let Some(id) = &k.memory_id else { continue };
                let Some(m) = self.store.get_memory(ws, id).map_err(map)? else {
                    continue;
                };
                if m.body.status != Status::Active {
                    continue;
                }
                for t in texts {
                    match likeness(&m.body.content, t) {
                        Likeness::Same if Some(k.project_id.as_str()) == project => {
                            return Err(refused(
                                "ALREADY_RECORDED",
                                "this statement of your user is already recorded; nothing new was stored",
                            ));
                        }
                        Likeness::Related if session.is_none_or(|s| s == k.session_id) => {
                            return Err(refused(
                                "REVIEW_REQUIRED",
                                "close to something already recorded from this conversation; nothing was stored. Recall it and use memory_update if it changed",
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        if self.matches_pending(p, ws, texts)? {
            return Err(refused(
                "REVIEW_REQUIRED",
                "a statement like this is waiting for the owner's review; nothing was stored",
            ));
        }
        Ok(())
    }

    pub(crate) fn matches_pending(
        &self,
        p: &Principal,
        ws: &str,
        texts: &[&str],
    ) -> Result<bool, E> {
        Ok(self
            .store
            .list_candidates(
                ws,
                Some("pending"),
                self.limits.max_pending_candidates as usize,
            )
            .map_err(map)?
            .iter()
            .filter(|k| k.principal_id == p.id)
            .filter_map(|k| k.text.as_deref())
            .any(|held| {
                texts
                    .iter()
                    .any(|t| likeness(held, t) != Likeness::Different)
            }))
    }

    /// Nothing new from a held conversation is disclosed, whatever its wording.
    pub(crate) fn held(&self, p: &Principal, ws: &str, session: Option<&str>) -> Result<bool, E> {
        self.store.held_statements(ws, &p.id, session).map_err(map)
    }

    /// The same checks for the items of an event, before it is accepted.
    fn screen_event(&self, p: &Principal, e: &EventRecord) -> Result<(), E> {
        let Some(items) = e.payload.as_ref().and_then(|x| x["candidates"].as_array()) else {
            return Ok(());
        };
        let ws = e.workspace_id.as_str();
        // a retry of an accepted event is answered as before
        if self.store.get_event(ws, &e.id).map_err(map)?.is_some() {
            return Ok(());
        }
        let texts: Vec<&str> = items
            .iter()
            .flat_map(|i| [i["title"].as_str(), i["content"].as_str()])
            .flatten()
            .collect();
        self.refuse_recognised(
            p,
            ws,
            e.project_id.as_deref(),
            e.session_id.as_deref(),
            &texts,
            true,
        )
    }

    fn checkpoint_privacy(
        &self,
        p: &Principal,
        ws: &str,
        session: &str,
        b: &CheckpointBody,
        wanted: Option<Privacy>,
    ) -> Result<Option<Privacy>, E> {
        if !self.screened(p) {
            return Ok(wanted);
        }
        let texts: Vec<&str> = std::iter::once(&b.task)
            .chain(&b.completed)
            .chain(&b.remaining)
            .chain(&b.blockers)
            .chain(&b.evidence)
            .chain(&b.next_action)
            .map(String::as_str)
            .collect();
        Ok(
            if self.held(p, ws, Some(session))? || self.matches_pending(p, ws, &texts)? {
                Some(Privacy::LocalOnly)
            } else {
                wanted
            },
        )
    }

    fn owner(&self, p: &Principal, ws: &str) -> Result<Grant, E> {
        let grant = self.access(p, ws, Need::Write)?;
        if p.kind != PrincipalKind::User || !grant.verify {
            return Err(E::Forbidden(
                "only a user with the verify grant may see or decide candidates".into(),
            ));
        }
        Ok(grant)
    }

    pub fn list_candidates(
        &self,
        p: &Principal,
        ws: &str,
        state: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<MemoryCandidate>, E> {
        self.owner(p, ws)?;
        self.store
            .list_candidates(ws, state, self.limit(limit)?)
            .map_err(map)
    }

    /// Approve (write the record through the canonical path) or reject a pending candidate. An
    /// approved record stays unverified and local_only.
    pub fn decide_candidate(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        approve: bool,
    ) -> Result<MemoryCandidate, E> {
        let grant = self.owner(p, ws)?;
        let _one_writer = self.extraction_guard();
        let get = || {
            self.store
                .get_candidate(ws, id)
                .map_err(map)?
                .ok_or(E::NotFound)
        };
        let k = get()?;
        let (Some(text), "pending") = (k.text.clone(), k.state.as_str()) else {
            return Err(E::Blocked {
                code: "CANDIDATE_STATE_CONFLICT",
                message: "the candidate is no longer pending".into(),
                items: Vec::new(),
            });
        };
        let (mut state, mut memory_id, mut commit) = ("rejected", None, None);
        if approve {
            let existing = self.project_records(ws, &k.project_id)?;
            if let (Some(m), _) = compare(existing.as_deref(), &text) {
                (state, memory_id) = ("duplicate", Some(m));
            } else {
                let e = self
                    .store
                    .get_event(ws, &k.event_id)
                    .map_err(map)?
                    .ok_or(E::NotFound)?;
                let mut ops = Vec::new();
                let created = self.candidate_record(p, grant, &e, &k, &text, &mut ops)?;
                commit = Some(self.commit_request(
                    p,
                    ws,
                    Some(format!("candidate:{}", k.id)),
                    sha256_hex(k.id.as_bytes()),
                    format!(
                        "approve candidate from event {} ({}/{})",
                        k.event_id, k.generator, k.rules_version
                    ),
                    ops,
                    None,
                ));
                (state, memory_id) = ("promoted", Some(created));
            }
        }
        self.m3(M3Command::ResolveCandidate {
            workspace_id: ws.into(),
            id: k.id.clone(),
            state,
            memory_id,
            commit,
            now_us: now_us(),
        })?;
        get()
    }

    // ------------------------------------------------------------------ transcript capture

    /// Capture new complete records of ONE file inside an authorized directory.
    pub fn capture(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        path: &std::path::Path,
    ) -> Result<CaptureReport, E> {
        self.access(p, ws, Need::Write)?;
        if p.kind != PrincipalKind::User {
            return Err(E::Forbidden(
                "only a user principal may ask the daemon to read files".into(),
            ));
        }
        let session = self.own_session(p, ws, session_id)?;
        let roots = &self.limits.capture.allowed_roots;
        if roots.is_empty() {
            return Err(E::Forbidden(
                "capture is disabled: no authorized source directory is configured".into(),
            ));
        }
        let fail = |e: CaptureError| match e {
            CaptureError::Denied(why) => E::Forbidden(format!("capture denied: {why}")),
            CaptureError::Missing => E::NotFound,
            CaptureError::Io(k) => E::Internal(format!("capture i/o: {k}")),
        };
        let canonical = check_path(path, roots).map_err(fail)?;
        let key = source_key(&canonical);
        let mut report = CaptureReport::default();
        for _ in 0..MAX_CHUNKS_PER_CALL {
            let prior = self.store.capture_cursor(ws, &p.id, &key).map_err(map)?;
            let chunk = read_chunk(&canonical, prior.as_ref()).map_err(fail)?;
            let make = |offset: u64,
                        line_sha: &str,
                        event_type: EventType,
                        ts: Option<String>,
                        payload: serde_json::Value| {
                let idem = derived("tx", &[&key, &offset.to_string(), line_sha]);
                let now = now_us();
                EventRecord {
                    workspace_id: ws.into(),
                    id: derived("evt", &[ws, &p.id, &idem]),
                    principal_id: p.id.clone(),
                    project_id: session.project_id.clone(),
                    session_id: Some(session.id.clone()),
                    protocol: PROTOCOL.into(),
                    event_type,
                    client_type: session.client_type.clone(),
                    client_version: None,
                    event_ts: ts.unwrap_or_else(|| crate::time::rfc3339_from_us(now)),
                    ingested_at_us: now,
                    source_kind: "transcript".into(),
                    source_ref: key.clone(),
                    source_offset: Some(offset),
                    privacy: Privacy::LocalOnly,
                    idempotency_key: idem,
                    // identity of the source line, independent of the capturing session
                    payload_sha256: line_sha.into(),
                    payload: Some(payload),
                    state: EventState::Accepted,
                    attempts: 0,
                    reason: None,
                    processed_commit_seq: None,
                }
            };
            let mut events = Vec::new();
            let mut skipped = 0;
            for r in &chunk.records {
                let wanted = match r.event_type {
                    EventType::AssistantMessageCaptured => self.limits.capture.assistant_messages,
                    EventType::ToolResultCaptured => self.limits.capture.tool_results,
                    _ => true,
                };
                if wanted {
                    events.push(make(
                        r.offset,
                        &r.line_sha256,
                        r.event_type,
                        r.event_ts.clone(),
                        r.payload.clone(),
                    ));
                } else {
                    skipped += 1;
                }
            }
            for r in &chunk.rejections {
                let mut e = make(
                    r.offset,
                    &r.line_sha256,
                    EventType::UserMessageCaptured,
                    None,
                    serde_json::json!({"rejected_record": r.excerpt}),
                );
                e.source_kind = "transcript_rejected".into();
                e.state = EventState::Quarantined;
                e.reason = Some(format!("capture: {}", r.reason));
                events.push(e);
            }
            let advanced = prior.as_ref() != Some(&chunk.next);
            if !events.is_empty() || advanced {
                let acks = self.accept(
                    events,
                    Some(CursorAdvance {
                        workspace_id: ws.into(),
                        principal_id: p.id.clone(),
                        source_key: key.clone(),
                        expected: prior,
                        next: chunk.next.clone(),
                    }),
                    None,
                )?;
                for a in acks {
                    if a.duplicate {
                        report.duplicates += 1;
                    } else if a.state == EventState::Quarantined {
                        report.quarantined += 1;
                    } else {
                        report.accepted += 1;
                    }
                }
            }
            report.skipped_by_policy += skipped;
            report.offset = chunk.next.offset;
            report.unread_bytes = chunk.unread_bytes;
            report.more = chunk.more;
            if let Some(r) = chunk.reset {
                report.reset = Some(r.into());
            }
            if !chunk.more {
                break;
            }
        }
        Ok(report)
    }

    // ------------------------------------------------------------------ sessions

    pub fn create_session(
        &self,
        p: &Principal,
        ws: &str,
        project_id: Option<&str>,
        client_type: &str,
    ) -> Result<Session, E> {
        self.create_session_for(p, ws, project_id, client_type, None)
    }

    /// `conversation` is an opaque identifier of the client conversation; once a session of it is
    /// purged no further session or event of it is accepted.
    pub fn create_session_for(
        &self,
        p: &Principal,
        ws: &str,
        project_id: Option<&str>,
        client_type: &str,
        conversation: Option<&str>,
    ) -> Result<Session, E> {
        self.access(p, ws, Need::Write)?;
        if conversation.is_some_and(|c| {
            !(8..=64).contains(&c.len()) || !c.bytes().all(|b| b.is_ascii_hexdigit())
        }) {
            return Err(E::invalid("conversation", "8-64 hexadecimal characters"));
        }
        self.project_in(ws, project_id)?;
        if !printable(client_type, 64) {
            return Err(E::invalid("client_type", "1-64 printable characters"));
        }
        let now = now_us();
        let session = Session {
            workspace_id: ws.into(),
            id: new_id("ses"),
            principal_id: p.id.clone(),
            project_id: project_id.map(str::to_string),
            client_type: client_type.into(),
            state: SessionState::Active,
            revision: 1,
            epoch: 0,
            unsaved_events: 0,
            checkpoint_requested: false,
            created_at_us: now,
            last_activity_us: now,
        };
        match self.m3(M3Command::CreateSession(
            session,
            conversation.map(str::to_string),
            self.limits.quotas,
        ))? {
            M3Outcome::Session(s) => Ok(s),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn get_session(&self, p: &Principal, ws: &str, id: &str) -> Result<Session, E> {
        self.access(p, ws, Need::Read)?;
        let all = self.user_admin(p, ws).is_ok();
        self.store
            .get_session(ws, id)
            .map_err(map)?
            .filter(|s| all || s.principal_id == p.id)
            .ok_or(E::NotFound)
    }

    pub fn list_sessions(
        &self,
        p: &Principal,
        ws: &str,
        limit: Option<usize>,
    ) -> Result<Vec<Session>, E> {
        self.access(p, ws, Need::Read)?;
        let all = self.user_admin(p, ws).is_ok();
        self.store
            .list_sessions(ws, (!all).then_some(p.id.as_str()), self.limit(limit)?)
            .map_err(map)
    }

    fn update_session(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        state: Option<SessionState>,
        new_epoch: bool,
    ) -> Result<Session, E> {
        self.access(p, ws, Need::Write)?;
        self.own_session(p, ws, id)?;
        match self.m3(M3Command::UpdateSession {
            workspace_id: ws.into(),
            session_id: id.into(),
            state,
            new_epoch,
            now_us: now_us(),
        })? {
            M3Outcome::Session(s) => Ok(s),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// Resume: what the client still holds is unknown, so a new context epoch starts.
    pub fn resume_session(&self, p: &Principal, ws: &str, id: &str) -> Result<Session, E> {
        self.update_session(p, ws, id, Some(SessionState::Active), true)
    }

    pub fn end_session(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        interrupted: bool,
    ) -> Result<Session, E> {
        let state = if interrupted {
            SessionState::Interrupted
        } else {
            SessionState::Completed
        };
        self.update_session(p, ws, id, Some(state), false)
    }

    /// Compaction or an explicit reset: start a new context epoch.
    pub fn reset_context(&self, p: &Principal, ws: &str, id: &str) -> Result<Session, E> {
        self.update_session(p, ws, id, None, true)
    }

    // ------------------------------------------------------------------ checkpoints and handoff

    fn draft(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        input: CheckpointInput,
    ) -> Result<CheckpointDraft, E> {
        self.own_session(p, ws, session_id)?;
        let mut b = input.body;
        let bad = || E::invalid("checkpoint", "text or list bounds exceeded");
        if b.task.trim().is_empty() || b.task.len() > 2000 {
            return Err(E::invalid("task", "1-2000 bytes"));
        }
        for list in [&b.completed, &b.remaining, &b.blockers, &b.evidence] {
            if list.len() > 50 || list.iter().any(|s| s.len() > 500) {
                return Err(bad());
            }
        }
        if b.decisions.len() > 50
            || b.next_action.as_ref().is_some_and(|s| s.len() > 500)
            || b.git_branch.as_ref().is_some_and(|s| !printable(s, 200))
        {
            return Err(bad());
        }
        if b.git_commit.as_ref().is_some_and(|c| {
            !(7..=64).contains(&c.len()) || !c.bytes().all(|x| x.is_ascii_hexdigit())
        }) {
            return Err(E::invalid("git_commit", "7-64 hexadecimal characters"));
        }
        for r in &b.decisions {
            let m = self.get_memory(p, ws, &r.memory_id).map_err(|e| {
                if unreadable_now(&e) {
                    e
                } else {
                    E::invalid("decisions", "unknown memory reference")
                }
            })?;
            if r.rev == 0 || r.rev > m.rev {
                return Err(E::invalid("decisions", "unknown revision"));
            }
        }
        let given = std::mem::take(&mut b.references);
        let mut named: Vec<(String, Option<u64>)> = given
            .into_iter()
            .map(|r| (r.memory_id, Some(r.rev)))
            .collect();
        named.extend(b.named_in_text());
        for (id, rev) in named {
            // an id the author cannot read is left as text and not recorded
            let m = match self.get_memory(p, ws, &id) {
                Ok(m) => m,
                // withheld or failing is not "unknown": the reference must not get lost
                Err(e) if unreadable_now(&e) => return Err(e),
                Err(_) => continue,
            };
            let rev = rev.filter(|r| (1..=m.rev).contains(r)).unwrap_or(m.rev);
            let known = |r: &MemoryRef| r.memory_id == id && r.rev == rev;
            if b.references.len() < 50 && !b.decisions.iter().chain(&b.references).any(known) {
                b.references.push(MemoryRef { memory_id: id, rev });
            }
        }
        let clean = |s: &mut String| *s = redact(s).0;
        clean(&mut b.task);
        for list in [
            &mut b.completed,
            &mut b.remaining,
            &mut b.blockers,
            &mut b.evidence,
        ] {
            list.iter_mut().for_each(clean);
        }
        b.next_action.iter_mut().for_each(clean);
        // an agent cannot widen sharing beyond what its binding already exposes
        let privacy = match p.kind {
            PrincipalKind::User => input.privacy.unwrap_or(Privacy::LocalOnly),
            PrincipalKind::Agent => {
                let policy = self.store.sharing_routes(ws).map_err(map)?;
                let max = match destination(p, &policy, None) {
                    Ok(Destination::Trusted(_) | Destination::External(_)) => {
                        Privacy::TrustedAgents
                    }
                    _ => Privacy::LocalOnly,
                };
                let wanted = input.privacy.unwrap_or(max);
                if wanted.rank() > max.rank() {
                    return Err(E::Forbidden(
                        "an agent cannot widen the sharing of a checkpoint".into(),
                    ));
                }
                wanted
            }
        };
        let digest = sha256_hex(
            serde_json::json!({"body": b, "privacy": privacy.as_str()})
                .to_string()
                .as_bytes(),
        );
        Ok(CheckpointDraft {
            quota: self.limits.quotas.max_checkpoints_per_workspace,
            workspace_id: ws.into(),
            id: new_id("ckp"),
            session_id: session_id.into(),
            principal_id: p.id.clone(),
            // only a user principal can make a checkpoint "manual"
            trigger: match (p.kind, input.trigger) {
                (PrincipalKind::Agent, CheckpointTrigger::Manual) => {
                    CheckpointTrigger::AgentInitiated
                }
                (_, t) => t,
            },
            privacy,
            digest_sha256: digest,
            body: b,
            now_us: now_us(),
            operation: None,
        })
    }

    /// `(checkpoint, created)`; `created` is false when nothing changed since the last one.
    pub fn create_checkpoint(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        input: CheckpointInput,
    ) -> Result<(Checkpoint, bool), E> {
        self.save_checkpoint(p, ws, session_id, input, None)
    }

    /// `operation`: the logical operation that saves it, with the digest of its request.
    pub(super) fn save_checkpoint(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        input: CheckpointInput,
        operation: Option<(OperationContext, String)>,
    ) -> Result<(Checkpoint, bool), E> {
        self.access(p, ws, Need::Write)?;
        if p.kind == PrincipalKind::Agent {
            self.warranted(p, ws, &input.body)?;
        }
        let mut input = input;
        let _one_writer = self.screened(p).then(|| self.extraction_guard());
        input.privacy = self.checkpoint_privacy(p, ws, session_id, &input.body, input.privacy)?;
        let mut d = self.draft(p, ws, session_id, input)?;
        d.operation = operation;
        match self.m3(M3Command::CreateCheckpoint(d))? {
            M3Outcome::Checkpoint {
                checkpoint,
                created,
            } => Ok((*checkpoint, created)),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// An agent summary must carry progress: open work, a decision, or a memory change since its
    /// last summary. Answering a question is none of these.
    fn warranted(&self, p: &Principal, ws: &str, b: &CheckpointBody) -> Result<(), E> {
        if !(b.remaining.is_empty()
            && b.blockers.is_empty()
            && b.decisions.is_empty()
            && b.next_action.is_none())
        {
            return Ok(());
        }
        let since = self
            .store
            .list_checkpoints(ws, None, None, 100)
            .map_err(map)?
            .into_iter()
            .filter(|c| c.principal_id == p.id && !c.body.is_recovery())
            .map(|c| c.memory_commit_seq)
            .max()
            .unwrap_or(0);
        let changed = self
            .store
            .list_commits(ws, None, None, 100)
            .map_err(map)?
            .iter()
            .any(|c| c.commit.seq > since && c.commit.author == p.id);
        if changed {
            return Ok(());
        }
        Err(E::Blocked {
            code: "CHECKPOINT_NOT_WARRANTED",
            message: "nothing to resume: give remaining work, blockers, decisions or a next action, or save after memory changed. Do not checkpoint a question you only answered".into(),
            items: Vec::new(),
        })
    }

    /// The author always sees it; others only if the firewall permits their destination.
    fn may_see(&self, p: &Principal, policy: &PolicyView, c: &Checkpoint) -> bool {
        c.principal_id == p.id
            || destination(p, policy.routes(), None).is_ok_and(|d| d.permits(c.privacy))
    }

    fn visible_checkpoint(&self, p: &Principal, ws: &str, id: &str) -> Result<Checkpoint, E> {
        let policy = self.policy_view(ws)?;
        let c = self
            .store
            .get_checkpoint(ws, id)
            .map_err(map)?
            .filter(|c| self.may_see(p, &policy, c))
            .ok_or(E::NotFound)?;
        Ok(Self::filtered(p, &policy, c))
    }

    /// A reader other than the author only learns of references the firewall permits.
    fn filtered(p: &Principal, policy: &PolicyView, mut c: Checkpoint) -> Checkpoint {
        if c.principal_id != p.id {
            let dest = destination(p, policy.routes(), None).ok();
            let permitted = |r: &MemoryRef| {
                dest.as_ref()
                    .is_some_and(|d| d.permits(policy.label(&r.memory_id)))
            };
            c.body.decisions.retain(permitted);
            c.body.references.retain(permitted);
        }
        c
    }

    fn status_of(
        &self,
        ws: &str,
        c: Checkpoint,
        visible: impl Fn(&str) -> bool,
    ) -> Result<CheckpointStatus, E> {
        let mut reasons = Vec::new();
        let latest = self
            .store
            .list_checkpoints(ws, Some(&c.session_id), None, 1)
            .map_err(map)?;
        if latest.first().is_some_and(|l| l.number > c.number) {
            reasons.push("a newer checkpoint exists for this session".to_string());
        }
        let head = self
            .store
            .list_commits(ws, None, None, 1)
            .map_err(map)?
            .first()
            .map_or(0, |s| s.commit.seq);
        if head > c.memory_commit_seq {
            reasons.push("memory changed after the checkpoint".into());
        }
        let (mut changed, mut checked) = (false, false);
        for r in Self::checkpoint_refs(&c) {
            if !visible(&r.0) {
                continue;
            }
            let Some(m) = self.store.get_memory(ws, &r.0).map_err(map)? else {
                continue;
            };
            checked = true;
            // text that names no revision is judged by when the record last changed
            let moved =
                r.1.map_or(m.updated_at_us > c.created_at_us, |rev| m.rev != rev);
            if moved || m.validity != Validity::Current || m.body.status != Status::Active {
                changed = true;
                reasons.push(format!(
                    "referenced record {} is now revision {} ({}, {})",
                    m.id,
                    m.rev,
                    m.validity.as_str(),
                    m.body.status.as_str()
                ));
            }
        }
        // a recovery checkpoint states nothing that could be out of date
        let freshness = if c.body.is_recovery() {
            "current"
        } else if changed {
            "stale"
        } else if !checked && head > c.memory_commit_seq {
            "needs_review"
        } else {
            "current"
        };
        let outdated =
            freshness != "current" || latest.first().is_some_and(|l| l.number > c.number);
        Ok(CheckpointStatus {
            checkpoint: c,
            outdated,
            reasons,
            freshness,
        })
    }

    /// Structured references, then ids that older records only name in their text.
    fn checkpoint_refs(c: &Checkpoint) -> Vec<(String, Option<u64>)> {
        let mut refs: Vec<(String, Option<u64>)> = c
            .body
            .decisions
            .iter()
            .chain(&c.body.references)
            .map(|r| (r.memory_id.clone(), Some(r.rev)))
            .collect();
        for (id, rev) in c.body.named_in_text() {
            if !refs.iter().any(|r| r.0 == id) {
                refs.push((id, rev));
            }
        }
        refs
    }

    pub fn get_checkpoint(&self, p: &Principal, ws: &str, id: &str) -> Result<CheckpointStatus, E> {
        self.coherent(p, ws, || {
            let c = self.visible_checkpoint(p, ws, id)?;
            let policy = self.policy_view(ws)?;
            let dest = destination(p, policy.routes(), None).ok();
            self.status_of(ws, c, |m| {
                dest.as_ref().is_some_and(|d| d.permits(policy.label(m)))
            })
        })
    }

    pub fn list_checkpoints(
        &self,
        p: &Principal,
        ws: &str,
        session_id: Option<&str>,
        project_id: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<Checkpoint>, E> {
        self.access(p, ws, Need::Read)?;
        let policy = self.policy_view(ws)?;
        let mut v = self
            .store
            .list_checkpoints(ws, session_id, project_id, self.limit(limit)?)
            .map_err(map)?;
        v.retain(|c| self.may_see(p, &policy, c));
        Ok(v.into_iter()
            .map(|c| Self::filtered(p, &policy, c))
            .collect())
    }

    /// What a conversation resumes from: the newest checkpoint `p` can be handed, then the newest
    /// summary it can be handed if that is an older one. However many recovery checkpoints lie
    /// between them. A checkpoint withheld from `p`'s destination is not mentioned.
    pub fn resumable_checkpoints(
        &self,
        p: &Principal,
        ws: &str,
        project_id: Option<&str>,
    ) -> Result<Vec<Checkpoint>, E> {
        self.access(p, ws, Need::Read)?;
        let policy = self.policy_view(ws)?;
        let dest = destination(p, policy.routes(), None)?;
        let permitted: Vec<Privacy> = [
            Privacy::LocalOnly,
            Privacy::TrustedAgents,
            Privacy::Shareable,
        ]
        .into_iter()
        .filter(|l| dest.permits(*l))
        .collect();
        let latest = |without: Option<&str>| {
            self.store
                .latest_checkpoint(ws, project_id, &permitted, without)
                .map_err(map)
        };
        let mut v: Vec<Checkpoint> = latest(None)?.into_iter().collect();
        if let Some(summary) = latest(Some(crate::event::RECOVERY_CHECKPOINT_TASK))?
            && v.first().is_none_or(|n| n.id != summary.id)
        {
            v.push(summary);
        }
        Ok(v.into_iter()
            .map(|c| Self::filtered(p, &policy, c))
            .collect())
    }

    /// The canonical handoff for the RECIPIENT `p`, filtered by the recipient's permissions.
    pub fn handoff(
        &self,
        p: &Principal,
        ws: &str,
        checkpoint_id: &str,
        requested: Option<&str>,
    ) -> Result<Handoff, E> {
        self.handoff_for(p, ws, checkpoint_id, requested, None)
    }

    /// A handoff delivered into a session (`startup`, `resume` or `handoff`) also leaves a
    /// receipt: identifiers and hashes, never the text.
    pub fn handoff_for(
        &self,
        p: &Principal,
        ws: &str,
        checkpoint_id: &str,
        requested: Option<&str>,
        delivery: Option<(&str, &str)>,
    ) -> Result<Handoff, E> {
        self.settled(|| self.handoff_once(p, ws, checkpoint_id, requested, delivery))
    }

    fn handoff_once(
        &self,
        p: &Principal,
        ws: &str,
        checkpoint_id: &str,
        requested: Option<&str>,
        delivery: Option<(&str, &str)>,
    ) -> Result<Handoff, E> {
        // before any content is read: a redaction applied later makes this package stale
        let grant = self.access(p, ws, Need::Read)?;
        let redactions = self.store.redaction_count(ws).map_err(map)?;
        let policy = self.store.sharing_routes(ws).map_err(map)?;
        let dest = destination(p, &policy, requested)?;
        let c = self
            .store
            .get_checkpoint(ws, checkpoint_id)
            .map_err(map)?
            .filter(|c| dest.permits(c.privacy))
            .ok_or(E::NotFound)?;
        let session = match delivery {
            None => None,
            Some((sid, purpose)) => {
                if !["startup", "resume", "handoff"].contains(&purpose) {
                    return Err(E::invalid("purpose", "startup, resume or handoff"));
                }
                Some((self.own_session(p, ws, sid)?, purpose))
            }
        };
        let refs = Self::checkpoint_refs(&c);
        let snap = self
            .store
            .context_snapshot(
                ws,
                &SnapshotQuery {
                    ids: refs.iter().map(|r| r.0.clone()).collect(),
                    ..SnapshotQuery::default()
                },
            )
            .map_err(map)?;
        if snap.policy.revision != policy.revision {
            // the destination was decided under another policy than the labels
            return Err(stale());
        }
        let labels = PolicyView::new(snap.policy.clone(), ws, &*self.store);
        let permitted = |id: &str| dest.permits(labels.label(id));
        let status = self.status_of(ws, c.clone(), permitted)?;
        let b = &c.body;
        let mut lines = vec![format!("HANDOFF checkpoint {} #{}\n", c.id, c.number)];
        if status.freshness == "current" {
            lines.push(format!("task: {}\n", clean_text(&b.task)));
            for (name, list) in [
                ("completed", &b.completed),
                ("remaining", &b.remaining),
                ("blocker", &b.blockers),
                ("evidence", &b.evidence),
            ] {
                for item in list {
                    lines.push(format!("{name}: {}\n", clean_text(item)));
                }
            }
            for (name, v) in [
                ("git_branch", &b.git_branch),
                ("git_commit", &b.git_commit),
                ("suggested_next_action", &b.next_action),
            ] {
                if let Some(v) = v {
                    lines.push(format!("{name}: {}\n", clean_text(v)));
                }
            }
        } else {
            lines.push(format!(
                "{}: memory changed since this summary was written, so its text is withheld. It is not the current state. Current records, if any, follow.\n",
                status.freshness.to_uppercase()
            ));
        }
        let mut incomplete = false;
        let mut items = Vec::new();
        for r in &refs {
            let Some(m) = snap.records.get(&r.0).filter(|m| permitted(&m.id)) else {
                incomplete = true;
                continue;
            };
            // a reference is only as good as its supports
            let supports_ok = snap
                .dependencies
                .iter()
                .filter(|d| d.src == m.id)
                .all(|d| permitted(&d.dst));
            if m.validity != Validity::Current || m.body.status != Status::Active {
                lines.push(format!(
                    "- INVALID {}@{}: {} {}. Do not rely on it.\n",
                    m.id,
                    r.1.unwrap_or(m.rev),
                    m.validity.as_str(),
                    m.body.status.as_str()
                ));
            } else if !supports_ok {
                incomplete = true;
            } else {
                let trust = format!(
                    "{} {} {}",
                    m.body.kind.as_str(),
                    m.body.verification.as_str(),
                    crate::model::attribution(m.body.source_kind, m.author_kind)
                );
                let label = match r.1 {
                    Some(rev) if rev != m.rev => format!("{trust} CHANGED since revision {rev}"),
                    _ => format!("{trust} current"),
                };
                items.push(Item {
                    memory_id: m.id.clone(),
                    rev: m.rev,
                    label: label.clone(),
                    reason: "checkpoint_reference".into(),
                    mandatory: false,
                    supports: Vec::new(),
                    review: None,
                    provenance: None,
                });
                lines.push(render_line(
                    &m.id,
                    m.rev,
                    &label,
                    &m.body.title,
                    &m.body.content,
                ));
            }
        }
        if incomplete {
            lines.push("note: some referenced records are not available to you\n".into());
        }
        if status.outdated {
            lines.push("warning: this checkpoint is outdated\n".into());
        }
        let text = wrap(&lines);
        if text.len() > HARD_MAX_BYTES {
            return Err(E::PayloadTooLarge(
                "the handoff package is too large".into(),
            ));
        }
        let context_id = match session {
            None => {
                // no receipt, so no writer check: the text must still be of one redaction state
                if self.store.redaction_count(ws).map_err(map)? != redactions {
                    return Err(stale());
                }
                None
            }
            Some((session, purpose)) => {
                let basis = ReceiptBasis {
                    grant,
                    session_state: session.state,
                    redactions,
                };
                let receipt = Receipt {
                    workspace_id: ws.into(),
                    id: new_id("ctx"),
                    principal_id: p.id.clone(),
                    session_id: session.id,
                    epoch: session.epoch,
                    state: DeliveryState::Compiled,
                    kind: PackKind::Full,
                    base_context_id: None,
                    fallback_reason: Some(format!("{purpose}:{}", status.freshness)),
                    profile: Profile::Handoff,
                    destination: dest.clone(),
                    project_id: c.project_id.clone(),
                    query_sha256: None,
                    head_seq: snap.head_seq,
                    policy_revision: snap.policy.revision,
                    grant: grant_label(grant),
                    compiler_version: COMPILER_VERSION.into(),
                    policy_version: POLICY_VERSION.into(),
                    budget_tokens: Profile::Handoff.default_budget(),
                    max_bytes: HARD_MAX_BYTES,
                    estimated_tokens: estimate_tokens(text.len()),
                    estimator: ESTIMATOR.into(),
                    bytes: text.len(),
                    context_sha256: sha256_hex(text.as_bytes()),
                    latency_us: 0,
                    complete: !incomplete,
                    items,
                    exclusions: Vec::new(),
                    delta: None,
                    created_at_us: now_us(),
                    checkpoint_id: Some(c.id.clone()),
                    retrieval: None,
                };
                self.save_receipt(&receipt, basis)?;
                Some(receipt.id)
            }
        };
        Ok(Handoff {
            context_id,
            status,
            destination: dest.label(),
            context_sha256: sha256_hex(text.as_bytes()),
            text,
            incomplete,
        })
    }

    // ------------------------------------------------------------------ context compiler

    pub fn compile_context(
        &self,
        p: &Principal,
        ws: &str,
        input: CompileInput,
    ) -> Result<Compiled, E> {
        self.compile_inner(p, ws, input, None)
    }

    /// Experimental and internal (no adapter offers it): the same compilation, with the optional
    /// candidates of a task or detailed query chosen by fused lexical and dense retrieval read in
    /// the compiler's own snapshot. Lexical stays the default of [`Self::compile_context`].
    pub fn compile_context_hybrid(
        &self,
        p: &Principal,
        ws: &str,
        input: CompileInput,
        hybrid: &crate::service::fusion_search::HybridCompile<'_>,
    ) -> Result<Compiled, E> {
        self.compile_inner(p, ws, input, Some(hybrid))
    }

    fn compile_inner(
        &self,
        p: &Principal,
        ws: &str,
        input: CompileInput,
        hybrid: Option<&crate::service::fusion_search::HybridCompile<'_>>,
    ) -> Result<Compiled, E> {
        // one clock and one query vector for all attempts: a repeat never runs inference again
        let started = Instant::now();
        let mut vector = None;
        self.settled(|| self.compile_once(p, ws, input.clone(), hybrid, started, &mut vector))
    }

    fn compile_once(
        &self,
        p: &Principal,
        ws: &str,
        input: CompileInput,
        hybrid: Option<&crate::service::fusion_search::HybridCompile<'_>>,
        started: Instant,
        vector: &mut Option<Result<crate::dense::QueryVector, &'static str>>,
    ) -> Result<Compiled, E> {
        if input.profile == Profile::Handoff {
            return Err(E::invalid("profile", "unknown profile"));
        }
        // before any content is read: a redaction applied later makes this package stale
        let grant = self.access(p, ws, Need::Read)?;
        let redactions = self.store.redaction_count(ws).map_err(map)?;
        let session = self.own_session(p, ws, &input.session_id)?;
        self.project_in(ws, input.project_id.as_deref())?;
        if session.project_id.is_some()
            && input.project_id.is_some()
            && session.project_id != input.project_id
        {
            return Err(E::invalid(
                "project_id",
                "differs from the session's project",
            ));
        }
        let project = session.project_id.clone().or(input.project_id);
        let query = input.query.filter(|q| !q.trim().is_empty());
        if query
            .as_ref()
            .is_some_and(|q| q.chars().count() > self.limits.max_query_chars)
        {
            return Err(E::invalid("query", "too long"));
        }
        let budget = input
            .budget_tokens
            .unwrap_or_else(|| input.profile.default_budget());
        if !(50..=32_000).contains(&budget) {
            return Err(E::invalid("budget_tokens", "50-32000"));
        }
        let max_bytes = input.max_bytes.unwrap_or(DEFAULT_MAX_BYTES);
        if !(256..=HARD_MAX_BYTES).contains(&max_bytes) {
            return Err(E::invalid("max_bytes", "256-65536"));
        }
        let policy = self.store.sharing_routes(ws).map_err(map)?;
        let dest = destination(p, &policy, input.destination.as_deref())?;
        let base = match &input.base_context_id {
            None => None,
            Some(id) => Some(
                self.store
                    .get_receipt(ws, id)
                    .map_err(map)?
                    .filter(|r| r.principal_id == p.id && r.session_id == session.id)
                    .ok_or(E::NotFound)?,
            ),
        };
        let searching = matches!(input.profile, Profile::Task | Profile::Detailed);
        let searched = query.as_deref().filter(|_| searching);
        let historical = input.include_historical && input.profile == Profile::Detailed;
        let eligibility = |dest: &Destination| Eligibility {
            project: ProjectScope::Shared(project.clone()),
            min_privacy: dest.min_rank(),
            validity: (!historical).then_some("current"),
            deliverable_supports: true,
        };
        let mut snap_query = SnapshotQuery {
            eligibility: eligibility(&dest),
            fts: searched.map_or_else(Vec::new, |q| match self.search.expansion {
                Expansion::Prefix5 => prefix_clauses(q, self.search),
                _ => query_clauses(q, self.search),
            }),
            expansions: match (searched, self.search.expansion) {
                (Some(q), Expansion::Hybrid | Expansion::Fallback) => {
                    expansion_terms(q, self.search)
                }
                _ => Vec::new(),
            },
            fts_limit: if input.profile == Profile::Detailed {
                60
            } else {
                30
            },
            kinds: match input.profile {
                Profile::Preferences => vec![MemoryKind::Preference],
                Profile::Project => vec![MemoryKind::Decision, MemoryKind::VerifiedResult],
                _ => Vec::new(),
            },
            ids: base
                .as_ref()
                .map(|b| b.items.iter().map(|i| i.memory_id.clone()).collect())
                .unwrap_or_default(),
        };
        // the query vector is taken ONCE, before any read: inference never runs inside a loop that
        // holds a read, and a retry reuses it
        let fused_mode = hybrid.zip(searched);
        // WP-01 deadline: the dense part may be USED only if it is ready within `query_deadline`
        // of the start of this compilation. The wait for the model gets only what is left; a
        // vector or a candidate read that arrives later is discarded (never used, never kept)
        // and the package is the lexical one with `query_deadline_exceeded`. An inference that
        // already holds the model runs to its end (it is synchronous and cannot be cancelled), so
        // the wall time can exceed the deadline by one model load plus one forward pass; no work
        // is left running after this call returns.
        const LATE: &str = "query_deadline_exceeded";
        let dense_until = fused_mode.map(|(h, _)| started + h.options.query_deadline);
        let late = || dense_until.is_some_and(|u| Instant::now() > u);
        // (a vector that arrives late is replaced by `expired` in the loop below)
        let embed = |(h, q): (&crate::service::fusion_search::HybridCompile<'_>, &str)| {
            let left = dense_until.map_or(h.options.query_deadline, |u| {
                u.saturating_duration_since(Instant::now())
            });
            if left.is_zero() {
                return Err(LATE);
            }
            let space = h.embedder.space();
            h.embedder
                .embed_query(q, left)
                .map_err(|e| e.code)
                .and_then(|v| {
                    crate::dense::QueryVector::new(v, space.dimension).map_err(|e| e.code())
                })
        };
        if vector.is_none() {
            *vector = fused_mode.map(embed);
        }
        let expired: Result<crate::dense::QueryVector, &'static str> = Err(LATE);
        let mut retrieval: Option<RetrievalBlock>;
        let mut accepted: Option<crate::service::fusion_search::FusedRead>;
        let mut fused_tries = 0;
        // Dependency warnings must describe the same commit as the records: if a commit lands
        // between the two reads, both are taken again; if that keeps happening they say "unknown".
        let mut attempt = 0;
        let (mut snap, dest) = loop {
            attempt += 1;
            // the fused candidates and the compiler's snapshot must describe ONE state (same
            // commit head and policy revision), under the compile eligibility: not the search one
            let mut read_query = snap_query.clone();
            let mut pending = None;
            // each attempt decides its retrieval afresh
            accepted = None;
            retrieval = None;
            if let (Some((h, q)), Some(v)) = (fused_mode, vector.as_ref()) {
                // a retry after the deadline does not read candidates again
                let v = if late() { &expired } else { v };
                match self.fused_attempt(ws, q, v, h, &snap_query.eligibility)? {
                    crate::service::fusion_search::FusedAttempt::Fused(r) if late() => {
                        // the candidate read finished after the deadline: discarded
                        let mut b = r.block;
                        b.dense = "unavailable".into();
                        b.used_space = None;
                        b.fallback_reason = Some(LATE.into());
                        b.dense_complete = Some(false);
                        b.abstained = None;
                        retrieval = Some(b);
                    }
                    crate::service::fusion_search::FusedAttempt::Fused(r) => {
                        // the full-text clauses stay: they only find matches that may not be
                        // delivered (reported as exclusions, as in the lexical compiler); the
                        // fused order, not their scores, ranks the candidates
                        read_query.expansions.clear();
                        read_query
                            .ids
                            .extend(r.qualified.iter().map(|q| q.id.clone()));
                        pending = Some(r);
                    }
                    crate::service::fusion_search::FusedAttempt::Lexical(b) => retrieval = Some(b),
                }
            }
            let mut snap = self.store.context_snapshot(ws, &read_query).map_err(map)?;
            if let Some(r) = pending {
                if snap.head_seq != r.head_seq || snap.policy.revision != r.revision {
                    fused_tries += 1;
                    if fused_tries >= 3 {
                        // writes keep landing: answer as the lexical compiler does, and say so
                        let mut b = r.block;
                        b.dense = "unavailable".into();
                        b.used_space = None;
                        b.fallback_reason = Some("workspace_changing".into());
                        b.dense_complete = Some(false);
                        // a fallback is not an abstention
                        b.abstained = None;
                        retrieval = Some(b);
                        snap = self.store.context_snapshot(ws, &snap_query).map_err(map)?;
                    } else {
                        continue;
                    }
                } else {
                    // roles need the final destination: decided after this loop
                    accepted = Some(r);
                }
            }
            // a policy change between the two reads must not widen what is sent
            let current = if snap.policy.revision == policy.revision {
                dest.clone()
            } else {
                destination(p, &snap.policy, input.destination.as_deref())?
            };
            // the candidates were chosen for the destination read before: if the policy moved
            // it, choose them again, so one snapshot and one eligibility describe the package
            if snap_query.eligibility != eligibility(&current) {
                if attempt >= 3 {
                    return Err(E::Blocked {
                        code: "POLICY_CHANGING",
                        message: "the sharing policy is changing: try again".into(),
                        items: vec![],
                    });
                }
                snap_query.eligibility = eligibility(&current);
                continue;
            }
            let dest = current;
            if self.dependency_warnings(ws, &mut snap, &dest, project.as_deref())? {
                break (snap, dest);
            }
            if attempt >= 3 {
                let unknown = DependencyReview::unknown();
                snap.reviews = snap
                    .records
                    .keys()
                    .map(|id| (id.clone(), unknown.clone()))
                    .collect();
                break (snap, dest);
            }
        };
        snap.expand_uncovered_only = self.search.expansion == Expansion::Fallback;
        let spec = CompileSpec {
            profile: input.profile,
            project_id: project.clone(),
            destination: dest.clone(),
            budget_tokens: budget,
            max_bytes,
            include_historical: input.include_historical,
            priorities: self.limits.priorities,
        };
        if let Some(r) = accepted {
            // roles (mandatory, dependency, optional) come from THIS snapshot and the FINAL
            // destination: only records it may receive can make a candidate mandatory
            let h = fused_mode
                .map(|(h, _)| h)
                .ok_or(E::Internal("no strategy".into()))?;
            let mandatory = crate::context::mandatory_records(&spec, &snap);
            let (candidates, abstained) = Self::qualify(h, &r, &snap, &mandatory)?;
            let mut block = r.block;
            block.abstained = abstained;
            snap.fused = Some(candidates);
            retrieval = Some(block);
        }
        let selection = select(&spec, &snap).map_err(|e| match e {
            CompileError::BudgetInsufficient {
                needed_tokens,
                needed_bytes,
            } => E::Blocked {
                code: "CONTEXT_BUDGET_INSUFFICIENT",
                message: "mandatory context does not fit the budget: request a larger one".into(),
                items: vec![
                    format!("needed_tokens={needed_tokens}"),
                    format!("needed_bytes={needed_bytes}"),
                ],
            },
        })?;
        let basis = ReceiptBasis {
            grant,
            session_state: session.state,
            redactions,
        };
        let grant = grant_label(grant);
        let mut kind = PackKind::Full;
        let mut delta = None;
        let mut fallback = None;
        let allowance = review_allowance(budget, max_bytes);
        let (lines, mut detailed) = render_items(&selection.items, &snap, allowance);
        let mut text = wrap(&lines);
        if let Some(b) = &base {
            let labels = PolicyView::new(snap.policy.clone(), ws, &*self.store);
            let incompatible = if b.state != DeliveryState::Confirmed {
                Some("baseline_not_acknowledged")
            } else if b.epoch != session.epoch {
                Some("context_epoch_changed")
            } else if b.destination != dest
                || !b.items.iter().all(|i| {
                    dest.permits(labels.label(&i.memory_id))
                        && i.review
                            .iter()
                            .flat_map(|r| &r.dependents)
                            .all(|d| dest.permits(labels.label(&d.memory_id)))
                })
            {
                Some("sharing_policy_changed")
            } else if b.grant != grant {
                Some("authorization_changed")
            } else if b.profile != input.profile || b.project_id != project {
                Some("request_shape_changed")
            } else if b.compiler_version != COMPILER_VERSION || b.policy_version != POLICY_VERSION {
                Some("compiler_changed")
            } else if b.retrieval.as_ref().map(RetrievalBlock::delta_key)
                != retrieval.as_ref().map(RetrievalBlock::delta_key)
            {
                // records dropping out because a channel, rule or space differs are not changes
                // in what is known
                Some("retrieval_changed")
            } else {
                None
            };
            match incompatible {
                Some(why) => fallback = Some(why.to_string()),
                None => {
                    let d = Delta::between(&b.items, &selection.items, &snap);
                    let (lines, all) = d.render(&selection.items, &b.items, &snap, allowance);
                    let t = wrap(&lines);
                    // removal notices share the room of the records, not the allowance
                    if t.len() <= max_bytes && estimate_tokens(t.len()) <= budget {
                        detailed = all;
                        text = t;
                        kind = PackKind::Delta;
                        delta = Some(d);
                    } else {
                        fallback = Some("delta_exceeds_budget".into());
                    }
                }
            }
        }
        let receipt = Receipt {
            workspace_id: ws.into(),
            id: new_id("ctx"),
            principal_id: p.id.clone(),
            session_id: session.id.clone(),
            epoch: session.epoch,
            state: DeliveryState::Compiled,
            kind,
            base_context_id: input.base_context_id,
            fallback_reason: fallback,
            profile: input.profile,
            destination: dest,
            project_id: project,
            query_sha256: query.map(|q| sha256_hex(format!("{ws}\0{q}").as_bytes())),
            head_seq: snap.head_seq,
            policy_revision: snap.policy.revision,
            grant,
            compiler_version: COMPILER_VERSION.into(),
            policy_version: POLICY_VERSION.into(),
            budget_tokens: budget,
            max_bytes,
            estimated_tokens: estimate_tokens(text.len()),
            estimator: ESTIMATOR.into(),
            bytes: text.len(),
            context_sha256: sha256_hex(text.as_bytes()),
            latency_us: started.elapsed().as_micros() as u64,
            complete: selection.complete && detailed,
            items: selection.items,
            exclusions: selection.exclusions,
            delta,
            created_at_us: now_us(),
            checkpoint_id: None,
            retrieval,
        };
        let commit_seq = self.receipt_commit(p, ws, &receipt);
        // the authorization of the package is decided HERE, in the writer's transaction. Nothing
        // is read afterwards, and nothing is returned if it fails.
        self.save_receipt(&receipt, basis)?;
        Ok(Compiled {
            receipt,
            text,
            commit_seq,
        })
    }

    /// Fill `snap.reviews`. False: the workspace moved since the snapshot was taken.
    fn dependency_warnings(
        &self,
        ws: &str,
        snap: &mut Snapshot,
        dest: &Destination,
        project: Option<&str>,
    ) -> Result<bool, E> {
        let mut reviews = BTreeMap::new();
        let mut same = false;
        self.store
            .read_view(ws, &mut |view| {
                same = view.head_seq()? == snap.head_seq;
                if !same {
                    return Ok(());
                }
                let labels = ViewLabels(view);
                let policy = PolicyView::new(snap.policy.clone(), ws, &labels);
                let sees = |m: &str| dest.permits(policy.label(m));
                for r in snap.records.values().filter(|r| sees(&r.id)) {
                    // the compiler's own scope: this project and project-less records only
                    let scope = |p: Option<&str>| p.is_none() || p == project;
                    reviews.insert(r.id.clone(), review::review(view, &r.id, &scope, &sees)?);
                }
                Ok(())
            })
            .map_err(map)?;
        snap.reviews = reviews;
        Ok(same)
    }

    /// The compiling principal, or a user workspace administrator.
    fn receipt(&self, p: &Principal, ws: &str, id: &str) -> Result<Receipt, E> {
        self.access(p, ws, Need::Read)?;
        let admin = self.user_admin(p, ws).is_ok();
        self.store
            .get_receipt(ws, id)
            .map_err(map)?
            .filter(|r| admin || r.principal_id == p.id)
            .ok_or(E::NotFound)
    }

    /// Report what happened to a compiled context. `confirmed` means the client reported that it
    /// received the text, not that a model read or understood it.
    pub fn report_delivery(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        to: DeliveryState,
    ) -> Result<ReceiptView, E> {
        let r = self.receipt(p, ws, id)?;
        if r.principal_id != p.id {
            return Err(E::Forbidden(
                "only the compiling principal reports delivery".into(),
            ));
        }
        use DeliveryState as D;
        let allowed = matches!(
            (r.state, to),
            (D::Compiled, D::Dispatched | D::Unknown) | (D::Dispatched, D::Confirmed | D::Unknown)
        );
        if !allowed {
            return Err(E::Blocked {
                code: "DELIVERY_STATE_CONFLICT",
                message: "compiled -> dispatched|unknown, dispatched -> confirmed|unknown".into(),
                items: vec![r.state.as_str().into()],
            });
        }
        // the answer is made first: once the report is recorded nothing can turn it into an error
        let mut view = self.inspect_receipt(p, ws, id)?;
        self.m3(M3Command::SetReceiptState {
            workspace_id: ws.into(),
            context_id: id.into(),
            from: r.state,
            to,
        })?;
        view.receipt.state = to;
        Ok(view)
    }

    pub fn inspect_receipt(&self, p: &Principal, ws: &str, id: &str) -> Result<ReceiptView, E> {
        let mut r = self.receipt(p, ws, id)?;
        let policy = self.policy_view(ws)?;
        let dest = destination(p, policy.routes(), None).ok();
        let ok = |m: &str| dest.as_ref().is_some_and(|d| d.permits(policy.label(m)));
        let before = r.items.len() + r.exclusions.len();
        let mut redacted_warnings = false;
        r.items.retain(|i| ok(&i.memory_id));
        for i in &mut r.items {
            i.supports.retain(|s| ok(s));
            if let Some(w) = &mut i.review {
                let n = w.dependents.len();
                w.dependents.retain(|d| ok(&d.memory_id));
                if n != w.dependents.len() {
                    w.needs_review_count -= n - w.dependents.len();
                    w.complete = false;
                    redacted_warnings = true;
                }
            }
            if let Some((_, root)) = i.reason.split_once("dependency_of:")
                && !ok(root)
            {
                i.reason = "dependency".into();
            }
        }
        r.exclusions.retain(|e| ok(&e.memory_id));
        let mut redacted = redacted_warnings || before != r.items.len() + r.exclusions.len();
        if let Some(d) = &mut r.delta {
            let n = d.invalidated.len() + d.no_longer_selected.len();
            for v in [
                &mut d.added,
                &mut d.updated,
                &mut d.no_longer_selected,
                &mut d.changed_dependencies,
            ] {
                v.retain(|m| ok(m));
            }
            d.invalidated.retain(|e| ok(&e.memory_id));
            redacted |= n != d.invalidated.len() + d.no_longer_selected.len();
        }
        // A rank counts the records that were ahead of it, so it can reveal that something now
        // hidden was eligible then. Provenance, `abstained` and `dense_complete` are shown only to
        // a reader whose destination and grant are those of the compilation, under the same
        // policy revision, with every item still visible; otherwise all of them are withheld.
        if r.retrieval.is_some() {
            let grant_now = self.access(p, ws, Need::Read).map(grant_label).ok();
            // an item that was archived, superseded or invalidated since has the same effect
            let items_current = r.items.iter().all(|i| {
                self.store
                    .get_memory(ws, &i.memory_id)
                    .ok()
                    .flatten()
                    .is_some_and(|m| {
                        m.validity == Validity::Current && m.body.status == Status::Active
                    })
            });
            let unchanged = dest.as_ref() == Some(&r.destination)
                && grant_now.as_deref() == Some(r.grant.as_str())
                && policy.routes().revision == r.policy_revision
                && items_current
                && !redacted;
            if !unchanged {
                for i in &mut r.items {
                    i.provenance = None;
                }
                if let Some(b) = &mut r.retrieval {
                    b.abstained = None;
                    b.dense_complete = None;
                    b.withheld = Some("provenance_withheld".into());
                }
            }
        }
        Ok(ReceiptView {
            commit_seq: self.receipt_commit(p, ws, &r),
            receipt: r,
            redacted,
        })
    }

    /// Rebuild the text from immutable revisions, under CURRENT authorization.
    pub fn replay_context(&self, p: &Principal, ws: &str, id: &str) -> Result<Replay, E> {
        self.coherent(p, ws, || self.replay_once(p, ws, id))
    }

    fn replay_once(&self, p: &Principal, ws: &str, id: &str) -> Result<Replay, E> {
        let r = self.receipt(p, ws, id)?;
        let policy = self.policy_view(ws)?;
        let mine = destination(p, policy.routes(), None)?;
        if r.profile == Profile::Handoff {
            return Ok(Replay {
                context_id: r.id,
                fidelity: "unavailable",
                text: String::new(),
                reasons: vec!["a handoff is not replayed: read the checkpoint".into()],
                now_invalid: Vec::new(),
            });
        }
        if !replay_supported(&r.compiler_version, &r.policy_version) {
            return Ok(Replay {
                context_id: r.id,
                fidelity: "unavailable",
                text: String::new(),
                reasons: vec!["compiler or policy version is no longer available".into()],
                now_invalid: Vec::new(),
            });
        }
        let permitted = |m: &str| {
            let l = policy.label(m);
            mine.permits(l) && r.destination.permits(l)
        };
        let base = match (&r.delta, &r.base_context_id) {
            (Some(_), Some(b)) => self.store.get_receipt(ws, b).map_err(map)?,
            _ => None,
        };
        let mut reasons = BTreeSet::new();
        let mut now_invalid = Vec::new();
        let mut entries = Vec::new();
        for i in &r.items {
            if r.delta.as_ref().is_some_and(|d| !d.changed(&i.memory_id)) {
                continue;
            }
            if !permitted(&i.memory_id) {
                reasons.insert("entries withheld by current sharing policy".to_string());
                continue;
            }
            let history = self.store.history(ws, &i.memory_id).map_err(map)?;
            let Some(h) = history.iter().find(|h| h.rev == i.rev) else {
                reasons.insert("a source revision is unavailable".into());
                continue;
            };
            if self
                .store
                .get_memory(ws, &i.memory_id)
                .map_err(map)?
                .is_none_or(|m| {
                    m.rev != i.rev
                        || m.validity != Validity::Current
                        || m.body.status != Status::Active
                })
            {
                now_invalid.push(i.memory_id.clone());
            }
            let line = render_line(
                &i.memory_id,
                i.rev,
                &i.label,
                &h.body.title,
                &h.body.content,
            );
            let review = i.review.as_ref().map(|w| {
                let mut w = w.clone();
                let n = w.dependents.len();
                w.dependents.retain(|d| permitted(&d.memory_id));
                if n != w.dependents.len() {
                    w.complete = false;
                    reasons.insert("entries withheld by current sharing policy".to_string());
                }
                std::borrow::Cow::Owned(w)
            });
            entries.push(Entry {
                line,
                memory_id: &i.memory_id,
                rev: i.rev,
                review,
            });
        }
        let (mut lines, _) = place_reviews(entries, review_allowance(r.budget_tokens, r.max_bytes));
        if let Some(d) = &r.delta {
            match &base {
                Some(b) => {
                    let mut d = d.clone();
                    let n = d.invalidated.len() + d.no_longer_selected.len();
                    d.invalidated.retain(|e| permitted(&e.memory_id));
                    d.no_longer_selected.retain(|m| permitted(m));
                    if n != d.invalidated.len() + d.no_longer_selected.len() {
                        reasons.insert("entries withheld by current sharing policy".into());
                    }
                    lines.extend(d.notices(&b.items));
                }
                None => {
                    reasons.insert("the delta baseline is unavailable".into());
                }
            }
        }
        let text = wrap(&lines);
        let exact = reasons.is_empty() && sha256_hex(text.as_bytes()) == r.context_sha256;
        if !exact && reasons.is_empty() {
            reasons.insert("the reconstructed text does not match the recorded hash".into());
        }
        Ok(Replay {
            context_id: r.id,
            fidelity: if exact { "exact" } else { "partial" },
            text,
            reasons: reasons.into_iter().collect(),
            now_invalid,
        })
    }
}

// ---------------------------------------------------------------------- derived vector index

/// Administration of the derived vector index (ADR-0042). Owner-class users only; nothing here is
/// reachable by an agent, and nothing here changes a canonical record.
impl<S: Store> MemoryService<S> {
    pub fn index_create_space(
        &self,
        p: &Principal,
        ws: &str,
        spec: &crate::index::SpaceSpec,
    ) -> Result<crate::index::SpaceStatus, E> {
        self.user_admin(p, ws)?;
        self.store
            .create_space(ws, spec, crate::time::now_us())
            .map_err(map)
    }

    pub fn index_status(
        &self,
        p: &Principal,
        ws: &str,
    ) -> Result<Vec<crate::index::SpaceStatus>, E> {
        self.user_admin(p, ws)?;
        self.store.space_statuses(ws).map_err(map)
    }

    /// Switch the active pointer. Refused while the space lacks a vector for any current record.
    pub fn index_activate(&self, p: &Principal, ws: &str, space: &str) -> Result<(), E> {
        self.user_admin(p, ws)?;
        self.store
            .activate_space(ws, space, crate::time::now_us())
            .map_err(map)
    }

    pub fn index_discard(&self, p: &Principal, ws: &str, space: &str) -> Result<(), E> {
        self.user_admin(p, ws)?;
        self.store.discard_space(ws, space).map_err(map)
    }

    pub fn index_rebuild(&self, p: &Principal, ws: &str, space: &str) -> Result<(), E> {
        self.user_admin(p, ws)?;
        self.store.rebuild_space(ws, space).map_err(map)
    }

    pub fn index_retry_dead(&self, p: &Principal, ws: &str, space: &str) -> Result<u64, E> {
        self.user_admin(p, ws)?;
        self.store.retry_dead_jobs(ws, space).map_err(map)
    }

    pub fn index_reconcile(
        &self,
        p: &Principal,
        ws: &str,
    ) -> Result<crate::index::ReconcileReport, E> {
        self.user_admin(p, ws)?;
        self.store.reconcile(ws).map_err(map)
    }
}

#[cfg(test)]
mod retry_classification {
    use super::*;

    fn blocked(code: &'static str) -> E {
        E::Blocked {
            code,
            message: String::new(),
            items: Vec::new(),
        }
    }

    /// ADR-0052: a policy that moved while an event was in flight wrote nothing and is decided
    /// again under the then-current policy (bounded by the event's attempts); a revoked principal
    /// or a withdrawn grant is permanent and quarantines the event.
    #[test]
    fn a_moved_policy_is_retried_and_a_revoked_principal_is_quarantined() {
        assert!(!permanent(&blocked("POLICY_CHANGED")));
        assert!(permanent(&blocked("PRINCIPAL_REVOKED")));
        assert!(permanent(&blocked("AUTHORIZATION_CHANGED")));
        assert!(permanent(&blocked("SHARING_POLICY_UNKNOWN")));
    }
}
