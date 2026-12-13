//! M5-I (ADR-0054): merge preview, the conflict inbox, applying a merge or a cherry-pick, and merge
//! provenance, in the application service. The plan is computed by the store in one transaction;
//! here it is disclosed (a reader sees only what its destination may receive, and is not told that
//! there is more) and its application is authorized: only a human maintainer applies.

use super::branch_svc::Reader;
use super::*;
use crate::branch::{BranchCommand, BranchData, BranchOutcome, BranchQuery, MergeParents};
use crate::merge::{
    Conflict, Decision, MemoryMerge, MergePlan, RelationMerge, Review, Side, Skipped, Subject,
    set_field,
};
use crate::validity::ValidityChange;

/// A merge as its reader may see it. Nothing was written.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MergePreview {
    pub branch_id: String,
    /// The branch commit being picked; `None`: the whole branch.
    pub pick: Option<u64>,
    /// Commit numbers and the policy revision move with changes a restricted reader may not know
    /// of: such a reader is told none of them.
    pub base_seq: Option<u64>,
    pub main_head: Option<u64>,
    pub branch_head: Option<u64>,
    pub policy_revision: Option<u64>,
    pub changes: Vec<MemoryMerge>,
    pub relations: Vec<RelationMerge>,
    pub conflicts: Vec<Conflict>,
    /// Branch content that does not enter main, with the reason.
    pub skipped: Vec<Skipped>,
    /// Records the merge marks for review because a support did not come along. What rests on
    /// them, or on any changed record, is marked by the dependency engine when the merge applies.
    pub reviews: Vec<Review>,
    /// No conflict the reader may see is undecided.
    pub ready: bool,
    /// The caller may apply it. `token` is then what applying needs: it binds the application to
    /// exactly this preview.
    pub may_apply: bool,
    pub token: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MergeApplied {
    /// Both parents of the new commit of main.
    pub parents: MergeParents,
    /// Records the merge changed or created on main.
    pub changed: Vec<String>,
    /// Validity transitions the dependency engine made in the same commit.
    pub validity: Vec<ValidityChange>,
    pub replayed: bool,
}

impl<S: Store> MemoryService<S> {
    /// The internal plan, the reader it was made for, and whether it is complete for that reader.
    fn merge_plan(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<u64>,
    ) -> Result<(MergePlan, Reader), E> {
        let (r, reader) = self.branch_query(p, ws, branch, &BranchQuery::Plan { pick })?;
        match r.data {
            BranchData::Plan(plan) => Ok((*plan, reader)),
            _ => Err(E::Internal("unexpected answer".into())),
        }
    }

    /// `pick`: a branch commit (number or id) the reader may see.
    fn picked(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<&str>,
    ) -> Result<Option<u64>, E> {
        match pick {
            None => Ok(None),
            // `head` is the newest commit this reader may see: the branch's own head number would
            // tell a restricted reader that there are others after it
            Some("head") => self
                .branch_log(p, ws, branch, Some(1), None)?
                .first()
                .map(|e| Some(e.commit.seq))
                .ok_or(E::NotFound),
            Some(x) => match self.branch_at(p, ws, branch, x)? {
                Some(0) | None => Err(E::NotFound),
                n => Ok(n),
            },
        }
    }

    fn disclose(plan: MergePlan, reader: &Reader) -> MergePreview {
        let sees =
            |id: &str| reader.sees(plan.labels.get(id).copied().unwrap_or(Privacy::LocalOnly));
        let number = |n: u64| reader.unrestricted().then_some(n);
        let conflicts: Vec<Conflict> = plan
            .conflicts
            .iter()
            .filter(|c| c.involved.iter().all(|id| sees(id)))
            .cloned()
            .collect();
        let undecided = conflicts
            .iter()
            .any(|c| c.state != crate::merge::ConflictState::Resolved);
        MergePreview {
            branch_id: plan.branch_id.clone(),
            pick: plan.pick,
            base_seq: number(plan.base_seq),
            main_head: number(plan.main_head),
            branch_head: number(plan.branch_head),
            policy_revision: number(plan.policy_revision),
            changes: plan
                .memories
                .iter()
                .filter(|m| sees(&m.memory_id))
                .cloned()
                .collect(),
            relations: plan
                .relations
                .iter()
                .filter(|r| match r {
                    RelationMerge::Add { src, dst, .. }
                    | RelationMerge::Remove { src, dst, .. } => sees(src) && sees(dst),
                })
                .cloned()
                .collect(),
            skipped: plan
                .skipped
                .iter()
                .filter(|s| sees(&s.memory_id))
                .cloned()
                .collect(),
            reviews: plan
                .reviews
                .iter()
                .filter(|r| sees(&r.memory_id) && sees(&r.trigger))
                .cloned()
                .collect(),
            ready: !undecided,
            may_apply: reader.maintainer,
            token: reader.maintainer.then(|| plan.token()),
            conflicts,
        }
    }

    /// What merging the branch (or picking one of its commits) into main would do NOW. Reads only.
    pub fn merge_preview(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<&str>,
    ) -> Result<MergePreview, E> {
        self.coherent(p, ws, || {
            let pick = self.picked(p, ws, branch, pick)?;
            let (plan, reader) = self.merge_plan(p, ws, branch, pick)?;
            Ok(Self::disclose(plan, &reader))
        })
    }

    /// The preview, with its conflicts recorded in the branch's inbox so that they can be decided.
    /// A decision made earlier is kept while both sides are what they were; otherwise its conflict
    /// is open again. Main is not changed.
    pub fn prepare_merge(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<&str>,
    ) -> Result<MergePreview, E> {
        self.access(p, ws, Need::Write)?;
        let n = self.picked(p, ws, branch, pick)?;
        self.branch_submit(BranchCommand::RecordConflicts {
            workspace_id: ws.into(),
            branch_id: branch.into(),
            by: p.id.clone(),
            pick: n,
            now_us: now_us(),
        })?;
        self.merge_preview(p, ws, branch, pick)
    }

    /// The conflict inbox of a branch: the conflicts that exist now and that this reader may see,
    /// with their decisions. Hidden ones are absent, not counted.
    pub fn merge_conflicts(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<&str>,
    ) -> Result<Vec<Conflict>, E> {
        Ok(self.merge_preview(p, ws, branch, pick)?.conflicts)
    }

    /// Decide a conflict as it was shown (`basis`). A human maintainer's decision counts for the
    /// merge; anyone else's is a proposal a maintainer can repeat. Nothing changes on main or on
    /// the branch.
    #[allow(clippy::too_many_arguments)]
    pub fn decide_conflict(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<&str>,
        conflict_id: &str,
        basis: &str,
        decision: Decision,
    ) -> Result<Conflict, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let find = || -> Result<Conflict, E> {
            self.merge_conflicts(p, ws, branch, pick)?
                .into_iter()
                .find(|c| c.id == conflict_id)
                .ok_or(E::NotFound)
        };
        let shown = find()?;
        if decision.side == Side::Value {
            // a replacement obeys the write policy of its author, like any text
            let (Subject::Field { memory_id, field }, Some(v)) = (&shown.subject, &decision.value)
            else {
                return Err(E::invalid("value", "a value for a field conflict"));
            };
            let rec = self.branch_record(p, ws, branch, memory_id, None)?;
            let (label, mut body) = (rec.label, rec.record.body);
            let before = body.evidence.clone();
            set_field(&mut body, field, v).map_err(|m| E::invalid("value", &m))?;
            self.check_merged(ws, &body)?;
            self.check_evidence_authority(p, &body.evidence)?;
            Self::check_links(p, &body.evidence, &before)?;
            if self.screened(p) {
                let _one_writer = self.extraction_guard();
                let mut texts: Vec<&str> = match field.as_str() {
                    "title" => vec![&body.title],
                    "content" => vec![&body.content],
                    _ => vec![],
                };
                if field == "evidence" {
                    texts.extend(body.evidence.iter().filter_map(|e| e.note.as_deref()));
                }
                self.screen_labelled(p, ws, label, None, &texts)?;
            }
            self.check_trust(
                p,
                grant,
                body.kind,
                Verification::Unverified,
                &body.evidence,
            )
            .or_else(|e| match (p.kind, e) {
                // the confirmation of a user's record is settled by the merge, not here
                (PrincipalKind::User, E::InvalidArgument { .. }) => Ok(()),
                (_, e) => Err(e),
            })?;
        }
        let n = self.picked(p, ws, branch, pick)?;
        self.branch_submit(BranchCommand::Decide {
            workspace_id: ws.into(),
            branch_id: branch.into(),
            by: p.id.clone(),
            pick: n,
            conflict_id: conflict_id.into(),
            basis: basis.into(),
            decision,
            now_us: now_us(),
        })?;
        find()
    }

    /// The limits every stored body obeys, for a body a merge combined.
    fn check_merged(&self, ws: &str, b: &RevisionBody) -> Result<(), E> {
        self.check_text(&b.title, &b.content)?;
        self.check_evidence(&b.evidence)?;
        self.check_validity(&b.valid_from, &b.valid_to)?;
        if let Some(pid) = &b.project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid(
                "project_id",
                "unknown project in this workspace",
            ));
        }
        if b.kind == MemoryKind::VerifiedResult && b.evidence.is_empty() {
            return Err(E::invalid(
                "kind",
                "verified_result requires at least one evidence reference",
            ));
        }
        Ok(())
    }

    /// Apply a previewed merge (or pick) to main, atomically, as ONE commit with two parents. Only
    /// a human maintainer may. Everything the preview rested on is checked again in the writer's
    /// transaction; if anything moved, nothing is written (`STALE_PREVIEW`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_merge(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        pick: Option<&str>,
        token: &str,
        message: Option<String>,
        idem: Option<&str>,
    ) -> Result<MergeApplied, E> {
        self.access(p, ws, Need::Write)?;
        // the branch first: a principal that may not know it learns nothing from the refusal
        let info = self.branch_query(p, ws, branch, &BranchQuery::Info)?.0;
        if !info.maintainer {
            return Err(E::Forbidden(
                "only a human administrator of the workspace applies a merge into main".into(),
            ));
        }
        let idem = self.idem(idem)?.key;
        let n = self.picked(p, ws, branch, pick)?;
        let mut replay_only = true;
        if info.branch.state == crate::branch::BranchState::Open {
            let plan = self.merge_plan(p, ws, branch, n)?.0;
            if plan.token() == token {
                for m in &plan.memories {
                    self.check_merged(ws, &m.body)?;
                }
                replay_only = false;
            }
        }
        // never a word about a branch: main's log has readers who may not know there is one
        let message = self.message(&message, "apply reviewed changes")?;
        let d = digest(
            "merge",
            ws,
            &serde_json::json!({"branch": branch, "pick": n, "token": token}),
        );
        match self.branch_submit(BranchCommand::Merge {
            workspace_id: ws.into(),
            branch_id: branch.into(),
            by: p.id.clone(),
            pick: n,
            token: token.into(),
            idempotency_key: idem,
            request_digest: d,
            message,
            limits: self.limits.dependency,
            replay_only,
            now_us: now_us(),
        })? {
            BranchOutcome::Merged {
                parents,
                commit,
                replayed,
            } => {
                let (changed, validity) = commit.map_or_else(Default::default, |c| {
                    (c.records.into_iter().map(|r| r.id).collect(), c.validity)
                });
                Ok(MergeApplied {
                    parents,
                    changed,
                    validity,
                    replayed,
                })
            }
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// The two parents of a commit of main, if it came from a merge or a pick. A caller that may
    /// not see the commit gets `NotFound`; one that may not see the BRANCH gets `None`, as for an
    /// ordinary commit.
    pub fn merge_provenance(
        &self,
        p: &Principal,
        ws: &str,
        reference: &str,
    ) -> Result<Option<MergeParents>, E> {
        let c = self.show_commit(p, ws, reference)?;
        let Some(m) = self.store.merge_parents(ws, c.commit.seq).map_err(map)? else {
            return Ok(None);
        };
        match self.branch_query(p, ws, &m.branch_id, &BranchQuery::Info) {
            // the main parent's number is a commit head: not for a restricted reader
            Ok((_, reader)) if reader.unrestricted() => Ok(Some(m)),
            Ok(_) | Err(E::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
}
