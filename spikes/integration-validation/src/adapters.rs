//! Thin client adapters: native hook payload -> canonical events. One shared builder; the only
//! per-client code is a field-name table and the documented event-name mapping. Unsupported
//! lifecycle events are never fabricated; each has a documented fallback.

use crate::event::{
    Event, EventError, EventType, PROTOCOL, Privacy, SourceRef, derive_id, sha256_hex,
};
use crate::redact::redact;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Client {
    ClaudeCode,
    Codex,
    Antigravity,
}

impl Client {
    pub const ALL: [Client; 3] = [Client::ClaudeCode, Client::Codex, Client::Antigravity];
    pub fn name(self) -> &'static str {
        match self {
            Client::ClaudeCode => "claude-code",
            Client::Codex => "codex",
            Client::Antigravity => "antigravity",
        }
    }
}

/// Identity resolved by the daemon from authenticated transport and explicit project mapping.
/// Client-supplied paths and names are hints only and never grant scope.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub principal: String,
    pub workspace: String,
    pub project: String,
    pub ingested_ts: String,
    pub client_version: Option<String>,
    /// Raw tool bodies are off by default (SECURITY-AND-PRIVACY.md).
    pub capture_tool_bodies: bool,
}

#[derive(Debug, PartialEq)]
pub enum Mapped {
    Events(Vec<Event>),
    /// The client has no native signal for this canonical event; `fallback` says what to do.
    Unsupported {
        native: String,
        fallback: &'static str,
    },
    /// A native event outside the canonical lifecycle.
    Ignored {
        native: String,
        reason: &'static str,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum MapError {
    MissingField(&'static str),
    Event(EventError),
}

impl From<EventError> for MapError {
    fn from(e: EventError) -> Self {
        MapError::Event(e)
    }
}

/// How each canonical event is obtained from a client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Native(&'static str),
    /// Produced by Kaiwen policy from other signals, not by a native client event.
    Derived(&'static str),
    Unsupported {
        fallback: &'static str,
    },
}

pub fn lifecycle(client: Client, et: EventType) -> Lifecycle {
    use EventType::*;
    use Lifecycle::*;
    match (client, et) {
        (Client::ClaudeCode | Client::Codex, SessionStarted) => {
            Native("SessionStart (source startup|clear|fork)")
        }
        (Client::ClaudeCode | Client::Codex, SessionResumed) => {
            Native("SessionStart (source resume)")
        }
        (Client::ClaudeCode | Client::Codex, UserMessageCaptured) => Native("UserPromptSubmit"),
        (Client::ClaudeCode | Client::Codex, AssistantMessageCaptured) => {
            Native("Stop (last_assistant_message)")
        }
        (Client::ClaudeCode | Client::Codex, ToolResultCaptured) => Native("PostToolUse"),
        (Client::ClaudeCode | Client::Codex, CheckpointRequested) => {
            Derived("policy: before compaction, at session end, after material turns")
        }
        (Client::ClaudeCode | Client::Codex, ContextCompactionStarted) => Native("PreCompact"),
        (Client::ClaudeCode | Client::Codex, ContextCompactionCompleted) => {
            Native("PostCompact / SessionStart (source compact)")
        }
        (Client::ClaudeCode | Client::Codex, SessionEnded) => {
            Native("SessionEnd (1 to 1.5 s budget by default)")
        }
        (Client::Antigravity, SessionStarted) => Native("SessionStart (new conversation)"),
        (Client::Antigravity, SessionResumed) => Unsupported {
            fallback: "no documented resume signal: treat a SessionStart or transcript activity for a known conversationId as resumed",
        },
        (Client::Antigravity, UserMessageCaptured) => Derived(
            "PreInvocation lastUserInput (invocationNum 0, provisional) or transcript ingestion",
        ),
        (Client::Antigravity, AssistantMessageCaptured) => Unsupported {
            fallback: "no assistant text in hook payloads: ingest the transcript",
        },
        (Client::Antigravity, ToolResultCaptured) => {
            Native("PostToolUse (call metadata and error only, no output body)")
        }
        (Client::Antigravity, CheckpointRequested) => {
            Derived("policy: Stop with fullyIdle=true (turn end)")
        }
        (Client::Antigravity, ContextCompactionStarted)
        | (Client::Antigravity, ContextCompactionCompleted) => Unsupported {
            fallback: "no compaction hook: refresh context at the next SessionStart/PreInvocation and detect a context drop from the transcript when its format allows (unverified)",
        },
        (Client::Antigravity, SessionEnded) => Unsupported {
            fallback: "no SessionEnd: infer from Stop with fullyIdle=true plus transcript quiescence timeout; recover dirty state at next start",
        },
    }
}

const MAX_TEXT: usize = 64 * 1024;

fn clip(s: &str) -> (String, bool) {
    if s.len() <= MAX_TEXT {
        return (s.to_string(), false);
    }
    let mut end = MAX_TEXT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    (s[..end].to_string(), true)
}

pub fn text_payload(raw: &str) -> Value {
    let (red, kinds) = redact(raw);
    let (text, truncated) = clip(&red);
    json!({"text": text, "redactions": kinds, "truncated": truncated})
}

struct Build<'a> {
    client: Client,
    ctx: &'a Ctx,
    session: String,
    turn: Option<String>,
    native: String,
}

impl Build<'_> {
    fn event(
        &self,
        et: EventType,
        discr: &str,
        derived: bool,
        mut payload: Value,
    ) -> Result<Event, EventError> {
        payload["native_event"] = json!(self.native);
        payload["event_ts_origin"] = json!("ingestion");
        if derived {
            payload["derived"] = json!(true);
        }
        let id = derive_id(
            "ev",
            &[
                self.client.name(),
                &self.ctx.workspace,
                &self.ctx.principal,
                &self.session,
                et.as_str(),
                discr,
            ],
        );
        let e = Event {
            protocol: PROTOCOL.into(),
            event_id: id.clone(),
            client_type: self.client.name().into(),
            client_version: self.ctx.client_version.clone(),
            principal_id: self.ctx.principal.clone(),
            workspace: self.ctx.workspace.clone(),
            project: self.ctx.project.clone(),
            session_id: self.session.clone(),
            turn_id: self.turn.clone(),
            event_type: et,
            event_ts: self.ctx.ingested_ts.clone(),
            ingested_ts: self.ctx.ingested_ts.clone(),
            source: SourceRef {
                kind: if derived {
                    "derived".into()
                } else {
                    "hook".into()
                },
                reference: format!("hook:{}", self.native),
                offset: None,
            },
            privacy: Privacy::LocalOnly,
            idempotency_key: id,
            payload,
        };
        e.validate()?;
        Ok(e)
    }
}

fn str_field<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// Digest of a payload: discriminator when a hook carries no natural identifier.
fn digest(v: &Value) -> String {
    sha256_hex(v.to_string().as_bytes())[..16].to_string()
}

/// Claude Code and Codex share event names and snake_case fields, so they share one mapping
/// (the field-name differences are confined to a few lookups).
fn map_snake(client: Client, v: &Value, ctx: &Ctx) -> Result<Mapped, MapError> {
    let native = str_field(v, "hook_event_name")
        .ok_or(MapError::MissingField("hook_event_name"))?
        .to_string();
    let session = str_field(v, "session_id")
        .ok_or(MapError::MissingField("session_id"))?
        .to_string();
    let turn_key = if client == Client::Codex {
        "turn_id"
    } else {
        "prompt_id"
    };
    let turn = str_field(v, turn_key).map(str::to_string);
    let b = Build {
        client,
        ctx,
        session,
        turn: turn.clone(),
        native: native.clone(),
    };
    let ev = |et, discr: &str, derived, payload| {
        b.event(et, discr, derived, payload).map_err(MapError::from)
    };
    Ok(match native.as_str() {
        "SessionStart" => {
            let source = str_field(v, "source").unwrap_or("startup");
            let discr = format!("{source}:{}", digest(v));
            match source {
                "resume" => Mapped::Events(vec![ev(
                    EventType::SessionResumed,
                    &discr,
                    false,
                    json!({"source": source}),
                )?]),
                "compact" => Mapped::Events(vec![ev(
                    EventType::ContextCompactionCompleted,
                    &discr,
                    false,
                    json!({"source": source, "via": "SessionStart"}),
                )?]),
                _ => Mapped::Events(vec![ev(
                    EventType::SessionStarted,
                    &discr,
                    false,
                    json!({"source": source, "new_context_epoch": source == "clear"}),
                )?]),
            }
        }
        "UserPromptSubmit" => {
            let prompt = str_field(v, "prompt").ok_or(MapError::MissingField("prompt"))?;
            let (discr, weak) = match &turn {
                Some(t) => (t.clone(), false),
                None => (digest(&json!(prompt)), true),
            };
            let mut p = text_payload(prompt);
            p["dedupe_weak"] = json!(weak);
            Mapped::Events(vec![ev(EventType::UserMessageCaptured, &discr, false, p)?])
        }
        "Stop" => match str_field(v, "last_assistant_message") {
            Some(m) => {
                let discr = turn.clone().unwrap_or_else(|| digest(&json!(m)));
                Mapped::Events(vec![ev(
                    EventType::AssistantMessageCaptured,
                    &discr,
                    false,
                    text_payload(m),
                )?])
            }
            None => Mapped::Ignored {
                native,
                reason: "no assistant text in the hook payload: capture it from the transcript",
            },
        },
        "PostToolUse" | "PostToolUseFailure" => {
            let tool = str_field(v, "tool_name").unwrap_or("unknown");
            let id = ["tool_use_id", "call_id"]
                .iter()
                .find_map(|k| str_field(v, k).map(str::to_string))
                .unwrap_or_else(|| digest(v));
            let out = v
                .get("tool_response")
                .map(Value::to_string)
                .unwrap_or_default();
            let mut p = json!({"tool": tool, "ok": native == "PostToolUse", "tool_id": id, "input_sha256": digest(&v["tool_input"]), "output_bytes": out.len()});
            if ctx.capture_tool_bodies {
                p["output_excerpt"] = text_payload(&out.chars().take(2000).collect::<String>());
            }
            Mapped::Events(vec![ev(EventType::ToolResultCaptured, &id, false, p)?])
        }
        "PreCompact" => {
            let trig = str_field(v, "trigger").unwrap_or("unknown");
            let d = format!("{trig}:{}", digest(v));
            Mapped::Events(vec![
                ev(
                    EventType::ContextCompactionStarted,
                    &d,
                    false,
                    json!({"trigger": trig}),
                )?,
                ev(
                    EventType::CheckpointRequested,
                    &d,
                    true,
                    json!({"reason": "pre_compaction"}),
                )?,
            ])
        }
        "PostCompact" => {
            let trig = str_field(v, "trigger").unwrap_or("unknown");
            Mapped::Events(vec![ev(
                EventType::ContextCompactionCompleted,
                &format!("{trig}:{}", digest(v)),
                false,
                json!({"trigger": trig, "via": "PostCompact"}),
            )?])
        }
        "SessionEnd" => {
            let reason = str_field(v, "reason").unwrap_or("other");
            let d = format!("{reason}:{}", digest(v));
            Mapped::Events(vec![
                ev(
                    EventType::SessionEnded,
                    &d,
                    false,
                    json!({"reason": reason}),
                )?,
                ev(
                    EventType::CheckpointRequested,
                    &d,
                    true,
                    json!({"reason": "session_end"}),
                )?,
            ])
        }
        _ => Mapped::Ignored {
            native,
            reason: "native event is outside the canonical lifecycle",
        },
    })
}

fn map_antigravity(v: &Value, ctx: &Ctx) -> Result<Mapped, MapError> {
    let native = str_field(v, "hookEventName")
        .ok_or(MapError::MissingField("hookEventName"))?
        .to_string();
    let session = str_field(v, "conversationId")
        .ok_or(MapError::MissingField("conversationId"))?
        .to_string();
    let b = Build {
        client: Client::Antigravity,
        ctx,
        session,
        turn: None,
        native: native.clone(),
    };
    let ev = |et, discr: &str, derived, payload| {
        b.event(et, discr, derived, payload).map_err(MapError::from)
    };
    Ok(match native.as_str() {
        "SessionStart" => Mapped::Events(vec![ev(
            EventType::SessionStarted,
            &digest(v),
            false,
            json!({"source": "new_conversation"}),
        )?]),
        "PreInvocation" => {
            let n = v
                .get("invocationNum")
                .and_then(Value::as_i64)
                .ok_or(MapError::MissingField("invocationNum"))?;
            if n != 0 {
                return Ok(Mapped::Ignored {
                    native,
                    reason: "fires before every model call: the user message is only captured at invocationNum 0 (provisional); the transcript is authoritative",
                });
            }
            let input =
                str_field(v, "lastUserInput").ok_or(MapError::MissingField("lastUserInput"))?;
            // initialNumSteps distinguishes two identical prompts in different turns.
            let steps = v
                .get("initialNumSteps")
                .and_then(Value::as_i64)
                .unwrap_or(-1);
            let mut p = text_payload(input);
            p["provisional"] = json!(true);
            Mapped::Events(vec![ev(
                EventType::UserMessageCaptured,
                &format!("{steps}:{}", digest(&json!(input))),
                true,
                p,
            )?])
        }
        "PostInvocation" => Mapped::Ignored {
            native,
            reason: "no assistant text in the payload: ingest the transcript",
        },
        "PostToolUse" => {
            let id = v["toolCall"]["id"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| digest(v));
            let ok = str_field(v, "error").is_none_or(str::is_empty);
            let p = json!({"tool": v["toolCall"]["name"], "ok": ok, "tool_id": id, "input_sha256": digest(&v["toolCall"]["args"]), "step_idx": v["stepIdx"]});
            Mapped::Events(vec![ev(EventType::ToolResultCaptured, &id, false, p)?])
        }
        "Stop" => {
            if v.get("fullyIdle").and_then(Value::as_bool) == Some(true) {
                let n = v.get("executionNum").and_then(Value::as_i64).unwrap_or(0);
                Mapped::Events(vec![ev(
                    EventType::CheckpointRequested,
                    &format!("{n}:{}", digest(v)),
                    true,
                    json!({"reason": "turn_end", "termination_reason": v["terminationReason"]}),
                )?])
            } else {
                Mapped::Ignored {
                    native,
                    reason: "background tasks still running (fullyIdle=false)",
                }
            }
        }
        _ => Mapped::Ignored {
            native,
            reason: "native event is outside the canonical lifecycle",
        },
    })
}

pub fn map_hook(client: Client, native: &Value, ctx: &Ctx) -> Result<Mapped, MapError> {
    match client {
        Client::ClaudeCode | Client::Codex => map_snake(client, native, ctx),
        Client::Antigravity => map_antigravity(native, ctx),
    }
}

/// Project hint from a native payload. A HINT only: the daemon maps it through an explicit
/// workspace/project table and never trusts it for authorization.
pub fn project_hint(client: Client, native: &Value) -> Option<String> {
    match client {
        Client::ClaudeCode | Client::Codex => str_field(native, "cwd").map(str::to_string),
        Client::Antigravity => native["workspacePaths"]
            .get(0)
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}
