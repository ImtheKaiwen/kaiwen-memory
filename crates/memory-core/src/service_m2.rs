//! M2 operations of the application service: version control, evidence, relations, revalidation,
//! revert, the Impact Analyzer and token administration. Same rules as every other write: access
//! check first, validation, trust rules, one atomic commit through the storage port.

use super::*;
use crate::deps::{Seed, seed_for_change};
use crate::diff::{BodyDiff, FieldBlame, blame, diff_bodies};

/// A memory is protected when it carries user authority (decision, preference, verified result)
/// or has been confirmed: ordinary agents may not alter or hide it.
fn protected(r: &MemoryRecord) -> bool {
    user_authority(r.body.kind) || r.body.verification != Verification::Unverified
}

#[derive(Clone, Debug)]
pub struct EvidenceInput {
    /// Revision to bind to (default: the current revision).
    pub revision: Option<u64>,
    pub kind: EvidenceKind,
    pub reference: String,
    /// Hex SHA-256 of the referenced content, if known.
    pub digest_sha256: Option<String>,
    /// Optional bytes (at most the content limit): the service hashes them and, when they match
    /// the digest, records the evidence as `integrity_checked`. They are NOT stored.
    pub content: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    /// Bind a dependency to the current revision of its target (default).
    Revision,
    /// Track the target's identity across revisions.
    Identity,
}

#[derive(Clone, Debug)]
pub struct RelationInput {
    pub kind: RelationKind,
    pub src: String,
    pub dst: String,
    pub track: Track,
}

#[derive(Clone, Debug)]
pub struct CommitResult {
    pub commit: CommitInfo,
    pub records: Vec<MemoryRecord>,
    pub validity: Vec<ValidityChange>,
    pub replayed: bool,
}

#[derive(Clone, Debug)]
pub struct RevisionDiff {
    pub memory_id: String,
    pub from_rev: Option<u64>,
    pub to_rev: u64,
    pub diff: BodyDiff,
}

#[derive(Clone, Debug)]
pub struct MemoryDiff {
    pub memory_id: String,
    pub op: ChangeOp,
    pub before_rev: Option<u64>,
    pub after_rev: u64,
    pub diff: BodyDiff,
}

#[derive(Clone, Debug)]
pub struct CommitDiff {
    pub commit: CommitSummary,
    pub memories: Vec<MemoryDiff>,
}

#[derive(Clone, Debug)]
pub struct RotatedToken {
    pub principal_id: String,
    /// Shown once; only its hash is stored.
    pub token: String,
}

/// What an impact preview evaluates.
#[derive(Clone, Debug)]
pub enum Proposal {
    Update(MemoryPatch),
    Archive {
        expected_revision: u64,
    },
    Revert {
        to_revision: u64,
        expected_revision: u64,
        confirm: bool,
    },
    Revalidate {
        expected_revision: u64,
    },
    RevertCommit {
        reference: String,
        confirm: bool,
    },
}

#[derive(Clone, Debug)]
pub struct ImpactNode {
    pub memory_id: String,
    pub title: String,
    pub depth: u32,
    pub reason: String,
    pub path: Vec<String>,
    pub current_validity: Validity,
    pub already_marked: bool,
    /// User-authority or confirmed: flagged for review, never rewritten.
    pub protected: bool,
}

#[derive(Clone, Debug)]
pub struct UnaffectedSupport {
    pub dependent: String,
    /// Other valid supports of an affected dependent that this change does not touch.
    pub supports: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ImpactReport {
    pub workspace_id: String,
    pub memory_id: String,
    pub proposal: String,
    pub current_revision: u64,
    pub proposed_revision: Option<u64>,
    pub diff: Option<BodyDiff>,
    pub semantic: bool,
    pub direct_dependents: Vec<ImpactNode>,
    pub transitive_dependents: Vec<ImpactNode>,
    pub proposed_validity_changes: Vec<ValidityChange>,
    pub evidence: Vec<EvidenceRecord>,
    pub unaffected_support: Vec<UnaffectedSupport>,
    /// Edges examined and found NOT affected: `(support, dependent)`.
    pub unaffected_edges: Vec<(String, String)>,
    pub conflicts: Vec<String>,
    pub warnings: Vec<String>,
    pub truncated: bool,
    /// Pass back as `impact_token` when committing; the write is refused if the closure moved.
    pub state_token: String,
}

struct PlannedChange {
    memory_id: String,
    old: RevisionBody,
    new: RevisionBody,
    new_rev: u64,
}

fn valid_tag(n: &str) -> bool {
    (1..=64).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !n.bytes().all(|b| b.is_ascii_digit())
        && !n.eq_ignore_ascii_case("head")
}

impl<S: Store> MemoryService<S> {
    // ------------------------------------------------------------------ version control

    fn resolve(&self, ws: &str, reference: &str) -> Result<u64, E> {
        if reference.is_empty() || reference.len() > 100 || reference.chars().any(char::is_control)
        {
            return Err(E::invalid("commit", "invalid commit reference"));
        }
        self.store
            .resolve_commit(ws, reference)
            .map_err(map)?
            .ok_or(E::NotFound)
    }

    /// Commit log, newest first. With `memory_id`: only commits that touched that memory.
    pub fn log(
        &self,
        p: &Principal,
        ws: &str,
        memory_id: Option<&str>,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<CommitSummary>, E> {
        self.coherent(p, ws, || self.log_once(p, ws, memory_id, limit, cursor))
    }

    fn log_once(
        &self,
        p: &Principal,
        ws: &str,
        memory_id: Option<&str>,
        limit: Option<usize>,
        cursor: Option<&str>,
    ) -> Result<Page<CommitSummary>, E> {
        let vis = self.visibility(p, ws)?;
        if let Some(m) = memory_id {
            if !is_valid_id(m) {
                return Err(E::NotFound);
            }
            vis.require(m)?;
        }
        let limit = self.limit(limit)?;
        let before = cursor
            .map(|c| {
                c.parse::<u64>()
                    .map_err(|_| E::invalid("cursor", "invalid cursor"))
            })
            .transpose()?;
        let mut before = before;
        let mut items: Vec<CommitSummary> = Vec::new();
        loop {
            let batch = self
                .store
                .list_commits(ws, memory_id, before, limit + 1)
                .map_err(map)?;
            let exhausted = batch.len() < limit + 1;
            before = batch.last().map(|c| c.commit.seq);
            for c in batch {
                if self.commit_visible(&vis, &c)? {
                    items.push(c);
                }
            }
            if exhausted || items.len() > limit {
                break;
            }
        }
        let next_cursor = if items.len() > limit {
            items.truncate(limit);
            items.last().map(|c| c.commit.seq.to_string())
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    pub fn show_commit(
        &self,
        p: &Principal,
        ws: &str,
        reference: &str,
    ) -> Result<CommitSummary, E> {
        self.coherent(p, ws, || self.show_commit_once(p, ws, reference))
    }

    fn show_commit_once(
        &self,
        p: &Principal,
        ws: &str,
        reference: &str,
    ) -> Result<CommitSummary, E> {
        let vis = self.visibility(p, ws)?;
        let seq = self.resolve(ws, reference)?;
        let c = self
            .store
            .get_commit(ws, seq)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        if !self.commit_visible(&vis, &c)? {
            return Err(E::NotFound);
        }
        Ok(c)
    }

    pub fn diff_revisions(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<RevisionDiff, E> {
        let h = self.history(p, ws, id, true)?;
        let to_rev = to.unwrap_or(h.len() as u64);
        let find = |r: u64| h.iter().find(|e| e.rev == r).ok_or(E::NotFound);
        let new = find(to_rev)?;
        let from_rev = match from {
            Some(f) => Some(f),
            None => to_rev.checked_sub(1).filter(|r| *r >= 1),
        };
        let old = from_rev.map(find).transpose()?;
        Ok(RevisionDiff {
            memory_id: id.into(),
            from_rev,
            to_rev,
            diff: diff_bodies(old.map(|e| &e.body), &new.body),
        })
    }

    pub fn diff_commit(&self, p: &Principal, ws: &str, reference: &str) -> Result<CommitDiff, E> {
        self.coherent(p, ws, || self.diff_commit_once(p, ws, reference))
    }

    fn diff_commit_once(&self, p: &Principal, ws: &str, reference: &str) -> Result<CommitDiff, E> {
        let commit = self.show_commit_once(p, ws, reference)?;
        let mut memories = Vec::new();
        for c in &commit.changes {
            let h = self.store.history(ws, &c.memory_id).map_err(map)?;
            let new = h.iter().find(|e| e.rev == c.after_rev).ok_or(E::NotFound)?;
            let old = c.before_rev.and_then(|b| h.iter().find(|e| e.rev == b));
            memories.push(MemoryDiff {
                memory_id: c.memory_id.clone(),
                op: c.op,
                before_rev: c.before_rev,
                after_rev: c.after_rev,
                diff: diff_bodies(old.map(|e| &e.body), &new.body),
            });
        }
        Ok(CommitDiff { commit, memories })
    }

    pub fn blame(&self, p: &Principal, ws: &str, id: &str) -> Result<Vec<FieldBlame>, E> {
        let h = self.history(p, ws, id, true)?;
        Ok(blame(&h))
    }

    pub fn create_tag(
        &self,
        p: &Principal,
        ws: &str,
        name: &str,
        reference: Option<&str>,
        message: Option<String>,
    ) -> Result<Tag, E> {
        self.access(p, ws, Need::Write)?;
        if !valid_tag(name) {
            return Err(E::invalid(
                "name",
                "1-64 of letters, digits, '.', '_', '-'; not purely numeric and not 'head'",
            ));
        }
        let seq = self.resolve(ws, reference.unwrap_or("head"))?;
        self.show_commit(p, ws, &seq.to_string())?;
        let message = self.message(&message, "tag")?;
        match self
            .store
            .submit(WriteCommand::CreateTag {
                workspace_id: ws.into(),
                name: name.into(),
                commit_seq: seq,
                created_by: p.id.clone(),
                message,
                now_us: now_us(),
            })
            .map_err(map)?
        {
            WriteOutcome::Tag(t) => Ok(t),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn list_tags(&self, p: &Principal, ws: &str) -> Result<Vec<Tag>, E> {
        let vis = self.visibility(p, ws)?;
        let mut tags = Vec::new();
        for t in self.store.list_tags(ws).map_err(map)? {
            let visible = match self.store.get_commit(ws, t.commit_seq).map_err(map)? {
                Some(c) => self.commit_visible(&vis, &c)?,
                None => false,
            };
            if visible {
                tags.push(t);
            }
        }
        Ok(tags)
    }

    // ------------------------------------------------------------------ evidence

    fn check_digest(d: &str) -> bool {
        d.len() == 64
            && d.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    pub fn add_evidence(
        &self,
        p: &Principal,
        ws: &str,
        memory_id: &str,
        req: EvidenceInput,
        idem: Option<&str>,
    ) -> Result<Written<EvidenceRecord>, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        if !is_valid_id(memory_id) {
            return Err(E::NotFound);
        }
        let vis = self.visibility(p, ws)?;
        vis.require(memory_id)?;
        let cur = self
            .store
            .get_memory(ws, memory_id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        let rev = req.revision.unwrap_or(cur.rev);
        if rev == 0 || rev > cur.rev {
            return Err(E::invalid("revision", "unknown revision of this memory"));
        }
        let reference = req.reference.trim().to_string();
        if p.kind == PrincipalKind::Agent
            && (reference.starts_with("event:") || reference.starts_with("session:"))
        {
            return Err(E::Forbidden(
                "links to events and sessions are written by the service".into(),
            ));
        }
        if reference.is_empty() || reference.len() > 500 || reference.chars().any(char::is_control)
        {
            return Err(E::invalid(
                "reference",
                "1-500 characters, no control characters",
            ));
        }
        if req
            .note
            .as_ref()
            .is_some_and(|n| n.len() > 500 || n.chars().any(char::is_control))
        {
            return Err(E::invalid("note", "at most 500 characters"));
        }
        // a note is text others read with the record (ADR-0040)
        let screened = self.screened(p);
        let _one_writer = screened.then(|| self.extraction_guard());
        if let Some(note) = req.note.as_deref()
            && screened
            && !self.replayed(p, ws, idem.as_deref())?
        {
            self.screen_revision(p, ws, memory_id, None, &[note])?;
        }
        if p.kind == PrincipalKind::Agent && req.kind == EvidenceKind::UserDecision {
            return Err(E::Forbidden(
                "an agent cannot record user_decision evidence".into(),
            ));
        }
        let mut digest_hex = req.digest_sha256.clone();
        if let Some(d) = &digest_hex
            && !Self::check_digest(d)
        {
            return Err(E::invalid(
                "digest_sha256",
                "64 lowercase hexadecimal characters",
            ));
        }
        let mut state = EvidenceState::Asserted;
        if let Some(content) = &req.content {
            if content.len() > self.limits.max_content_bytes {
                return Err(E::PayloadTooLarge(format!(
                    "content exceeds {} bytes",
                    self.limits.max_content_bytes
                )));
            }
            let actual = sha256_hex(content.as_bytes());
            if let Some(d) = &digest_hex
                && *d != actual
            {
                return Err(E::invalid(
                    "digest_sha256",
                    "does not match the supplied content",
                ));
            }
            digest_hex = Some(actual);
            state = EvidenceState::IntegrityChecked;
        }
        let mut state_by = None;
        if req.kind == EvidenceKind::UserDecision && p.kind == PrincipalKind::User && grant.verify {
            state = EvidenceState::UserApproved;
            state_by = Some(p.id.clone());
        }
        let ev_id = new_id("ev");
        let d = digest(
            "evidence_add",
            ws,
            &serde_json::json!({"m": memory_id, "rev": rev, "kind": req.kind.as_str(), "ref": reference, "digest": digest_hex, "note": req.note}),
        );
        let ops = vec![CommitOp::AddEvidence(NewEvidence {
            id: ev_id,
            memory_id: memory_id.into(),
            memory_rev: rev,
            kind: req.kind,
            reference,
            digest_sha256: digest_hex,
            note: req.note,
            source_kind: Self::source(p),
            state,
            state_by,
        })];
        let (out, replayed) = self
            .submit_commit(self.commit_request(p, ws, idem, d, "add evidence".into(), ops, None))
            .map_err(|e| vis.error(e))?;
        let ev = out
            .evidence
            .into_iter()
            .next()
            .ok_or_else(|| E::Internal("commit without evidence".into()))?;
        Ok(Written {
            value: ev,
            commit: Some(out.commit),
            replayed,
            validity: vis.changes(out.validity),
        })
    }

    pub fn list_evidence(
        &self,
        p: &Principal,
        ws: &str,
        memory_id: &str,
        rev: Option<u64>,
    ) -> Result<Vec<EvidenceRecord>, E> {
        let vis = self.visibility(p, ws)?;
        if !is_valid_id(memory_id)
            || !vis.sees(memory_id)
            || self.store.get_memory(ws, memory_id).map_err(map)?.is_none()
        {
            return Err(E::NotFound);
        }
        self.store
            .list_evidence(ws, Some(memory_id), rev)
            .map_err(map)
    }

    /// Set the verification state of evidence. Only a USER principal with the verify permission
    /// may do this; an agent can never verify, approve or reject evidence (including its own).
    pub fn verify_evidence(
        &self,
        p: &Principal,
        ws: &str,
        evidence_id: &str,
        state: EvidenceState,
        note: Option<String>,
        idem: Option<&str>,
    ) -> Result<Written<EvidenceRecord>, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        if p.kind == PrincipalKind::Agent || !grant.verify {
            return Err(E::Forbidden(
                "only a user principal with the verify permission can verify or reject evidence"
                    .into(),
            ));
        }
        if !is_valid_id(evidence_id) {
            return Err(E::NotFound);
        }
        let ev = self
            .store
            .get_evidence(ws, evidence_id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        if ev.state == EvidenceState::Rejected {
            return Err(E::invalid("state", "rejected evidence is terminal"));
        }
        let allowed = match state {
            EvidenceState::Rejected => true,
            EvidenceState::UserApproved => ev.kind == EvidenceKind::UserDecision,
            EvidenceState::Verified => ev.kind != EvidenceKind::UserDecision,
            _ => false,
        };
        if !allowed {
            return Err(E::invalid(
                "state",
                "verified (not a user_decision), user_approved (user_decision only) or rejected",
            ));
        }
        if ev.state == state {
            return Err(E::invalid("state", "the evidence is already in that state"));
        }
        if note
            .as_ref()
            .is_some_and(|n| n.len() > 500 || n.chars().any(char::is_control))
        {
            return Err(E::invalid("note", "at most 500 characters"));
        }
        let d = digest(
            "evidence_state",
            ws,
            &serde_json::json!({"ev": evidence_id, "state": state.as_str(), "note": note}),
        );
        let ops = vec![CommitOp::SetEvidenceState {
            evidence_id: evidence_id.into(),
            state,
            note,
        }];
        let (out, replayed) = self.submit_commit(self.commit_request(
            p,
            ws,
            idem,
            d,
            format!("set evidence {}", state.as_str()),
            ops,
            None,
        ))?;
        let ev = out
            .evidence
            .into_iter()
            .next()
            .ok_or_else(|| E::Internal("commit without evidence".into()))?;
        Ok(Written {
            value: ev,
            commit: Some(out.commit),
            replayed,
            validity: out.validity,
        })
    }

    // ------------------------------------------------------------------ relations

    pub fn add_relation<'a>(
        &self,
        p: &Principal,
        ws: &str,
        input: RelationInput,
        idem: impl Into<Retry<'a>>,
    ) -> Result<Written<Relation>, E> {
        self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        for id in [&input.src, &input.dst] {
            if !is_valid_id(id) {
                return Err(E::invalid("memory", "unknown memory in this workspace"));
            }
        }
        if input.src == input.dst {
            return Err(E::invalid("dst", "a memory cannot relate to itself"));
        }
        let unknown = || E::invalid("memory", "unknown memory in this workspace");
        let vis = self.visibility(p, ws)?;
        if !vis.sees(&input.src) || !vis.sees(&input.dst) {
            return Err(unknown());
        }
        let (mut src, mut dst) = (input.src.clone(), input.dst.clone());
        if input.kind.is_symmetric() && src > dst {
            std::mem::swap(&mut src, &mut dst);
        }
        let s = self
            .store
            .get_memory(ws, &src)
            .map_err(map)?
            .ok_or_else(unknown)?;
        let d = self
            .store
            .get_memory(ws, &dst)
            .map_err(map)?
            .ok_or_else(unknown)?;
        if s.body.status == Status::Archived || d.body.status == Status::Archived {
            return Err(E::invalid(
                "memory",
                "relations can only be created between active memories",
            ));
        }
        if input.kind.is_dependency() && (d.validity != Validity::Current) {
            return Err(E::Blocked {
                code: "SUPPORT_NOT_VALID",
                message: "a dependency needs a valid current support".into(),
                items: vec![format!("{}: {}", d.id, d.validity.as_str())],
            });
        }
        if p.kind == PrincipalKind::Agent {
            let touches_authority = match input.kind {
                RelationKind::DependsOn | RelationKind::DerivedFrom => protected(&s),
                RelationKind::Contradicts | RelationKind::Supersedes => {
                    protected(&s) || protected(&d)
                }
                RelationKind::RelatedTo | RelationKind::Supports => false,
            };
            if touches_authority {
                return Err(E::Forbidden(
                    "an agent cannot create relations that change the validity or dependencies of a decision, preference, verified result or confirmed memory".into(),
                ));
            }
        }
        let dg = digest(
            "relation_add",
            ws,
            &serde_json::json!({"kind": input.kind.as_str(), "src": src, "dst": dst, "track": format!("{:?}", input.track)}),
        );
        let ops = vec![CommitOp::AddRelation(NewRelation {
            id: new_id("rel"),
            kind: input.kind,
            src,
            dst,
            src_rev: s.rev,
            dst_rev: d.rev,
            bind_revision: input.kind.is_dependency() && input.track == Track::Revision,
        })];
        let (out, replayed) = self
            .submit_commit(self.commit_request(
                p,
                ws,
                idem,
                dg,
                format!("add {} relation", input.kind.as_str()),
                ops,
                None,
            ))
            .map_err(|e| vis.error(e))?;
        let rel = out
            .relations
            .into_iter()
            .next()
            .ok_or_else(|| E::Internal("commit without relation".into()))?;
        Ok(Written {
            value: rel,
            commit: Some(out.commit),
            replayed,
            validity: vis.changes(out.validity),
        })
    }

    pub fn remove_relation(
        &self,
        p: &Principal,
        ws: &str,
        relation_id: &str,
        idem: Option<&str>,
    ) -> Result<Written<Relation>, E> {
        self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        if !is_valid_id(relation_id) {
            return Err(E::NotFound);
        }
        let rel = self
            .store
            .get_relation(ws, relation_id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        let vis = self.visibility(p, ws)?;
        vis.require(&rel.src)?;
        vis.require(&rel.dst)?;
        if p.kind == PrincipalKind::Agent {
            for id in [&rel.src, &rel.dst] {
                if let Some(m) = self.store.get_memory(ws, id).map_err(map)?
                    && protected(&m)
                {
                    return Err(E::Forbidden(
                        "an agent cannot remove relations of a decision, preference, verified result or confirmed memory".into(),
                    ));
                }
            }
        }
        let dg = digest(
            "relation_remove",
            ws,
            &serde_json::json!({"rel": relation_id}),
        );
        let ops = vec![CommitOp::RemoveRelation {
            relation_id: relation_id.into(),
        }];
        let (out, replayed) = self
            .submit_commit(self.commit_request(
                p,
                ws,
                idem,
                dg,
                format!("remove {} relation", rel.kind.as_str()),
                ops,
                None,
            ))
            .map_err(|e| vis.error(e))?;
        let rel = out
            .relations
            .into_iter()
            .next()
            .ok_or_else(|| E::Internal("commit without relation".into()))?;
        Ok(Written {
            value: rel,
            commit: Some(out.commit),
            replayed,
            validity: vis.changes(out.validity),
        })
    }

    pub fn list_relations(
        &self,
        p: &Principal,
        ws: &str,
        memory_id: Option<&str>,
        include_removed: bool,
    ) -> Result<Vec<Relation>, E> {
        let vis = self.visibility(p, ws)?;
        if let Some(m) = memory_id
            && (!is_valid_id(m)
                || !vis.sees(m)
                || self.store.get_memory(ws, m).map_err(map)?.is_none())
        {
            return Err(E::NotFound);
        }
        let mut rels = self
            .store
            .list_relations(ws, memory_id, include_removed)
            .map_err(map)?;
        rels.retain(|r| vis.sees(&r.src) && vis.sees(&r.dst));
        Ok(rels)
    }

    // ------------------------------------------------------------------ revalidate / revert

    fn revalidated_body(
        &self,
        p: &Principal,
        grant: Grant,
        cur: &MemoryRecord,
    ) -> Result<(RevisionBody, Vec<Evidence>), E> {
        if cur.validity != Validity::NeedsReview {
            return Err(E::invalid(
                "validity",
                "only a memory that needs review can be revalidated (disputed and superseded records are resolved by removing the relation)",
            ));
        }
        let mut b = cur.body.clone();
        // a confirmation survives only when a user with the verify permission re-affirms it
        let reaffirm = p.kind == PrincipalKind::User && grant.verify;
        if !reaffirm {
            b.verification = Verification::Unverified;
        }
        self.check_trust(p, grant, b.kind, b.verification, &b.evidence)?;
        Ok((b, vec![]))
    }

    /// Confirm that a memory flagged `needs_review` is still correct. Creates a new revision
    /// (same content), clears its review marks and rebinds its revision-bound dependencies to the
    /// current revisions of their supports; refused while a support is itself not valid.
    pub fn revalidate_memory(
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
        let principal = p.clone();
        self.mutate_with(
            p,
            ws,
            id,
            expected_revision,
            idem,
            &message,
            "revalidate memory",
            ChangeOp::Revalidate,
            None,
            |cur, grant| self.revalidated_body(&principal, grant, cur),
            serde_json::json!({"revalidate": true}),
        )
    }

    fn reverted_body(
        &self,
        p: &Principal,
        grant: Grant,
        target: &RevisionBody,
        confirm: bool,
    ) -> Result<RevisionBody, E> {
        let mut b = target.clone();
        // historical verification never becomes current verification by itself
        b.verification = Verification::Unverified;
        if confirm {
            b.verification = Verification::UserConfirmed;
        }
        self.check_trust(p, grant, b.kind, b.verification, &b.evidence)?;
        Ok(b)
    }

    /// Restore the content of an earlier revision as a NEW revision (history is never rewritten).
    #[allow(clippy::too_many_arguments)]
    pub fn revert_memory(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        to_revision: u64,
        expected_revision: u64,
        confirm: bool,
        message: Option<String>,
        idem: Option<&str>,
        impact_token: Option<String>,
    ) -> Result<Written<MemoryRecord>, E> {
        if expected_revision == 0 || to_revision == 0 {
            return Err(E::invalid("revision", "revisions start at 1"));
        }
        self.access(p, ws, Need::Write)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        self.visibility(p, ws)?.require(id)?;
        let h = self.store.history(ws, id).map_err(map)?;
        let target = h
            .iter()
            .find(|e| e.rev == to_revision)
            .ok_or_else(|| E::invalid("to_revision", "unknown revision of this memory"))?
            .body
            .clone();
        let principal = p.clone();
        self.mutate_with(
            p,
            ws,
            id,
            expected_revision,
            idem,
            &message,
            "revert memory",
            ChangeOp::Revert,
            impact_token,
            |_, grant| {
                Ok((
                    self.reverted_body(&principal, grant, &target, confirm)?,
                    vec![],
                ))
            },
            serde_json::json!({"to": to_revision, "confirm": confirm}),
        )
    }

    /// Undo the memory changes of one commit as a NEW commit. Refused with a structured
    /// `REVERT_CONFLICT` (nothing applied) if any affected memory changed after that commit.
    #[allow(clippy::too_many_arguments)]
    pub fn revert_commit(
        &self,
        p: &Principal,
        ws: &str,
        reference: &str,
        confirm: bool,
        message: Option<String>,
        idem: Option<&str>,
        impact_token: Option<String>,
    ) -> Result<CommitResult, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?;
        let seq = self.resolve(ws, reference)?;
        let target = self
            .store
            .get_commit(ws, seq)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        let vis = self.visibility(p, ws)?;
        if !self.commit_visible(&vis, &target)? {
            return Err(E::NotFound);
        }
        if target.changes.is_empty() {
            return Err(E::invalid(
                "commit",
                "the commit contains no memory changes to revert",
            ));
        }
        let message = self.message(
            &message,
            &format!("revert commit {}", target.commit.commit_id),
        )?;
        let mut conflicts = Vec::new();
        let mut ops = Vec::new();
        for c in &target.changes {
            let cur = self
                .store
                .get_memory(ws, &c.memory_id)
                .map_err(map)?
                .ok_or(E::NotFound)?;
            if cur.rev != c.after_rev {
                conflicts.push(format!(
                    "{}: changed after this commit (current revision {}, the commit produced revision {})",
                    c.memory_id, cur.rev, c.after_rev
                ));
                continue;
            }
            if p.kind == PrincipalKind::Agent && protected(&cur) {
                return Err(E::Forbidden("agents cannot modify or archive decisions, preferences, verified results or confirmed memories".into()));
            }
            let body = match c.before_rev {
                None => {
                    if cur.body.status == Status::Archived {
                        conflicts.push(format!("{}: already archived", c.memory_id));
                        continue;
                    }
                    let mut b = cur.body.clone();
                    b.status = Status::Archived;
                    b
                }
                Some(before) => {
                    let h = self.store.history(ws, &c.memory_id).map_err(map)?;
                    let t = h.iter().find(|e| e.rev == before).ok_or(E::NotFound)?;
                    self.reverted_body(p, grant, &t.body, confirm)?
                }
            };
            if body == cur.body {
                continue;
            }
            ops.push(CommitOp::Memory(MemoryChange::Update {
                memory_id: c.memory_id.clone(),
                expected_rev: cur.rev,
                op: ChangeOp::Revert,
                body,
            }));
        }
        let dg = digest(
            "revert_commit",
            ws,
            &serde_json::json!({"commit": target.commit.commit_id, "confirm": confirm}),
        );
        if !conflicts.is_empty() && idem.is_none() {
            return Err(E::Blocked {
                code: "REVERT_CONFLICT",
                message: "later changes conflict with this revert: nothing was applied".into(),
                items: conflicts,
            });
        }
        if ops.is_empty() && conflicts.is_empty() {
            return Err(E::invalid(
                "request",
                "no change: the revert would not alter any memory",
            ));
        }
        if !conflicts.is_empty() {
            // Only reachable with an idempotency key. Nothing may be applied: submit a probe that
            // can only succeed as a REPLAY of an earlier identical request (the storage layer
            // answers replays before anything else); otherwise it fails and we report the conflict.
            ops = vec![CommitOp::RemoveRelation {
                relation_id: "rel_replay_probe".into(),
            }];
        }
        let r =
            self.submit_commit(self.commit_request(p, ws, idem, dg, message, ops, impact_token));
        let (out, replayed) = match r {
            Err(E::NotFound | E::Conflict { .. }) if !conflicts.is_empty() => {
                return Err(E::Blocked {
                    code: "REVERT_CONFLICT",
                    message: "later changes conflict with this revert: nothing was applied".into(),
                    items: conflicts,
                });
            }
            other => other.map_err(|e| vis.error(e))?,
        };
        Ok(CommitResult {
            commit: out.commit,
            // dependents of the reverted records may themselves be withheld
            records: out
                .records
                .into_iter()
                .filter(|r| vis.sees(&r.id))
                .map(|r| vis.record(r))
                .collect(),
            validity: vis.changes(out.validity),
            replayed,
        })
    }

    // ------------------------------------------------------------------ impact analyzer

    fn planned_changes(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        proposal: &Proposal,
        conflicts: &mut Vec<String>,
    ) -> Result<(MemoryRecord, Vec<PlannedChange>, String, Option<BodyDiff>), E> {
        let grant = self.access(p, ws, Need::Read)?;
        // a preview needs only read access, but reports what the caller could NOT do
        let can_write = p.is_admin
            || self
                .store
                .grant(&p.id, ws)
                .map_err(map)?
                .is_some_and(|g| g.write);
        if !can_write {
            conflicts.push(
                "the caller has no write permission: the change itself would be refused".into(),
            );
        }
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let cur = self
            .store
            .get_memory(ws, id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        if p.kind == PrincipalKind::Agent && protected(&cur) {
            conflicts.push("protected: agents cannot modify or archive decisions, preferences, verified results or confirmed memories".into());
        }
        let expected = match proposal {
            Proposal::Update(patch) => patch.expected_revision,
            Proposal::Archive { expected_revision }
            | Proposal::Revert {
                expected_revision, ..
            }
            | Proposal::Revalidate { expected_revision } => *expected_revision,
            Proposal::RevertCommit { .. } => cur.rev,
        };
        if expected != cur.rev {
            conflicts.push(format!(
                "revision conflict: expected {expected}, current {}",
                cur.rev
            ));
        }
        let rev = cur.rev + 1;
        let mut out = Vec::new();
        let (label, body) = match proposal {
            Proposal::Update(patch) => (
                "update",
                self.patched_body(p, grant, &cur, patch).map(|(b, _)| b),
            ),
            Proposal::Archive { .. } => {
                let mut b = cur.body.clone();
                b.status = Status::Archived;
                ("archive", Ok(b))
            }
            Proposal::Revert {
                to_revision,
                confirm,
                ..
            } => {
                let h = self.store.history(ws, id).map_err(map)?;
                match h.iter().find(|e| e.rev == *to_revision) {
                    Some(t) => ("revert", self.reverted_body(p, grant, &t.body, *confirm)),
                    None => {
                        return Err(E::invalid("to_revision", "unknown revision of this memory"));
                    }
                }
            }
            Proposal::Revalidate { .. } => (
                "revalidate",
                self.revalidated_body(p, grant, &cur).map(|(b, _)| b),
            ),
            Proposal::RevertCommit { reference, confirm } => {
                let seq = self.resolve(ws, reference)?;
                let c = self
                    .store
                    .get_commit(ws, seq)
                    .map_err(map)?
                    .ok_or(E::NotFound)?;
                let mut diff = None;
                for ch in &c.changes {
                    let Some(cr) = self.store.get_memory(ws, &ch.memory_id).map_err(map)? else {
                        continue;
                    };
                    if cr.rev != ch.after_rev {
                        conflicts.push(format!("{}: changed after this commit", ch.memory_id));
                        continue;
                    }
                    let nb = match ch.before_rev {
                        None => {
                            let mut b = cr.body.clone();
                            b.status = Status::Archived;
                            b
                        }
                        Some(before) => {
                            let h = self.store.history(ws, &ch.memory_id).map_err(map)?;
                            match h.iter().find(|e| e.rev == before) {
                                Some(t) => match self.reverted_body(p, grant, &t.body, *confirm) {
                                    Ok(b) => b,
                                    Err(e) => {
                                        conflicts.push(format!("{}: {e}", ch.memory_id));
                                        continue;
                                    }
                                },
                                None => continue,
                            }
                        }
                    };
                    if ch.memory_id == id {
                        diff = Some(diff_bodies(Some(&cr.body), &nb));
                    }
                    out.push(PlannedChange {
                        memory_id: ch.memory_id.clone(),
                        old: cr.body.clone(),
                        new: nb,
                        new_rev: cr.rev + 1,
                    });
                }
                return Ok((cur, out, "revert_commit".into(), diff));
            }
        };
        let diff = match body {
            Ok(new) => {
                let d = diff_bodies(Some(&cur.body), &new);
                out.push(PlannedChange {
                    memory_id: id.into(),
                    old: cur.body.clone(),
                    new,
                    new_rev: rev,
                });
                Some(d)
            }
            Err(E::Forbidden(m)) => {
                conflicts.push(m);
                None
            }
            Err(e) => return Err(e),
        };
        Ok((cur, out, label.into(), diff))
    }

    /// Read-only preview of what a change would do: affected dependents (direct and transitive),
    /// proposed validity changes, evidence, unaffected independent support, conflicts and
    /// traversal limits. Nothing is written. `state_token` binds a later commit to this preview.
    pub fn impact(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        proposal: Proposal,
    ) -> Result<ImpactReport, E> {
        let vis = self.visibility(p, ws)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        vis.require(id)?;
        if let Proposal::RevertCommit { reference, .. } = &proposal {
            self.show_commit(p, ws, reference)?;
        }
        let mut conflicts = Vec::new();
        let (cur, changes, label, diff) =
            self.planned_changes(p, ws, id, &proposal, &mut conflicts)?;
        let seeds: Vec<Seed> = changes
            .iter()
            .filter_map(|c| seed_for_change(&c.memory_id, &c.old, &c.new, c.new_rev))
            .collect();
        let res = self
            .store
            .impact(ws, &seeds, &self.limits.dependency)
            .map_err(map)?;
        let plan = res.plan;
        let node = |m: &crate::deps::PlannedMark| -> Result<ImpactNode, E> {
            let rec = self.store.get_memory(ws, &m.memory_id).map_err(map)?;
            Ok(ImpactNode {
                memory_id: m.memory_id.clone(),
                title: rec
                    .as_ref()
                    .map(|r| r.body.title.clone())
                    .unwrap_or_default(),
                depth: m.depth,
                reason: m.reason.clone(),
                path: m.path.clone(),
                current_validity: rec.as_ref().map_or(Validity::Current, |r| r.validity),
                already_marked: m.already_marked,
                protected: rec.as_ref().is_some_and(protected),
            })
        };
        let (mut direct, mut transitive) = (Vec::new(), Vec::new());
        let mut changes_v = Vec::new();
        for m in &plan.marks {
            let n = node(m)?;
            if !m.already_marked {
                changes_v.push(ValidityChange {
                    memory_id: m.memory_id.clone(),
                    from: n.current_validity,
                    to: Validity::NeedsReview,
                    reason: m.reason.clone(),
                    mark_id: None,
                    depth: m.depth,
                    path: m.path.clone(),
                });
            }
            if m.depth == 1 {
                direct.push(n);
            } else {
                transitive.push(n);
            }
        }
        // other valid supports of affected dependents that this change does not touch
        let affected: std::collections::HashSet<&str> = plan
            .marks
            .iter()
            .map(|m| m.memory_id.as_str())
            .chain(seeds.iter().map(|s| s.memory_id.as_str()))
            .collect();
        let mut unaffected_support = Vec::new();
        for m in &plan.marks {
            let rels = self
                .store
                .list_relations(ws, Some(&m.memory_id), false)
                .map_err(map)?;
            let mut sup = Vec::new();
            for r in rels
                .iter()
                .filter(|r| r.kind.is_dependency() && r.src == m.memory_id)
            {
                if affected.contains(r.dst.as_str()) {
                    continue;
                }
                if let Some(d) = self.store.get_memory(ws, &r.dst).map_err(map)?
                    && d.validity == Validity::Current
                    && d.body.status == Status::Active
                {
                    sup.push(r.dst.clone());
                }
            }
            if !sup.is_empty() {
                unaffected_support.push(UnaffectedSupport {
                    dependent: m.memory_id.clone(),
                    supports: sup,
                });
            }
        }
        let mut warnings = Vec::new();
        if plan.truncated {
            warnings.push(format!(
                "traversal limit reached ({} memories / depth {}): the real change would be REFUSED until the closure is smaller",
                self.limits.dependency.max_nodes, self.limits.dependency.max_depth
            ));
        }
        let semantic = changes
            .iter()
            .any(|c| crate::deps::is_semantic_change(&c.old, &c.new));
        if !semantic && !changes.is_empty() {
            warnings.push("metadata-only change: nothing is invalidated".into());
        }
        let evidence = self
            .store
            .list_evidence(ws, Some(id), Some(cur.rev))
            .map_err(map)?;
        // withheld records are absent from the preview, not summarised
        for list in [&mut direct, &mut transitive] {
            list.retain(|n| vis.sees(&n.memory_id));
            for n in list.iter_mut() {
                if !n.path.iter().all(|x| vis.sees(x)) {
                    n.path.clear();
                }
            }
        }
        let changes_v = vis.changes(changes_v);
        unaffected_support.retain(|u| vis.sees(&u.dependent));
        for u in &mut unaffected_support {
            u.supports.retain(|x| vis.sees(x));
        }
        let mut unaffected_edges = plan.unaffected.clone();
        unaffected_edges.retain(|(a, b)| vis.sees(a) && vis.sees(b));
        conflicts.retain(|c| {
            vis.unrestricted()
                || c.split_once(':')
                    .is_none_or(|(m, _)| !m.starts_with("mem_") || vis.sees(m))
        });
        Ok(ImpactReport {
            workspace_id: ws.into(),
            memory_id: id.into(),
            proposal: label,
            current_revision: cur.rev,
            proposed_revision: changes
                .iter()
                .find(|c| c.memory_id == id)
                .map(|c| c.new_rev),
            diff,
            semantic,
            direct_dependents: direct,
            transitive_dependents: transitive,
            proposed_validity_changes: changes_v,
            evidence,
            unaffected_support,
            unaffected_edges,
            conflicts,
            warnings,
            truncated: plan.truncated,
            state_token: plan.token,
        })
    }

    // ------------------------------------------------------------------ token administration

    /// Limit (or unlimit) how long an AGENT principal's token authenticates. Administrator only,
    /// so a client cannot extend its own lifetime; rotation does not change the expiry.
    pub fn set_token_expiry(
        &self,
        p: &Principal,
        principal_id: &str,
        expires_in_seconds: Option<u64>,
    ) -> Result<Option<i64>, E> {
        if !p.is_admin {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        if !is_valid_id(principal_id) {
            return Err(E::NotFound);
        }
        let target = self
            .store
            .principal(principal_id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        if target.kind != PrincipalKind::Agent {
            return Err(E::invalid("principal_id", "only agent tokens can expire"));
        }
        if expires_in_seconds.is_some_and(|s| s > 366 * 24 * 3600) {
            return Err(E::invalid("expires_in_seconds", "at most one year"));
        }
        let at = expires_in_seconds.map(|s| now_us() + s as i64 * 1_000_000);
        self.store
            .submit(WriteCommand::SetTokenExpiry {
                principal_id: principal_id.into(),
                expires_at_us: at,
            })
            .map_err(map)?;
        Ok(at)
    }

    /// Replace a principal's token; the old token stops working at once. A principal may rotate
    /// its own token; an administrator any token.
    pub fn rotate_token(&self, p: &Principal, principal_id: &str) -> Result<RotatedToken, E> {
        if !is_valid_id(principal_id) {
            return Err(E::NotFound);
        }
        if !p.is_admin && p.id != principal_id {
            return Err(E::NotFound);
        }
        if !self.store.principal_exists(principal_id).map_err(map)? {
            return Err(E::NotFound);
        }
        let token = new_token();
        self.store
            .submit(WriteCommand::RotateToken {
                principal_id: principal_id.into(),
                new_token_sha256: token_hash(&token),
                now_us: now_us(),
            })
            .map_err(map)?;
        Ok(RotatedToken {
            principal_id: principal_id.into(),
            token,
        })
    }

    /// Disable a principal: its token stops working; its history and provenance stay.
    pub fn revoke_principal(&self, p: &Principal, principal_id: &str) -> Result<(), E> {
        if !p.is_admin {
            return Err(E::Forbidden("administrator permission required".into()));
        }
        if !is_valid_id(principal_id) || !self.store.principal_exists(principal_id).map_err(map)? {
            return Err(E::NotFound);
        }
        if principal_id == p.id {
            return Err(E::invalid(
                "principal_id",
                "you cannot revoke the principal you are using (rotate its token instead)",
            ));
        }
        self.store
            .submit(WriteCommand::DisablePrincipal {
                principal_id: principal_id.into(),
                now_us: now_us(),
            })
            .map_err(map)?;
        Ok(())
    }
}
