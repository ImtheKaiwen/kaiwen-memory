//! The canonical, versioned event envelope. One model for every client.

use crate::time::is_rfc3339_utc;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const PROTOCOL: &str = "kaiwen.event/0.1";
pub const MAX_PAYLOAD_BYTES: usize = 256 * 1024;

/// Canonical internal event names. These are NOT native client event names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventType {
    SessionStarted,
    SessionResumed,
    UserMessageCaptured,
    AssistantMessageCaptured,
    ToolResultCaptured,
    CheckpointRequested,
    ContextCompactionStarted,
    ContextCompactionCompleted,
    SessionEnded,
}

impl EventType {
    pub const ALL: [EventType; 9] = [
        Self::SessionStarted,
        Self::SessionResumed,
        Self::UserMessageCaptured,
        Self::AssistantMessageCaptured,
        Self::ToolResultCaptured,
        Self::CheckpointRequested,
        Self::ContextCompactionStarted,
        Self::ContextCompactionCompleted,
        Self::SessionEnded,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SessionStarted => "SESSION_STARTED",
            Self::SessionResumed => "SESSION_RESUMED",
            Self::UserMessageCaptured => "USER_MESSAGE_CAPTURED",
            Self::AssistantMessageCaptured => "ASSISTANT_MESSAGE_CAPTURED",
            Self::ToolResultCaptured => "TOOL_RESULT_CAPTURED",
            Self::CheckpointRequested => "CHECKPOINT_REQUESTED",
            Self::ContextCompactionStarted => "CONTEXT_COMPACTION_STARTED",
            Self::ContextCompactionCompleted => "CONTEXT_COMPACTION_COMPLETED",
            Self::SessionEnded => "SESSION_ENDED",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// Data classification (SECURITY-AND-PRIVACY.md). Default for captured data is `LocalOnly`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Privacy {
    LocalOnly,
    TrustedAgents,
    Shareable,
}

impl Privacy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalOnly => "local_only",
            Self::TrustedAgents => "trusted_agents",
            Self::Shareable => "shareable",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [Self::LocalOnly, Self::TrustedAgents, Self::Shareable]
            .into_iter()
            .find(|p| p.as_str() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRef {
    /// `hook` or `transcript`.
    pub kind: String,
    /// Opaque reference (for example a hash of the transcript path); never raw secrets.
    pub reference: String,
    /// Byte offset of the record in a transcript source.
    pub offset: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub protocol: String,
    pub event_id: String,
    pub client_type: String,
    pub client_version: Option<String>,
    pub principal_id: String,
    pub workspace: String,
    pub project: String,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub event_type: EventType,
    pub event_ts: String,
    pub ingested_ts: String,
    pub source: SourceRef,
    pub privacy: Privacy,
    /// Scoped by (workspace, principal) in the store, as in the M0-A storage design.
    pub idempotency_key: String,
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventError {
    UnsupportedProtocol(String),
    Invalid(String),
}

fn ok_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(|c| c.is_control())
}

/// Deterministic identifier from a domain-separated hash of its parts.
pub fn derive_id(prefix: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    let d = h.finalize();
    let hex: String = d.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{prefix}_{hex}")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Event {
    pub fn validate(&self) -> Result<(), EventError> {
        let bad = |m: &str| Err(EventError::Invalid(m.to_string()));
        if self.protocol != PROTOCOL {
            return Err(EventError::UnsupportedProtocol(self.protocol.clone()));
        }
        for (name, v) in [
            ("event_id", &self.event_id),
            ("client_type", &self.client_type),
            ("principal_id", &self.principal_id),
            ("workspace", &self.workspace),
            ("project", &self.project),
            ("session_id", &self.session_id),
            ("idempotency_key", &self.idempotency_key),
            ("source.kind", &self.source.kind),
        ] {
            if !ok_id(v) {
                return bad(&format!("{name} missing or invalid"));
            }
        }
        if let Some(t) = &self.turn_id
            && !ok_id(t)
        {
            return bad("turn_id invalid");
        }
        if !is_rfc3339_utc(&self.event_ts) || !is_rfc3339_utc(&self.ingested_ts) {
            return bad("timestamps must be RFC 3339 UTC");
        }
        if !self.payload.is_object() {
            return bad("payload must be an object");
        }
        if self.payload.to_string().len() > MAX_PAYLOAD_BYTES {
            return bad("payload too large");
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("protocol".into(), json!(self.protocol));
        m.insert("event_id".into(), json!(self.event_id));
        m.insert(
            "client".into(),
            json!({"type": self.client_type, "version": self.client_version}),
        );
        m.insert("principal_id".into(), json!(self.principal_id));
        m.insert("workspace".into(), json!(self.workspace));
        m.insert("project".into(), json!(self.project));
        m.insert("session_id".into(), json!(self.session_id));
        m.insert("turn_id".into(), json!(self.turn_id));
        m.insert("event_type".into(), json!(self.event_type.as_str()));
        m.insert("event_ts".into(), json!(self.event_ts));
        m.insert("ingested_ts".into(), json!(self.ingested_ts));
        m.insert("source".into(), json!({"kind": self.source.kind, "ref": self.source.reference, "offset": self.source.offset}));
        m.insert("privacy".into(), json!(self.privacy.as_str()));
        m.insert("idempotency_key".into(), json!(self.idempotency_key));
        m.insert("payload".into(), self.payload.clone());
        Value::Object(m)
    }

    /// Strict parse: unknown protocol versions and unknown event types are rejected; unknown
    /// extra top-level fields are ignored (forward compatibility within a protocol version).
    pub fn from_json(v: &Value) -> Result<Event, EventError> {
        let s = |k: &str| -> Result<String, EventError> {
            v[k].as_str()
                .map(str::to_string)
                .ok_or_else(|| EventError::Invalid(format!("missing {k}")))
        };
        let protocol = s("protocol")?;
        if protocol != PROTOCOL {
            return Err(EventError::UnsupportedProtocol(protocol));
        }
        let et = s("event_type")?;
        let event_type = EventType::parse(&et)
            .ok_or_else(|| EventError::Invalid(format!("unknown event_type {et}")))?;
        let pv = s("privacy")?;
        let privacy = Privacy::parse(&pv)
            .ok_or_else(|| EventError::Invalid(format!("unknown privacy {pv}")))?;
        let e = Event {
            protocol,
            event_id: s("event_id")?,
            client_type: v["client"]["type"].as_str().unwrap_or_default().to_string(),
            client_version: v["client"]["version"].as_str().map(str::to_string),
            principal_id: s("principal_id")?,
            workspace: s("workspace")?,
            project: s("project")?,
            session_id: s("session_id")?,
            turn_id: v["turn_id"].as_str().map(str::to_string),
            event_type,
            event_ts: s("event_ts")?,
            ingested_ts: s("ingested_ts")?,
            source: SourceRef {
                kind: v["source"]["kind"].as_str().unwrap_or_default().to_string(),
                reference: v["source"]["ref"].as_str().unwrap_or_default().to_string(),
                offset: v["source"]["offset"].as_u64(),
            },
            privacy,
            idempotency_key: s("idempotency_key")?,
            payload: v["payload"].clone(),
        };
        e.validate()?;
        Ok(e)
    }
}
