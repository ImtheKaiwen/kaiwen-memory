//! The application service: the ONLY place where validation, authorization and mutation rules live.
//! The HTTP daemon calls it; the CLI reaches it through the daemon. Adapters never validate or
//! authorize on their own and never touch storage.

use crate::deps::DependencyLimits;
use crate::error::ServiceError as E;
use crate::event::Privacy;
use crate::ids::{is_valid_id, new_id, new_token, sha256_hex, token_hash};
use crate::model::*;
use crate::operation::{Identity, KEY_PREFIX, Retry};
use crate::review::{self, DependencyReview};
use crate::search::{Eligibility, ProjectScope, SearchConfig, query_clauses};
use crate::store::*;
use crate::time::{is_rfc3339_utc, now_us};
use crate::validity::*;
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Limits {
    pub max_name_chars: usize,
    pub max_title_chars: usize,
    pub max_content_bytes: usize,
    pub max_query_chars: usize,
    pub max_message_chars: usize,
    pub max_evidence: usize,
    pub default_page: usize,
    pub max_page: usize,
    pub max_search_offset: usize,
    /// Bounds of one dependency evaluation; exceeding them refuses the write (fail safe).
    pub dependency: DependencyLimits,
    pub events: crate::event::EventLimits,
    pub quotas: crate::event::Quotas,
    pub capture: CapturePolicy,
    pub priorities: crate::context::Priorities,
    /// Recommend a checkpoint after this many captured messages (0 = never).
    pub checkpoint_every: u64,
    /// Active sessions idle longer than this are marked interrupted.
    pub idle_session_hours: u32,
    /// Projects whose hook-captured user messages have marked statements recorded (ADR-0029).
    /// Empty (the default) disables it.
    pub extract_statements_projects: Vec<String>,
    /// Automatic extraction per project id (ADR-0039). Empty (the default) disables it.
    pub extraction: std::collections::BTreeMap<String, crate::extract::ExtractionPolicy>,
    pub max_pending_candidates: u64,
    pub candidate_ttl_days: u32,
    /// Checkpoint hook-captured sessions at compaction, session end and by activity.
    pub auto_checkpoint: bool,
    /// Activity threshold of automatic checkpoints (0 = compaction and session end only).
    pub auto_checkpoint_every: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_name_chars: 100,
            max_title_chars: 200,
            max_content_bytes: 64 * 1024,
            max_query_chars: 500,
            max_message_chars: 500,
            max_evidence: 20,
            default_page: 50,
            max_page: 200,
            max_search_offset: 5000,
            dependency: DependencyLimits::default(),
            events: Default::default(),
            quotas: Default::default(),
            capture: CapturePolicy::default(),
            priorities: Default::default(),
            checkpoint_every: 10,
            idle_session_hours: 24,
            extract_statements_projects: Vec::new(),
            extraction: Default::default(),
            max_pending_candidates: 500,
            candidate_ttl_days: 14,
            auto_checkpoint: true,
            auto_checkpoint_every: 25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Read,
    Write,
    Admin,
}

#[derive(Clone, Debug, Default)]
pub struct NewMemory {
    pub project_id: Option<String>,
    pub kind: Option<MemoryKind>,
    pub title: String,
    pub content: String,
    pub importance: Option<u8>,
    pub pinned: Option<bool>,
    pub verification: Option<Verification>,
    pub evidence: Vec<Evidence>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub message: Option<String>,
}

/// Partial update. `expected_revision` is mandatory: there are no blind overwrites.
#[derive(Clone, Debug, Default)]
pub struct MemoryPatch {
    pub expected_revision: u64,
    pub kind: Option<MemoryKind>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub importance: Option<u8>,
    pub pinned: Option<bool>,
    pub verification: Option<Verification>,
    pub evidence: Option<Vec<Evidence>>,
    pub valid_from: Option<Option<String>>,
    pub valid_to: Option<Option<String>>,
    pub message: Option<String>,
    /// Token of an impact preview: the write is refused (`STALE_PREVIEW`) if the dependency
    /// closure changed since the preview.
    pub impact_token: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Written<T> {
    pub value: T,
    pub commit: Option<CommitInfo>,
    pub replayed: bool,
    /// Validity transitions the dependency engine made in the same commit.
    pub validity: Vec<ValidityChange>,
}

#[derive(Clone, Debug)]
pub struct PrincipalCreated {
    pub principal: Principal,
    /// Shown once; only its hash is stored.
    pub token: String,
}

pub struct MemoryService<S: Store> {
    store: Arc<S>,
    limits: Limits,
    search: SearchConfig,
    /// Serialises "is this already recorded?" with the write that follows (ADR-0039).
    extraction_lock: std::sync::Mutex<()>,
}

fn map(e: StoreError) -> E {
    match e {
        StoreError::Conflict {
            memory_id,
            expected,
            actual,
        } => E::Conflict {
            memory_id,
            expected,
            actual,
        },
        StoreError::AlreadyExists(m) => E::AlreadyExists(m),
        StoreError::IdempotencyMismatch => E::IdempotencyMismatch,
        StoreError::NotFound => E::NotFound,
        StoreError::QueueFull => E::QueueFull,
        StoreError::Timeout => E::Timeout,
        StoreError::Blocked {
            code,
            message,
            items,
        } => E::Blocked {
            code,
            message,
            items,
        },
        StoreError::Invalid(m) => E::invalid("request", &m),
        StoreError::Internal(m) => E::Internal(m),
    }
}

fn digest<T: Serialize>(op: &str, ws: &str, v: &T) -> String {
    sha256_hex(
        serde_json::json!({"op": op, "ws": ws, "req": v})
            .to_string()
            .as_bytes(),
    )
}

/// What of a patch its request digest covers.
pub(crate) fn patch_request(patch: &MemoryPatch) -> serde_json::Value {
    serde_json::json!({
        "kind": patch.kind.map(MemoryKind::as_str), "title": patch.title, "content": patch.content, "importance": patch.importance,
        "pinned": patch.pinned, "verification": patch.verification.map(Verification::as_str), "evidence": patch.evidence.as_ref().map(|e| e.iter().map(|x| (&x.kind, &x.reference, &x.note)).collect::<Vec<_>>()),
        "valid_from": patch.valid_from, "valid_to": patch.valid_to,
    })
}

/// The request digest of a relation: a symmetric kind is stored with the smaller id first.
pub(crate) fn relation_digest(ws: &str, input: &RelationInput) -> String {
    let (mut src, mut dst) = (input.src.as_str(), input.dst.as_str());
    if input.kind.is_symmetric() && src > dst {
        std::mem::swap(&mut src, &mut dst);
    }
    digest(
        "relation_add",
        ws,
        &serde_json::json!({"kind": input.kind.as_str(), "src": src, "dst": dst, "track": format!("{:?}", input.track)}),
    )
}

/// Memory kinds an agent principal may NOT author or modify: they carry user authority.
fn user_authority(kind: MemoryKind) -> bool {
    matches!(
        kind,
        MemoryKind::Decision | MemoryKind::Preference | MemoryKind::VerifiedResult
    )
}

impl<S: Store> MemoryService<S> {
    pub fn new(store: Arc<S>, limits: Limits, search: SearchConfig) -> Self {
        Self {
            store,
            limits,
            search,
            extraction_lock: Default::default(),
        }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    // ------------------------------------------------------------------ authn / authz

    pub fn authenticate(&self, token: &str) -> Result<Principal, E> {
        if token.len() > 200 || !token.starts_with("kwn_") {
            return Err(E::Unauthenticated);
        }
        self.store
            .authenticate(&token_hash(token))
            .map_err(map)?
            .ok_or(E::Unauthenticated)
    }

    /// Authorization BEFORE any data access. Unknown workspaces and workspaces the caller has no
    /// grant on are both `NotFound`: existence is never revealed.
    fn access(&self, p: &Principal, ws: &str, need: Need) -> Result<Grant, E> {
        if !is_valid_id(ws) {
            return Err(E::NotFound);
        }
        let grant = if p.is_admin {
            self.store.workspace(ws).map_err(map)?.ok_or(E::NotFound)?;
            Grant::FULL
        } else {
            self.store
                .grant(&p.id, ws)
                .map_err(map)?
                .ok_or(E::NotFound)?
        };
        let ok = match need {
            Need::Read => grant.read,
            Need::Write => grant.write,
            Need::Admin => grant.admin,
        };
        if ok {
            Ok(grant)
        } else {
            Err(E::Forbidden(format!(
                "{need:?} permission required on this workspace"
            )))
        }
    }

    // ------------------------------------------------------------------ validation helpers

    fn name(&self, field: &str, v: &str) -> Result<String, E> {
        let t = v.trim();
        if t.is_empty()
            || t.chars().count() > self.limits.max_name_chars
            || t.chars().any(char::is_control)
        {
            return Err(E::invalid(
                field,
                &format!(
                    "1-{} characters, no control characters",
                    self.limits.max_name_chars
                ),
            ));
        }
        Ok(t.to_string())
    }

    fn message(&self, m: &Option<String>, default: &str) -> Result<String, E> {
        match m {
            None => Ok(default.to_string()),
            Some(m) => {
                if m.chars().count() > self.limits.max_message_chars
                    || m.chars().any(|c| c.is_control() && c != '\n')
                {
                    return Err(E::invalid(
                        "message",
                        "too long or contains control characters",
                    ));
                }
                Ok(m.clone())
            }
        }
    }

    /// Keys of logical operations are taken only with their operation (ADR-0052 B): a stored
    /// result must not be reachable around the consent check.
    fn idem<'a>(&self, retry: impl Into<Retry<'a>>) -> Result<Identity, E> {
        match retry.into() {
            Retry::Operation(op) => Ok(Identity {
                key: Some(op.key()),
                operation: Some(op.clone()),
            }),
            Retry::Key(k) if k.is_some_and(|k| k.starts_with(KEY_PREFIX)) => Err(E::invalid(
                "Idempotency-Key",
                "this prefix is reserved for logical operations",
            )),
            Retry::Key(k) => self.plain_idem(k).map(Into::into),
        }
    }

    fn plain_idem(&self, key: Option<&str>) -> Result<Option<String>, E> {
        match key {
            None => Ok(None),
            Some(k)
                if (1..=128).contains(&k.len()) && k.bytes().all(|b| (0x21..0x7f).contains(&b)) =>
            {
                Ok(Some(k.to_string()))
            }
            Some(_) => Err(E::invalid(
                "Idempotency-Key",
                "1-128 printable ASCII characters",
            )),
        }
    }

    fn check_text(&self, title: &str, content: &str) -> Result<(), E> {
        let t = title.trim();
        if t.is_empty()
            || title.chars().count() > self.limits.max_title_chars
            || title.chars().any(|c| c.is_control())
        {
            return Err(E::invalid(
                "title",
                &format!(
                    "1-{} characters, no control characters",
                    self.limits.max_title_chars
                ),
            ));
        }
        if content.len() > self.limits.max_content_bytes {
            return Err(E::PayloadTooLarge(format!(
                "content exceeds {} bytes",
                self.limits.max_content_bytes
            )));
        }
        if content.chars().any(|c| c == '\u{0}') {
            return Err(E::invalid("content", "NUL characters are not allowed"));
        }
        Ok(())
    }

    fn check_evidence(&self, ev: &[Evidence]) -> Result<(), E> {
        if ev.len() > self.limits.max_evidence {
            return Err(E::invalid(
                "evidence",
                &format!("at most {} items", self.limits.max_evidence),
            ));
        }
        for e in ev {
            if !EVIDENCE_KINDS.contains(&e.kind.as_str()) {
                return Err(E::invalid("evidence.kind", "unknown evidence kind"));
            }
            if e.reference.trim().is_empty()
                || e.reference.len() > 500
                || e.reference.chars().any(char::is_control)
            {
                return Err(E::invalid(
                    "evidence.reference",
                    "1-500 characters, no control characters",
                ));
            }
            if e.note
                .as_ref()
                .is_some_and(|n| n.len() > 500 || n.chars().any(char::is_control))
            {
                return Err(E::invalid("evidence.note", "at most 500 characters"));
            }
        }
        Ok(())
    }

    fn check_validity(&self, from: &Option<String>, to: &Option<String>) -> Result<(), E> {
        for (f, v) in [("valid_from", from), ("valid_to", to)] {
            if let Some(v) = v
                && !is_rfc3339_utc(v)
            {
                return Err(E::invalid(
                    f,
                    "RFC 3339 UTC timestamp required (for example 2026-12-03T10:00:00Z)",
                ));
            }
        }
        if let (Some(a), Some(b)) = (from, to)
            && a > b
        {
            return Err(E::invalid("valid_to", "must not be before valid_from"));
        }
        Ok(())
    }

    /// Trust rules: agents never author user-authority kinds and never verify anything.
    fn check_trust(
        &self,
        p: &Principal,
        grant: Grant,
        kind: MemoryKind,
        verification: Verification,
        evidence: &[Evidence],
    ) -> Result<(), E> {
        if p.kind == PrincipalKind::Agent {
            if user_authority(kind) {
                return Err(E::Forbidden("agents may record proposals, observations, notes and references; a user principal records decisions, preferences and verified results".into()));
            }
            if verification != Verification::Unverified {
                return Err(E::Forbidden(
                    "an agent assertion is never verified automatically".into(),
                ));
            }
        }
        match verification {
            Verification::Unverified => {}
            Verification::UserConfirmed => {
                if !grant.verify {
                    return Err(E::Forbidden(
                        "verify permission required to confirm a memory".into(),
                    ));
                }
            }
            Verification::ToolVerified => {
                return Err(E::invalid(
                    "verification",
                    "tool_verified is reserved for the evidence engine and is not available yet",
                ));
            }
        }
        if kind == MemoryKind::VerifiedResult
            && (verification == Verification::Unverified || evidence.is_empty())
        {
            return Err(E::invalid(
                "kind",
                "verified_result requires user confirmation and at least one evidence reference",
            ));
        }
        Ok(())
    }

    fn source(p: &Principal) -> SourceKind {
        match p.kind {
            PrincipalKind::User => SourceKind::User,
            PrincipalKind::Agent => SourceKind::Agent,
        }
    }

    // ------------------------------------------------------------------ workspaces / projects / principals

    pub fn create_workspace(&self, p: &Principal, name: &str) -> Result<Workspace, E> {
        if !p.is_admin {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        let name = self.name("name", name)?;
        match self
            .store
            .submit(WriteCommand::CreateWorkspace {
                id: new_id("ws"),
                name,
                created_by: p.id.clone(),
                now_us: now_us(),
            })
            .map_err(map)?
        {
            WriteOutcome::Workspace(w) => Ok(w),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn list_workspaces(&self, p: &Principal) -> Result<Vec<Workspace>, E> {
        self.store.list_workspaces(p).map_err(map)
    }

    pub fn create_project(&self, p: &Principal, ws: &str, name: &str) -> Result<Project, E> {
        self.access(p, ws, Need::Admin)?;
        let name = self.name("name", name)?;
        match self
            .store
            .submit(WriteCommand::CreateProject {
                workspace_id: ws.into(),
                id: new_id("prj"),
                name,
                created_by: p.id.clone(),
                now_us: now_us(),
            })
            .map_err(map)?
        {
            WriteOutcome::Project(pr) => Ok(pr),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn list_projects(&self, p: &Principal, ws: &str) -> Result<Vec<Project>, E> {
        self.access(p, ws, Need::Read)?;
        self.store.list_projects(ws).map_err(map)
    }

    pub fn create_principal(
        &self,
        p: &Principal,
        name: &str,
        kind: PrincipalKind,
        is_admin: bool,
    ) -> Result<PrincipalCreated, E> {
        if !p.is_admin {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        if is_admin && kind == PrincipalKind::Agent {
            return Err(E::invalid(
                "is_admin",
                "an agent principal cannot be a global administrator",
            ));
        }
        let name = self.name("name", name)?;
        let token = new_token();
        match self
            .store
            .submit(WriteCommand::CreatePrincipal {
                id: new_id("pr"),
                name,
                kind,
                is_admin,
                token_sha256: token_hash(&token),
                now_us: now_us(),
            })
            .map_err(map)?
        {
            WriteOutcome::Principal(principal) => Ok(PrincipalCreated { principal, token }),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn set_grant(
        &self,
        p: &Principal,
        ws: &str,
        principal_id: &str,
        grant: Grant,
    ) -> Result<(), E> {
        self.access(p, ws, Need::Admin)?;
        if !is_valid_id(principal_id) || !self.store.principal_exists(principal_id).map_err(map)? {
            return Err(E::invalid("principal_id", "unknown principal"));
        }
        if (grant.write || grant.verify || grant.admin) && !grant.read {
            return Err(E::invalid("grant", "write, verify and admin require read"));
        }
        self.store
            .submit(WriteCommand::SetGrant {
                workspace_id: ws.into(),
                principal_id: principal_id.into(),
                grant,
            })
            .map_err(map)?;
        Ok(())
    }

    // ------------------------------------------------------------------ memories

    fn finish(&self, out: WriteOutcome) -> Result<Written<MemoryRecord>, E> {
        match out {
            WriteOutcome::Commit { outcome, replayed } => {
                let record = outcome
                    .record
                    .ok_or_else(|| E::Internal("commit without a memory".into()))?;
                Ok(Written {
                    value: record,
                    commit: Some(outcome.commit),
                    replayed,
                    validity: outcome.validity,
                })
            }
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub(crate) fn submit_commit(&self, req: CommitRequest) -> Result<(CommitOutcome, bool), E> {
        match self.store.submit(WriteCommand::Commit(req)).map_err(map)? {
            WriteOutcome::Commit { outcome, replayed } => Ok((outcome, replayed)),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_request(
        &self,
        p: &Principal,
        ws: &str,
        idem: impl Into<Identity>,
        digest: String,
        message: String,
        ops: Vec<CommitOp>,
        expect_impact: Option<String>,
    ) -> CommitRequest {
        let Identity { key, operation } = idem.into();
        CommitRequest {
            workspace_id: ws.into(),
            principal_id: p.id.clone(),
            idempotency_key: key,
            request_digest: digest,
            message,
            now_us: now_us(),
            ops,
            expect_impact,
            limits: self.limits.dependency,
            initial_label: None,
            operation,
        }
    }

    /// Agents may never attribute evidence to the user.
    fn check_evidence_authority(&self, p: &Principal, ev: &[Evidence]) -> Result<(), E> {
        if p.kind == PrincipalKind::Agent && ev.iter().any(|e| e.kind == "user_decision") {
            return Err(E::Forbidden(
                "an agent cannot record user_decision evidence".into(),
            ));
        }
        Ok(())
    }

    /// Registry records for the references supplied with a revision (bound to that revision).
    pub(crate) fn evidence_ops(
        &self,
        p: &Principal,
        grant: Grant,
        memory_id: &str,
        rev: u64,
        ev: &[Evidence],
    ) -> Vec<CommitOp> {
        ev.iter()
            .map(|e| {
                let kind =
                    EvidenceKind::parse_alias(&e.kind).unwrap_or(EvidenceKind::AgentAssertion);
                let approved = kind == EvidenceKind::UserDecision
                    && p.kind == PrincipalKind::User
                    && grant.verify;
                CommitOp::AddEvidence(NewEvidence {
                    id: new_id("ev"),
                    memory_id: memory_id.into(),
                    memory_rev: rev,
                    kind,
                    reference: e.reference.clone(),
                    digest_sha256: None,
                    note: e.note.clone(),
                    source_kind: Self::source(p),
                    state: if approved {
                        EvidenceState::UserApproved
                    } else {
                        EvidenceState::Asserted
                    },
                    state_by: approved.then(|| p.id.clone()),
                })
            })
            .collect()
    }

    /// The turn a record came from: the session's latest captured user message. A link to follow,
    /// never evidence that the assertion is true: its state stays `asserted`.
    fn origin(&self, p: &Principal, ws: &str, session_id: &str) -> Result<Evidence, E> {
        self.origin_before(p, ws, session_id, i64::MAX)
    }

    /// [`Self::origin`] as of a moment: later messages are not the origin.
    pub(crate) fn origin_before(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        until_us: i64,
    ) -> Result<Evidence, E> {
        let session = self
            .store
            .get_session(ws, session_id)
            .map_err(map)?
            .filter(|s| s.principal_id == p.id)
            .ok_or_else(|| E::invalid("origin_session_id", "unknown session of this principal"))?;
        let message = self
            .store
            .list_events(ws, Some(&p.id), None, 500)
            .map_err(map)?
            .into_iter()
            .find(|e| {
                e.session_id.as_deref() == Some(&session.id)
                    && e.event_type == crate::event::EventType::UserMessageCaptured
                    && e.ingested_at_us <= until_us
            });
        Ok(Evidence {
            kind: "transcript".into(),
            reference: match message {
                Some(e) => format!("event:{}", e.id),
                None => format!("session:{}", session.id),
            },
            note: Some(format!(
                "originating turn in {}; related, not proof",
                session.id
            )),
        })
    }

    /// An agent cannot write a link to an event or session: only the service does.
    fn check_links(p: &Principal, new: &[Evidence], existing: &[Evidence]) -> Result<(), E> {
        let link = |e: &&Evidence| {
            e.reference.trim_start().starts_with("event:")
                || e.reference.trim_start().starts_with("session:")
        };
        if p.kind == PrincipalKind::Agent && new.iter().filter(link).any(|e| !existing.contains(e))
        {
            return Err(E::Forbidden(
                "links to events and sessions are written by the service".into(),
            ));
        }
        Ok(())
    }

    fn replayed(&self, p: &Principal, ws: &str, key: Option<&str>) -> Result<bool, E> {
        match key {
            Some(k) => self.store.operation_recorded(ws, &p.id, k).map_err(map),
            None => Ok(false),
        }
    }

    /// New text for an existing record, under the same policy as a new one (ADR-0040).
    fn screen_revision(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        session: Option<&str>,
        texts: &[&str],
    ) -> Result<(), E> {
        let label = self.policy_view(ws)?.label(id);
        self.screen_labelled(p, ws, label, session, texts)
    }

    /// [`Self::screen_revision`] for a record others may receive under `label`.
    fn screen_labelled(
        &self,
        p: &Principal,
        ws: &str,
        label: Privacy,
        session: Option<&str>,
        texts: &[&str],
    ) -> Result<(), E> {
        if texts.is_empty() {
            return Ok(());
        }
        self.refuse_recognised(p, ws, None, session, texts, false)?;
        if label != Privacy::LocalOnly && self.held(p, ws, session)? {
            return Err(E::Blocked {
                code: "REVIEW_REQUIRED",
                message: "a statement of this conversation is waiting for the owner's review, so a record others receive is not changed from it".into(),
                items: Vec::new(),
            });
        }
        Ok(())
    }

    /// The validated first revision of a record `p` creates (on main or on a branch).
    fn new_body(
        &self,
        p: &Principal,
        grant: Grant,
        ws: &str,
        req: NewMemory,
    ) -> Result<RevisionBody, E> {
        self.check_text(&req.title, &req.content)?;
        self.check_evidence(&req.evidence)?;
        self.check_evidence_authority(p, &req.evidence)?;
        Self::check_links(p, &req.evidence, &[])?;
        self.check_validity(&req.valid_from, &req.valid_to)?;
        if req.importance.is_some_and(|i| i > 100) {
            return Err(E::invalid("importance", "0-100"));
        }
        let body = Self::canonical_body(p, req);
        self.check_trust(p, grant, body.kind, body.verification, &body.evidence)?;
        if let Some(pid) = &body.project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid(
                "project_id",
                "unknown project in this workspace",
            ));
        }
        Ok(body)
    }

    /// The body a request asks for, with its defaults: no validation and no state read, so that a
    /// repeat can be compared with what was recorded whatever has changed since.
    pub(crate) fn canonical_body(p: &Principal, req: NewMemory) -> RevisionBody {
        RevisionBody {
            project_id: req.project_id,
            kind: req.kind.unwrap_or(match p.kind {
                PrincipalKind::User => MemoryKind::Note,
                PrincipalKind::Agent => MemoryKind::Observation,
            }),
            title: req.title.trim().to_string(),
            content: req.content,
            status: Status::Active,
            importance: req.importance.unwrap_or(50),
            pinned: req.pinned.unwrap_or(false),
            verification: req.verification.unwrap_or(Verification::Unverified),
            source_kind: Self::source(p),
            evidence: req.evidence,
            valid_from: req.valid_from,
            valid_to: req.valid_to,
        }
    }

    pub fn create_memory(
        &self,
        p: &Principal,
        ws: &str,
        req: NewMemory,
        idem: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        self.create_memory_from(p, ws, req, idem, None)
    }

    /// [`Self::create_memory`], linked to the session the record came from.
    pub fn create_memory_from<'a>(
        &self,
        p: &Principal,
        ws: &str,
        req: NewMemory,
        idem: impl Into<Retry<'a>>,
        origin_session: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        let grant = self.access(p, ws, Need::Write)?;
        // read BEFORE the decisions it guards; the writer compares it inside the commit (ADR-0052)
        let gate = (p.kind == PrincipalKind::Agent)
            .then(|| self.store.policy_gate(ws, &p.id).map_err(map))
            .transpose()?;
        let vis = self.visibility(p, ws)?;
        let idem = self.idem(idem)?;
        let message = self.message(&req.message, "create memory")?;
        let mut body = self.new_body(p, grant, ws, req)?;
        // computed before the link, so a retry after another message is still the same request
        let d = digest("create", ws, &body);
        // held across the checks and the commit, as extraction holds it (ADR-0040)
        let screened = self.screened(p);
        let _one_writer = screened.then(|| self.extraction_guard());
        let mut held = false;
        if screened && !self.replayed(p, ws, idem.as_deref())? {
            let mut texts = vec![body.title.as_str(), body.content.as_str()];
            texts.extend(body.evidence.iter().filter_map(|e| e.note.as_deref()));
            let project = body.project_id.as_deref();
            self.refuse_recognised(p, ws, project, origin_session, &texts, true)?;
            held = self.held(p, ws, origin_session)?;
        }
        if let Some(sid) = origin_session {
            body.evidence.push(self.origin(p, ws, sid)?);
        }
        if held {
            body.evidence.push(m3::held_note());
        }
        let memory_id = new_id("mem");
        let mut ops = vec![CommitOp::Memory(MemoryChange::Create {
            memory_id: memory_id.clone(),
            body: body.clone(),
        })];
        ops.extend(self.evidence_ops(p, grant, &memory_id, 1, &body.evidence));
        let mut request = self.commit_request(p, ws, idem, d, message, ops, None);
        // the label is decided inside the commit: a held conversation never receives the default
        request.initial_label = gate.map(|gate| InitialLabel {
            cap: if held {
                Privacy::LocalOnly
            } else {
                Privacy::Shareable
            },
            gate,
            needs_read: true,
        });
        let (outcome, replayed) = self.submit_commit(request)?;
        let w = self.finish(WriteOutcome::Commit { outcome, replayed })?;
        // a replay is decided on the CURRENT policy and never writes a label
        let vis = if w.replayed {
            self.visibility(p, ws)?
        } else {
            vis
        };
        vis.written(w)
    }

    /// A record with the review status of its dependents, both from one read snapshot.
    pub fn get_memory_reviewed(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
    ) -> Result<(MemoryRecord, DependencyReview), E> {
        let vis = self.visibility(p, ws)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        vis.require(id)?;
        let mut out = None;
        self.store
            .read_view(ws, &mut |view| {
                let labels = disclosure::ViewLabels(view);
                let vis = vis.within(&labels);
                if let Some(r) = view.record(id)? {
                    let own = r.body.project_id.clone();
                    let scope = review::same_project(own.as_deref());
                    let status = review::review(view, id, &scope, &|m| vis.sees(m))?;
                    out = Some((vis.record(r), status));
                }
                Ok(())
            })
            .map_err(map)?;
        out.ok_or(E::NotFound)
    }

    /// Search, then give every hit the review status of its dependents. Hits and statuses are
    /// read again in one snapshot, so a status always belongs to the revision returned with it.
    #[allow(clippy::too_many_arguments)]
    pub fn search_reviewed(
        &self,
        p: &Principal,
        ws: &str,
        query: &str,
        project_id: Option<&str>,
        validity: ValidityFilter,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<(SearchHit, DependencyReview)>, E> {
        let page = self.search_filtered(p, ws, query, project_id, validity, limit, cursor)?;
        let vis = self.visibility(p, ws)?;
        let mut items = Vec::new();
        self.store
            .read_view(ws, &mut |view| {
                let labels = disclosure::ViewLabels(view);
                let vis = vis.within(&labels);
                for hit in &page.items {
                    let Some(r) = view.record(&hit.record.id)? else {
                        continue;
                    };
                    // changed since the search: apply the search's own filters again
                    if !vis.sees(&r.id)
                        || r.body.status != Status::Active
                        || (validity == ValidityFilter::default()
                            && r.validity != Validity::Current)
                    {
                        continue;
                    }
                    let own = r.body.project_id.clone();
                    let scope = review::same_project(project_id.or(own.as_deref()));
                    let status = review::review(view, &r.id, &scope, &|m| vis.sees(m))?;
                    let hit = SearchHit {
                        record: vis.record(r),
                        score: hit.score,
                    };
                    items.push((hit, status));
                }
                Ok(())
            })
            .map_err(map)?;
        Ok(Page {
            items,
            next_cursor: page.next_cursor,
        })
    }

    pub fn get_memory(&self, p: &Principal, ws: &str, id: &str) -> Result<MemoryRecord, E> {
        let vis = self.visibility(p, ws)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        vis.require(id)?;
        self.store
            .get_memory(ws, id)
            .map_err(map)?
            .map(|r| vis.record(r))
            .ok_or(E::NotFound)
    }

    fn encode_cursor(updated_at_us: i64, id: &str) -> String {
        crate::ids::hex(format!("{updated_at_us}:{id}").as_bytes())
    }

    fn decode_cursor(c: &str) -> Result<(i64, String), E> {
        let bad = || E::invalid("cursor", "invalid cursor");
        if c.len() > 400 || !c.len().is_multiple_of(2) {
            return Err(bad());
        }
        let bytes: Option<Vec<u8>> = (0..c.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&c[i..i + 2], 16).ok())
            .collect();
        let s = String::from_utf8(bytes.ok_or_else(bad)?).map_err(|_| bad())?;
        let (a, b) = s.split_once(':').ok_or_else(bad)?;
        if !is_valid_id(b) {
            return Err(bad());
        }
        Ok((a.parse().map_err(|_| bad())?, b.to_string()))
    }

    pub(crate) fn limit(&self, l: Option<usize>) -> Result<usize, E> {
        match l {
            None => Ok(self.limits.default_page),
            Some(n) if (1..=self.limits.max_page).contains(&n) => Ok(n),
            Some(_) => Err(E::invalid("limit", &format!("1-{}", self.limits.max_page))),
        }
    }

    /// Newest first; active and valid-current only unless the arguments say otherwise.
    pub fn list_memories(
        &self,
        p: &Principal,
        ws: &str,
        project_id: Option<&str>,
        status: Option<Status>,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<MemoryRecord>, E> {
        self.list_memories_filtered(
            p,
            ws,
            project_id,
            status,
            ValidityFilter::Current,
            limit,
            cursor,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn list_memories_filtered(
        &self,
        p: &Principal,
        ws: &str,
        project_id: Option<&str>,
        status: Option<Status>,
        validity: ValidityFilter,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<MemoryRecord>, E> {
        let vis = self.visibility(p, ws)?;
        let limit = self.limit(limit)?;
        if let Some(pid) = project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid("project", "unknown project in this workspace"));
        }
        let after = cursor.map(Self::decode_cursor).transpose()?;
        let q = ListQuery {
            project_id: project_id.map(str::to_string),
            status: Some(status.unwrap_or(Status::Active)),
            validity,
            limit: limit + 1,
            after,
        };
        // withheld records are skipped BEFORE paging, so neither page sizes nor cursors reveal them
        let mut q = q;
        let mut items: Vec<MemoryRecord> = Vec::new();
        loop {
            let batch = self.store.list_memories(ws, &q).map_err(map)?;
            let exhausted = batch.len() < q.limit;
            q.after = batch.last().map(|r| (r.updated_at_us, r.id.clone()));
            items.extend(
                batch
                    .into_iter()
                    .filter(|r| vis.sees(&r.id))
                    .map(|r| vis.record(r)),
            );
            if exhausted || items.len() > limit {
                break;
            }
        }
        let next_cursor = if items.len() > limit {
            items.truncate(limit);
            items
                .last()
                .map(|r| Self::encode_cursor(r.updated_at_us, &r.id))
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    /// Shared by update/archive/revert/revalidate: one atomic commit for one memory. `build`
    /// returns the new body and the evidence references to register for the NEW revision.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mutate_with<'a>(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        expected: u64,
        idem: impl Into<Retry<'a>>,
        message: &Option<String>,
        default_msg: &str,
        op: ChangeOp,
        impact_token: Option<String>,
        build: impl FnOnce(&MemoryRecord, Grant) -> Result<(RevisionBody, Vec<Evidence>), E>,
        request_for_digest: serde_json::Value,
    ) -> Result<Written<MemoryRecord>, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let vis = self.visibility(p, ws)?;
        vis.require(id)?;
        let current = self
            .store
            .get_memory(ws, id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        // An idempotent retry must be able to replay even after the record moved on: the storage
        // layer answers replays before it looks at revisions, so only fail early when the
        // request carries no idempotency key.
        if idem.is_none() && current.rev != expected {
            return Err(E::Conflict {
                memory_id: id.into(),
                expected,
                actual: current.rev,
            });
        }
        if p.kind == PrincipalKind::Agent
            && (user_authority(current.body.kind)
                || current.body.verification != Verification::Unverified)
        {
            return Err(E::Forbidden("agents cannot modify or archive decisions, preferences, verified results or confirmed memories".into()));
        }
        if current.body.status == Status::Archived && op != ChangeOp::Revert {
            return Err(E::invalid("status", "the memory is archived"));
        }
        let message = self.message(message, default_msg)?;
        let (body, new_evidence) = if current.rev == expected {
            let (body, ev) = build(&current, grant)?;
            if body == current.body && op != ChangeOp::Revalidate {
                return Err(E::invalid(
                    "request",
                    "no change: the request would not alter the memory",
                ));
            }
            (body, ev)
        } else {
            // Replay path: the body is irrelevant because the storage layer returns the stored result.
            (current.body.clone(), vec![])
        };
        let d = digest(
            default_msg,
            ws,
            &serde_json::json!({"id": id, "expected": expected, "req": request_for_digest}),
        );
        let mut ops = vec![CommitOp::Memory(MemoryChange::Update {
            memory_id: id.into(),
            expected_rev: expected,
            op,
            body,
        })];
        ops.extend(self.evidence_ops(p, grant, id, expected + 1, &new_evidence));
        let (outcome, replayed) = self
            .submit_commit(self.commit_request(p, ws, idem, d, message, ops, impact_token))
            .map_err(|e| vis.error(e))?;
        vis.written(self.finish(WriteOutcome::Commit { outcome, replayed })?)
    }

    /// Apply a patch to the current body (shared by `update_memory` and the impact preview).
    pub(crate) fn patched_body(
        &self,
        p: &Principal,
        grant: Grant,
        cur: &MemoryRecord,
        patch: &MemoryPatch,
    ) -> Result<(RevisionBody, Vec<Evidence>), E> {
        let mut b = cur.body.clone();
        let text_changed = patch.title.is_some() || patch.content.is_some();
        if let Some(k) = patch.kind {
            b.kind = k;
        }
        if let Some(t) = &patch.title {
            b.title = t.trim().to_string();
        }
        if let Some(c) = &patch.content {
            b.content = c.clone();
        }
        self.check_text(&b.title, &b.content)?;
        if let Some(i) = patch.importance {
            if i > 100 {
                return Err(E::invalid("importance", "0-100"));
            }
            b.importance = i;
        }
        if let Some(pin) = patch.pinned {
            b.pinned = pin;
        }
        let mut new_evidence = vec![];
        if let Some(ev) = &patch.evidence {
            self.check_evidence(ev)?;
            self.check_evidence_authority(p, ev)?;
            Self::check_links(p, ev, &cur.body.evidence)?;
            b.evidence = ev.clone();
            new_evidence = ev.clone();
        }
        if let Some(v) = &patch.valid_from {
            b.valid_from = v.clone();
        }
        if let Some(v) = &patch.valid_to {
            b.valid_to = v.clone();
        }
        self.check_validity(&b.valid_from, &b.valid_to)?;
        // changing the substance of a confirmed memory withdraws the confirmation
        if text_changed
            && b.verification != Verification::Unverified
            && patch.verification.is_none()
        {
            b.verification = Verification::Unverified;
        }
        if let Some(v) = patch.verification {
            b.verification = v;
        }
        self.check_trust(p, grant, b.kind, b.verification, &b.evidence)?;
        Ok((b, new_evidence))
    }

    pub fn update_memory(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        patch: MemoryPatch,
        idem: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        self.update_memory_from(p, ws, id, patch, idem, None)
    }

    /// [`Self::update_memory`], linking the new revision to the session it came from.
    pub fn update_memory_from<'a>(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        patch: MemoryPatch,
        idem: impl Into<Retry<'a>>,
        origin_session: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        let idem: Retry = idem.into();
        let origin = origin_session
            .map(|sid| self.origin(p, ws, sid))
            .transpose()?;
        if patch.expected_revision == 0 {
            return Err(E::invalid(
                "expected_revision",
                "required (>= 1): blind overwrites are not allowed",
            ));
        }
        let screened = self.screened(p);
        let _one_writer = screened.then(|| self.extraction_guard());
        if screened && !self.replayed(p, ws, self.idem(idem)?.as_deref())? {
            // authorization first: a refusal must not say anything to a caller without it
            self.access(p, ws, Need::Write)?;
            self.visibility(p, ws)?.require(id)?;
            let mut texts: Vec<&str> = [patch.title.as_deref(), patch.content.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            texts.extend(
                patch
                    .evidence
                    .iter()
                    .flatten()
                    .filter_map(|e| e.note.as_deref()),
            );
            self.screen_revision(p, ws, id, origin_session, &texts)?;
        }
        let req = patch_request(&patch);
        let (expected, message, token) = (
            patch.expected_revision,
            patch.message.clone(),
            patch.impact_token.clone(),
        );
        let principal = p.clone();
        self.mutate_with(
            p,
            ws,
            id,
            expected,
            idem,
            &message,
            "update memory",
            ChangeOp::Update,
            token,
            |cur, grant| {
                let (mut body, mut evidence) = self.patched_body(&principal, grant, cur, &patch)?;
                if let Some(link) = &origin
                    && !body.evidence.contains(link)
                    && body.evidence.len() < self.limits.max_evidence
                {
                    body.evidence.push(link.clone());
                    evidence.push(link.clone());
                }
                Ok((body, evidence))
            },
            req,
        )
    }

    pub fn archive_memory(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        expected_revision: u64,
        message: Option<String>,
        idem: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        self.archive_memory_checked(p, ws, id, expected_revision, message, idem, None)
    }

    /// Archive, optionally bound to an impact-preview token.
    #[allow(clippy::too_many_arguments)]
    pub fn archive_memory_checked(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        expected_revision: u64,
        message: Option<String>,
        idem: Option<&str>,
        impact_token: Option<String>,
    ) -> Result<Written<MemoryRecord>, E> {
        if expected_revision == 0 {
            return Err(E::invalid("expected_revision", "required (>= 1)"));
        }
        self.mutate_with(
            p,
            ws,
            id,
            expected_revision,
            idem,
            &message,
            "archive memory",
            ChangeOp::Archive,
            impact_token,
            |cur, _| {
                let mut b = cur.body.clone();
                b.status = Status::Archived;
                Ok((b, vec![]))
            },
            serde_json::json!({"archive": true}),
        )
    }

    pub fn history(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        include_content: bool,
    ) -> Result<Vec<RevisionEntry>, E> {
        let vis = self.visibility(p, ws)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        vis.require(id)?;
        let mut h = self.store.history(ws, id).map_err(map)?;
        if h.is_empty() {
            return Err(E::NotFound);
        }
        if !vis.unrestricted() {
            for e in &mut h {
                // a commit message may describe other records the commit touched
                let whole = match self.store.get_commit(ws, e.commit.seq).map_err(map)? {
                    Some(c) => self.commit_visible(&vis, &c)?,
                    None => false,
                };
                if !whole {
                    e.commit.message.clear();
                }
            }
        }
        if !include_content {
            for e in &mut h {
                e.body.content.clear();
            }
        }
        Ok(h)
    }

    pub fn search(
        &self,
        p: &Principal,
        ws: &str,
        query: &str,
        project_id: Option<&str>,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<SearchHit>, E> {
        self.search_filtered(
            p,
            ws,
            query,
            project_id,
            ValidityFilter::Current,
            limit,
            cursor,
        )
    }

    /// Full-text recall. The default (`Current`) returns only memories that are active AND valid;
    /// `Only(..)`/`Any` give explicit access to needs_review, disputed and superseded records.
    #[allow(clippy::too_many_arguments)]
    pub fn search_filtered(
        &self,
        p: &Principal,
        ws: &str,
        query: &str,
        project_id: Option<&str>,
        validity: ValidityFilter,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<SearchHit>, E> {
        let vis = self.visibility(p, ws)?;
        if query.chars().count() > self.limits.max_query_chars {
            return Err(E::invalid(
                "q",
                &format!("at most {} characters", self.limits.max_query_chars),
            ));
        }
        let limit = self.limit(limit)?;
        let offset = match cursor {
            None => 0,
            Some(c) => c
                .parse::<usize>()
                .ok()
                .filter(|o| *o <= self.limits.max_search_offset)
                .ok_or_else(|| E::invalid("cursor", "invalid cursor"))?,
        };
        if let Some(pid) = project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid("project", "unknown project in this workspace"));
        }
        let clauses = query_clauses(query, self.search);
        if clauses.is_empty() {
            return Ok(Page {
                items: vec![],
                next_cursor: None,
            });
        }
        // the eligibility and the records must come from the same sharing policy
        let mut vis = vis;
        let mut attempt = 0;
        let mut hits = loop {
            attempt += 1;
            let eligibility = Eligibility {
                project: project_id.map_or(ProjectScope::All, |p| ProjectScope::Only(p.into())),
                min_privacy: vis.min_rank(),
                validity: validity.as_sql(),
                deliverable_supports: false,
            };
            let (hits, revision) = self
                .store
                .search(ws, &clauses, &eligibility, limit + 1, offset)
                .map_err(map)?;
            if vis.revision().is_none_or(|r| r == revision) {
                break hits;
            }
            if attempt == 3 {
                return Err(E::Blocked {
                    code: "POLICY_CHANGING",
                    message: "the sharing policy is changing: try again".into(),
                    items: vec![],
                });
            }
            vis = self.visibility(p, ws)?;
        };
        for h in &mut hits {
            h.record = vis.record(h.record.clone());
        }
        let next_cursor = if hits.len() > limit {
            hits.truncate(limit);
            Some((offset + limit).to_string())
        } else {
            None
        };
        Ok(Page {
            items: hits,
            next_cursor,
        })
    }

    // ------------------------------------------------------------------ operations

    pub fn health(&self) -> Result<Health, E> {
        self.store.health().map_err(map)
    }

    pub fn storage_status(&self, p: &Principal) -> Result<StorageStatus, E> {
        if !p.is_admin || p.kind != PrincipalKind::User {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        self.store.status().map_err(map)
    }

    pub fn backup(&self, p: &Principal, dest: &std::path::Path) -> Result<BackupInfo, E> {
        if !p.is_admin || p.kind != PrincipalKind::User {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        self.store.backup_to(dest).map_err(map)
    }
}

#[path = "service_disclosure.rs"]
mod disclosure;

#[path = "service_branch.rs"]
mod branch_svc;

#[path = "service_bisect.rs"]
mod bisect_svc;

#[path = "service_merge.rs"]
mod merge_svc;

#[path = "service_dense.rs"]
mod dense;

#[path = "service_fusion.rs"]
mod fusion_search;

#[path = "service_graph.rs"]
mod graph_read;

#[path = "service_history.rs"]
mod history_read;

#[path = "service_m2.rs"]
mod m2;

#[path = "service_m3.rs"]
mod m3;

#[path = "service_operation.rs"]
mod operation_svc;

pub use bisect_svc::{
    BisectOutcome, BisectRequest, BisectResult, BisectSnapshot, Order, SnapshotPredicate, Verdict,
};
pub use branch_svc::{BranchItem, BranchMemory, BranchView, BranchWritten};
pub use dense::{DenseChannel, DenseFallback, DenseOptions, DenseSearchResult};
pub use fusion_search::{
    DenseOnly, FusedHit, FusedSearchResult, FusionChannel, FusionOptions, FusionRule,
    HybridCompile, OnIncompleteIndex,
};
pub use history_read::{HistoricalExpansion, HistoricalHit, HistoricalQuery, HistoricalSearch};
pub use m3::*;
pub use merge_svc::{MergeApplied, MergePreview};

pub use m2::{
    CommitDiff, CommitResult, EvidenceInput, ImpactNode, ImpactReport, MemoryDiff, Proposal,
    RelationInput, RevisionDiff, RotatedToken, Track, UnaffectedSupport,
};
