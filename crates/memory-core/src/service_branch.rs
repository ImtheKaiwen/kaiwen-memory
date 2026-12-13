//! M5-I (ADR-0054): branches in the application service: lifecycle, access, writes on a branch and
//! reads of its effective state. A branch is private: visible to its creator, to principals the
//! owner granted it to and to HUMAN workspace administrators, and only while they hold workspace
//! read access. Everyone else gets the same `NotFound` as for an unknown id.
//!
//! The rules of a write on main apply to a write on a branch (text limits, trust, protected records,
//! capture screening, expected revision, idempotency); the writer authorizes again inside its
//! transaction. Internal: no adapter offers branches.

use super::*;
use crate::branch::{
    Branch, BranchCommand, BranchCommitEntry, BranchCommitInfo, BranchCommitRequest, BranchData,
    BranchOp, BranchOutcome, BranchQuery, BranchRead, BranchRecord, BranchState,
};
use crate::context::Destination;
use crate::history::{HistRelation, HistoricalRead, HistoricalSnapshot, HistoryCaps};
use crate::validity::{Relation, RelationKind, Validity};

/// A branch as a caller may be told about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BranchView {
    pub id: String,
    pub name: String,
    pub created_by: String,
    pub created_at_us: i64,
    pub state: BranchState,
    pub abandoned_at_us: Option<i64>,
    pub merged_at_us: Option<i64>,
    /// The main commit it forked from, and its own last commit (0: none). Both count commits the
    /// caller may not see, so a restricted caller is told neither.
    pub base_seq: Option<u64>,
    pub head_seq: Option<u64>,
}

/// One record of the branch's effective state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchMemory {
    pub record: MemoryRecord,
    /// Changed or created on the branch; otherwise the revision of the base.
    pub on_branch: bool,
    pub redacted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BranchWritten {
    pub commit: BranchCommitInfo,
    pub memory_id: Option<String>,
    /// The record after the commit, if the caller may read it.
    pub memory: Option<BranchMemory>,
    pub relation: Option<Relation>,
    pub replayed: bool,
}

/// A record of a branch snapshot, as listed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BranchItem {
    pub memory_id: String,
    pub rev: u64,
    pub project_id: Option<String>,
    pub title: String,
    pub content: String,
    pub status: Status,
    pub validity: Validity,
    pub on_branch: bool,
}

/// What the principal of one read may be shown, from that read's own transaction.
pub(super) struct Reader {
    destination: Destination,
    pub maintainer: bool,
}

impl Reader {
    pub fn new(destination: Destination) -> Self {
        Self {
            destination,
            maintainer: false,
        }
    }
    pub fn unrestricted(&self) -> bool {
        self.destination == Destination::Local
    }
    pub fn sees(&self, label: Privacy) -> bool {
        self.destination.permits(label)
    }
}

impl<S: Store> MemoryService<S> {
    pub(super) fn branch_query(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        q: &BranchQuery,
    ) -> Result<(BranchRead, Reader), E> {
        self.access(p, ws, Need::Read)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let r = self.store.branch_read(ws, &p.id, id, q).map_err(map)?;
        let reader = Reader {
            destination: m3::destination(p, &r.policy, None)?,
            maintainer: r.maintainer,
        };
        Ok((r, reader))
    }

    pub(super) fn branch_submit(&self, cmd: BranchCommand) -> Result<BranchOutcome, E> {
        match self.store.submit(WriteCommand::Branch(cmd)).map_err(map)? {
            WriteOutcome::Branch(o) => Ok(o),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    fn view(b: &Branch, unrestricted: bool) -> BranchView {
        BranchView {
            id: b.id.clone(),
            name: b.name.clone(),
            created_by: b.created_by.clone(),
            created_at_us: b.created_at_us,
            state: b.state,
            abandoned_at_us: b.abandoned_at_us,
            merged_at_us: b.merged_at_us,
            base_seq: unrestricted.then_some(b.base_seq),
            head_seq: unrestricted.then_some(b.head_seq),
        }
    }

    // ------------------------------------------------------------------------ lifecycle

    /// Create a private branch at the current head of main. Needs write access to the workspace.
    pub fn create_branch(&self, p: &Principal, ws: &str, name: &str) -> Result<BranchView, E> {
        self.create_branch_from(p, ws, name, None)
    }

    /// Create a private branch at a commit of main the caller may see (`None`: the head).
    pub fn create_branch_from(
        &self,
        p: &Principal,
        ws: &str,
        name: &str,
        as_of: Option<&str>,
    ) -> Result<BranchView, E> {
        self.access(p, ws, Need::Write)?;
        let name = self.name("name", name)?;
        let base_seq = match as_of {
            None | Some("head") => None,
            Some(r) => Some(self.show_commit(p, ws, r)?.commit.seq),
        };
        match self.branch_submit(BranchCommand::Create {
            workspace_id: ws.into(),
            id: new_id("brn"),
            name,
            created_by: p.id.clone(),
            base_seq,
            now_us: now_us(),
        })? {
            BranchOutcome::Branch(b) => Ok(Self::view(&b, self.head_disclosed(p, ws))),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// The branches `p` may see, oldest first. Others are neither listed nor counted.
    pub fn list_branches(&self, p: &Principal, ws: &str) -> Result<Vec<BranchView>, E> {
        self.access(p, ws, Need::Read)?;
        let mut out = Vec::new();
        for b in self.store.list_branches(ws).map_err(map)? {
            match self.get_branch(p, ws, &b.id) {
                Ok(v) => out.push(v),
                Err(E::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    pub fn get_branch(&self, p: &Principal, ws: &str, id: &str) -> Result<BranchView, E> {
        self.access(p, ws, Need::Read)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let r = self
            .store
            .branch_read(ws, &p.id, id, &BranchQuery::Info)
            .map_err(map)?;
        // an agent without a destination still knows its branch, and no number
        let open = m3::destination(p, &r.policy, None).is_ok_and(|d| d == Destination::Local);
        Ok(Self::view(&r.branch, open))
    }

    /// The branch, for an action only a human administrator of the workspace may take.
    fn administered(&self, p: &Principal, ws: &str, id: &str) -> Result<Branch, E> {
        self.access(p, ws, Need::Read)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let r = self
            .store
            .branch_read(ws, &p.id, id, &BranchQuery::Info)
            .map_err(map)?;
        if !r.maintainer {
            return Err(E::Forbidden(
                "only a human administrator of the workspace may do that".into(),
            ));
        }
        Ok(r.branch)
    }

    /// Owner-controlled: only a human workspace administrator grants or revokes branch access, and
    /// the grantee must already hold read access to the workspace.
    pub fn grant_branch(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        principal_id: &str,
    ) -> Result<(), E> {
        self.administered(p, ws, id)?;
        self.branch_submit(BranchCommand::Grant {
            workspace_id: ws.into(),
            branch_id: id.into(),
            principal_id: principal_id.into(),
            granted_by: p.id.clone(),
            now_us: now_us(),
        })?;
        Ok(())
    }

    pub fn revoke_branch(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        principal_id: &str,
    ) -> Result<(), E> {
        self.administered(p, ws, id)?;
        self.branch_submit(BranchCommand::Revoke {
            workspace_id: ws.into(),
            branch_id: id.into(),
            principal_id: principal_id.into(),
            by: p.id.clone(),
        })?;
        Ok(())
    }

    /// Who the owner granted the branch to. Human administrators only.
    pub fn branch_grants(&self, p: &Principal, ws: &str, id: &str) -> Result<Vec<String>, E> {
        self.administered(p, ws, id)?;
        self.store.branch_grantees(ws, id).map_err(map)
    }

    /// Mark an open branch abandoned (kept; see `ABANDONED_RETENTION_DAYS`; never deleted).
    /// Its creator or a human workspace administrator may do it.
    pub fn abandon_branch(&self, p: &Principal, ws: &str, id: &str) -> Result<BranchView, E> {
        let b = self.get_branch(p, ws, id)?;
        if b.created_by != p.id {
            self.administered(p, ws, id)?;
        }
        self.branch_submit(BranchCommand::Abandon {
            workspace_id: ws.into(),
            branch_id: id.into(),
            by: p.id.clone(),
            now_us: now_us(),
        })?;
        self.get_branch(p, ws, id)
    }

    // ------------------------------------------------------------------------ writes

    #[allow(clippy::too_many_arguments)]
    fn branch_commit(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        grant: Grant,
        idem: Option<String>,
        request_digest: String,
        message: String,
        op: BranchOp,
        label_cap: Privacy,
    ) -> Result<BranchWritten, E> {
        match self.branch_submit(BranchCommand::Commit(Box::new(BranchCommitRequest {
            workspace_id: ws.into(),
            branch_id: branch.into(),
            principal_id: p.id.clone(),
            grant,
            idempotency_key: idem,
            request_digest,
            message,
            now_us: now_us(),
            op,
            label_cap,
            limits: self.limits.dependency,
        })))? {
            BranchOutcome::Committed {
                commit,
                memory_id,
                relation_id,
                replayed,
            } if replayed => self.coherent(p, ws, || {
                // written by an earlier request: what it wrote is disclosed like any other commit
                // of the branch, under the authorization of NOW, or not at all (ADR-0052 A.6:
                // `NotFound`, as on main). The operation stays recorded; nothing is written.
                let e = self.branch_entry(p, ws, branch, commit.seq)?;
                let memory = match &memory_id {
                    Some(id) => {
                        let at = Some(commit.seq);
                        let r = self.branch_record(p, ws, branch, id, at)?;
                        Some(self.shown(p, ws, branch, at, r)?)
                    }
                    None => None,
                };
                Ok(BranchWritten {
                    relation: (e.relations_added.into_iter())
                        .find(|r| Some(&r.id) == relation_id.as_ref()),
                    commit: e.commit,
                    memory_id: memory_id.clone(),
                    memory,
                    replayed,
                })
            }),
            BranchOutcome::Committed {
                commit,
                memory_id,
                relation_id,
                replayed,
            } => {
                // the commit is durable: nothing read for the answer can turn it into an error
                let at = Some(commit.seq);
                let memory = memory_id.as_deref().and_then(|id| {
                    let r = self.branch_record(p, ws, branch, id, at).ok()?;
                    self.shown(p, ws, branch, at, r).ok()
                });
                let relation = relation_id.as_deref().and_then(|id| {
                    let q = BranchQuery::Commit { seq: commit.seq };
                    match self.branch_query(p, ws, branch, &q).ok()?.0.data {
                        BranchData::Commits(v) => v
                            .into_iter()
                            .flat_map(|e| e.relations_added)
                            .find(|r| r.id == id),
                        _ => None,
                    }
                });
                Ok(BranchWritten {
                    commit,
                    memory_id,
                    memory,
                    relation,
                    replayed,
                })
            }
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// A new record that exists on this branch only, until a merge or a pick brings it to main.
    pub fn branch_create_memory(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        req: NewMemory,
        idem: Option<&str>,
    ) -> Result<BranchWritten, E> {
        let grant = self.access(p, ws, Need::Write)?;
        self.branch_query(p, ws, branch, &BranchQuery::Info)?;
        let idem = self.idem(idem)?.key;
        let message = self.message(&req.message, "create memory")?;
        let mut body = self.new_body(p, grant, ws, req)?;
        let d = digest("branch_create", ws, &(branch, &body));
        // the write policy of main: a waiting or refused statement is not recorded elsewhere, and
        // a held conversation never receives the default label
        let screened = self.screened(p);
        let _one_writer = screened.then(|| self.extraction_guard());
        let mut held = false;
        if screened {
            let mut texts = vec![body.title.as_str(), body.content.as_str()];
            texts.extend(body.evidence.iter().filter_map(|e| e.note.as_deref()));
            self.refuse_recognised(p, ws, body.project_id.as_deref(), None, &texts, true)?;
            held = self.held(p, ws, None)?;
        }
        if held {
            body.evidence.push(m3::held_note());
        }
        let op = BranchOp::Create {
            memory_id: new_id("mem"),
            body,
        };
        let cap = if held {
            Privacy::LocalOnly
        } else {
            Privacy::Shareable
        };
        self.branch_commit(p, ws, branch, grant, idem, d, message, op, cap)
    }

    /// The record a write starts from, under the same refusals as on main.
    #[allow(clippy::too_many_arguments)]
    fn branch_mutate(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        id: &str,
        expected: u64,
        idem: Option<&str>,
        message: &Option<String>,
        default: &str,
        op: ChangeOp,
        request: serde_json::Value,
        build: impl FnOnce(&MemoryRecord, Grant) -> Result<RevisionBody, E>,
    ) -> Result<BranchWritten, E> {
        let grant = self.access(p, ws, Need::Write)?;
        if expected == 0 {
            return Err(E::invalid(
                "expected_revision",
                "required (>= 1): blind overwrites are not allowed",
            ));
        }
        let idem = self.idem(idem)?.key;
        let cur = self.branch_record(p, ws, branch, id, None)?;
        if cur.redacted {
            return Err(E::Blocked {
                code: "MEMORY_REDACTED",
                message: "the record was redacted: it takes no further change on any branch".into(),
                items: vec![],
            });
        }
        let cur = cur.record;
        if idem.is_none() && cur.rev != expected {
            return Err(E::Conflict {
                memory_id: id.into(),
                expected,
                actual: cur.rev,
            });
        }
        if p.kind == PrincipalKind::Agent && crate::merge::protected(&cur.body) {
            return Err(E::Forbidden("agents cannot modify or archive decisions, preferences, verified results or confirmed memories".into()));
        }
        let message = self.message(message, default)?;
        let body = if cur.rev == expected {
            if cur.body.status == Status::Archived {
                return Err(E::invalid("status", "the memory is archived"));
            }
            let body = build(&cur, grant)?;
            if body == cur.body {
                return Err(E::invalid(
                    "request",
                    "no change: the request would not alter the memory",
                ));
            }
            body
        } else {
            // only a replay can succeed, and the writer answers it before looking at revisions
            cur.body.clone()
        };
        let d = digest(
            default,
            ws,
            &serde_json::json!({"branch": branch, "id": id, "expected": expected, "req": request}),
        );
        let op = BranchOp::Update {
            memory_id: id.into(),
            expected_rev: expected,
            op,
            body,
        };
        self.branch_commit(
            p,
            ws,
            branch,
            grant,
            idem,
            d,
            message,
            op,
            Privacy::Shareable,
        )
    }

    /// A new revision on the branch. `expected_revision` is the revision the BRANCH shows.
    pub fn branch_update_memory(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        id: &str,
        patch: MemoryPatch,
        idem: Option<&str>,
    ) -> Result<BranchWritten, E> {
        let screened = self.screened(p);
        let _one_writer = screened.then(|| self.extraction_guard());
        if screened {
            // the label the BRANCH shows it under: a record of the branch only has none on main
            let label = self.branch_record(p, ws, branch, id, None)?.label;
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
            self.screen_labelled(p, ws, label, None, &texts)?;
        }
        let request = serde_json::json!({
            "kind": patch.kind, "title": patch.title, "content": patch.content,
            "importance": patch.importance, "pinned": patch.pinned,
            "verification": patch.verification, "evidence": patch.evidence,
            "valid_from": patch.valid_from, "valid_to": patch.valid_to,
        });
        let (expected, message) = (patch.expected_revision, patch.message.clone());
        self.branch_mutate(
            p,
            ws,
            branch,
            id,
            expected,
            idem,
            &message,
            "update memory",
            ChangeOp::Update,
            request,
            |cur, grant| Ok(self.patched_body(p, grant, cur, &patch)?.0),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn branch_archive_memory(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        id: &str,
        expected_revision: u64,
        message: Option<String>,
        idem: Option<&str>,
    ) -> Result<BranchWritten, E> {
        self.branch_mutate(
            p,
            ws,
            branch,
            id,
            expected_revision,
            idem,
            &message,
            "archive memory",
            ChangeOp::Archive,
            serde_json::json!({"archive": true}),
            |cur, _| {
                let mut b = cur.body.clone();
                b.status = Status::Archived;
                Ok(b)
            },
        )
    }

    fn guard_relation(
        p: &Principal,
        kind: RelationKind,
        src: &MemoryRecord,
        dst: &MemoryRecord,
    ) -> Result<(), E> {
        use crate::merge::protected;
        let touches = match kind {
            RelationKind::DependsOn | RelationKind::DerivedFrom => protected(&src.body),
            RelationKind::Contradicts | RelationKind::Supersedes => {
                protected(&src.body) || protected(&dst.body)
            }
            RelationKind::RelatedTo | RelationKind::Supports => false,
        };
        if p.kind == PrincipalKind::Agent && touches {
            return Err(E::Forbidden(
                "an agent cannot change the validity or dependencies of a decision, preference, verified result or confirmed memory".into(),
            ));
        }
        Ok(())
    }

    /// A relation that exists on this branch only.
    pub fn branch_add_relation(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        input: RelationInput,
        idem: Option<&str>,
    ) -> Result<BranchWritten, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?.key;
        if input.src == input.dst {
            return Err(E::invalid("dst", "a memory cannot relate to itself"));
        }
        let (mut src, mut dst) = (input.src.clone(), input.dst.clone());
        if input.kind.is_symmetric() && src > dst {
            std::mem::swap(&mut src, &mut dst);
        }
        let end = |id: &str| self.branch_record(p, ws, branch, id, None);
        let (s, d) = (end(&src)?, end(&dst)?);
        Self::guard_relation(p, input.kind, &s.record, &d.record)?;
        let dg = digest(
            "branch_relation_add",
            ws,
            &serde_json::json!({"branch": branch, "kind": input.kind.as_str(), "src": src, "dst": dst, "track": format!("{:?}", input.track)}),
        );
        let op = BranchOp::AddRelation(NewRelation {
            id: new_id("rel"),
            kind: input.kind,
            src_rev: s.record.rev,
            dst_rev: d.record.rev,
            src,
            dst,
            bind_revision: input.kind.is_dependency() && input.track == Track::Revision,
        });
        let message = format!("add {} relation", input.kind.as_str());
        self.branch_commit(
            p,
            ws,
            branch,
            grant,
            idem,
            dg,
            message,
            op,
            Privacy::Shareable,
        )
    }

    /// Remove a relation (of the base or of the branch) ON THE BRANCH.
    pub fn branch_remove_relation(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        relation_id: &str,
        idem: Option<&str>,
    ) -> Result<BranchWritten, E> {
        let grant = self.access(p, ws, Need::Write)?;
        let idem = self.idem(idem)?.key;
        let known = self
            .branch_relations(p, ws, branch, None)?
            .into_iter()
            .find(|r| r.id == relation_id);
        let message = match &known {
            Some(r) => {
                let end = |id: &str| self.branch_record(p, ws, branch, id, None);
                let (s, d) = (end(&r.src)?.record, end(&r.dst)?.record);
                if p.kind == PrincipalKind::Agent
                    && (crate::merge::protected(&s.body) || crate::merge::protected(&d.body))
                {
                    return Err(E::Forbidden(
                        "an agent cannot remove relations of a decision, preference, verified result or confirmed memory".into(),
                    ));
                }
                format!("remove {} relation", r.kind.as_str())
            }
            // gone already: only a replay of the removal can still succeed
            None if idem.is_some() => "remove relation".into(),
            None => return Err(E::NotFound),
        };
        let dg = digest(
            "branch_relation_remove",
            ws,
            &serde_json::json!({"branch": branch, "rel": relation_id}),
        );
        let op = BranchOp::RemoveRelation {
            relation_id: relation_id.into(),
        };
        self.branch_commit(
            p,
            ws,
            branch,
            grant,
            idem,
            dg,
            message,
            op,
            Privacy::Shareable,
        )
    }

    // ------------------------------------------------------------------------ reads

    /// A branch commit `reference` names: `head` (`None`), `base` (0), or a commit number or id
    /// the caller may see; anything else is the same `NotFound`.
    pub(super) fn branch_at(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        reference: &str,
    ) -> Result<Option<u64>, E> {
        match reference {
            "head" => return Ok(None),
            "base" => return Ok(Some(0)),
            _ => {}
        }
        let q = BranchQuery::Resolve {
            reference: reference.into(),
        };
        let seq = match self.branch_query(p, ws, branch, &q)?.0.data {
            BranchData::Resolved(s) => s.ok_or(E::NotFound)?,
            _ => return Err(E::Internal("unexpected answer".into())),
        };
        self.branch_entry(p, ws, branch, seq)?;
        Ok(Some(seq))
    }

    /// One branch commit, if every record it touches or mentions may be shown.
    fn branch_entry(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        seq: u64,
    ) -> Result<BranchCommitEntry, E> {
        let (r, reader) = self.branch_query(p, ws, branch, &BranchQuery::Commit { seq })?;
        let BranchData::Commits(v) = r.data else {
            return Err(E::Internal("unexpected answer".into()));
        };
        let e = v.into_iter().next().ok_or(E::NotFound)?;
        if self.entry_visible(p, ws, branch, &reader, &e)? {
            Ok(e)
        } else {
            Err(E::NotFound)
        }
    }

    fn entry_visible(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        reader: &Reader,
        e: &BranchCommitEntry,
    ) -> Result<bool, E> {
        if reader.unrestricted() {
            return Ok(true);
        }
        if !e.touched.iter().all(|(_, l)| reader.sees(*l)) {
            return Ok(false);
        }
        for id in disclosure::mentioned_memory_ids(&e.commit.message) {
            if !e.touched.iter().any(|(t, _)| *t == id) {
                match self.branch_record(p, ws, branch, &id, None) {
                    Ok(_) => {}
                    Err(E::NotFound) => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(true)
    }

    pub(super) fn branch_record(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        id: &str,
        at: Option<u64>,
    ) -> Result<BranchRecord, E> {
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let q = BranchQuery::Record {
            memory_id: id.into(),
            at,
        };
        let (r, reader) = self.branch_query(p, ws, branch, &q)?;
        match r.data {
            BranchData::Record(Some(x)) if reader.sees(x.label) => Ok(*x),
            BranchData::Record(_) => Err(E::NotFound),
            _ => Err(E::Internal("unexpected answer".into())),
        }
    }

    /// The record with the validity THIS reader may be shown: a mark with a hidden cause does not
    /// count for it, as in [`Self::branch_memories`].
    fn shown(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        at: Option<u64>,
        r: BranchRecord,
    ) -> Result<BranchMemory, E> {
        let mut record = r.record;
        let mut hidden = std::collections::BTreeSet::new();
        for id in r.marks.iter().flat_map(|m| m.path.iter().chain(&m.trigger)) {
            if *id != record.id && !hidden.contains(id) {
                match self.branch_record(p, ws, branch, id, at) {
                    Ok(_) => {}
                    Err(E::NotFound) => {
                        hidden.insert(id.clone());
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        record.validity = crate::graph::visible_validity(&r.marks, &|id| !hidden.contains(id));
        Ok(BranchMemory {
            record,
            on_branch: r.on_branch,
            redacted: r.redacted,
        })
    }

    /// One record of the branch's effective state, at its head or at an earlier branch commit.
    pub fn branch_memory(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        id: &str,
        at: Option<&str>,
    ) -> Result<BranchMemory, E> {
        self.coherent(p, ws, || {
            let at = self.branch_at(p, ws, branch, at.unwrap_or("head"))?;
            let r = self.branch_record(p, ws, branch, id, at)?;
            self.shown(p, ws, branch, at, r)
        })
    }

    /// The branch snapshot, whole, with the reader's view of it. Bounded; refused, never cut.
    pub(super) fn branch_snapshot(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        at: Option<u64>,
    ) -> Result<(HistoricalSnapshot, Branch, Reader), E> {
        let q = BranchQuery::Snapshot {
            at,
            caps: HistoryCaps::HARD,
        };
        let (r, reader) = self.branch_query(p, ws, branch, &q)?;
        match r.data {
            BranchData::Snapshot(HistoricalRead::Snapshot(s)) => Ok((*s, r.branch, reader)),
            BranchData::Snapshot(HistoricalRead::TooLarge { what, limit }) => Err(E::Blocked {
                code: "HISTORY_LIMIT_EXCEEDED",
                message: format!(
                    "the branch has more than {limit} {what}: the exact read was refused (nothing was truncated)"
                ),
                items: vec![format!("{what}_limit={limit}")],
            }),
            _ => Err(E::Internal("unexpected answer".into())),
        }
    }

    /// Every record of the effective state the caller may see, archived and redacted ones included.
    pub fn branch_memories(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        at: Option<&str>,
    ) -> Result<Vec<BranchItem>, E> {
        self.coherent(p, ws, || {
            let at = self.branch_at(p, ws, branch, at.unwrap_or("head"))?;
            let (snap, b, reader) = self.branch_snapshot(p, ws, branch, at)?;
            Ok(Self::items(&snap, b.base_seq, &reader))
        })
    }

    pub(super) fn items(snap: &HistoricalSnapshot, base: u64, reader: &Reader) -> Vec<BranchItem> {
        let sees = |id: &str| reader.sees(snap.policy.label(id));
        snap.records
            .values()
            .filter(|r| sees(&r.memory_id))
            .map(|r| BranchItem {
                memory_id: r.memory_id.clone(),
                rev: r.rev,
                project_id: r.project_id.clone(),
                title: r.title.clone(),
                content: r.content.clone(),
                status: r.status,
                validity: crate::graph::visible_validity(&r.marks, &sees),
                // the resolver numbers branch revisions after every revision of the base
                on_branch: r.commit_seq > base,
            })
            .collect()
    }

    /// Effective relations between records the caller may see.
    pub fn branch_relations(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        at: Option<&str>,
    ) -> Result<Vec<HistRelation>, E> {
        self.coherent(p, ws, || {
            let at = self.branch_at(p, ws, branch, at.unwrap_or("head"))?;
            let (mut snap, _, reader) = self.branch_snapshot(p, ws, branch, at)?;
            let policy = snap.policy;
            snap.relations
                .retain(|r| reader.sees(policy.label(&r.src)) && reader.sees(policy.label(&r.dst)));
            Ok(snap.relations)
        })
    }

    /// Every revision the branch shows of a record: the base's, then its own.
    pub fn branch_history(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        id: &str,
    ) -> Result<Vec<RevisionEntry>, E> {
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let q = BranchQuery::Revisions {
            memory_id: id.into(),
        };
        self.coherent(p, ws, || {
            let (r, reader) = self.branch_query(p, ws, branch, &q)?;
            let (mut v, of_base) = match r.data {
                BranchData::Revisions(v, n, label) if reader.sees(label) && !v.is_empty() => (v, n),
                BranchData::Revisions(..) => return Err(E::NotFound),
                _ => return Err(E::Internal("unexpected answer".into())),
            };
            if !reader.unrestricted() {
                // a commit message may describe other records the commit touched, as on main
                let vis = self.visibility(p, ws)?;
                for (i, e) in v.iter_mut().enumerate() {
                    let whole = if i < of_base {
                        match self.store.get_commit(ws, e.commit.seq).map_err(map)? {
                            Some(c) => self.commit_visible(&vis, &c)?,
                            None => false,
                        }
                    } else {
                        match self.branch_entry(p, ws, branch, e.commit.seq) {
                            Ok(_) => true,
                            Err(E::NotFound) => false,
                            Err(e) => return Err(e),
                        }
                    };
                    if !whole {
                        e.commit.message.clear();
                    }
                }
            }
            Ok(v)
        })
    }

    /// The branch's own commits, newest first; a commit that touches a hidden record is absent.
    pub fn branch_log(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        limit: Option<usize>,
        before: Option<u64>,
    ) -> Result<Vec<BranchCommitEntry>, E> {
        let limit = self.limit(limit)?;
        self.coherent(p, ws, || {
            let (mut out, mut before) = (Vec::new(), before);
            loop {
                let q = BranchQuery::Commits { before, limit };
                let (r, reader) = self.branch_query(p, ws, branch, &q)?;
                let BranchData::Commits(v) = r.data else {
                    return Err(E::Internal("unexpected answer".into()));
                };
                let last = v.len() < limit;
                before = v.last().map(|e| e.commit.seq);
                for e in v {
                    if out.len() < limit && self.entry_visible(p, ws, branch, &reader, &e)? {
                        out.push(e);
                    }
                }
                if last || out.len() >= limit {
                    return Ok(out);
                }
            }
        })
    }

    /// What one branch commit changed, field by field.
    pub fn branch_diff(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        reference: &str,
    ) -> Result<(BranchCommitEntry, Vec<MemoryDiff>), E> {
        self.coherent(p, ws, || {
            let seq = match self.branch_at(p, ws, branch, reference)? {
                Some(n) => n,
                None => {
                    self.branch_query(p, ws, branch, &BranchQuery::Info)?
                        .0
                        .branch
                        .head_seq
                }
            };
            if seq == 0 {
                return Err(E::NotFound);
            }
            let e = self.branch_entry(p, ws, branch, seq)?;
            let mut out = Vec::new();
            for (id, before, after) in &e.changes {
                let h = self.branch_history(p, ws, branch, id)?;
                let rev = |r: u64| h.iter().find(|x| x.rev == r);
                let new = rev(*after).ok_or(E::NotFound)?;
                out.push(MemoryDiff {
                    memory_id: id.clone(),
                    op: new.op,
                    before_rev: *before,
                    after_rev: *after,
                    diff: crate::diff::diff_bodies(
                        before.and_then(rev).map(|x| &x.body),
                        &new.body,
                    ),
                });
            }
            Ok((e, out))
        })
    }
}
