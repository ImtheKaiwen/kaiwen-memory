//! ADR-0052 part B: one logical operation of the MCP adapter, and the consent it runs under.
//!
//! Three identities stay apart: the transport request id (JSON-RPC), the native tool-call id (a
//! one-time authorization binding, kept by the adapter) and the LOGICAL OPERATION ID below (one
//! intended write). The vault holds the authoritative consent registry: a generation exists only
//! because an owner granted it there. What a client says about its consent is a CLAIM, compared
//! with the registry in the transaction that writes.

use crate::StoreError;
use serde::{Deserialize, Serialize};

/// The request header that carries an [`OperationContext`].
pub const HEADER: &str = "Kaiwen-Operation";
/// Idempotency keys with this prefix belong to logical operations. A request outside the operation
/// contract may not use one, so a stored result cannot be fetched around the consent check.
pub const KEY_PREFIX: &str = "mcpop-";

/// What the adapter claims about the operation a request belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationContext {
    /// Stable digest of tool and operation id; the same for every attempt of one intended write.
    pub id: String,
    pub tool: String,
    pub client: String,
    /// Opaque identifier of the client conversation.
    pub conversation: String,
    pub session_id: String,
    /// The consent generation the write was started under.
    pub generation: String,
}

impl OperationContext {
    pub fn parse(header: &str) -> Result<Self, &'static str> {
        let c: Self = serde_json::from_str(header).map_err(|_| "not an operation context")?;
        let hex = |s: &str, n: std::ops::RangeInclusive<usize>| {
            n.contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        };
        let name = |s: &str| {
            (1..=64).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        };
        if hex(&c.id, 32..=32)
            && hex(&c.conversation, 8..=64)
            && [&c.tool, &c.client, &c.session_id, &c.generation]
                .into_iter()
                .all(|s| name(s))
        {
            Ok(c)
        } else {
            Err("a field of the operation context is malformed")
        }
    }

    /// The idempotency key of every attempt.
    pub fn key(&self) -> String {
        format!("{KEY_PREFIX}{}", self.id)
    }
}

/// How a write asks to be recognised when it is repeated.
#[derive(Clone, Copy, Debug)]
pub enum Retry<'a> {
    /// The optional `Idempotency-Key` of an ordinary request.
    Key(Option<&'a str>),
    Operation(&'a OperationContext),
}

impl<'a> From<Option<&'a str>> for Retry<'a> {
    fn from(k: Option<&'a str>) -> Self {
        Retry::Key(k)
    }
}

impl<'a> From<&'a OperationContext> for Retry<'a> {
    fn from(o: &'a OperationContext) -> Self {
        Retry::Operation(o)
    }
}

/// A validated [`Retry`]: the key the writer deduplicates by, and the operation it belongs to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Identity {
    pub key: Option<String>,
    pub operation: Option<OperationContext>,
}

impl Identity {
    pub fn as_deref(&self) -> Option<&str> {
        self.key.as_deref()
    }
    pub fn is_none(&self) -> bool {
        self.key.is_none()
    }
}

impl From<Option<String>> for Identity {
    fn from(key: Option<String>) -> Self {
        Self {
            key,
            operation: None,
        }
    }
}

/// One consent generation, as the vault recorded it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentGrant {
    pub workspace_id: String,
    pub principal_id: String,
    pub client: String,
    pub conversation: String,
    pub generation: String,
    pub capture: bool,
    pub read: bool,
    pub granted_by: String,
    pub granted_at_us: i64,
    pub revoked_at_us: Option<i64>,
}

/// What an operation became.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationResult {
    Commit,
    Checkpoint,
    /// A durably accepted event; its commit follows.
    Event,
}

impl OperationResult {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Checkpoint => "checkpoint",
            Self::Event => "event",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Commit, Self::Checkpoint, Self::Event]
            .into_iter()
            .find(|k| k.as_str() == s)
    }
}

/// Answered when an operation is durable but its result may not be shown (any more).
pub const ALREADY_COMMITTED: &str = "OPERATION_ALREADY_COMMITTED";

/// An owner's decision about one client conversation. The vault issues the generation.
#[derive(Clone, Debug)]
pub enum ConsentCommand {
    /// A new generation; whatever was current for the conversation ends in the same commit.
    Grant {
        workspace_id: String,
        principal_id: String,
        client: String,
        conversation: String,
        capture: bool,
        read: bool,
        by: String,
        now_us: i64,
    },
    Revoke {
        workspace_id: String,
        principal_id: String,
        client: String,
        conversation: String,
        by: String,
        now_us: i64,
    },
}

impl ConsentCommand {
    pub fn workspace_id(&self) -> &str {
        match self {
            Self::Grant { workspace_id, .. } | Self::Revoke { workspace_id, .. } => workspace_id,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ConsentOutcome {
    Granted(ConsentGrant),
    /// Whether a generation was current.
    Revoked(bool),
}

/// The canonical record of a completed operation: identities and a digest, no content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationRecord {
    pub context: OperationContext,
    pub result: OperationResult,
    pub result_ref: String,
    pub created_at_us: i64,
    /// Its request digest was removed by a redaction: it can be named, never compared.
    pub redacted: bool,
}

/// The state of one operation as its owner may inspect it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationStatus {
    /// `None`: the vault has no completed operation with this identity.
    pub record: Option<OperationRecord>,
    /// What became of the result: `committed` (a commit), `saved` (a checkpoint), or the state of
    /// an accepted batch event (`accepted`, `processing`, `committed`, `processed` without a
    /// commit, `quarantined`, `rejected`, or `gone`).
    pub result_state: Option<String>,
    /// The generation that is current for the conversation asked about, if any.
    pub current_generation: Option<String>,
}

/// How a request compares with the completed operation it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Same,
    Different,
    /// The stored digest was removed by a redaction: nothing can be compared, nothing is rebuilt.
    Redacted,
    /// The request is not valid, so it has no canonical digest.
    Unknown,
}

pub trait OperationReads {
    fn current_consents(&self, ws: &str) -> Result<Vec<ConsentGrant>, StoreError>;
    fn operation(
        &self,
        ws: &str,
        principal_id: &str,
        id: &str,
    ) -> Result<Option<OperationRecord>, StoreError>;
    /// Whether exactly this operation (same tool, conversation, session and generation) completed
    /// AND its consent is current: both from one snapshot.
    fn operation_completed(
        &self,
        ws: &str,
        principal_id: &str,
        op: &OperationContext,
    ) -> Result<bool, StoreError>;
    /// [`Self::operation_completed`], and how `digest` compares with the stored one. `None`:
    /// not completed with this context, or its consent is not current.
    fn operation_compared(
        &self,
        ws: &str,
        principal_id: &str,
        op: &OperationContext,
        digest: Option<&str>,
    ) -> Result<Option<Comparison>, StoreError>;
}

/// What a consent grant is asked for.
#[derive(Clone, Debug)]
pub struct ConsentRequest {
    pub principal_id: String,
    pub client: String,
    pub conversation: String,
    pub capture: bool,
    pub read: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_context_is_strictly_validated() {
        let good = OperationContext {
            id: "0123456789abcdef0123456789abcdef".into(),
            tool: "memory_remember".into(),
            client: "claude-code".into(),
            conversation: "0123456789abcdef".into(),
            session_id: "ses_1".into(),
            generation: "cg_1".into(),
        };
        let text = |c: &OperationContext| serde_json::to_string(c).unwrap();
        assert_eq!(OperationContext::parse(&text(&good)), Ok(good.clone()));
        for bad in [
            OperationContext {
                id: "short".into(),
                ..good.clone()
            },
            OperationContext {
                id: "0123456789ABCDEF0123456789ABCDEF".into(),
                ..good.clone()
            },
            OperationContext {
                tool: "a b".into(),
                ..good.clone()
            },
            OperationContext {
                generation: String::new(),
                ..good.clone()
            },
            OperationContext {
                conversation: "not hex!".into(),
                ..good.clone()
            },
        ] {
            assert!(OperationContext::parse(&text(&bad)).is_err(), "{bad:?}");
        }
        assert!(OperationContext::parse("{}").is_err());
        assert!(OperationContext::parse("nonsense").is_err());
    }
}
