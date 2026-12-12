//! M3 routes: events, capture, sessions, checkpoints, sharing policy and context. Adapter only:
//! every decision is made by the application service.

use super::{Outcome, parse_json, qget, query_params, to_value};
use memory_core::event::EventState;
use memory_core::model::Principal;
use memory_core::{MemoryService, ServiceError};
use memory_protocol::*;
use memory_storage::SqliteStore;

fn number(q: &[(String, String)], key: &str) -> Result<Option<usize>, ServiceError> {
    qget(q, key)
        .map(|v| {
            v.parse::<usize>()
                .map_err(|_| ServiceError::invalid(key, "not a number"))
        })
        .transpose()
}

/// Paths owned by this module, for the 405 answer.
pub(super) fn known(segs: &[&str]) -> bool {
    matches!(
        segs,
        [
            "v1",
            "workspaces",
            _,
            "events" | "capture" | "sessions" | "checkpoints" | "sharing" | "context"
        ] | [
            "v1",
            "workspaces",
            _,
            "events" | "sessions" | "checkpoints" | "context",
            _
        ] | ["v1", "workspaces", _, "events", _, "resolve"]
            | [
                "v1",
                "workspaces",
                _,
                "sessions",
                _,
                "resume" | "end" | "reset-context"
            ]
            | ["v1", "workspaces", _, "checkpoints", _, "handoff"]
            | [
                "v1",
                "workspaces",
                _,
                "sharing",
                "providers" | "bindings" | "defaults"
            ]
            | ["v1", "workspaces", _, "sharing", "memories", _]
            | ["v1", "workspaces", _, "context", _, "delivery" | "replay"]
    )
}

pub(super) fn route(
    svc: &MemoryService<SqliteStore>,
    p: &Principal,
    method: &str,
    segs: &[&str],
    query: &str,
    body: &[u8],
    template: &mut String,
) -> Option<Outcome> {
    let ["v1", "workspaces", ws, rest @ ..] = segs else {
        return None;
    };
    let ws = *ws;
    let (tail, run): (&str, Box<dyn FnOnce() -> Outcome + '_>) = match (method, rest) {
        ("POST", ["events"]) => (
            "events",
            Box::new(move || {
                let r: SubmitEventsRequest = parse_json(body)?;
                let acks = svc.submit_events(p, ws, r.into_core()?)?;
                let events = acks.iter().map(Into::into).collect();
                to_value(201, &SubmitEventsResponse { events })
            }),
        ),
        ("GET", ["events"]) => (
            "events",
            Box::new(move || {
                let q = query_params(query, &["state", "limit"])?;
                let state = qget(&q, "state")
                    .map(|s| {
                        EventState::parse(s)
                            .ok_or_else(|| ServiceError::invalid("state", "unknown event state"))
                    })
                    .transpose()?;
                let items = svc.list_events(p, ws, state, number(&q, "limit")?)?;
                let head = svc.head_disclosed(p, ws);
                let items = items.iter().map(|e| EventDto::new(e, head)).collect();
                to_value(200, &EventList { items })
            }),
        ),
        ("POST", ["events", "process"]) => (
            "events/process",
            Box::new(move || {
                let r: ProcessEventsRequest = parse_json(body)?;
                let rep = svc.process_events(p, ws, r.limit)?;
                to_value(200, &ProcessReportDto::from(&rep))
            }),
        ),
        ("GET", ["events", id]) => (
            "events/{event_id}",
            Box::new(move || {
                query_params(query, &[])?;
                to_value(
                    200,
                    &EventDto::new(&svc.get_event(p, ws, id)?, svc.head_disclosed(p, ws)),
                )
            }),
        ),
        ("POST", ["events", id, "resolve"]) => (
            "events/{event_id}/resolve",
            Box::new(move || {
                let r: ResolveEventRequest = parse_json(body)?;
                let retry = match r.action.as_str() {
                    "retry" => true,
                    "reject" => false,
                    _ => return Err(ServiceError::invalid("action", "retry or reject").into()),
                };
                let e = svc.resolve_quarantine(p, ws, id, retry)?;
                to_value(200, &EventDto::new(&e, svc.head_disclosed(p, ws)))
            }),
        ),
        ("GET", ["candidates"]) => (
            "candidates",
            Box::new(move || {
                let q = query_params(query, &["state", "limit"])?;
                let items = svc
                    .list_candidates(p, ws, qget(&q, "state"), number(&q, "limit")?)?
                    .iter()
                    .map(Into::into)
                    .collect();
                to_value(200, &CandidateList { items })
            }),
        ),
        ("POST", ["candidates", id]) => (
            "candidates/{candidate_id}",
            Box::new(move || {
                let r: DecideCandidateRequest = parse_json(body)?;
                let approve = match r.action.as_str() {
                    "approve" => true,
                    "reject" => false,
                    _ => return Err(ServiceError::invalid("action", "approve or reject").into()),
                };
                let k = svc.decide_candidate(p, ws, id, approve)?;
                to_value(200, &CandidateDto::from(&k))
            }),
        ),
        ("POST", ["capture"]) => (
            "capture",
            Box::new(move || {
                let r: CaptureRequest = parse_json(body)?;
                let rep = svc.capture(p, ws, &r.session_id, std::path::Path::new(&r.path))?;
                to_value(200, &CaptureReportDto::from(&rep))
            }),
        ),
        ("POST", ["sessions"]) => (
            "sessions",
            Box::new(move || {
                let r: CreateSessionRequest = parse_json(body)?;
                let s = svc.create_session_for(
                    p,
                    ws,
                    r.project_id.as_deref(),
                    &r.client_type,
                    r.conversation.as_deref(),
                )?;
                to_value(201, &SessionDto::new(&s, svc.limits().checkpoint_every))
            }),
        ),
        ("GET", ["sessions"]) => (
            "sessions",
            Box::new(move || {
                let q = query_params(query, &["limit"])?;
                let items = svc
                    .list_sessions(p, ws, number(&q, "limit")?)?
                    .iter()
                    .map(|s| SessionDto::new(s, svc.limits().checkpoint_every))
                    .collect();
                to_value(200, &SessionList { items })
            }),
        ),
        ("GET", ["sessions", id]) => (
            "sessions/{session_id}",
            Box::new(move || {
                query_params(query, &[])?;
                let s = svc.get_session(p, ws, id)?;
                to_value(200, &SessionDto::new(&s, svc.limits().checkpoint_every))
            }),
        ),
        ("POST", ["sessions", id, "resume"]) => (
            "sessions/{session_id}/resume",
            Box::new(move || {
                let s = svc.resume_session(p, ws, id)?;
                to_value(200, &SessionDto::new(&s, svc.limits().checkpoint_every))
            }),
        ),
        ("POST", ["sessions", id, "end"]) => (
            "sessions/{session_id}/end",
            Box::new(move || {
                let r: EndSessionRequest = parse_json(body)?;
                let s = svc.end_session(p, ws, id, r.interrupted)?;
                to_value(200, &SessionDto::new(&s, svc.limits().checkpoint_every))
            }),
        ),
        ("POST", ["sessions", id, "purge"]) => (
            "sessions/{session_id}/purge",
            Box::new(move || {
                let r: PurgeRequest = parse_json(body)?;
                let confirm = confirmation(r.dry_run, r.confirm.as_deref())?;
                let (report, cleaned) = svc.redact(
                    p,
                    ws,
                    memory_core::inbox::RedactionRequest {
                        session_id: Some(id.to_string()),
                        conversations: r.conversations.clone(),
                        ..Default::default()
                    },
                    confirm,
                )?;
                to_value(200, &PurgeDto::new(report, cleaned))
            }),
        ),
        ("POST", ["redactions"]) => (
            "redactions",
            Box::new(move || {
                let r: RedactRequest = parse_json(body)?;
                let (dry_run, confirm) = (r.dry_run, r.confirm.clone());
                let confirm = confirmation(dry_run, confirm.as_deref())?;
                let (report, cleaned) = svc.redact(p, ws, r.into_core(), confirm)?;
                to_value(200, &PurgeDto::new(report, cleaned))
            }),
        ),
        ("POST", ["sessions", id, "reset-context"]) => (
            "sessions/{session_id}/reset-context",
            Box::new(move || {
                let s = svc.reset_context(p, ws, id)?;
                to_value(200, &SessionDto::new(&s, svc.limits().checkpoint_every))
            }),
        ),
        ("POST", ["checkpoints"]) => (
            "checkpoints",
            Box::new(move || {
                let r: CreateCheckpointRequest = parse_json(body)?;
                let (session, input) = r.into_core()?;
                let (c, created) = svc.create_checkpoint(p, ws, &session, input)?;
                to_value(
                    if created { 201 } else { 200 },
                    &CheckpointCreatedDto {
                        checkpoint: CheckpointDto::new(&c, svc.head_disclosed(p, ws)),
                        created,
                    },
                )
            }),
        ),
        ("GET", ["checkpoints"]) => (
            "checkpoints",
            Box::new(move || {
                let q = query_params(query, &["session_id", "project_id", "limit", "resumable"])?;
                let items = match qget(&q, "resumable") {
                    // takes only a project: at most two items, whatever lies between them
                    Some("true")
                        if q.iter().all(|(k, _)| k == "project_id" || k == "resumable") =>
                    {
                        svc.resumable_checkpoints(p, ws, qget(&q, "project_id"))?
                    }
                    Some(_) => {
                        return Err(ServiceError::invalid(
                            "resumable",
                            "only `true`, with at most project_id",
                        )
                        .into());
                    }
                    None => svc.list_checkpoints(
                        p,
                        ws,
                        qget(&q, "session_id"),
                        qget(&q, "project_id"),
                        number(&q, "limit")?,
                    )?,
                };
                let head = svc.head_disclosed(p, ws);
                let items = items.iter().map(|c| CheckpointDto::new(c, head)).collect();
                to_value(200, &CheckpointList { items })
            }),
        ),
        ("GET", ["checkpoints", id]) => (
            "checkpoints/{checkpoint_id}",
            Box::new(move || {
                query_params(query, &[])?;
                let s = svc.get_checkpoint(p, ws, id)?;
                to_value(
                    200,
                    &CheckpointStatusDto::new(&s, svc.head_disclosed(p, ws)),
                )
            }),
        ),
        ("POST", ["checkpoints", id, "handoff"]) => (
            "checkpoints/{checkpoint_id}/handoff",
            Box::new(move || {
                let r: HandoffRequest = parse_json(body)?;
                let purpose = r.purpose.as_deref().unwrap_or("handoff");
                let delivery = r.session_id.as_deref().map(|s| (s, purpose));
                let h = svc.handoff_for(p, ws, id, r.destination.as_deref(), delivery)?;
                to_value(200, &HandoffDto::from(&h))
            }),
        ),
        ("GET", ["sharing"]) => (
            "sharing",
            Box::new(move || {
                query_params(query, &[])?;
                to_value(200, &SharingPolicyDto::from(&svc.sharing_policy(p, ws)?))
            }),
        ),
        ("PUT", ["sharing", "providers"]) => (
            "sharing/providers",
            Box::new(move || {
                let r: SetProviderRequest = parse_json(body)?;
                let revision = svc.set_provider(p, ws, &r.name, &r.level)?;
                to_value(200, &PolicyRevisionDto { revision })
            }),
        ),
        ("PUT", ["sharing", "bindings"]) => (
            "sharing/bindings",
            Box::new(move || {
                let r: SetBindingRequest = parse_json(body)?;
                let revision = svc.set_binding(p, ws, &r.principal_id, &r.destination)?;
                to_value(200, &PolicyRevisionDto { revision })
            }),
        ),
        ("PUT", ["sharing", "defaults"]) => (
            "sharing/defaults",
            Box::new(move || {
                let r: SetDefaultSharingRequest = parse_json(body)?;
                let revision = svc.set_default_sharing(p, ws, &r.principal_id, r.privacy()?)?;
                to_value(200, &PolicyRevisionDto { revision })
            }),
        ),
        ("PUT", ["sharing", "memories", id]) => (
            "sharing/memories/{memory_id}",
            Box::new(move || {
                let r: SetSharingRequest = parse_json(body)?;
                let revision = svc.set_sharing(p, ws, id, r.privacy()?)?;
                to_value(200, &PolicyRevisionDto { revision })
            }),
        ),
        ("POST", ["context"]) => (
            "context",
            Box::new(move || {
                let r: CompileRequest = parse_json(body)?;
                let c = svc.compile_context(p, ws, r.into_core()?)?;
                to_value(201, &CompiledDto::from(&c))
            }),
        ),
        ("GET", ["context", id]) => (
            "context/{context_id}",
            Box::new(move || {
                query_params(query, &[])?;
                to_value(200, &ReceiptDto::from(&svc.inspect_receipt(p, ws, id)?))
            }),
        ),
        ("POST", ["context", id, "delivery"]) => (
            "context/{context_id}/delivery",
            Box::new(move || {
                let r: DeliveryRequest = parse_json(body)?;
                let v = svc.report_delivery(p, ws, id, r.state()?)?;
                to_value(200, &ReceiptDto::from(&v))
            }),
        ),
        ("GET", ["context", id, "replay"]) => (
            "context/{context_id}/replay",
            Box::new(move || {
                query_params(query, &[])?;
                to_value(200, &ReplayDto::from(&svc.replay_context(p, ws, id)?))
            }),
        ),
        _ => return None,
    };
    *template = format!("/v1/workspaces/{{workspace_id}}/{tail}");
    Some(run())
}

/// A dry run carries no confirmation; anything else needs the token of its plan.
fn confirmation(
    dry_run: bool,
    token: Option<&str>,
) -> Result<Option<&str>, memory_core::ServiceError> {
    match (dry_run, token) {
        (true, None) => Ok(None),
        (false, Some(t)) => Ok(Some(t)),
        _ => Err(memory_core::ServiceError::InvalidArgument {
            field: "confirm".into(),
            message: "give either dry_run or the token of a plan".into(),
        }),
    }
}
