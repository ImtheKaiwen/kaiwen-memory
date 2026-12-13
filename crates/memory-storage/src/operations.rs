//! ADR-0052 part B: the consent registry and the canonical record of logical operations.
//!
//! [`admit`] runs in the transaction that writes. A command that carries an operation is alone in
//! its transaction (`write::runs_alone`), so nothing can withdraw its consent between this check
//! and the COMMIT that makes the write, or the disclosure of a stored result, final. Grants and
//! revocations go through the same writer: the order of commits is the order of events.

use crate::SqliteStore;
use crate::migrate::db_err;
use crate::write::{authorize_principal, blocked, map_write};
use memory_core::StoreError;
use memory_core::ids::new_id;
use memory_core::operation::*;
use rusqlite::{Connection, OptionalExtension, Row, params};

const CONSENT_COLS: &str = "workspace_id, principal_id, client, conversation_ref, generation, can_capture, can_read, granted_by, granted_at_us, revoked_at_us";

fn consent_from(r: &Row) -> rusqlite::Result<ConsentGrant> {
    Ok(ConsentGrant {
        workspace_id: r.get(0)?,
        principal_id: r.get(1)?,
        client: r.get(2)?,
        conversation: r.get(3)?,
        generation: r.get(4)?,
        capture: r.get(5)?,
        read: r.get(6)?,
        granted_by: r.get(7)?,
        granted_at_us: r.get(8)?,
        revoked_at_us: r.get(9)?,
    })
}

/// One answer for every reason: never registered, revoked, replaced by a later generation, another
/// session or conversation, or purged. It says nothing about the operation.
fn no_consent() -> StoreError {
    blocked(
        "CONSENT_NOT_CURRENT",
        "the vault holds no current consent of the owner for this conversation and this authorization: nothing was written. The owner decides with `consent allow`",
        vec![],
    )
}

/// `true` while the claimed generation is the current one, may capture, and the session is this
/// principal's session of that conversation.
fn consent_holds(
    c: &Connection,
    ws: &str,
    principal: &str,
    op: &OperationContext,
) -> Result<bool, StoreError> {
    c.prepare_cached(
        "SELECT 1 FROM consent_grants g
         JOIN sessions s ON s.workspace_id = g.workspace_id AND s.id = ?6 AND s.principal_id = g.principal_id
              AND s.client_type = g.client AND s.conversation_ref = g.conversation_ref
         WHERE g.workspace_id = ?1 AND g.principal_id = ?2 AND g.client = ?3 AND g.conversation_ref = ?4
           AND g.generation = ?5 AND g.revoked_at_us IS NULL AND g.can_capture = 1
           AND NOT EXISTS (SELECT 1 FROM blocked_conversations b WHERE b.workspace_id = ?1 AND b.conversation_ref = ?4)
           AND NOT EXISTS (SELECT 1 FROM purged_sessions p WHERE p.workspace_id = ?1 AND p.session_id = ?6)",
    )
    .and_then(|mut s| {
        s.exists(params![
            ws,
            principal,
            op.client,
            op.conversation,
            op.generation,
            op.session_id
        ])
    })
    .map_err(db_err)
}

struct Stored {
    record: OperationRecord,
    digest: String,
}

fn stored(
    c: &Connection,
    ws: &str,
    principal: &str,
    id: &str,
) -> Result<Option<Stored>, StoreError> {
    c.prepare_cached(
        "SELECT tool, client, conversation_ref, session_id, generation, request_digest, result_kind, result_ref, created_at_us
         FROM logical_operations WHERE workspace_id = ?1 AND principal_id = ?2 AND operation_id = ?3",
    )
    .and_then(|mut s| {
        s.query_row(params![ws, principal, id], |r| {
            Ok(Stored {
                record: OperationRecord {
                    context: OperationContext {
                        id: id.to_string(),
                        tool: r.get(0)?,
                        client: r.get(1)?,
                        conversation: r.get(2)?,
                        session_id: r.get(3)?,
                        generation: r.get(4)?,
                    },
                    result: OperationResult::parse(&r.get::<_, String>(6)?).ok_or_else(|| {
                        rusqlite::Error::InvalidParameterName("corrupt operation result".into())
                    })?,
                    result_ref: r.get(7)?,
                    created_at_us: r.get(8)?,
                    redacted: r.get::<_, String>(5)? == "redacted",
                },
                digest: r.get(5)?,
            })
        })
        .optional()
    })
    .map_err(db_err)
}

/// May this operation write now? `None`: yes, and [`complete`] must record it in this transaction.
/// `Some`: it already completed with this very request, and its result may be answered.
pub(crate) fn admit(
    c: &Connection,
    ws: &str,
    principal: &str,
    op: &OperationContext,
    digest: &str,
) -> Result<Option<OperationRecord>, StoreError> {
    authorize_principal(c, ws, principal, true)?;
    // the authorization first: without it, a caller learns nothing about the identity
    if !consent_holds(c, ws, principal, op)? {
        return Err(no_consent());
    }
    let Some(s) = stored(c, ws, principal, &op.id)? else {
        // ADR-0053: completed in another lineage (the reference of a restore, the superseded
        // authority of an adoption) and unknown here: never a fresh write
        if retired(c, ws, principal, &op.id)? {
            return Err(blocked(
                "OPERATION_ID_EARLIER_AUTHORIZATION",
                "this operation was completed under an earlier authorization (in another line of this vault's history): nothing was written. A new write needs a new operation_id",
                vec![],
            ));
        }
        return Ok(None);
    };
    let was = &s.record.context;
    let refuse = |code, message| Err(blocked(code, message, vec![]));
    if was.conversation != op.conversation
        || was.session_id != op.session_id
        || was.client != op.client
    {
        return refuse(
            "OPERATION_ID_OTHER_CONVERSATION",
            "this operation belongs to another conversation or session: nothing was written. A new write needs a new operation_id",
        );
    }
    if was.generation != op.generation {
        return refuse(
            "OPERATION_ID_EARLIER_AUTHORIZATION",
            "this operation was completed under an earlier authorization: nothing was written. A new write needs a new operation_id",
        );
    }
    if s.digest == "redacted" {
        return Err(already_committed());
    }
    if was.tool != op.tool || s.digest != digest {
        return refuse(
            "OPERATION_ID_CONFLICT",
            "this operation completed with a different request: nothing was written. Repeat the original arguments, or use a new operation_id",
        );
    }
    Ok(Some(s.record))
}

/// An identity retired by a restore or an adoption (`operation_tombstones`, schema 20).
fn retired(c: &Connection, ws: &str, principal: &str, id: &str) -> Result<bool, StoreError> {
    let present: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'operation_tombstones')",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if !present {
        return Ok(false);
    }
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM operation_tombstones WHERE workspace_id = ?1 AND principal_id = ?2 AND operation_id = ?3)",
        rusqlite::params![ws, principal, id],
        |r| r.get(0),
    )
    .map_err(db_err)
}

/// The operation is durable, its result may no longer be shown to the caller. Says no more.
pub(crate) fn already_committed() -> StoreError {
    blocked(
        ALREADY_COMMITTED,
        "this operation was recorded earlier (a batch: accepted); its result can no longer be shown here. Nothing was written again",
        vec![],
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn complete(
    c: &Connection,
    ws: &str,
    principal: &str,
    op: &OperationContext,
    digest: &str,
    result: OperationResult,
    result_ref: &str,
    now_us: i64,
) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO logical_operations(workspace_id, principal_id, operation_id, tool, client, conversation_ref, session_id, generation, request_digest, result_kind, result_ref, created_at_us)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            ws, principal, op.id, op.tool, op.client, op.conversation, op.session_id,
            op.generation, digest, result.as_str(), result_ref, now_us
        ],
    )
    .map(drop)
    .map_err(map_write)
}

/// The commit of an accepted batch happens later than its acceptance: the consent it was accepted
/// under must still be the current one in THAT transaction too.
pub(crate) fn event_may_commit(c: &Connection, ws: &str, event: &str) -> Result<(), StoreError> {
    let found: Option<(String, String)> = c
        .query_row(
            "SELECT principal_id, operation_id FROM logical_operations WHERE workspace_id = ?1 AND result_kind = 'event' AND result_ref = ?2",
            params![ws, event],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db_err)?;
    let Some((principal, id)) = found else {
        return Ok(());
    };
    let s = stored(c, ws, &principal, &id)?.ok_or(StoreError::NotFound)?;
    if consent_holds(c, ws, &principal, &s.record.context)? {
        Ok(())
    } else {
        Err(no_consent())
    }
}

// ------------------------------------------------------------------------------ the registry

/// The caller of a registry command is authorized HERE too, not only when it was queued.
fn owner(c: &Connection, ws: &str, by: &str) -> Result<(), StoreError> {
    let who = crate::branch_access::caller(c, ws, by)?;
    if who.maintainer {
        Ok(())
    } else {
        Err(blocked(
            "AUTHORIZATION_CHANGED",
            "only a user who administers the workspace decides about consent: nothing was changed",
            vec![],
        ))
    }
}

fn revoke_current(
    c: &Connection,
    ws: &str,
    principal: &str,
    client: &str,
    conversation: &str,
    now_us: i64,
) -> Result<usize, StoreError> {
    c.execute(
        "UPDATE consent_grants SET revoked_at_us = ?5 WHERE workspace_id = ?1 AND principal_id = ?2 AND client = ?3 AND conversation_ref = ?4 AND revoked_at_us IS NULL",
        params![ws, principal, client, conversation, now_us],
    )
    .map_err(map_write)
}

pub(crate) fn exec(c: &Connection, cmd: &ConsentCommand) -> Result<ConsentOutcome, StoreError> {
    match cmd {
        ConsentCommand::Grant {
            workspace_id: ws,
            principal_id,
            client,
            conversation,
            capture,
            read,
            by,
            now_us,
        } => {
            owner(c, ws, by)?;
            let agent: bool = c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM principals WHERE id = ?1 AND kind = 'agent' AND disabled_at_us IS NULL)",
                    [principal_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if !agent {
                return Err(StoreError::Invalid("unknown agent principal".into()));
            }
            let blocked_for_good: bool = c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM blocked_conversations WHERE workspace_id = ?1 AND conversation_ref = ?2)",
                    params![ws, conversation],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if blocked_for_good {
                return Err(blocked(
                    "CONVERSATION_PURGED",
                    "this conversation was purged and cannot be allowed again",
                    vec![],
                ));
            }
            revoke_current(c, ws, principal_id, client, conversation, *now_us)?;
            let g = ConsentGrant {
                workspace_id: ws.clone(),
                principal_id: principal_id.clone(),
                client: client.clone(),
                conversation: conversation.clone(),
                generation: new_id("cg"),
                capture: *capture,
                read: *read,
                granted_by: by.clone(),
                granted_at_us: *now_us,
                revoked_at_us: None,
            };
            c.execute(
                &format!("INSERT INTO consent_grants({CONSENT_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,NULL)"),
                params![
                    g.workspace_id, g.principal_id, g.client, g.conversation, g.generation,
                    g.capture, g.read, g.granted_by, g.granted_at_us
                ],
            )
            .map_err(map_write)?;
            Ok(ConsentOutcome::Granted(g))
        }
        ConsentCommand::Revoke {
            workspace_id: ws,
            principal_id,
            client,
            conversation,
            by,
            now_us,
        } => {
            owner(c, ws, by)?;
            let n = revoke_current(c, ws, principal_id, client, conversation, *now_us)?;
            Ok(ConsentOutcome::Revoked(n > 0))
        }
    }
}

/// A purged conversation loses its consent with its content.
pub(crate) fn purge_conversation(
    c: &Connection,
    ws: &str,
    conversation: &str,
    now_us: i64,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE consent_grants SET revoked_at_us = ?3 WHERE workspace_id = ?1 AND conversation_ref = ?2 AND revoked_at_us IS NULL",
        params![ws, conversation, now_us],
    )
    .map(drop)
    .map_err(map_write)
}

/// A restored vault starts without any consent: the owner decides again.
pub(crate) fn revoke_all(c: &Connection, now_us: i64) -> Result<(), StoreError> {
    c.execute(
        "UPDATE consent_grants SET revoked_at_us = ?1 WHERE revoked_at_us IS NULL",
        [now_us],
    )
    .map(drop)
    .map_err(map_write)
}

/// The digest of a request that carried redacted text would let a short text be guessed.
pub(crate) fn scrub_digest(
    c: &Connection,
    ws: &str,
    result: OperationResult,
    result_ref: &str,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE logical_operations SET request_digest = 'redacted' WHERE workspace_id = ?1 AND result_kind = ?2 AND result_ref = ?3",
        params![ws, result.as_str(), result_ref],
    )
    .map(drop)
    .map_err(map_write)
}

/// [`scrub_digest`] for an operation whose commit is scrubbed by its idempotency key.
pub(crate) fn scrub_operation(
    c: &Connection,
    ws: &str,
    principal: &str,
    id: &str,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE logical_operations SET request_digest = 'redacted' WHERE workspace_id = ?1 AND principal_id = ?2 AND operation_id = ?3",
        params![ws, principal, id],
    )
    .map(drop)
    .map_err(map_write)
}

impl OperationReads for SqliteStore {
    fn current_consents(&self, ws: &str) -> Result<Vec<ConsentGrant>, StoreError> {
        let lease = self.readers.get()?;
        lease
            .conn()
            .prepare_cached(&format!("SELECT {CONSENT_COLS} FROM consent_grants WHERE workspace_id = ?1 AND revoked_at_us IS NULL ORDER BY granted_at_us, generation"))
            .and_then(|mut s| s.query_map([ws], consent_from)?.collect())
            .map_err(db_err)
    }
    fn operation(
        &self,
        ws: &str,
        principal_id: &str,
        id: &str,
    ) -> Result<Option<OperationRecord>, StoreError> {
        let lease = self.readers.get()?;
        Ok(stored(lease.conn(), ws, principal_id, id)?.map(|s| s.record))
    }
    fn operation_completed(
        &self,
        ws: &str,
        principal_id: &str,
        op: &OperationContext,
    ) -> Result<bool, StoreError> {
        let lease = self.readers.get()?;
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        Ok(consent_holds(&tx, ws, principal_id, op)?
            && stored(&tx, ws, principal_id, &op.id)?.is_some_and(|s| s.record.context == *op))
    }
    fn operation_compared(
        &self,
        ws: &str,
        principal_id: &str,
        op: &OperationContext,
        digest: &str,
    ) -> Result<Option<Comparison>, StoreError> {
        let lease = self.readers.get()?;
        let tx = lease.conn().unchecked_transaction().map_err(db_err)?;
        if !consent_holds(&tx, ws, principal_id, op)? {
            return Ok(None);
        }
        let Some(s) = stored(&tx, ws, principal_id, &op.id)?.filter(|s| s.record.context == *op)
        else {
            return Ok(None);
        };
        Ok(Some(match digest {
            _ if s.digest == "redacted" => Comparison::Redacted,
            d if d == s.digest => Comparison::Same,
            _ => Comparison::Different,
        }))
    }
}
