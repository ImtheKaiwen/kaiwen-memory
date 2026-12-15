//! Kaiwen Memory v1 wire protocol: request/response DTOs, error mapping and the OpenAPI contract.
//!
//! The Rust types in this crate are the single source of truth. `contracts/openapi.json` is
//! GENERATED from them (`cargo run -p memory-protocol --bin gen-openapi`) and a test fails when the
//! checked-in file drifts. The crate has no storage or HTTP-server dependency.

use memory_core::model::*;
use memory_core::time::rfc3339_from_us;
use memory_core::{BackupInfo, MemoryPatch, NewMemory, PrincipalCreated, ServiceError, Written};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{OpenApi, ToSchema};

pub mod catalogue;
pub mod m2;
pub mod m3;
pub mod openapi;
pub use m2::*;
pub use m3::*;
pub use openapi::ApiDoc;

pub const API_VERSION: &str = "v1";
/// Name of the idempotency header.
pub const IDEMPOTENCY_HEADER: &str = "Idempotency-Key";

// ----------------------------------------------------------------------------- errors

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorDetail {
    /// Stable machine-readable code. Generic codes: `INVALID_ARGUMENT`, `UNAUTHENTICATED`,
    /// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT`, `ALREADY_EXISTS`, `IDEMPOTENCY_MISMATCH`, `QUEUE_FULL`,
    /// `TIMEOUT`, `PAYLOAD_TOO_LARGE`, `INTERNAL`; transport and domain codes (structured refusals
    /// such as `STALE_PLAN` or `CONSENT_NOT_CURRENT`) are listed with their status and retry rule in
    /// `contracts/api-catalogue.json`. Clients MUST accept codes they do not know.
    pub code: String,
    pub message: String,
    /// Present for `CONFLICT`: the revision the client expected and the current one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<u64>,
    /// Present for `INVALID_ARGUMENT`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Present for structured refusals (`REVERT_CONFLICT`, `SUPPORT_NOT_VALID`, `RELATION_CYCLE`):
    /// the offending objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

/// HTTP status for a service error.
pub fn http_status(e: &ServiceError) -> u16 {
    match e {
        ServiceError::InvalidArgument { .. } => 400,
        ServiceError::Unauthenticated => 401,
        ServiceError::Forbidden(_) => 403,
        ServiceError::NotFound => 404,
        ServiceError::Conflict { .. } | ServiceError::AlreadyExists(_) => 409,
        ServiceError::IdempotencyMismatch => 422,
        ServiceError::PayloadTooLarge(_) => 413,
        ServiceError::Blocked {
            code: "DEPENDENCY_LIMIT_EXCEEDED",
            ..
        } => 422,
        // the write grant was withdrawn while the request was in flight (ADR-0052)
        ServiceError::Blocked {
            code: "AUTHORIZATION_CHANGED" | "PRINCIPAL_REVOKED" | "CONSENT_NOT_CURRENT",
            ..
        } => 403,
        ServiceError::Blocked {
            code: "EVENT_QUOTA_EXCEEDED" | "QUOTA_EXCEEDED",
            ..
        } => 429,
        ServiceError::Blocked { .. } => 409,
        ServiceError::QueueFull => 503,
        ServiceError::Timeout => 504,
        ServiceError::Internal(_) => 500,
    }
}

/// Wire form of a service error. Internal details are never exposed.
pub fn error_body(e: &ServiceError) -> ErrorBody {
    let mut d = ErrorDetail {
        code: e.code().into(),
        message: e.to_string(),
        expected_revision: None,
        current_revision: None,
        field: None,
        items: Vec::new(),
    };
    match e {
        ServiceError::Conflict {
            expected, actual, ..
        } => {
            d.expected_revision = Some(*expected);
            d.current_revision = Some(*actual);
        }
        ServiceError::InvalidArgument { field, .. } => d.field = Some(field.clone()),
        ServiceError::Blocked { items, .. } => d.items = items.clone(),
        _ => {}
    }
    ErrorBody { error: d }
}

pub fn simple_error(code: &str, message: &str) -> ErrorBody {
    ErrorBody {
        error: ErrorDetail {
            code: code.into(),
            message: message.into(),
            expected_revision: None,
            current_revision: None,
            field: None,
            items: Vec::new(),
        },
    }
}

// ----------------------------------------------------------------------------- requests

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateWorkspaceRequest {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateProjectRequest {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePrincipalRequest {
    pub name: String,
    /// `user` or `agent`.
    pub kind: String,
    #[serde(default)]
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetGrantRequest {
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub write: bool,
    #[serde(default)]
    pub verify: bool,
    #[serde(default)]
    pub admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceDto {
    /// Free text, NOT validated and kept as given in the memory body. The registry record made
    /// from it uses `user_decision`, `agent_assertion`, `tool_result`, `test_result`,
    /// `file_content`, `git_commit` or `external_source`, or the M1 aliases `transcript`/`other`
    /// (agent_assertion), `file_hash` (file_content), `test_artifact` (test_result), `url`
    /// (external_source); any other value is registered as `agent_assertion`. Use `POST
    /// .../memories/{id}/evidence` for a validated kind.
    pub kind: String,
    pub reference: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateMemoryRequest {
    /// The caller's own session; links the record to its latest user message.
    #[serde(default)]
    pub origin_session_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    /// `decision`, `preference`, `observation`, `proposal`, `verified_result`, `note`,
    /// `reference`. Default: `note` for users, `observation` for agents.
    #[serde(default)]
    pub kind: Option<String>,
    pub title: String,
    #[serde(default)]
    pub content: String,
    /// 0-100, default 50. Importance is a retrieval hint, not trust.
    #[serde(default)]
    pub importance: Option<u8>,
    #[serde(default)]
    pub pinned: Option<bool>,
    /// `unverified` (default) or `user_confirmed` (users with the verify permission only).
    #[serde(default)]
    pub verification: Option<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceDto>,
    /// RFC 3339 UTC.
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_to: Option<String>,
    /// Commit message.
    #[serde(default)]
    pub message: Option<String>,
}

pub(crate) fn double_option<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMemoryRequest {
    #[serde(default)]
    pub origin_session_id: Option<String>,
    /// Required: the revision this change is based on (no blind overwrite).
    pub expected_revision: u64,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub importance: Option<u8>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub verification: Option<String>,
    #[serde(default)]
    pub evidence: Option<Vec<EvidenceDto>>,
    /// Absent: unchanged. `null`: clear. String: set.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub valid_from: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub valid_to: Option<Option<String>>,
    #[serde(default)]
    pub message: Option<String>,
    /// `state_token` of an impact preview; the write fails with STALE_PREVIEW if the closure moved.
    #[serde(default)]
    pub impact_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchiveMemoryRequest {
    pub expected_revision: u64,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub impact_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    pub query: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub cursor: Option<String>,
    /// `current` (default: valid, current records only), `needs_review`, `disputed`,
    /// `superseded` or `any`.
    #[serde(default)]
    pub validity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRequest {
    /// Destination file path on the daemon's machine. Must not exist.
    pub path: String,
}

// ----------------------------------------------------------------------------- responses

pub(crate) fn ts(us: i64) -> String {
    rfc3339_from_us(us)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceDto {
    pub id: String,
    pub name: String,
    pub created_by: String,
    pub created_at: String,
}

impl From<&Workspace> for WorkspaceDto {
    fn from(w: &Workspace) -> Self {
        Self {
            id: w.id.clone(),
            name: w.name.clone(),
            created_by: w.created_by.clone(),
            created_at: ts(w.created_at_us),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProjectDto {
    pub workspace_id: String,
    pub id: String,
    pub name: String,
    pub created_by: String,
    pub created_at: String,
}

impl From<&Project> for ProjectDto {
    fn from(p: &Project) -> Self {
        Self {
            workspace_id: p.workspace_id.clone(),
            id: p.id.clone(),
            name: p.name.clone(),
            created_by: p.created_by.clone(),
            created_at: ts(p.created_at_us),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PrincipalDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PrincipalCreatedDto {
    pub principal: PrincipalDto,
    /// Shown exactly once; only a hash is stored.
    pub token: String,
}

impl From<&Principal> for PrincipalDto {
    fn from(p: &Principal) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            kind: p.kind.as_str().into(),
            is_admin: p.is_admin,
        }
    }
}

impl From<&PrincipalCreated> for PrincipalCreatedDto {
    fn from(c: &PrincipalCreated) -> Self {
        Self {
            principal: (&c.principal).into(),
            token: c.token.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MemoryDto {
    pub workspace_id: String,
    pub id: String,
    /// Current revision number, starting at 1.
    pub revision: u64,
    pub project_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub content: String,
    /// `active` or `archived`.
    pub status: String,
    pub importance: u8,
    pub pinned: bool,
    /// `unverified`, `user_confirmed`, `tool_verified` (reserved).
    pub verification: String,
    /// Who asserted this: `user` or `agent`.
    pub source_kind: String,
    /// Who wrote this revision; `source_kind` is who originally asserted the memory.
    pub revision_author_kind: String,
    pub evidence: Vec<EvidenceDto>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    pub commit_id: String,
    pub content_sha256: String,
    /// Derived validity: `current`, `needs_review`, `disputed` or `superseded`. Independent of
    /// `status` (lifecycle) and `verification` (trust).
    pub validity: String,
    /// Active validity marks explaining a non-current validity.
    #[serde(default)]
    pub validity_marks: Vec<ValidityMarkDto>,
    /// Evidence bound to the current revision.
    #[serde(default)]
    pub evidence_summary: EvidenceSummaryDto,
    /// Dependents of this record that await review. Present on get and search only; an absent
    /// field says nothing about dependents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency_review: Option<DependencyReviewDto>,
}

/// Records that depend on a memory and are `needs_review`. They are NOT current facts and ordinary
/// current-only search does not return them. Only records the caller may receive are considered.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DependencyReviewDto {
    /// Found dependents awaiting review; a lower bound when `complete` is false.
    pub needs_review_count: usize,
    pub dependents: Vec<ReviewDependentDto>,
    /// True: every dependent you may see was examined and every one found is listed. False: the
    /// list or the traversal was cut off, so absence proves nothing.
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReviewDependentDto {
    pub memory_id: String,
    /// `depends_on` or `derived_from`.
    pub relation: String,
    /// Always `needs_review`.
    pub validity: String,
    /// 1 is a direct dependent.
    pub depth: u32,
}

impl From<&memory_core::review::DependencyReview> for DependencyReviewDto {
    fn from(d: &memory_core::review::DependencyReview) -> Self {
        Self {
            needs_review_count: d.needs_review_count,
            dependents: d
                .dependents
                .iter()
                .map(|x| ReviewDependentDto {
                    memory_id: x.memory_id.clone(),
                    relation: x.relation.as_str().into(),
                    validity: "needs_review".into(),
                    depth: x.depth,
                })
                .collect(),
            complete: d.complete,
        }
    }
}

impl MemoryDto {
    pub fn reviewed(r: &MemoryRecord, review: &memory_core::review::DependencyReview) -> Self {
        let mut dto = Self::from(r);
        dto.dependency_review = Some(review.into());
        dto
    }
}

fn evidence_dto(e: &Evidence) -> EvidenceDto {
    EvidenceDto {
        kind: e.kind.clone(),
        reference: e.reference.clone(),
        note: e.note.clone(),
    }
}

impl From<&MemoryRecord> for MemoryDto {
    fn from(r: &MemoryRecord) -> Self {
        Self {
            workspace_id: r.workspace_id.clone(),
            id: r.id.clone(),
            revision: r.rev,
            project_id: r.body.project_id.clone(),
            kind: r.body.kind.as_str().into(),
            title: r.body.title.clone(),
            content: r.body.content.clone(),
            status: r.body.status.as_str().into(),
            importance: r.body.importance,
            pinned: r.body.pinned,
            verification: r.body.verification.as_str().into(),
            source_kind: r.body.source_kind.as_str().into(),
            revision_author_kind: r.author_kind.as_str().into(),
            evidence: r.body.evidence.iter().map(evidence_dto).collect(),
            valid_from: r.body.valid_from.clone(),
            valid_to: r.body.valid_to.clone(),
            author: r.author.clone(),
            created_at: ts(r.created_at_us),
            updated_at: ts(r.updated_at_us),
            commit_id: r.commit_id.clone(),
            content_sha256: r.content_sha256.clone(),
            validity: r.validity.as_str().into(),
            validity_marks: r.marks.iter().map(Into::into).collect(),
            evidence_summary: (&r.evidence_summary).into(),
            dependency_review: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitDto {
    pub commit_id: String,
    pub workspace_id: String,
    /// Per-workspace linear sequence number.
    pub seq: u64,
    pub parent_commit_id: Option<String>,
    pub author: String,
    pub message: String,
    pub created_at: String,
}

impl From<&CommitInfo> for CommitDto {
    fn from(c: &CommitInfo) -> Self {
        Self {
            commit_id: c.commit_id.clone(),
            workspace_id: c.workspace_id.clone(),
            seq: c.seq,
            parent_commit_id: c.parent_commit_id.clone(),
            author: c.author.clone(),
            message: c.message.clone(),
            created_at: ts(c.created_at_us),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MemoryWriteResponse {
    pub memory: MemoryDto,
    pub commit: Option<CommitDto>,
    /// True when this is the stored result of an earlier request with the same idempotency key.
    pub replayed: bool,
    /// Validity transitions the dependency engine made in the same commit.
    #[serde(default)]
    pub validity_changes: Vec<ValidityChangeDto>,
}

impl From<&Written<MemoryRecord>> for MemoryWriteResponse {
    fn from(w: &Written<MemoryRecord>) -> Self {
        Self {
            memory: (&w.value).into(),
            commit: w.commit.as_ref().map(Into::into),
            replayed: w.replayed,
            validity_changes: w.validity.iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceList {
    pub items: Vec<WorkspaceDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProjectList {
    pub items: Vec<ProjectDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MemoryPageDto {
    pub items: Vec<MemoryDto>,
    /// Always present; `null` on the last page.
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SearchHitDto {
    pub memory: MemoryDto,
    /// BM25 relevance, higher is more relevant. Relevance is NOT trust: see `verification`.
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SearchPageDto {
    pub items: Vec<SearchHitDto>,
    /// Always present; `null` on the last page.
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RevisionDto {
    pub revision: u64,
    /// `create`, `update` or `archive`.
    pub op: String,
    pub before_revision: Option<u64>,
    pub commit: CommitDto,
    pub project_id: Option<String>,
    pub kind: String,
    pub title: String,
    /// Empty unless `include_content=true`.
    pub content: String,
    pub status: String,
    pub importance: u8,
    pub pinned: bool,
    pub verification: String,
    pub source_kind: String,
    /// Who wrote this revision; `source_kind` is who originally asserted the memory.
    pub revision_author_kind: String,
    pub evidence: Vec<EvidenceDto>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub content_sha256: String,
}

impl From<&RevisionEntry> for RevisionDto {
    fn from(e: &RevisionEntry) -> Self {
        Self {
            revision: e.rev,
            op: e.op.as_str().into(),
            before_revision: e.before_rev,
            commit: (&e.commit).into(),
            project_id: e.body.project_id.clone(),
            kind: e.body.kind.as_str().into(),
            title: e.body.title.clone(),
            content: e.body.content.clone(),
            status: e.body.status.as_str().into(),
            importance: e.body.importance,
            pinned: e.body.pinned,
            verification: e.body.verification.as_str().into(),
            source_kind: e.body.source_kind.as_str().into(),
            revision_author_kind: e.author_kind.as_str().into(),
            evidence: e.body.evidence.iter().map(evidence_dto).collect(),
            valid_from: e.body.valid_from.clone(),
            valid_to: e.body.valid_to.clone(),
            content_sha256: e.content_sha256.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HistoryResponse {
    pub items: Vec<RevisionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HealthDto {
    pub status: String,
    pub version: String,
    pub api_version: String,
    pub schema_version: u32,
}

impl From<&Health> for HealthDto {
    fn from(h: &Health) -> Self {
        Self {
            status: h.status.clone(),
            version: h.version.clone(),
            api_version: API_VERSION.into(),
            schema_version: h.schema_version,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StorageStatusDto {
    pub schema_version: u32,
    pub journal_mode: String,
    pub synchronous: String,
    pub foreign_keys: bool,
    pub integrity: String,
    pub database_bytes: u64,
    pub wal_bytes: u64,
    pub workspaces: u64,
    pub memories: u64,
    pub commits: u64,
    pub normalization: String,
}

impl From<&StorageStatus> for StorageStatusDto {
    fn from(s: &StorageStatus) -> Self {
        Self {
            schema_version: s.schema_version,
            journal_mode: s.journal_mode.clone(),
            synchronous: s.synchronous.clone(),
            foreign_keys: s.foreign_keys,
            integrity: s.integrity.clone(),
            database_bytes: s.database_bytes,
            wal_bytes: s.wal_bytes,
            workspaces: s.workspaces,
            memories: s.memories,
            commits: s.commits,
            normalization: s.normalization.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BackupResponse {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub schema_version: u32,
}

impl BackupResponse {
    pub fn new(path: &str, i: &BackupInfo) -> Self {
        Self {
            path: path.into(),
            bytes: i.bytes,
            sha256: i.sha256.clone(),
            schema_version: i.schema_version,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Ack {
    pub ok: bool,
}

// ------------------------------------------------------------- local indexing (M5-G, WP-02)

/// The identity of an embedding space: every parameter that makes vectors comparable. A space is
/// created once from a verified local model package (`kaiwen-memory index create-space`) and
/// never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceSpecDto {
    pub model: String,
    pub model_sha256: String,
    pub precision: String,
    pub dimension: u32,
    pub pooling: String,
    pub prompt_template: String,
    pub chunking_version: String,
    pub normalization: String,
}

impl From<&memory_core::index::SpaceSpec> for SpaceSpecDto {
    fn from(s: &memory_core::index::SpaceSpec) -> Self {
        Self {
            model: s.model.clone(),
            model_sha256: s.model_sha256.clone(),
            precision: s.precision.clone(),
            dimension: s.dimension,
            pooling: s.pooling.clone(),
            prompt_template: s.prompt_template.clone(),
            chunking_version: s.chunking_version.clone(),
            normalization: s.normalization.clone(),
        }
    }
}

impl SpaceSpecDto {
    pub fn into_core(self) -> memory_core::index::SpaceSpec {
        memory_core::index::SpaceSpec {
            model: self.model,
            model_sha256: self.model_sha256,
            precision: self.precision,
            dimension: self.dimension,
            pooling: self.pooling,
            prompt_template: self.prompt_template,
            chunking_version: self.chunking_version,
            normalization: self.normalization,
        }
    }
}

/// One embedding space of one workspace (workspace administrators only).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SpaceStatusDto {
    pub space_id: String,
    /// `building`, `active` or `retired`.
    pub state: String,
    pub dimension: u32,
    pub expected: u64,
    pub indexed: u64,
    pub pending: u64,
    pub leased: u64,
    pub dead: u64,
    pub complete: bool,
}

impl From<&memory_core::index::SpaceStatus> for SpaceStatusDto {
    fn from(s: &memory_core::index::SpaceStatus) -> Self {
        Self {
            space_id: s.space_id.clone(),
            state: s.state.as_str().into(),
            dimension: s.dimension,
            expected: s.expected,
            indexed: s.indexed,
            pending: s.pending,
            leased: s.leased,
            dead: s.dead,
            complete: s.complete,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SpaceStatusList {
    pub items: Vec<SpaceStatusDto>,
}

/// The daemon-wide background indexing worker (vault owner / human administrator only). Holds no
/// path, credential or memory content.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct IndexingStatusDto {
    /// `false`: lexical-only operation, no worker exists.
    pub enabled: bool,
    /// `disabled`, `idle`, `running`, `paused`, `pressure_paused`, `lexical_fallback`,
    /// `load_failed`, `store_failed`, `failed` (never started) or `stopped`.
    pub state: String,
    /// Stable machine-readable reason codes of the last decision.
    pub reasons: Vec<String>,
    /// `not_loaded`, `loaded` or `active`; absent when no worker exists.
    pub model: Option<String>,
    pub space_id: Option<String>,
    pub pending: u64,
    pub batches: u64,
    pub claimed: u64,
    pub stored: u64,
    pub obsolete: u64,
    pub failed: u64,
    pub lease_lost: u64,
    pub loads: u32,
    pub unloads: u32,
}

// ----------------------------------------------------------------------------- conversions

fn parse<T>(
    field: &str,
    v: &str,
    f: fn(&str) -> Option<T>,
    allowed: &[&str],
) -> Result<T, ServiceError> {
    f(v).ok_or_else(|| {
        ServiceError::invalid(field, &format!("must be one of: {}", allowed.join(", ")))
    })
}

fn names<T: Copy>(all: &[T], s: fn(T) -> &'static str) -> Vec<&'static str> {
    all.iter().map(|x| s(*x)).collect()
}

pub fn parse_kind(v: &str) -> Result<MemoryKind, ServiceError> {
    parse(
        "kind",
        v,
        MemoryKind::parse,
        &names(MemoryKind::ALL, MemoryKind::as_str),
    )
}

pub fn parse_status(v: &str) -> Result<Status, ServiceError> {
    parse(
        "status",
        v,
        Status::parse,
        &names(Status::ALL, Status::as_str),
    )
}

pub fn parse_verification(v: &str) -> Result<Verification, ServiceError> {
    parse(
        "verification",
        v,
        Verification::parse,
        &names(Verification::ALL, Verification::as_str),
    )
}

pub fn parse_principal_kind(v: &str) -> Result<PrincipalKind, ServiceError> {
    parse(
        "kind",
        v,
        PrincipalKind::parse,
        &names(PrincipalKind::ALL, PrincipalKind::as_str),
    )
}

fn evidence_in(e: &EvidenceDto) -> Evidence {
    Evidence {
        kind: e.kind.clone(),
        reference: e.reference.clone(),
        note: e.note.clone(),
    }
}

impl CreateMemoryRequest {
    pub fn into_core(self) -> Result<NewMemory, ServiceError> {
        Ok(NewMemory {
            project_id: self.project_id,
            kind: self.kind.as_deref().map(parse_kind).transpose()?,
            title: self.title,
            content: self.content,
            importance: self.importance,
            pinned: self.pinned,
            verification: self
                .verification
                .as_deref()
                .map(parse_verification)
                .transpose()?,
            evidence: self.evidence.iter().map(evidence_in).collect(),
            valid_from: self.valid_from,
            valid_to: self.valid_to,
            message: self.message,
        })
    }
}

impl UpdateMemoryRequest {
    pub fn into_core(self) -> Result<MemoryPatch, ServiceError> {
        Ok(MemoryPatch {
            expected_revision: self.expected_revision,
            kind: self.kind.as_deref().map(parse_kind).transpose()?,
            title: self.title,
            content: self.content,
            importance: self.importance,
            pinned: self.pinned,
            verification: self
                .verification
                .as_deref()
                .map(parse_verification)
                .transpose()?,
            evidence: self.evidence.map(|v| v.iter().map(evidence_in).collect()),
            valid_from: self.valid_from,
            valid_to: self.valid_to,
            message: self.message,
            impact_token: self.impact_token,
        })
    }
}

pub fn parse_validity_filter(v: &str) -> Result<memory_core::ValidityFilter, ServiceError> {
    memory_core::ValidityFilter::parse(v).ok_or_else(|| {
        ServiceError::invalid(
            "validity",
            "must be one of: current, needs_review, disputed, superseded, any",
        )
    })
}

impl SetGrantRequest {
    pub fn into_core(self) -> Grant {
        Grant {
            read: self.read,
            write: self.write,
            verify: self.verify,
            admin: self.admin,
        }
    }
}

/// The generated OpenAPI document as pretty JSON (stable, newline terminated).
pub fn openapi_json() -> String {
    let mut s = ApiDoc::openapi()
        .to_pretty_json()
        .expect("OpenAPI serialisation cannot fail");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_map_to_stable_codes_and_statuses_without_leaking_internals() {
        let cases = [
            (
                ServiceError::invalid("title", "empty"),
                400,
                "INVALID_ARGUMENT",
            ),
            (ServiceError::Unauthenticated, 401, "UNAUTHENTICATED"),
            (ServiceError::Forbidden("x".into()), 403, "FORBIDDEN"),
            (ServiceError::NotFound, 404, "NOT_FOUND"),
            (
                ServiceError::Conflict {
                    memory_id: "m".into(),
                    expected: 1,
                    actual: 2,
                },
                409,
                "CONFLICT",
            ),
            (
                ServiceError::AlreadyExists("x".into()),
                409,
                "ALREADY_EXISTS",
            ),
            (
                ServiceError::IdempotencyMismatch,
                422,
                "IDEMPOTENCY_MISMATCH",
            ),
            (
                ServiceError::PayloadTooLarge("x".into()),
                413,
                "PAYLOAD_TOO_LARGE",
            ),
            (ServiceError::QueueFull, 503, "QUEUE_FULL"),
            (ServiceError::Timeout, 504, "TIMEOUT"),
            (
                ServiceError::Internal("SECRET path C:\\x".into()),
                500,
                "INTERNAL",
            ),
        ];
        for (e, status, code) in cases {
            assert_eq!(http_status(&e), status);
            let b = error_body(&e);
            assert_eq!(b.error.code, code);
            assert!(!b.error.message.contains("SECRET"));
        }
        let c = error_body(&ServiceError::Conflict {
            memory_id: "m".into(),
            expected: 3,
            actual: 5,
        });
        assert_eq!(
            (c.error.expected_revision, c.error.current_revision),
            (Some(3), Some(5))
        );
    }

    #[test]
    fn requests_reject_unknown_fields_and_bad_enums() {
        assert!(
            serde_json::from_str::<CreateMemoryRequest>(r#"{"title":"t","admin":true}"#).is_err()
        );
        let ok: CreateMemoryRequest =
            serde_json::from_str(r#"{"title":"t","kind":"decision"}"#).unwrap();
        assert_eq!(ok.into_core().unwrap().kind, Some(MemoryKind::Decision));
        let bad: CreateMemoryRequest =
            serde_json::from_str(r#"{"title":"t","kind":"god"}"#).unwrap();
        assert!(
            matches!(bad.into_core(), Err(ServiceError::InvalidArgument { field, .. }) if field == "kind")
        );
    }

    #[test]
    fn update_distinguishes_absent_null_and_value() {
        let u: UpdateMemoryRequest = serde_json::from_str(r#"{"expected_revision":1}"#).unwrap();
        assert_eq!(u.valid_from, None);
        let u: UpdateMemoryRequest = serde_json::from_str(
            r#"{"expected_revision":1,"valid_from":null,"valid_to":"2026-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(u.valid_from, Some(None));
        assert_eq!(u.valid_to, Some(Some("2026-01-01T00:00:00Z".into())));
    }

    #[test]
    fn checked_in_openapi_contract_matches_the_code() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/openapi.json");
        let on_disk = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| {
                panic!(
                    "{} missing: run `cargo run -p memory-protocol --bin gen-openapi`",
                    path.display()
                )
            })
            .replace("\r\n", "\n");
        assert_eq!(
            on_disk,
            openapi_json(),
            "contracts/openapi.json is stale: run `cargo run -p memory-protocol --bin gen-openapi`"
        );
    }

    #[test]
    fn contract_declares_every_route_auth_and_error_shape() {
        let doc: serde_json::Value = serde_json::from_str(&openapi_json()).unwrap();
        let paths = doc["paths"].as_object().unwrap();
        for p in [
            "/v1/health",
            "/v1/status",
            "/v1/workspaces",
            "/v1/workspaces/{workspace_id}/projects",
            "/v1/workspaces/{workspace_id}/memories",
            "/v1/workspaces/{workspace_id}/memories/{memory_id}",
            "/v1/workspaces/{workspace_id}/memories/{memory_id}/archive",
            "/v1/workspaces/{workspace_id}/memories/{memory_id}/history",
            "/v1/workspaces/{workspace_id}/search",
            "/v1/principals",
            "/v1/workspaces/{workspace_id}/grants/{principal_id}",
            "/v1/admin/backup",
            "/v1/admin/shutdown",
        ] {
            assert!(paths.contains_key(p), "{p} missing from the contract");
        }
        assert_eq!(
            doc["components"]["securitySchemes"]["bearer"]["scheme"],
            "bearer"
        );
        assert!(doc["components"]["schemas"]["ErrorBody"].is_object());
        assert_eq!(
            paths["/v1/health"]["get"]["security"],
            serde_json::json!([{}]),
            "health is the only unauthenticated route"
        );
        assert_eq!(
            paths["/v1/status"]["get"]["security"],
            serde_json::json!([{"bearer": []}])
        );
    }
}
