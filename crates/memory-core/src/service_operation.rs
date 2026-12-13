//! ADR-0052 part B: the writes of the MCP operation contract, and the owner's consent registry.
//!
//! Each `*_operation` method is the ordinary write with one difference: the writer checks the
//! consent and the identity of the operation in the transaction of the write, records the
//! operation with its result, and answers a repeat with that result.

use super::m3::{CheckpointInput, EventAck, EventInput};
use super::*;
use crate::event::Checkpoint;
use crate::inbox::{M3Command, M3Outcome};
use crate::operation::{
    ALREADY_COMMITTED, Comparison, ConsentCommand, ConsentGrant, ConsentOutcome, ConsentRequest,
    OperationContext, OperationStatus,
};

impl<S: Store> MemoryService<S> {
    /// The claim must fit the request it came with. (Whether it is TRUE, the writer decides.)
    fn fits(op: &OperationContext, tool: &str, session: Option<&str>) -> Result<(), E> {
        if op.tool != tool || session.is_some_and(|s| s != op.session_id) {
            return Err(E::invalid(
                crate::operation::HEADER,
                "the operation context does not belong to this request",
            ));
        }
        Ok(())
    }

    /// A refusal of a request whose operation is durable is answered as the writer would answer a
    /// repeat: the same canonical request learns that it was recorded, and no more (the refusal
    /// itself, a hidden record, is not repeated); a different one is a conflict; an invalid one
    /// keeps its own error. Only for the caller whose consent and access are current: anyone else
    /// gets the refusal unchanged, which says nothing about the operation. `digest`: the canonical
    /// digest of this request, computed exactly as the writer computes it; `None` if the request
    /// is not valid.
    fn settled_operation<T>(
        &self,
        p: &Principal,
        ws: &str,
        op: &OperationContext,
        digest: Option<&str>,
        r: Result<T, E>,
    ) -> Result<T, E> {
        let about_the_result = match &r {
            Err(
                E::NotFound
                | E::Forbidden(_)
                | E::InvalidArgument { .. }
                | E::Conflict { .. }
                | E::AlreadyExists(_)
                | E::PayloadTooLarge(_),
            ) => true,
            Err(E::Blocked { code, .. }) => {
                !code.starts_with("OPERATION_")
                    && ![
                        "CONSENT_NOT_CURRENT",
                        "REDACTION_PENDING",
                        "PRINCIPAL_REVOKED",
                        "AUTHORIZATION_CHANGED",
                    ]
                    .contains(code)
            }
            _ => false,
        };
        if !about_the_result || self.access(p, ws, Need::Write).is_err() {
            return r;
        }
        let blocked = |code, message: &str| E::Blocked {
            code,
            message: message.into(),
            items: vec![],
        };
        match self
            .store
            .operation_compared(ws, &p.id, op, digest)
            .map_err(map)?
        {
            Some(Comparison::Same | Comparison::Redacted) => Err(blocked(
                ALREADY_COMMITTED,
                "this operation was recorded earlier (a batch: accepted); its result can no longer be shown here. Nothing was written again",
            )),
            Some(Comparison::Different) => Err(blocked(
                "OPERATION_ID_CONFLICT",
                "this operation completed with a different request: nothing was written. Repeat the original arguments, or use a new operation_id",
            )),
            Some(Comparison::Unknown) | None => r,
        }
    }

    pub fn create_memory_operation(
        &self,
        p: &Principal,
        ws: &str,
        req: NewMemory,
        origin_session: Option<&str>,
        op: &OperationContext,
    ) -> Result<Written<MemoryRecord>, E> {
        Self::fits(op, "memory_remember", origin_session)?;
        // the digest `create_memory_from` gives the writer, from the same validated body
        let d = (self.access(p, ws, Need::Write).ok())
            .and_then(|grant| self.new_body(p, grant, ws, req.clone()).ok())
            .map(|body| digest("create", ws, &body));
        let r = self.create_memory_from(p, ws, req, op, origin_session);
        self.settled_operation(p, ws, op, d.as_deref(), r)
    }

    pub fn update_memory_operation(
        &self,
        p: &Principal,
        ws: &str,
        id: &str,
        patch: MemoryPatch,
        origin_session: Option<&str>,
        op: &OperationContext,
    ) -> Result<Written<MemoryRecord>, E> {
        Self::fits(op, "memory_update", origin_session)?;
        let d = digest(
            "update memory",
            ws,
            &serde_json::json!({"id": id, "expected": patch.expected_revision, "req": super::patch_request(&patch)}),
        );
        let r = self.update_memory_from(p, ws, id, patch, op, origin_session);
        self.settled_operation(p, ws, op, Some(&d), r)
    }

    pub fn add_relation_operation(
        &self,
        p: &Principal,
        ws: &str,
        input: RelationInput,
        op: &OperationContext,
    ) -> Result<Written<Relation>, E> {
        Self::fits(op, "memory_link", None)?;
        let d = super::relation_digest(ws, &input);
        let r = self.add_relation(p, ws, input, op);
        self.settled_operation(p, ws, op, Some(&d), r)
    }

    /// One event carrying a batch. `Ok` means durably accepted; its commit checks the consent
    /// again when it happens.
    pub fn submit_event_operation(
        &self,
        p: &Principal,
        ws: &str,
        input: EventInput,
        op: &OperationContext,
    ) -> Result<Vec<EventAck>, E> {
        Self::fits(
            op,
            "memory_batch",
            Some(input.session_id.as_deref().unwrap_or_default()),
        )?;
        if input.idempotency_key != op.key() {
            return Err(E::invalid("idempotency_key", "must be the operation's key"));
        }
        let d = (self.access(p, ws, Need::Write).ok())
            .and_then(|_| self.event_record(p, ws, input.clone()).ok())
            .map(|e| e.payload_sha256);
        let r = self.submit_events_as(p, ws, vec![input], Some(op));
        self.settled_operation(p, ws, op, d.as_deref(), r)
    }

    /// The operation, not the content, decides whether this save already happened.
    pub fn create_checkpoint_operation(
        &self,
        p: &Principal,
        ws: &str,
        session_id: &str,
        input: CheckpointInput,
        op: &OperationContext,
    ) -> Result<(Checkpoint, bool), E> {
        Self::fits(op, "memory_checkpoint", Some(session_id))?;
        self.access(p, ws, Need::Write)?;
        let request_digest = digest(
            "checkpoint",
            ws,
            &serde_json::json!({"session": session_id, "body": input.body,
                "trigger": input.trigger.as_str(), "privacy": input.privacy.map(Privacy::as_str)}),
        );
        let done = self.store.operation_completed(ws, &p.id, op).map_err(map)?;
        let r = if done {
            // whether a checkpoint was warranted was decided when it was saved
            self.m3(M3Command::ReplayCheckpoint {
                workspace_id: ws.into(),
                principal_id: p.id.clone(),
                operation: op.clone(),
                request_digest: request_digest.clone(),
            })
            .and_then(|o| match o {
                M3Outcome::Checkpoint {
                    checkpoint,
                    created,
                } => Ok((*checkpoint, created)),
                _ => Err(E::Internal("unexpected outcome".into())),
            })
        } else {
            self.save_checkpoint(
                p,
                ws,
                session_id,
                input,
                Some((op.clone(), request_digest.clone())),
            )
        };
        self.settled_operation(p, ws, op, Some(&request_digest), r)
    }

    // ------------------------------------------------------------------------ the owner

    fn consent(&self, cmd: ConsentCommand) -> Result<ConsentOutcome, E> {
        match self.store.submit(WriteCommand::Consent(cmd)).map_err(map)? {
            WriteOutcome::Consent(o) => Ok(o),
            _ => Err(E::Internal("unexpected outcome".into())),
        }
    }

    fn check_scope(client: &str, conversation: &str) -> Result<(), E> {
        if !m3::printable(client, 64) {
            return Err(E::invalid("client", "1-64 printable characters"));
        }
        if !(8..=64).contains(&conversation.len())
            || !conversation.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(E::invalid("conversation", "8-64 hexadecimal characters"));
        }
        Ok(())
    }

    /// A new generation for one conversation of one agent. Only a user who administers the
    /// workspace; the generation is issued here and nowhere else.
    pub fn grant_consent(
        &self,
        p: &Principal,
        ws: &str,
        r: ConsentRequest,
    ) -> Result<ConsentGrant, E> {
        self.user_admin(p, ws)?;
        Self::check_scope(&r.client, &r.conversation)?;
        if !r.capture && !r.read {
            return Err(E::invalid("capture", "nothing to allow"));
        }
        match self.consent(ConsentCommand::Grant {
            workspace_id: ws.into(),
            principal_id: r.principal_id,
            client: r.client,
            conversation: r.conversation,
            capture: r.capture,
            read: r.read,
            by: p.id.clone(),
            now_us: now_us(),
        })? {
            ConsentOutcome::Granted(g) => Ok(g),
            ConsentOutcome::Revoked(_) => Err(E::Internal("unexpected outcome".into())),
        }
    }

    /// `true`: a generation was current and is not any more.
    pub fn revoke_consent(
        &self,
        p: &Principal,
        ws: &str,
        principal_id: &str,
        client: &str,
        conversation: &str,
    ) -> Result<bool, E> {
        self.user_admin(p, ws)?;
        Self::check_scope(client, conversation)?;
        match self.consent(ConsentCommand::Revoke {
            workspace_id: ws.into(),
            principal_id: principal_id.into(),
            client: client.into(),
            conversation: conversation.into(),
            by: p.id.clone(),
            now_us: now_us(),
        })? {
            ConsentOutcome::Revoked(b) => Ok(b),
            ConsentOutcome::Granted(_) => Err(E::Internal("unexpected outcome".into())),
        }
    }

    pub fn current_consents(&self, p: &Principal, ws: &str) -> Result<Vec<ConsentGrant>, E> {
        self.user_admin(p, ws)?;
        self.store.current_consents(ws).map_err(map)
    }

    /// Whether an operation completed, for the owner's recovery. Identities only.
    pub fn operation_status(
        &self,
        p: &Principal,
        ws: &str,
        principal_id: &str,
        id: &str,
        client: &str,
        conversation: &str,
    ) -> Result<OperationStatus, E> {
        self.user_admin(p, ws)?;
        let record = self.store.operation(ws, principal_id, id).map_err(map)?;
        let result_state = match &record {
            None => None,
            Some(r) => Some(match r.result {
                crate::operation::OperationResult::Commit => "committed".into(),
                crate::operation::OperationResult::Checkpoint => "saved".into(),
                crate::operation::OperationResult::Event => {
                    match self.store.get_event(ws, &r.result_ref).map_err(map)? {
                        None => "gone".into(),
                        Some(e) if e.processed_commit_seq.is_some() => "committed".into(),
                        Some(e) => e.state.as_str().into(),
                    }
                }
            }),
        };
        Ok(OperationStatus {
            result_state,
            record,
            current_generation: self
                .store
                .current_consents(ws)
                .map_err(map)?
                .into_iter()
                .find(|g| {
                    g.principal_id == principal_id
                        && g.client == client
                        && g.conversation == conversation
                })
                .map(|g| g.generation),
        })
    }
}
