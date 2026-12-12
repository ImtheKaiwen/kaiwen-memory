//! M5-I (ADR-0054): who may touch a branch, decided inside the transaction that acts (or reads).
//! What the service checked before queueing is repeated here against the principal, workspace grant,
//! branch access and branch state this transaction sees.

use crate::migrate::db_err;
use crate::overlay;
use crate::write::blocked;
use memory_core::StoreError;
use memory_core::branch::{Branch, BranchState};
use memory_core::event::Privacy;
use memory_core::model::*;
use rusqlite::{Connection, OptionalExtension, params};

/// Who is asking, as THIS transaction sees them.
pub(crate) struct Caller {
    pub id: String,
    pub kind: PrincipalKind,
    pub grant: Grant,
    /// A human administrator of the workspace: the only authority over other principals' branches,
    /// over branch grants and over merges into main. An agent never is one, whatever it holds.
    pub maintainer: bool,
}

/// An enabled principal with read access to the workspace; anyone else learns nothing.
pub(crate) fn caller(c: &Connection, ws: &str, principal: &str) -> Result<Caller, StoreError> {
    let found: Option<(String, bool)> = c
        .query_row(
            "SELECT kind, is_admin FROM principals WHERE id = ?1 AND disabled_at_us IS NULL",
            [principal],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db_err)?;
    let (kind, admin) = found.ok_or(StoreError::NotFound)?;
    let kind = PrincipalKind::parse(&kind).ok_or_else(|| overlay::corrupt("principal kind"))?;
    let exists: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id = ?1)",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let grant = if !exists {
        None
    } else if admin {
        Some(Grant::FULL)
    } else {
        crate::read::grant(c, principal, ws)?
    };
    let grant = grant.filter(|g| g.read).ok_or(StoreError::NotFound)?;
    Ok(Caller {
        id: principal.to_string(),
        maintainer: kind == PrincipalKind::User && grant.admin,
        kind,
        grant,
    })
}

/// The branch, if this caller may know it now; the same `NotFound` for unknown and hidden ones.
pub(crate) fn visible(
    c: &Connection,
    ws: &str,
    who: &Caller,
    branch: &str,
) -> Result<Branch, StoreError> {
    let b = crate::branch::get(c, ws, branch)?.ok_or(StoreError::NotFound)?;
    let granted = || -> Result<bool, StoreError> {
        c.prepare_cached("SELECT 1 FROM branch_grants WHERE workspace_id = ?1 AND branch_id = ?2 AND principal_id = ?3")
            .and_then(|mut s| s.exists(params![ws, branch, who.id]))
            .map_err(db_err)
    };
    if b.created_by == who.id || who.maintainer || granted()? {
        Ok(b)
    } else {
        Err(StoreError::NotFound)
    }
}

pub(crate) fn changed() -> StoreError {
    blocked(
        "AUTHORIZATION_CHANGED",
        "this principal may not do that (any more): nothing was written",
        vec![],
    )
}

pub(crate) fn open(b: &Branch) -> Result<(), StoreError> {
    if b.state == BranchState::Open {
        Ok(())
    } else {
        Err(blocked(
            "BRANCH_NOT_OPEN",
            "the branch is closed: nothing was written",
            vec![],
        ))
    }
}

/// The lowest privacy rank this caller's destination may receive. A principal whose destination
/// does not resolve can neither read nor write content.
pub(crate) fn min_rank(c: &Connection, ws: &str, who: &Caller) -> Result<u8, StoreError> {
    if who.kind == PrincipalKind::User {
        return Ok(0);
    }
    let policy = crate::inbox::routes(c, ws)?;
    policy
        .bindings
        .get(&who.id)
        .and_then(|b| {
            if b == "local" {
                return Some(0);
            }
            match policy.providers.get(b).map(String::as_str) {
                Some("trusted") => Some(Privacy::TrustedAgents.rank()),
                Some("external") => Some(Privacy::Shareable.rank()),
                _ => None,
            }
        })
        .ok_or_else(|| {
            blocked(
                "SHARING_POLICY_UNKNOWN",
                "the destination of this principal does not resolve: nothing was written",
                vec![],
            )
        })
}

/// The label a record created by `principal` starts with: an agent's current default, a user's
/// records `local_only`, like on main.
pub(crate) fn creation_label(
    c: &Connection,
    ws: &str,
    principal: &str,
) -> Result<Privacy, StoreError> {
    let kind: Option<String> = c
        .query_row(
            "SELECT kind FROM principals WHERE id = ?1 AND disabled_at_us IS NULL",
            [principal],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    if kind.as_deref() != Some(PrincipalKind::Agent.as_str()) {
        return Ok(Privacy::LocalOnly);
    }
    let policy = crate::inbox::routes(c, ws)?;
    let bound = policy
        .bindings
        .get(principal)
        .is_some_and(|b| b == "local" || policy.providers.contains_key(b));
    if !bound {
        return Ok(Privacy::LocalOnly);
    }
    overlay::main_label(c, ws, &format!("default:{principal}"))
}

pub(crate) fn narrower(a: Privacy, b: Privacy) -> Privacy {
    if a.rank() < b.rank() { a } else { b }
}
