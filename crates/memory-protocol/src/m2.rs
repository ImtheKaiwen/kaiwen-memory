//! v1 wire types of the M2 features: version control, evidence, relations, validity, impact.

use crate::{CommitDto, MemoryDto, ts};
use memory_core::diff::{BodyDiff, FieldBlame};
use memory_core::validity::*;
use memory_core::{
    CommitDiff, CommitResult, EvidenceInput, ImpactNode, ImpactReport, RelationInput, RevisionDiff,
    ServiceError, Track,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ValidityMarkDto {
    pub id: String,
    /// `needs_review`, `disputed` or `superseded`.
    pub kind: String,
    pub reason: String,
    pub trigger_memory_id: Option<String>,
    pub trigger_revision: Option<u64>,
    pub relation_id: Option<String>,
    pub depth: u32,
    pub path: Vec<String>,
    pub created_at: String,
}

impl From<&ValidityMark> for ValidityMarkDto {
    fn from(m: &ValidityMark) -> Self {
        Self {
            id: m.id.clone(),
            kind: m.kind.as_str().into(),
            reason: m.reason.clone(),
            trigger_memory_id: m.trigger_memory_id.clone(),
            trigger_revision: m.trigger_rev,
            relation_id: m.relation_id.clone(),
            depth: m.depth,
            path: m.path.clone(),
            created_at: ts(m.created_at_us),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct EvidenceSummaryDto {
    pub total: u32,
    pub asserted: u32,
    pub integrity_checked: u32,
    pub verified: u32,
    pub user_approved: u32,
    pub rejected: u32,
    /// Derived: a verified tool/test result is bound to the CURRENT revision.
    pub tool_verified: bool,
}

impl From<&EvidenceSummary> for EvidenceSummaryDto {
    fn from(s: &EvidenceSummary) -> Self {
        Self {
            total: s.total,
            asserted: s.asserted,
            integrity_checked: s.integrity_checked,
            verified: s.verified,
            user_approved: s.user_approved,
            rejected: s.rejected,
            tool_verified: s.tool_verified,
        }
    }
}

/// The evidence kinds of the registry. Documentation type only: the wire fields stay strings; a
/// test keeps this list equal to `memory_core::validity::EvidenceKind`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKindDto {
    UserDecision,
    AgentAssertion,
    ToolResult,
    TestResult,
    FileContent,
    GitCommit,
    ExternalSource,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EvidenceRecordDto {
    pub workspace_id: String,
    pub id: String,
    pub memory_id: String,
    /// The revision this evidence is bound to.
    pub revision: u64,
    /// Always one of [`EvidenceKindDto`]: the registry stores only values the daemon validated
    /// (a row outside the set is an internal error on read, never returned).
    #[schema(value_type = EvidenceKindDto)]
    pub kind: String,
    pub reference: String,
    pub digest_sha256: Option<String>,
    pub note: Option<String>,
    /// Who supplied the reference: `user` or `agent`.
    pub source_kind: String,
    pub author: String,
    pub created_at: String,
    pub commit_id: String,
    /// `asserted`, `integrity_checked`, `verified`, `user_approved`, `rejected`.
    pub state: String,
    /// Who set the state (verifier or approver).
    pub state_by: Option<String>,
    pub state_at: Option<String>,
    pub state_note: Option<String>,
}

impl From<&EvidenceRecord> for EvidenceRecordDto {
    fn from(e: &EvidenceRecord) -> Self {
        Self {
            workspace_id: e.workspace_id.clone(),
            id: e.id.clone(),
            memory_id: e.memory_id.clone(),
            revision: e.memory_rev,
            kind: e.kind.as_str().into(),
            reference: e.reference.clone(),
            digest_sha256: e.digest_sha256.clone(),
            note: e.note.clone(),
            source_kind: e.source_kind.as_str().into(),
            author: e.author.clone(),
            created_at: ts(e.created_at_us),
            commit_id: e.commit_id.clone(),
            state: e.state.as_str().into(),
            state_by: e.state_by.clone(),
            state_at: e.state_at_us.map(ts),
            state_note: e.state_note.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RelationDto {
    pub workspace_id: String,
    pub id: String,
    /// `related_to`, `depends_on`, `derived_from`, `supports`, `contradicts`, `supersedes`.
    pub kind: String,
    /// `src KIND dst`: "src depends_on dst" means src needs dst.
    pub src: String,
    pub dst: String,
    /// Revision of `dst` a dependency is bound to; null = identity-level.
    pub bound_revision: Option<u64>,
    pub created_by: String,
    pub created_at: String,
    pub created_commit_id: String,
    pub removed_commit_id: Option<String>,
    pub removed_by: Option<String>,
    pub removed_at: Option<String>,
}

impl From<&Relation> for RelationDto {
    fn from(r: &Relation) -> Self {
        Self {
            workspace_id: r.workspace_id.clone(),
            id: r.id.clone(),
            kind: r.kind.as_str().into(),
            src: r.src.clone(),
            dst: r.dst.clone(),
            bound_revision: r.bound_rev,
            created_by: r.created_by.clone(),
            created_at: ts(r.created_at_us),
            created_commit_id: r.created_commit_id.clone(),
            removed_commit_id: r.removed_commit_id.clone(),
            removed_by: r.removed_by.clone(),
            removed_at: r.removed_at_us.map(ts),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ValidityChangeDto {
    pub memory_id: String,
    pub from: String,
    pub to: String,
    pub reason: String,
    pub mark_id: Option<String>,
    pub depth: u32,
    pub path: Vec<String>,
}

impl From<&ValidityChange> for ValidityChangeDto {
    fn from(v: &ValidityChange) -> Self {
        Self {
            memory_id: v.memory_id.clone(),
            from: v.from.as_str().into(),
            to: v.to.as_str().into(),
            reason: v.reason.clone(),
            mark_id: v.mark_id.clone(),
            depth: v.depth,
            path: v.path.clone(),
        }
    }
}

// ----------------------------------------------------------------------------- commits and tags

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitChangeDto {
    pub memory_id: String,
    /// `create`, `update`, `archive`, `revalidate`, `revert`.
    pub op: String,
    pub before_revision: Option<u64>,
    pub after_revision: u64,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitEventDto {
    /// `evidence_added`, `evidence_state`, `relation_added`, `relation_removed`,
    /// `validity_marked`, `validity_cleared`.
    pub kind: String,
    pub ref_id: String,
    pub memory_id: Option<String>,
    #[schema(value_type = Object)]
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitSummaryDto {
    pub commit: CommitDto,
    pub changes: Vec<CommitChangeDto>,
    pub events: Vec<CommitEventDto>,
}

impl From<&CommitSummary> for CommitSummaryDto {
    fn from(c: &CommitSummary) -> Self {
        Self {
            commit: (&c.commit).into(),
            changes: c
                .changes
                .iter()
                .map(|x| CommitChangeDto {
                    memory_id: x.memory_id.clone(),
                    op: x.op.as_str().into(),
                    before_revision: x.before_rev,
                    after_revision: x.after_rev,
                    title: x.title.clone(),
                })
                .collect(),
            events: c
                .events
                .iter()
                .map(|e| CommitEventDto {
                    kind: e.kind.clone(),
                    ref_id: e.ref_id.clone(),
                    memory_id: e.memory_id.clone(),
                    detail: e.detail.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitPageDto {
    pub items: Vec<CommitSummaryDto>,
    /// Always present; `null` on the last page.
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTagRequest {
    pub name: String,
    /// Commit sequence number, commit id, tag or `head` (default).
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TagDto {
    pub name: String,
    pub commit_id: String,
    pub commit_seq: u64,
    pub created_by: String,
    pub created_at: String,
    pub message: String,
}

impl From<&Tag> for TagDto {
    fn from(t: &Tag) -> Self {
        Self {
            name: t.name.clone(),
            commit_id: t.commit_id.clone(),
            commit_seq: t.commit_seq,
            created_by: t.created_by.clone(),
            created_at: ts(t.created_at_us),
            message: t.message.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TagList {
    pub items: Vec<TagDto>,
}

// ----------------------------------------------------------------------------- diffs and blame

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FieldChangeDto {
    pub field: String,
    #[schema(value_type = Option<Object>)]
    pub before: Option<serde_json::Value>,
    #[schema(value_type = Option<Object>)]
    pub after: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LineOpDto {
    /// `equal`, `add` or `remove`.
    pub op: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BodyDiffDto {
    pub fields: Vec<FieldChangeDto>,
    pub content_lines: Option<Vec<LineOpDto>>,
    pub content_lines_omitted: bool,
    /// A field that changes the meaning of the memory changed (drives dependency invalidation).
    pub semantic: bool,
}

impl From<&BodyDiff> for BodyDiffDto {
    fn from(d: &BodyDiff) -> Self {
        Self {
            fields: d
                .fields
                .iter()
                .map(|f| FieldChangeDto {
                    field: f.field.clone(),
                    before: f.before.clone(),
                    after: f.after.clone(),
                })
                .collect(),
            content_lines: d.content_lines.as_ref().map(|l| {
                l.iter()
                    .map(|o| LineOpDto {
                        op: o.op.clone(),
                        text: o.text.clone(),
                    })
                    .collect()
            }),
            content_lines_omitted: d.content_lines_omitted,
            semantic: d.semantic,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RevisionDiffDto {
    pub memory_id: String,
    pub from_revision: Option<u64>,
    pub to_revision: u64,
    pub diff: BodyDiffDto,
}

impl From<&RevisionDiff> for RevisionDiffDto {
    fn from(d: &RevisionDiff) -> Self {
        Self {
            memory_id: d.memory_id.clone(),
            from_revision: d.from_rev,
            to_revision: d.to_rev,
            diff: (&d.diff).into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MemoryDiffDto {
    pub memory_id: String,
    pub op: String,
    pub before_revision: Option<u64>,
    pub after_revision: u64,
    pub diff: BodyDiffDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitDiffDto {
    pub commit: CommitSummaryDto,
    pub memories: Vec<MemoryDiffDto>,
}

impl From<&CommitDiff> for CommitDiffDto {
    fn from(d: &CommitDiff) -> Self {
        Self {
            commit: (&d.commit).into(),
            memories: d
                .memories
                .iter()
                .map(|m| MemoryDiffDto {
                    memory_id: m.memory_id.clone(),
                    op: m.op.as_str().into(),
                    before_revision: m.before_rev,
                    after_revision: m.after_rev,
                    diff: (&m.diff).into(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BlameDto {
    pub field: String,
    #[schema(value_type = Option<Object>)]
    pub value: serde_json::Value,
    /// Revision in which the field took its current value.
    pub revision: u64,
    pub commit_id: String,
    pub commit_seq: u64,
    pub author: String,
    pub at: String,
    pub message: String,
}

impl From<&FieldBlame> for BlameDto {
    fn from(b: &FieldBlame) -> Self {
        Self {
            field: b.field.clone(),
            value: b.value.clone(),
            revision: b.rev,
            commit_id: b.commit_id.clone(),
            commit_seq: b.commit_seq,
            author: b.author.clone(),
            at: ts(b.at_us),
            message: b.message.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BlameResponse {
    pub items: Vec<BlameDto>,
}

// ----------------------------------------------------------------------------- revert / revalidate

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RevertMemoryRequest {
    /// The revision whose content is restored as a NEW revision.
    pub to_revision: u64,
    /// Required: the current revision this request is based on.
    pub expected_revision: u64,
    /// Re-confirm the restored memory (needs the verify permission). Default: the result is unverified.
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub impact_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RevertCommitRequest {
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub impact_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RevalidateRequest {
    pub expected_revision: u64,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CommitResultDto {
    pub commit: CommitDto,
    pub memories: Vec<MemoryDto>,
    pub validity_changes: Vec<ValidityChangeDto>,
    pub replayed: bool,
}

impl From<&CommitResult> for CommitResultDto {
    fn from(c: &CommitResult) -> Self {
        Self {
            commit: (&c.commit).into(),
            memories: c.records.iter().map(Into::into).collect(),
            validity_changes: c.validity.iter().map(Into::into).collect(),
            replayed: c.replayed,
        }
    }
}

// ----------------------------------------------------------------------------- evidence

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRequest {
    /// Revision to bind to (default: current).
    #[serde(default)]
    pub revision: Option<u64>,
    /// One of [`EvidenceKindDto`], exactly as written (case-sensitive; M1 aliases such as `url`
    /// or `other` are NOT accepted here). Any other value is `400 INVALID_ARGUMENT` with
    /// `error.field = "kind"` and nothing is recorded.
    #[schema(value_type = EvidenceKindDto)]
    pub kind: String,
    pub reference: String,
    #[serde(default)]
    pub digest_sha256: Option<String>,
    /// Optional bytes (not stored): hashed and compared with the digest; a match records the
    /// evidence as `integrity_checked`, which proves equality of bytes and nothing more.
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

impl EvidenceRequest {
    pub fn into_core(self) -> Result<EvidenceInput, ServiceError> {
        let kind = EvidenceKind::parse(&self.kind).ok_or_else(|| {
            ServiceError::invalid(
                "kind",
                "must be one of: user_decision, agent_assertion, tool_result, test_result, file_content, git_commit, external_source",
            )
        })?;
        Ok(EvidenceInput {
            revision: self.revision,
            kind,
            reference: self.reference,
            digest_sha256: self.digest_sha256,
            content: self.content,
            note: self.note,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyEvidenceRequest {
    /// `verified` (or `user_approved` for user_decision evidence) or `rejected`.
    pub state: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EvidenceWriteResponse {
    pub evidence: EvidenceRecordDto,
    pub commit: Option<CommitDto>,
    pub replayed: bool,
    pub validity_changes: Vec<ValidityChangeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EvidenceList {
    pub items: Vec<EvidenceRecordDto>,
}

// ----------------------------------------------------------------------------- relations

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RelationRequest {
    pub kind: String,
    /// "src KIND dst": for `depends_on`, src needs dst.
    pub src: String,
    pub dst: String,
    /// Dependencies only: `revision` (default, bound to dst's current revision) or `identity`.
    #[serde(default)]
    pub track: Option<String>,
}

impl RelationRequest {
    pub fn into_core(self) -> Result<RelationInput, ServiceError> {
        let kind = RelationKind::parse(&self.kind).ok_or_else(|| {
            ServiceError::invalid(
                "kind",
                "must be one of: related_to, depends_on, derived_from, supports, contradicts, supersedes",
            )
        })?;
        let track = match self.track.as_deref() {
            None | Some("revision") => Track::Revision,
            Some("identity") => Track::Identity,
            Some(_) => return Err(ServiceError::invalid("track", "revision or identity")),
        };
        if self.track.is_some() && !kind.is_dependency() {
            return Err(ServiceError::invalid(
                "track",
                "only depends_on and derived_from can be bound",
            ));
        }
        Ok(RelationInput {
            kind,
            src: self.src,
            dst: self.dst,
            track,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RelationWriteResponse {
    pub relation: RelationDto,
    pub commit: Option<CommitDto>,
    pub replayed: bool,
    pub validity_changes: Vec<ValidityChangeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RelationList {
    pub items: Vec<RelationDto>,
}

// ----------------------------------------------------------------------------- impact

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImpactRequest {
    /// `update`, `archive`, `revert`, `revalidate` or `revert_commit`.
    pub proposal: String,
    /// The revision the change would be based on (all proposals except `revert_commit`).
    #[serde(default)]
    pub expected_revision: Option<u64>,
    /// For `update`: the fields to change (same shape as a PATCH, without expected_revision).
    #[serde(default)]
    pub update: Option<ImpactUpdateFields>,
    /// For `revert`.
    #[serde(default)]
    pub to_revision: Option<u64>,
    /// For `revert_commit`: the commit reference.
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub confirm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ImpactNodeDto {
    pub memory_id: String,
    pub title: String,
    pub depth: u32,
    pub reason: String,
    pub path: Vec<String>,
    pub current_validity: String,
    pub already_marked: bool,
    /// Carries user authority or is confirmed: it will be flagged for review, never rewritten.
    pub protected: bool,
}

impl From<&ImpactNode> for ImpactNodeDto {
    fn from(n: &ImpactNode) -> Self {
        Self {
            memory_id: n.memory_id.clone(),
            title: n.title.clone(),
            depth: n.depth,
            reason: n.reason.clone(),
            path: n.path.clone(),
            current_validity: n.current_validity.as_str().into(),
            already_marked: n.already_marked,
            protected: n.protected,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UnaffectedSupportDto {
    pub dependent: String,
    pub supports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UnaffectedEdgeDto {
    pub support: String,
    pub dependent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ImpactReportDto {
    pub workspace_id: String,
    pub memory_id: String,
    pub proposal: String,
    pub current_revision: u64,
    pub proposed_revision: Option<u64>,
    pub diff: Option<BodyDiffDto>,
    pub semantic: bool,
    pub direct_dependents: Vec<ImpactNodeDto>,
    pub transitive_dependents: Vec<ImpactNodeDto>,
    pub proposed_validity_changes: Vec<ValidityChangeDto>,
    pub evidence: Vec<EvidenceRecordDto>,
    pub unaffected_support: Vec<UnaffectedSupportDto>,
    pub unaffected_edges: Vec<UnaffectedEdgeDto>,
    pub conflicts: Vec<String>,
    pub warnings: Vec<String>,
    /// The traversal limit was reached: the real change would be refused.
    pub truncated: bool,
    /// Pass as `impact_token` when writing; a changed dependency closure makes the write fail
    /// with STALE_PREVIEW.
    pub state_token: String,
}

impl From<&ImpactReport> for ImpactReportDto {
    fn from(r: &ImpactReport) -> Self {
        Self {
            workspace_id: r.workspace_id.clone(),
            memory_id: r.memory_id.clone(),
            proposal: r.proposal.clone(),
            current_revision: r.current_revision,
            proposed_revision: r.proposed_revision,
            diff: r.diff.as_ref().map(Into::into),
            semantic: r.semantic,
            direct_dependents: r.direct_dependents.iter().map(Into::into).collect(),
            transitive_dependents: r.transitive_dependents.iter().map(Into::into).collect(),
            proposed_validity_changes: r.proposed_validity_changes.iter().map(Into::into).collect(),
            evidence: r.evidence.iter().map(Into::into).collect(),
            unaffected_support: r
                .unaffected_support
                .iter()
                .map(|u| UnaffectedSupportDto {
                    dependent: u.dependent.clone(),
                    supports: u.supports.clone(),
                })
                .collect(),
            unaffected_edges: r
                .unaffected_edges
                .iter()
                .map(|(s, d)| UnaffectedEdgeDto {
                    support: s.clone(),
                    dependent: d.clone(),
                })
                .collect(),
            conflicts: r.conflicts.clone(),
            warnings: r.warnings.clone(),
            truncated: r.truncated,
            state_token: r.state_token.clone(),
        }
    }
}

// ----------------------------------------------------------------------------- tokens

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RotateTokenResponse {
    pub principal_id: String,
    /// Shown exactly once; the previous token stopped working immediately.
    pub token: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImpactUpdateFields {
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
    #[serde(default, deserialize_with = "crate::double_option")]
    #[schema(value_type = Option<String>)]
    pub valid_from: Option<Option<String>>,
    #[serde(default, deserialize_with = "crate::double_option")]
    #[schema(value_type = Option<String>)]
    pub valid_to: Option<Option<String>>,
}

impl ImpactRequest {
    /// Translate the request into the service's proposal type.
    pub fn into_proposal(self) -> Result<memory_core::Proposal, ServiceError> {
        use memory_core::Proposal;
        let need = |v: Option<u64>, f: &str| {
            v.ok_or_else(|| ServiceError::invalid(f, "required for this proposal"))
        };
        Ok(match self.proposal.as_str() {
            "update" => {
                let u = self.update.unwrap_or_default();
                let req = crate::UpdateMemoryRequest {
                    origin_session_id: None,
                    expected_revision: need(self.expected_revision, "expected_revision")?,
                    kind: u.kind,
                    title: u.title,
                    content: u.content,
                    importance: u.importance,
                    pinned: u.pinned,
                    verification: u.verification,
                    evidence: None,
                    valid_from: u.valid_from,
                    valid_to: u.valid_to,
                    message: None,
                    impact_token: None,
                };
                Proposal::Update(req.into_core()?)
            }
            "archive" => Proposal::Archive {
                expected_revision: need(self.expected_revision, "expected_revision")?,
            },
            "revert" => Proposal::Revert {
                to_revision: need(self.to_revision, "to_revision")?,
                expected_revision: need(self.expected_revision, "expected_revision")?,
                confirm: self.confirm,
            },
            "revalidate" => Proposal::Revalidate {
                expected_revision: need(self.expected_revision, "expected_revision")?,
            },
            "revert_commit" => Proposal::RevertCommit {
                reference: self
                    .commit
                    .ok_or_else(|| ServiceError::invalid("commit", "required for this proposal"))?,
                confirm: self.confirm,
            },
            _ => {
                return Err(ServiceError::invalid(
                    "proposal",
                    "must be one of: update, archive, revert, revalidate, revert_commit",
                ));
            }
        })
    }
}
