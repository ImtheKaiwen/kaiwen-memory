//! M5-I foundation (ADR-0054, Proposed): branch lifecycle and access in the application service.
//! A branch is private: visible to its creator, to principals the owner granted it to and to
//! workspace administrators, and ONLY while they still hold workspace read access (a branch grant
//! never replaces workspace authorization). Everyone else gets the same `NotFound` as for an
//! unknown id. Nothing here reads or writes memory content, and no existing read surface knows
//! about branches.

use super::*;
use crate::branch::{Branch, BranchCommand, BranchOutcome, BranchState};

impl<S: Store> MemoryService<S> {
    fn is_workspace_admin(&self, p: &Principal, ws: &str) -> bool {
        self.access(p, ws, Need::Admin).is_ok()
    }

    /// The branch, if `p` may see it now; `NotFound` otherwise (unknown and hidden look alike).
    fn visible_branch(&self, p: &Principal, ws: &str, id: &str) -> Result<Branch, E> {
        self.access(p, ws, Need::Read)?;
        if !is_valid_id(id) {
            return Err(E::NotFound);
        }
        let b = self
            .store
            .get_branch(ws, id)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        if b.created_by == p.id
            || self.is_workspace_admin(p, ws)
            || self
                .store
                .branch_grantees(ws, id)
                .map_err(map)?
                .contains(&p.id)
        {
            Ok(b)
        } else {
            Err(E::NotFound)
        }
    }

    /// Create a private branch at the current head of main. Needs write access to the workspace.
    pub fn create_branch(&self, p: &Principal, ws: &str, name: &str) -> Result<Branch, E> {
        self.access(p, ws, Need::Write)?;
        let name = self.name("name", name)?;
        match self
            .store
            .submit(WriteCommand::Branch(BranchCommand::Create {
                workspace_id: ws.into(),
                id: new_id("brn"),
                name,
                created_by: p.id.clone(),
                now_us: now_us(),
            }))
            .map_err(map)?
        {
            WriteOutcome::Branch(BranchOutcome::Branch(b)) => Ok(b),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// The branches `p` may see, oldest first.
    pub fn list_branches(&self, p: &Principal, ws: &str) -> Result<Vec<Branch>, E> {
        self.access(p, ws, Need::Read)?;
        let admin = self.is_workspace_admin(p, ws);
        let mut out = Vec::new();
        for b in self.store.list_branches(ws).map_err(map)? {
            let granted = || {
                self.store
                    .branch_grantees(ws, &b.id)
                    .map(|g| g.contains(&p.id))
                    .unwrap_or(false)
            };
            if admin || b.created_by == p.id || granted() {
                out.push(b);
            }
        }
        Ok(out)
    }

    pub fn get_branch(&self, p: &Principal, ws: &str, id: &str) -> Result<Branch, E> {
        self.visible_branch(p, ws, id)
    }

    /// Owner-controlled: only a workspace administrator grants or revokes branch access, and the
    /// grantee must already hold read access to the workspace.
    pub fn grant_branch(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        principal_id: &str,
    ) -> Result<(), E> {
        let b = self.visible_branch(p, ws, id)?;
        self.access(p, ws, Need::Admin)?;
        if b.state != BranchState::Open {
            return Err(E::invalid("state", "the branch is not open"));
        }
        let held = self
            .store
            .grant(principal_id, ws)
            .map_err(map)?
            .is_some_and(|g| g.read);
        if !held {
            return Err(E::invalid(
                "principal_id",
                "the principal needs read access to the workspace first",
            ));
        }
        match self
            .store
            .submit(WriteCommand::Branch(BranchCommand::Grant {
                workspace_id: ws.into(),
                branch_id: id.into(),
                principal_id: principal_id.into(),
                granted_by: p.id.clone(),
                now_us: now_us(),
            }))
            .map_err(map)?
        {
            WriteOutcome::Branch(BranchOutcome::Done) => Ok(()),
            WriteOutcome::Branch(BranchOutcome::Refused) => {
                Err(E::invalid("state", "the branch is not open"))
            }
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn revoke_branch(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        principal_id: &str,
    ) -> Result<(), E> {
        self.visible_branch(p, ws, id)?;
        self.access(p, ws, Need::Admin)?;
        self.store
            .submit(WriteCommand::Branch(BranchCommand::Revoke {
                workspace_id: ws.into(),
                branch_id: id.into(),
                principal_id: principal_id.into(),
            }))
            .map_err(map)?;
        Ok(())
    }

    /// Who the owner granted the branch to. Administrators only.
    pub fn branch_grants(&self, p: &Principal, ws: &str, id: &str) -> Result<Vec<String>, E> {
        self.visible_branch(p, ws, id)?;
        self.access(p, ws, Need::Admin)?;
        self.store.branch_grantees(ws, id).map_err(map)
    }

    /// Mark an open branch abandoned (kept; see `ABANDONED_RETENTION_DAYS`; never deleted).
    /// Its creator or a workspace administrator may do it.
    pub fn abandon_branch(&self, p: &Principal, ws: &str, id: &str) -> Result<Branch, E> {
        let b = self.visible_branch(p, ws, id)?;
        if b.created_by != p.id && !self.is_workspace_admin(p, ws) {
            return Err(E::Forbidden(
                "only the creator or a workspace administrator may abandon a branch".into(),
            ));
        }
        match self
            .store
            .submit(WriteCommand::Branch(BranchCommand::Abandon {
                workspace_id: ws.into(),
                branch_id: id.into(),
                now_us: now_us(),
            }))
            .map_err(map)?
        {
            WriteOutcome::Branch(BranchOutcome::Done) => self.visible_branch(p, ws, id),
            WriteOutcome::Branch(BranchOutcome::Refused) => {
                Err(E::invalid("state", "the branch is not open"))
            }
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }
}
