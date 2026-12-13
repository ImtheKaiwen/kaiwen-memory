//! M3 wire types: events, capture, sessions, checkpoints, handoff, sharing policy, context
//! compilation, receipts and replay. Request bodies reject unknown fields, so a client cannot
//! smuggle identity or authority (`principal_id`, `workspace`, `verification`).

use crate::ts;
use memory_core::context::{DeliveryState, Delta, Item, Profile, Receipt};
use memory_core::event::*;
use memory_core::{
    CaptureReport, CheckpointInput, CheckpointStatus, CompileInput, Compiled, EventAck, EventInput,
    Handoff, ProcessReport, ReceiptView, Replay, ServiceError,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

fn bad(field: &str, message: &str) -> ServiceError {
    ServiceError::invalid(field, message)
}

fn privacy(s: &str) -> Result<Privacy, ServiceError> {
    Privacy::parse(s).ok_or_else(|| bad("privacy", "local_only, trusted_agents or shareable"))
}

// ----------------------------------------------------------------------------- events

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventClientDto {
    #[serde(rename = "type")]
    pub client_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventSourceDto {
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventSubmitDto {
    /// `kaiwen.event/0.1`.
    pub protocol: String,
    /// Stable identity of the event within (workspace, principal).
    pub idempotency_key: String,
    /// One of the nine canonical lifecycle names, for example `USER_MESSAGE_CAPTURED`.
    pub event_type: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub client: EventClientDto,
    #[serde(default)]
    pub event_ts: Option<String>,
    pub source: EventSourceDto,
    /// `local_only` (default), `trusted_agents` or `shareable`.
    #[serde(default)]
    pub privacy: Option<String>,
    /// Untrusted data. `candidates` (and `checkpoint` for CHECKPOINT_REQUESTED) are the only
    /// structured members that cause anything to be written.
    #[schema(value_type = Object)]
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitEventsRequest {
    pub events: Vec<EventSubmitDto>,
}

impl SubmitEventsRequest {
    pub fn into_core(self) -> Result<Vec<EventInput>, ServiceError> {
        self.events
            .into_iter()
            .map(|e| {
                Ok(EventInput {
                    protocol: e.protocol,
                    idempotency_key: e.idempotency_key,
                    event_type: EventType::parse(&e.event_type)
                        .ok_or_else(|| bad("event_type", "unknown event type"))?,
                    session_id: e.session_id,
                    project_id: e.project_id,
                    client_type: e.client.client_type,
                    client_version: e.client.version,
                    event_ts: e.event_ts,
                    source_kind: e.source.kind,
                    source_ref: e.source.reference,
                    source_offset: e.source.offset,
                    privacy: e.privacy.as_deref().map(privacy).transpose()?,
                    payload: e.payload,
                })
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventAckDto {
    pub event_id: String,
    /// `accepted` means durably stored, NOT processed.
    pub state: String,
    pub duplicate: bool,
}

impl From<&EventAck> for EventAckDto {
    fn from(a: &EventAck) -> Self {
        Self {
            event_id: a.event_id.clone(),
            state: a.state.as_str().into(),
            duplicate: a.duplicate,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SubmitEventsResponse {
    pub events: Vec<EventAckDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventDto {
    pub id: String,
    pub principal_id: String,
    pub project_id: Option<String>,
    pub session_id: Option<String>,
    pub event_type: String,
    pub client_type: String,
    pub event_ts: String,
    pub ingested_at: String,
    pub source_kind: String,
    pub source_ref: String,
    pub source_offset: Option<u64>,
    pub privacy: String,
    pub state: String,
    pub attempts: u32,
    pub reason: Option<String>,
    /// Set when processing produced a structured-memory commit; null also when the number is
    /// withheld from this caller.
    pub processed_commit_seq: Option<u64>,
    /// Redacted payload; null after retention purged it.
    #[schema(value_type = Option<Object>)]
    pub payload: Option<serde_json::Value>,
}

impl EventDto {
    /// `head`: the caller may be told commit numbers (`MemoryService::head_disclosed`).
    pub fn new(e: &EventRecord, head: bool) -> Self {
        Self {
            id: e.id.clone(),
            principal_id: e.principal_id.clone(),
            project_id: e.project_id.clone(),
            session_id: e.session_id.clone(),
            event_type: e.event_type.as_str().into(),
            client_type: e.client_type.clone(),
            event_ts: e.event_ts.clone(),
            ingested_at: ts(e.ingested_at_us),
            source_kind: e.source_kind.clone(),
            source_ref: e.source_ref.clone(),
            source_offset: e.source_offset,
            privacy: e.privacy.as_str().into(),
            state: e.state.as_str().into(),
            attempts: e.attempts,
            reason: e.reason.clone(),
            processed_commit_seq: e.processed_commit_seq.filter(|_| head),
            payload: e.payload.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventList {
    pub items: Vec<EventDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessEventsRequest {
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProcessReportDto {
    pub claimed: u32,
    pub processed: u32,
    pub committed: u32,
    pub retried: u32,
    pub quarantined: u32,
    /// Extracted statements committed as memory records.
    pub promoted: u32,
    /// Extracted statements waiting for the owner: NOT memory.
    pub pending: u32,
    /// Extracted statements that were already recorded.
    pub duplicates: u32,
}

/// A statement selected from a captured user message. It is not a memory.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CandidateDto {
    pub id: String,
    pub event_id: String,
    pub session_id: String,
    pub project_id: String,
    /// Byte range in the captured message.
    pub span_start: u64,
    pub span_end: u64,
    /// Exact source text; present only while pending.
    pub text: Option<String>,
    pub kind: String,
    pub rule: String,
    pub generator: String,
    pub rules_version: String,
    /// `promote` or `review`.
    pub class: String,
    /// `pending`, `promoted`, `rejected`, `expired`, `duplicate` or `purged`.
    pub state: String,
    pub reason: Option<String>,
    /// The memory record, only once durably committed.
    pub memory_id: Option<String>,
}

impl From<&memory_core::inbox::MemoryCandidate> for CandidateDto {
    fn from(k: &memory_core::inbox::MemoryCandidate) -> Self {
        Self {
            id: k.id.clone(),
            event_id: k.event_id.clone(),
            session_id: k.session_id.clone(),
            project_id: k.project_id.clone(),
            span_start: k.span_start,
            span_end: k.span_end,
            text: k.text.clone(),
            kind: k.kind.clone(),
            rule: k.rule.clone(),
            generator: k.generator.clone(),
            rules_version: k.rules_version.clone(),
            class: k.class.clone(),
            state: k.state.clone(),
            reason: k.reason.clone(),
            memory_id: k.memory_id.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CandidateList {
    pub items: Vec<CandidateDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DecideCandidateRequest {
    /// `approve` or `reject`.
    pub action: String,
}

impl From<&ProcessReport> for ProcessReportDto {
    fn from(r: &ProcessReport) -> Self {
        Self {
            claimed: r.claimed,
            processed: r.processed,
            committed: r.committed,
            retried: r.retried,
            quarantined: r.quarantined,
            promoted: r.promoted,
            pending: r.pending,
            duplicates: r.duplicates,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveEventRequest {
    /// `retry` or `reject`.
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptureRequest {
    pub session_id: String,
    /// Absolute path of ONE transcript file inside an authorized directory.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CaptureReportDto {
    pub accepted: u64,
    pub duplicates: u64,
    pub quarantined: u64,
    pub skipped_by_policy: u64,
    pub offset: u64,
    pub unread_bytes: u64,
    pub reset: Option<String>,
    pub more: bool,
}

impl From<&CaptureReport> for CaptureReportDto {
    fn from(r: &CaptureReport) -> Self {
        Self {
            accepted: r.accepted,
            duplicates: r.duplicates,
            quarantined: r.quarantined,
            skipped_by_policy: r.skipped_by_policy,
            offset: r.offset,
            unread_bytes: r.unread_bytes,
            reset: r.reset.clone(),
            more: r.more,
        }
    }
}

// ----------------------------------------------------------------------------- sessions

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSessionRequest {
    #[serde(default)]
    pub project_id: Option<String>,
    pub client_type: String,
    /// Opaque identifier of the client conversation (hexadecimal). Purging a session blocks it.
    #[serde(default)]
    pub conversation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EndSessionRequest {
    #[serde(default)]
    pub interrupted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SessionDto {
    pub id: String,
    pub principal_id: String,
    pub project_id: Option<String>,
    pub client_type: String,
    pub state: String,
    pub revision: u64,
    pub epoch: u64,
    pub unsaved_events: u64,
    /// A hint only; nothing is summarised automatically.
    pub checkpoint_recommended: bool,
    pub created_at: String,
    pub last_activity_at: String,
}

impl SessionDto {
    pub fn new(s: &Session, checkpoint_every: u64) -> Self {
        Self {
            id: s.id.clone(),
            principal_id: s.principal_id.clone(),
            project_id: s.project_id.clone(),
            client_type: s.client_type.clone(),
            state: s.state.as_str().into(),
            revision: s.revision,
            epoch: s.epoch,
            unsaved_events: s.unsaved_events,
            checkpoint_recommended: s.checkpoint_recommended(checkpoint_every),
            created_at: ts(s.created_at_us),
            last_activity_at: ts(s.last_activity_us),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SessionList {
    pub items: Vec<SessionDto>,
}

// ----------------------------------------------------------------------------- checkpoints

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryRefDto {
    pub memory_id: String,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateCheckpointRequest {
    pub session_id: String,
    pub task: String,
    #[serde(default)]
    pub completed: Vec<String>,
    #[serde(default)]
    pub remaining: Vec<String>,
    #[serde(default)]
    pub decisions: Vec<MemoryRefDto>,
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub git_commit: Option<String>,
    #[serde(default)]
    pub next_action: Option<String>,
    /// `manual` (default), `state_change`, `task_completion`, `periodic`, `compaction`,
    /// `session_end`.
    #[serde(default)]
    pub trigger: Option<String>,
    #[serde(default)]
    pub privacy: Option<String>,
}

impl CreateCheckpointRequest {
    pub fn into_core(self) -> Result<(String, CheckpointInput), ServiceError> {
        let trigger = match &self.trigger {
            None => CheckpointTrigger::Manual,
            Some(t) => CheckpointTrigger::parse(t).ok_or_else(|| bad("trigger", "unknown"))?,
        };
        Ok((
            self.session_id,
            CheckpointInput {
                trigger,
                privacy: self.privacy.as_deref().map(privacy).transpose()?,
                body: CheckpointBody {
                    task: self.task,
                    completed: self.completed,
                    remaining: self.remaining,
                    decisions: self
                        .decisions
                        .into_iter()
                        .map(|r| MemoryRef {
                            memory_id: r.memory_id,
                            rev: r.revision,
                        })
                        .collect(),
                    blockers: self.blockers,
                    evidence: self.evidence,
                    git_branch: self.git_branch,
                    git_commit: self.git_commit,
                    next_action: self.next_action,
                    references: Vec::new(),
                },
            },
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CheckpointDto {
    pub id: String,
    pub session_id: String,
    pub principal_id: String,
    pub project_id: Option<String>,
    pub number: u64,
    pub session_revision: u64,
    /// Commit head when the checkpoint was taken; null when it is withheld from this caller.
    pub memory_commit_seq: Option<u64>,
    pub trigger: String,
    pub privacy: String,
    pub task: String,
    pub completed: Vec<String>,
    pub remaining: Vec<String>,
    pub decisions: Vec<MemoryRefDto>,
    pub blockers: Vec<String>,
    pub evidence: Vec<String>,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
    pub next_action: Option<String>,
    /// Every memory revision the summary names, found by the service.
    pub references: Vec<MemoryRefDto>,
    pub created_at: String,
}

impl CheckpointDto {
    /// `head`: the caller may be told the commit head (`MemoryService::head_disclosed`).
    pub fn new(c: &Checkpoint, head: bool) -> Self {
        let b = &c.body;
        Self {
            id: c.id.clone(),
            session_id: c.session_id.clone(),
            principal_id: c.principal_id.clone(),
            project_id: c.project_id.clone(),
            number: c.number,
            session_revision: c.session_revision,
            memory_commit_seq: head.then_some(c.memory_commit_seq),
            trigger: c.trigger.as_str().into(),
            privacy: c.privacy.as_str().into(),
            task: b.task.clone(),
            completed: b.completed.clone(),
            remaining: b.remaining.clone(),
            decisions: b
                .decisions
                .iter()
                .map(|r| MemoryRefDto {
                    memory_id: r.memory_id.clone(),
                    revision: r.rev,
                })
                .collect(),
            blockers: b.blockers.clone(),
            evidence: b.evidence.clone(),
            git_branch: b.git_branch.clone(),
            git_commit: b.git_commit.clone(),
            next_action: b.next_action.clone(),
            references: b
                .references
                .iter()
                .map(|r| MemoryRefDto {
                    memory_id: r.memory_id.clone(),
                    revision: r.rev,
                })
                .collect(),
            created_at: ts(c.created_at_us),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CheckpointCreatedDto {
    pub checkpoint: CheckpointDto,
    /// False when nothing changed since the latest checkpoint (that one is returned).
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CheckpointStatusDto {
    pub checkpoint: CheckpointDto,
    pub outdated: bool,
    pub reasons: Vec<String>,
    /// `current`, `stale` or `needs_review`.
    pub freshness: String,
}

impl CheckpointStatusDto {
    pub fn new(s: &CheckpointStatus, head: bool) -> Self {
        Self {
            checkpoint: CheckpointDto::new(&s.checkpoint, head),
            outdated: s.outdated,
            reasons: s.reasons.clone(),
            freshness: s.freshness.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CheckpointList {
    pub items: Vec<CheckpointDto>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PurgeRequest {
    /// Client conversations to block as well, for a session that recorded none.
    #[serde(default)]
    pub conversations: Vec<String>,
    /// Only report what would be redacted, and the token that confirms it.
    #[serde(default)]
    pub dry_run: bool,
    /// The token of the plan being applied. Required unless `dry_run`.
    #[serde(default)]
    pub confirm: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RedactRequest {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub conversations: Vec<String>,
    #[serde(default)]
    pub memory_ids: Vec<String>,
    #[serde(default)]
    pub event_ids: Vec<String>,
    #[serde(default)]
    pub checkpoint_ids: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub confirm: Option<String>,
}

impl RedactRequest {
    pub fn into_core(self) -> memory_core::inbox::RedactionRequest {
        memory_core::inbox::RedactionRequest {
            session_id: self.session_id,
            conversations: self.conversations,
            memory_ids: self.memory_ids,
            event_ids: self.event_ids,
            checkpoint_ids: self.checkpoint_ids,
            tags: self.tags,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PurgeDto {
    pub dry_run: bool,
    pub redaction_id: Option<String>,
    pub token: String,
    pub sessions: Vec<String>,
    pub events: u64,
    pub checkpoints: u64,
    pub memories: Vec<String>,
    pub commits: u64,
    pub operations: u64,
    pub tags: u64,
    /// Possibly derived from what is redacted; NOT redacted unless named.
    pub derived_memories: Vec<String>,
    pub candidate_events: Vec<String>,
    pub candidate_checkpoints: Vec<String>,
    /// Resting on a redacted memory: marked for review, text kept.
    pub dependents: Vec<String>,
    /// Purged sessions whose client conversation is unknown and therefore NOT blocked.
    pub unidentified_sessions: Vec<String>,
    /// Write-ahead log emptied and purge ledger written; if false, restart the daemon.
    pub cleaned: bool,
}

impl PurgeDto {
    pub fn new(r: memory_core::inbox::RedactionReport, cleaned: bool) -> Self {
        Self {
            dry_run: r.dry_run,
            redaction_id: r.redaction_id,
            token: r.token,
            sessions: r.sessions,
            events: r.events,
            checkpoints: r.checkpoints,
            memories: r.memories,
            commits: r.commits,
            operations: r.operations,
            tags: r.tags,
            derived_memories: r.derived_memories,
            candidate_events: r.candidate_events,
            candidate_checkpoints: r.candidate_checkpoints,
            dependents: r.dependents,
            unidentified_sessions: r.unidentified_sessions,
            cleaned,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HandoffRequest {
    #[serde(default)]
    pub destination: Option<String>,
    /// With `purpose`, leaves a receipt for what is delivered into this session.
    #[serde(default)]
    pub session_id: Option<String>,
    /// `startup`, `resume` or `handoff` (default).
    #[serde(default)]
    pub purpose: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HandoffDto {
    pub checkpoint_id: String,
    pub destination: String,
    pub outdated: bool,
    pub reasons: Vec<String>,
    pub incomplete: bool,
    /// Contextual data only: it authorises nothing.
    pub text: String,
    pub context_sha256: String,
    pub freshness: String,
    /// The delivery receipt, if a session was named.
    pub context_id: Option<String>,
}

impl From<&Handoff> for HandoffDto {
    fn from(h: &Handoff) -> Self {
        Self {
            checkpoint_id: h.status.checkpoint.id.clone(),
            destination: h.destination.clone(),
            outdated: h.status.outdated,
            reasons: h.status.reasons.clone(),
            incomplete: h.incomplete,
            text: h.text.clone(),
            context_sha256: h.context_sha256.clone(),
            freshness: h.status.freshness.into(),
            context_id: h.context_id.clone(),
        }
    }
}

// ----------------------------------------------------------------------------- sharing policy

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetProviderRequest {
    pub name: String,
    /// `trusted`, `external` or `none`.
    pub level: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetBindingRequest {
    pub principal_id: String,
    /// `local`, a registered provider name, or `none`.
    pub destination: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSharingRequest {
    /// `local_only`, `trusted_agents` or `shareable`.
    pub privacy: String,
}

impl SetSharingRequest {
    pub fn privacy(&self) -> Result<Privacy, ServiceError> {
        privacy(&self.privacy)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetDefaultSharingRequest {
    pub principal_id: String,
    /// Label for records this agent principal creates from now on.
    pub privacy: String,
}

impl SetDefaultSharingRequest {
    pub fn privacy(&self) -> Result<Privacy, ServiceError> {
        privacy(&self.privacy)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetExpiryRequest {
    /// Seconds from now; `null` removes the limit.
    #[serde(default)]
    pub expires_in_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ExpiryDto {
    pub principal_id: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PolicyRevisionDto {
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SharingPolicyDto {
    pub revision: u64,
    pub providers: std::collections::BTreeMap<String, String>,
    pub bindings: std::collections::BTreeMap<String, String>,
    pub labels: std::collections::BTreeMap<String, String>,
}

impl From<&SharingPolicy> for SharingPolicyDto {
    fn from(p: &SharingPolicy) -> Self {
        Self {
            revision: p.revision,
            providers: p.providers.clone(),
            bindings: p.bindings.clone(),
            labels: p
                .labels
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().to_string()))
                .collect(),
        }
    }
}

// ----------------------------------------------------------------------------- context

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CompileRequest {
    pub session_id: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    /// `bootstrap`, `preferences`, `project`, `task` (default) or `detailed`.
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub budget_tokens: Option<usize>,
    #[serde(default)]
    pub max_bytes: Option<usize>,
    #[serde(default)]
    pub destination: Option<String>,
    #[serde(default)]
    pub include_historical: bool,
    /// Ask for a delta against this CONFIRMED context; otherwise a full package is returned.
    #[serde(default)]
    pub base_context_id: Option<String>,
}

impl CompileRequest {
    pub fn into_core(self) -> Result<CompileInput, ServiceError> {
        Ok(CompileInput {
            profile: match &self.profile {
                None => Profile::Task,
                Some(p) => Profile::parse(p).ok_or_else(|| bad("profile", "unknown profile"))?,
            },
            session_id: self.session_id,
            query: self.query,
            project_id: self.project_id,
            budget_tokens: self.budget_tokens,
            max_bytes: self.max_bytes,
            destination: self.destination,
            include_historical: self.include_historical,
            base_context_id: self.base_context_id,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ContextItemDto {
    pub memory_id: String,
    pub revision: u64,
    pub label: String,
    pub reason: String,
    pub mandatory: bool,
    pub supports: Vec<String>,
    /// Dependents of this entry awaiting review; absent when none was found in a complete check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency_review: Option<crate::DependencyReviewDto>,
}

impl From<&Item> for ContextItemDto {
    fn from(i: &Item) -> Self {
        Self {
            memory_id: i.memory_id.clone(),
            revision: i.rev,
            label: i.label.clone(),
            reason: i.reason.clone(),
            mandatory: i.mandatory,
            supports: i.supports.clone(),
            dependency_review: i.review.as_ref().map(Into::into),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ExclusionDto {
    pub memory_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeltaDto {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub invalidated: Vec<ExclusionDto>,
    pub no_longer_selected: Vec<String>,
    pub changed_dependencies: Vec<String>,
}

impl From<&Delta> for DeltaDto {
    fn from(d: &Delta) -> Self {
        Self {
            added: d.added.clone(),
            updated: d.updated.clone(),
            invalidated: d
                .invalidated
                .iter()
                .map(|e| ExclusionDto {
                    memory_id: e.memory_id.clone(),
                    reason: e.reason.clone(),
                })
                .collect(),
            no_longer_selected: d.no_longer_selected.clone(),
            changed_dependencies: d.changed_dependencies.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReceiptDto {
    pub context_id: String,
    pub principal_id: String,
    pub session_id: String,
    pub epoch: u64,
    /// `compiled`, `dispatched`, `confirmed` or `unknown`. None of them means "understood".
    pub delivery_state: String,
    /// `full` or `delta`.
    pub kind: String,
    pub base_context_id: Option<String>,
    pub fallback_reason: Option<String>,
    pub profile: String,
    pub destination: String,
    pub project_id: Option<String>,
    pub query_sha256: Option<String>,
    /// The commit the package describes; null when it is withheld from this caller.
    pub memory_commit_seq: Option<u64>,
    pub policy_revision: u64,
    pub grant: String,
    pub compiler_version: String,
    pub policy_version: String,
    pub budget_tokens: usize,
    pub max_bytes: usize,
    pub estimated_tokens: usize,
    /// How tokens were counted: an estimate, not a model tokenizer.
    pub estimator: String,
    pub bytes: usize,
    pub context_sha256: String,
    pub latency_us: u64,
    pub complete: bool,
    pub items: Vec<ContextItemDto>,
    pub exclusions: Vec<ExclusionDto>,
    pub delta: Option<DeltaDto>,
    pub created_at: String,
    /// Entries were removed because the caller may no longer see them.
    pub redacted: bool,
}

impl ReceiptDto {
    pub fn new(r: &Receipt, commit_seq: Option<u64>, redacted: bool) -> Self {
        Self {
            context_id: r.id.clone(),
            principal_id: r.principal_id.clone(),
            session_id: r.session_id.clone(),
            epoch: r.epoch,
            delivery_state: r.state.as_str().into(),
            kind: r.kind.as_str().into(),
            base_context_id: r.base_context_id.clone(),
            fallback_reason: r.fallback_reason.clone(),
            profile: r.profile.as_str().into(),
            destination: r.destination.label(),
            project_id: r.project_id.clone(),
            query_sha256: r.query_sha256.clone(),
            memory_commit_seq: commit_seq,
            policy_revision: r.policy_revision,
            grant: r.grant.clone(),
            compiler_version: r.compiler_version.clone(),
            policy_version: r.policy_version.clone(),
            budget_tokens: r.budget_tokens,
            max_bytes: r.max_bytes,
            estimated_tokens: r.estimated_tokens,
            estimator: r.estimator.clone(),
            bytes: r.bytes,
            context_sha256: r.context_sha256.clone(),
            latency_us: r.latency_us,
            complete: r.complete,
            items: r.items.iter().map(Into::into).collect(),
            exclusions: r
                .exclusions
                .iter()
                .map(|e| ExclusionDto {
                    memory_id: e.memory_id.clone(),
                    reason: e.reason.clone(),
                })
                .collect(),
            delta: r.delta.as_ref().map(Into::into),
            created_at: ts(r.created_at_us),
            redacted,
        }
    }
}

impl From<&ReceiptView> for ReceiptDto {
    fn from(v: &ReceiptView) -> Self {
        ReceiptDto::new(&v.receipt, v.commit_seq, v.redacted)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompiledDto {
    pub context_id: String,
    pub text: String,
    pub receipt: ReceiptDto,
}

impl From<&Compiled> for CompiledDto {
    fn from(c: &Compiled) -> Self {
        Self {
            context_id: c.receipt.id.clone(),
            text: c.text.clone(),
            receipt: ReceiptDto::new(&c.receipt, c.commit_seq, false),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryRequest {
    /// `dispatched`, `confirmed` or `unknown`.
    pub state: String,
}

impl DeliveryRequest {
    pub fn state(&self) -> Result<DeliveryState, ServiceError> {
        DeliveryState::parse(&self.state)
            .ok_or_else(|| bad("state", "dispatched, confirmed or unknown"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReplayDto {
    pub context_id: String,
    /// `exact` (hash verified), `partial` or `unavailable`.
    pub fidelity: String,
    pub text: String,
    pub reasons: Vec<String>,
    /// Replayed records that are no longer current.
    pub now_invalid: Vec<String>,
}

impl From<&Replay> for ReplayDto {
    fn from(r: &Replay) -> Self {
        Self {
            context_id: r.context_id.clone(),
            fidelity: r.fidelity.into(),
            text: r.text.clone(),
            reasons: r.reasons.clone(),
            now_invalid: r.now_invalid.clone(),
        }
    }
}

// ----------------------------------------------------------------- consent and operations

/// The owner allows one client conversation. The vault issues the generation.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantConsentRequest {
    /// The agent principal the conversation acts as.
    pub principal_id: String,
    pub client: String,
    /// Opaque hexadecimal identifier of the client conversation.
    pub conversation: String,
    pub capture: bool,
    pub read: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokeConsentRequest {
    pub principal_id: String,
    pub client: String,
    pub conversation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConsentRevokedDto {
    /// False: no generation was current.
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConsentDto {
    pub principal_id: String,
    pub client: String,
    pub conversation: String,
    pub generation: String,
    pub capture: bool,
    pub read: bool,
    pub granted_by: String,
    pub granted_at: String,
}

impl From<&memory_core::operation::ConsentGrant> for ConsentDto {
    fn from(g: &memory_core::operation::ConsentGrant) -> Self {
        Self {
            principal_id: g.principal_id.clone(),
            client: g.client.clone(),
            conversation: g.conversation.clone(),
            generation: g.generation.clone(),
            capture: g.capture,
            read: g.read,
            granted_by: g.granted_by.clone(),
            granted_at: ts(g.granted_at_us),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConsentList {
    pub items: Vec<ConsentDto>,
}

/// One logical operation as its owner may inspect it: identities, no content and no digest.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OperationStatusDto {
    pub operation_id: String,
    /// The vault recorded the operation (with its commit, checkpoint or accepted batch). False:
    /// nothing was written under this identity.
    pub recorded: bool,
    /// committed, saved, or the state of an accepted batch (accepted, processing, processed,
    /// quarantined, rejected, gone). Only `committed` and `saved` mean the content is in memory.
    pub state: Option<String>,
    /// The request digest was removed by a redaction.
    pub redacted: bool,
    pub tool: Option<String>,
    pub session_id: Option<String>,
    pub generation: Option<String>,
    /// commit, checkpoint or event.
    pub result: Option<String>,
    pub result_ref: Option<String>,
    pub committed_at: Option<String>,
    /// The generation that is current for the conversation now; absent if none is.
    pub current_generation: Option<String>,
}

impl OperationStatusDto {
    pub fn new(id: &str, s: &memory_core::operation::OperationStatus) -> Self {
        let r = s.record.as_ref();
        Self {
            operation_id: id.into(),
            recorded: r.is_some(),
            state: s.result_state.clone(),
            redacted: r.is_some_and(|r| r.redacted),
            tool: r.map(|r| r.context.tool.clone()),
            session_id: r.map(|r| r.context.session_id.clone()),
            generation: r.map(|r| r.context.generation.clone()),
            result: r.map(|r| r.result.as_str().into()),
            result_ref: r.map(|r| r.result_ref.clone()),
            committed_at: r.map(|r| ts(r.created_at_us)),
            current_generation: s.current_generation.clone(),
        }
    }
}
