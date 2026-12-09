//! Service errors. Authorization failures that would reveal the existence of a workspace or record
//! are reported as `NotFound`, identical to a missing object.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    InvalidArgument {
        field: String,
        message: String,
    },
    Unauthenticated,
    /// The caller can see the object but lacks a permission.
    Forbidden(String),
    /// Missing, or not visible to the caller (indistinguishable by design).
    NotFound,
    /// Stale expected revision.
    Conflict {
        memory_id: String,
        expected: u64,
        actual: u64,
    },
    /// A unique name or similar already exists inside a scope the caller can see.
    AlreadyExists(String),
    /// The same idempotency key was reused with a different request.
    IdempotencyMismatch,
    /// The bounded write queue is full: nothing was admitted, retry with backoff.
    QueueFull,
    /// No acknowledgement in time: the outcome is unknown, retry with the same idempotency key.
    Timeout,
    PayloadTooLarge(String),
    /// Structured refusal: code is one of STALE_PREVIEW, REVERT_CONFLICT, SUPPORT_NOT_VALID,
    /// DEPENDENCY_LIMIT_EXCEEDED, RELATION_CYCLE, POLICY_CHANGED (repeat the request; nothing was written),
    /// AUTHORIZATION_CHANGED (the write or read grant was withdrawn), PRINCIPAL_REVOKED, DEPENDENCY_CHANGED (an existing support is no longer disclosable to the author; names nothing); nothing was written; items name the offending objects.
    Blocked {
        code: &'static str,
        message: String,
        items: Vec<String>,
    },
    Internal(String),
}

impl ServiceError {
    pub fn invalid(field: &str, message: &str) -> Self {
        ServiceError::InvalidArgument {
            field: field.into(),
            message: message.into(),
        }
    }
    pub fn code(&self) -> &'static str {
        match self {
            ServiceError::InvalidArgument { .. } => "INVALID_ARGUMENT",
            ServiceError::Unauthenticated => "UNAUTHENTICATED",
            ServiceError::Forbidden(_) => "FORBIDDEN",
            ServiceError::NotFound => "NOT_FOUND",
            ServiceError::Conflict { .. } => "CONFLICT",
            ServiceError::AlreadyExists(_) => "ALREADY_EXISTS",
            ServiceError::IdempotencyMismatch => "IDEMPOTENCY_MISMATCH",
            ServiceError::QueueFull => "QUEUE_FULL",
            ServiceError::Timeout => "TIMEOUT",
            ServiceError::PayloadTooLarge(_) => "PAYLOAD_TOO_LARGE",
            ServiceError::Blocked { code, .. } => code,
            ServiceError::Internal(_) => "INTERNAL",
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServiceError::InvalidArgument { field, message } => {
                write!(f, "invalid {field}: {message}")
            }
            ServiceError::Unauthenticated => write!(f, "authentication required"),
            ServiceError::Forbidden(m) => write!(f, "forbidden: {m}"),
            ServiceError::NotFound => write!(f, "not found"),
            ServiceError::Conflict {
                expected, actual, ..
            } => write!(
                f,
                "revision conflict: expected {expected}, current {actual}"
            ),
            ServiceError::AlreadyExists(m) => write!(f, "already exists: {m}"),
            ServiceError::IdempotencyMismatch => {
                write!(f, "idempotency key reused with a different request")
            }
            ServiceError::QueueFull => write!(f, "write queue full, retry later"),
            ServiceError::Timeout => write!(
                f,
                "timed out; outcome unknown, retry with the same idempotency key"
            ),
            ServiceError::PayloadTooLarge(m) => write!(f, "payload too large: {m}"),
            ServiceError::Blocked { message, .. } => write!(f, "{message}"),
            ServiceError::Internal(_) => write!(f, "internal error"),
        }
    }
}

impl std::error::Error for ServiceError {}
