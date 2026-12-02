//! The application service: the ONLY place where validation, authorization and mutation rules live.
//! The HTTP daemon calls it; the CLI reaches it through the daemon. Adapters never validate or
//! authorize on their own and never touch storage.

use crate::error::ServiceError as E;
use crate::ids::{is_valid_id, new_id, new_token, sha256_hex, token_hash};
use crate::model::*;
use crate::search::{SearchConfig, build_fts_query};
use crate::store::*;
use crate::time::{is_rfc3339_utc, now_us};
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Written<T> {
    pub value: T,
    pub commit: Option<CommitInfo>,
    pub replayed: bool,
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

    fn idem(&self, key: Option<&str>) -> Result<Option<String>, E> {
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
            WriteOutcome::Memory { outcome, replayed } => Ok(Written {
                value: outcome.record,
                commit: Some(outcome.commit),
                replayed,
            }),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn create_memory(
        &self,
        p: &Principal,
        ws: &str,
        req: NewMemory,
        idem: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        self.check_text(&req.title, &req.content)?;
        self.check_evidence(&req.evidence)?;
        self.check_validity(&req.valid_from, &req.valid_to)?;
        let importance = req.importance.unwrap_or(50);
        if importance > 100 {
            return Err(E::invalid("importance", "0-100"));
        }
        let kind = req.kind.unwrap_or(match p.kind {
            PrincipalKind::User => MemoryKind::Note,
            PrincipalKind::Agent => MemoryKind::Observation,
        });
        let verification = req.verification.unwrap_or(Verification::Unverified);
        self.check_trust(p, grant, kind, verification, &req.evidence)?;
        if let Some(pid) = &req.project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid(
                "project_id",
                "unknown project in this workspace",
            ));
        }
        let message = self.message(&req.message, "create memory")?;
        let body = RevisionBody {
            project_id: req.project_id,
            kind,
            title: req.title.trim().to_string(),
            content: req.content,
            status: Status::Active,
            importance,
            pinned: req.pinned.unwrap_or(false),
            verification,
            source_kind: Self::source(p),
            evidence: req.evidence,
            valid_from: req.valid_from,
            valid_to: req.valid_to,
        };
        let d = digest("create", ws, &body);
        let out = self
            .store
            .submit(WriteCommand::Memory(MemoryCommit {
                workspace_id: ws.into(),
                principal_id: p.id.clone(),
                idempotency_key: idem,
                request_digest: d,
                message,
                now_us: now_us(),
                change: MemoryChange::Create {
                    memory_id: new_id("mem"),
                    body,
                },
            }))
            .map_err(map)?;
        self.finish(out)
    }

    pub fn get_memory(&self, p: &Principal, ws: &str, id: &str) -> Result<MemoryRecord, E> {
        self.access(p, ws, Need::Read)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        self.store
            .get_memory(ws, id)
            .map_err(map)?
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

    fn limit(&self, l: Option<usize>) -> Result<usize, E> {
        match l {
            None => Ok(self.limits.default_page),
            Some(n) if (1..=self.limits.max_page).contains(&n) => Ok(n),
            Some(_) => Err(E::invalid("limit", &format!("1-{}", self.limits.max_page))),
        }
    }

    /// Newest first; active only unless `status` says otherwise.
    pub fn list_memories(
        &self,
        p: &Principal,
        ws: &str,
        project_id: Option<&str>,
        status: Option<Status>,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<MemoryRecord>, E> {
        self.access(p, ws, Need::Read)?;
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
            limit: limit + 1,
            after,
        };
        let mut items = self.store.list_memories(ws, &q).map_err(map)?;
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

    // One private helper shared by create/update/archive; a parameter struct would only move the list.
    #[allow(clippy::too_many_arguments)]
    fn mutate(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        expected: u64,
        idem: Option<&str>,
        message: &Option<String>,
        default_msg: &str,
        op: ChangeOp,
        build: impl FnOnce(&MemoryRecord, Grant) -> Result<RevisionBody, E>,
        request_for_digest: serde_json::Value,
    ) -> Result<Written<MemoryRecord>, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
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
        if current.body.status == Status::Archived {
            return Err(E::invalid("status", "the memory is archived"));
        }
        let message = self.message(message, default_msg)?;
        let body = if current.rev == expected {
            let body = build(&current, grant)?;
            if body == current.body {
                return Err(E::invalid(
                    "request",
                    "no change: the request would not alter the memory",
                ));
            }
            body
        } else {
            // Replay path: the body is irrelevant because the storage layer returns the stored result.
            current.body.clone()
        };
        let d = digest(
            default_msg,
            ws,
            &serde_json::json!({"id": id, "expected": expected, "req": request_for_digest}),
        );
        let out = self
            .store
            .submit(WriteCommand::Memory(MemoryCommit {
                workspace_id: ws.into(),
                principal_id: p.id.clone(),
                idempotency_key: idem,
                request_digest: d,
                message,
                now_us: now_us(),
                change: MemoryChange::Update {
                    memory_id: id.into(),
                    expected_rev: expected,
                    op,
                    body,
                },
            }))
            .map_err(map)?;
        self.finish(out)
    }

    pub fn update_memory(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        patch: MemoryPatch,
        idem: Option<&str>,
    ) -> Result<Written<MemoryRecord>, E> {
        if patch.expected_revision == 0 {
            return Err(E::invalid(
                "expected_revision",
                "required (>= 1): blind overwrites are not allowed",
            ));
        }
        let req = serde_json::json!({
            "kind": patch.kind.map(MemoryKind::as_str), "title": patch.title, "content": patch.content, "importance": patch.importance,
            "pinned": patch.pinned, "verification": patch.verification.map(Verification::as_str), "evidence": patch.evidence.as_ref().map(|e| e.iter().map(|x| (&x.kind, &x.reference, &x.note)).collect::<Vec<_>>()),
            "valid_from": patch.valid_from, "valid_to": patch.valid_to,
        });
        let (expected, message) = (patch.expected_revision, patch.message.clone());
        let principal = p.clone();
        self.mutate(
            p,
            ws,
            id,
            expected,
            idem,
            &message,
            "update memory",
            ChangeOp::Update,
            |cur, grant| {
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
                if let Some(ev) = &patch.evidence {
                    self.check_evidence(ev)?;
                    b.evidence = ev.clone();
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
                self.check_trust(&principal, grant, b.kind, b.verification, &b.evidence)?;
                Ok(b)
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
        if expected_revision == 0 {
            return Err(E::invalid("expected_revision", "required (>= 1)"));
        }
        self.mutate(
            p,
            ws,
            id,
            expected_revision,
            idem,
            &message,
            "archive memory",
            ChangeOp::Archive,
            |cur, _| {
                let mut b = cur.body.clone();
                b.status = Status::Archived;
                Ok(b)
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
        self.access(p, ws, Need::Read)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let mut h = self.store.history(ws, id).map_err(map)?;
        if h.is_empty() {
            return Err(E::NotFound);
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
        self.access(p, ws, Need::Read)?;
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
        let Some(fts) = build_fts_query(query, self.search, ws) else {
            return Ok(Page {
                items: vec![],
                next_cursor: None,
            });
        };
        let mut hits = self
            .store
            .search(ws, &fts, project_id, limit + 1, offset)
            .map_err(map)?;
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
        if !p.is_admin {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        self.store.status().map_err(map)
    }

    pub fn backup(&self, p: &Principal, dest: &std::path::Path) -> Result<BackupInfo, E> {
        if !p.is_admin {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        self.store.backup_to(dest).map_err(map)
    }
}
