//! Machine-readable API catalogue (WP-06C): per-operation semantics a client needs and the OpenAPI
//! document cannot express (authorization class, retry safety), the error-code catalogue, and the
//! version identities. GENERATED into `contracts/api-catalogue.json` together with the OpenAPI
//! contract (`gen-openapi`); never edited by hand.
//!
//! Sources of truth: the request/response shapes, the `Idempotency-Key` header, the
//! `expected_revision` field and the pagination parameters come from the OpenAPI document generated
//! from this crate; the tables below add only what the code decides and the OpenAPI document cannot
//! say. Tests compare both with the daemon's router (`memory-daemon`) and with the error codes the
//! code can emit.

use serde::Serialize;
use serde_json::{Value, json};

/// Who may call an operation (as the service checks it; WP-06C review). The service may answer
/// `NOT_FOUND` instead of `FORBIDDEN` so as not to reveal that an object exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Auth {
    /// No credential (`GET /v1/health` only).
    None,
    /// Any valid principal; the answer is filtered to what it may see.
    Authenticated,
    /// The principal itself, or an administrator.
    SelfOrAdmin,
    /// A read grant on the workspace.
    WorkspaceRead,
    /// A write grant on the workspace (agents additionally pass the sharing firewall and, for the
    /// MCP operation contract, consent).
    WorkspaceWrite,
    /// A USER principal with a write grant on the workspace.
    WorkspaceWriteUser,
    /// A USER principal with write AND verify grants on the workspace (the owner's decisions:
    /// evidence verification, sharing labels, candidates, redaction, session purge).
    WorkspaceVerifyUser,
    /// An admin grant on the workspace.
    WorkspaceAdmin,
    /// A USER principal with an admin grant on the workspace (sharing policy, consent, operation
    /// status, index spaces).
    WorkspaceAdminUser,
    /// An administrator principal (global).
    Admin,
}

/// When a client may repeat a request automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Retry {
    /// Read-only: repeating has no effect.
    Safe,
    /// Repeating with the SAME `Idempotency-Key` returns the first outcome; a different body under
    /// the same key is `IDEMPOTENCY_MISMATCH`. Without a key a repeat may apply twice.
    SameIdempotencyKey,
    /// Deduplicated by a key inside the body (each event's own `idempotency_key`; the same key
    /// with another payload is `IDEMPOTENCY_MISMATCH`): repeat the identical body.
    NaturalKey,
    /// Never repeated automatically: a lost response leaves the outcome unknown and the caller
    /// must read the state (or repeat a two-step plan/confirm) instead.
    Never,
}

/// Per-operation additions to the OpenAPI document, keyed by `operationId`.
pub const OPERATIONS: &[(&str, Auth, Retry)] = {
    use Auth::*;
    use Retry::*;
    &[
        ("health", None, Safe),
        ("me", Authenticated, Safe),
        ("status", Admin, Safe),
        ("list_workspaces", Authenticated, Safe),
        ("create_workspace", Admin, Never),
        ("list_projects", WorkspaceRead, Safe),
        ("create_project", WorkspaceAdmin, Never),
        ("list_memories", WorkspaceRead, Safe),
        ("create_memory", WorkspaceWrite, SameIdempotencyKey),
        ("get_memory", WorkspaceRead, Safe),
        ("update_memory", WorkspaceWrite, SameIdempotencyKey),
        ("archive_memory", WorkspaceWrite, SameIdempotencyKey),
        ("revert_memory", WorkspaceWrite, SameIdempotencyKey),
        ("memory_history", WorkspaceRead, Safe),
        ("diff_revisions", WorkspaceRead, Safe),
        ("blame", WorkspaceRead, Safe),
        ("search", WorkspaceRead, Safe),
        ("impact", WorkspaceRead, Safe),
        ("revalidate_memory", WorkspaceWrite, SameIdempotencyKey),
        ("list_evidence", WorkspaceRead, Safe),
        ("add_evidence", WorkspaceWrite, SameIdempotencyKey),
        ("verify_evidence", WorkspaceVerifyUser, SameIdempotencyKey),
        ("list_relations", WorkspaceRead, Safe),
        ("add_relation", WorkspaceWrite, SameIdempotencyKey),
        ("remove_relation", WorkspaceWrite, SameIdempotencyKey),
        ("list_commits", WorkspaceRead, Safe),
        ("show_commit", WorkspaceRead, Safe),
        ("diff_commit", WorkspaceRead, Safe),
        ("revert_commit", WorkspaceWrite, SameIdempotencyKey),
        ("list_tags", WorkspaceRead, Safe),
        ("create_tag", WorkspaceWrite, Never),
        ("list_events", WorkspaceRead, Safe),
        ("submit_events", WorkspaceWrite, NaturalKey),
        ("process_events", WorkspaceWriteUser, Never),
        ("get_event", WorkspaceRead, Safe),
        ("resolve_event", WorkspaceAdminUser, Never),
        ("capture", WorkspaceWriteUser, Never),
        ("list_candidates", WorkspaceVerifyUser, Safe),
        ("decide_candidate", WorkspaceVerifyUser, Never),
        ("list_sessions", WorkspaceRead, Safe),
        ("create_session", WorkspaceWrite, Never),
        ("get_session", WorkspaceRead, Safe),
        ("end_session", WorkspaceWrite, Never),
        ("resume_session", WorkspaceWrite, Never),
        ("reset_context", WorkspaceWrite, Never),
        ("purge_session", WorkspaceVerifyUser, Never),
        ("redact", WorkspaceVerifyUser, Never),
        ("list_checkpoints", WorkspaceRead, Safe),
        ("create_checkpoint", WorkspaceWrite, Never),
        ("get_checkpoint", WorkspaceRead, Safe),
        ("handoff", WorkspaceRead, Never),
        ("compile_context", WorkspaceRead, Never),
        ("get_receipt", WorkspaceRead, Safe),
        ("report_delivery", WorkspaceRead, Never),
        ("replay_context", WorkspaceRead, Safe),
        ("get_sharing", WorkspaceAdminUser, Safe),
        ("set_default_sharing", WorkspaceVerifyUser, Never),
        ("set_binding", WorkspaceAdminUser, Never),
        ("set_provider", WorkspaceAdminUser, Never),
        ("set_sharing", WorkspaceVerifyUser, Never),
        ("list_consents", WorkspaceAdminUser, Safe),
        ("grant_consent", WorkspaceAdminUser, Never),
        ("revoke_consent", WorkspaceAdminUser, Never),
        ("operation_status", WorkspaceAdminUser, Safe),
        ("create_principal", Admin, Never),
        ("set_token_expiry", Admin, Never),
        ("revoke_principal", Admin, Never),
        ("rotate_token", SelfOrAdmin, Never),
        ("set_grant", WorkspaceAdmin, Never),
        ("backup", Admin, Never),
        ("indexing_status", Admin, Safe),
        ("indexing_pause", Admin, Never),
        ("indexing_resume", Admin, Never),
        ("list_spaces", WorkspaceAdminUser, Safe),
        ("create_space", WorkspaceAdminUser, Never),
        ("activate_space", WorkspaceAdminUser, Never),
        ("shutdown", Admin, Never),
    ]
};

/// What a client may do after receiving an error code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorRetry {
    /// Repeating the same request cannot succeed (fix the request, the credential or the grant).
    Never,
    /// Nothing was applied; the same request may be repeated later (with backoff, honouring
    /// `Retry-After` where present).
    Later,
    /// Nothing was applied; something must change first (new plan, current revision, reconciled
    /// draft, new consent) before a NEW request.
    AfterChange,
    /// The outcome is unknown: repeat only an operation whose `Retry` is `same_idempotency_key` or
    /// `natural_key`, with the same key or body; otherwise read the state.
    IfIdempotent,
}

/// Where a code is produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// The HTTP transport, before any service logic.
    Transport,
    /// The application service, through any HTTP route.
    Http,
    /// Owner commands run offline by the CLI (never an HTTP response today).
    OwnerOffline,
    /// Internal experimental capabilities with no API surface (never an HTTP response today).
    Internal,
}

/// One error code: (code, HTTP status, retry, outcome may be unknown, surface, meaning). The
/// status is the one the daemon actually sends (a test checks it against `http_status`).
pub type ErrorSpec = (&'static str, u16, ErrorRetry, bool, Surface, &'static str);

pub const ERRORS: &[ErrorSpec] = {
    use ErrorRetry::*;
    use Surface::*;
    &[
        // generic service errors
        (
            "INVALID_ARGUMENT",
            400,
            Never,
            false,
            Http,
            "the request is malformed; `field` names it",
        ),
        (
            "UNAUTHENTICATED",
            401,
            Never,
            false,
            Http,
            "missing, invalid, expired or revoked credential",
        ),
        (
            "FORBIDDEN",
            403,
            Never,
            false,
            Http,
            "authenticated, but not permitted (or a non-loopback peer, a foreign Host or an Origin header)",
        ),
        (
            "NOT_FOUND",
            404,
            Never,
            false,
            Http,
            "missing, or not visible to the caller (indistinguishable by design)",
        ),
        (
            "CONFLICT",
            409,
            AfterChange,
            false,
            Http,
            "stale expected_revision; current_revision is given; reconcile, then send a new request",
        ),
        (
            "ALREADY_EXISTS",
            409,
            Never,
            false,
            Http,
            "a unique name already exists in a scope the caller can see",
        ),
        (
            "IDEMPOTENCY_MISMATCH",
            422,
            Never,
            false,
            Http,
            "the Idempotency-Key was used with a different request",
        ),
        (
            "PAYLOAD_TOO_LARGE",
            413,
            Never,
            false,
            Http,
            "a body or field exceeds its limit",
        ),
        (
            "QUEUE_FULL",
            503,
            Later,
            false,
            Http,
            "the bounded write queue (or the connection limit) is full; nothing was admitted",
        ),
        (
            "TIMEOUT",
            504,
            IfIdempotent,
            true,
            Http,
            "no acknowledgement in time; the write may or may not have been applied",
        ),
        (
            "INTERNAL",
            500,
            IfIdempotent,
            true,
            Http,
            "unexpected failure; details stay in the daemon log; outcome of a write unknown",
        ),
        // transport
        (
            "RATE_LIMITED",
            429,
            Later,
            false,
            Transport,
            "too many requests or failed authentications; honour Retry-After",
        ),
        (
            "REQUEST_TIMEOUT",
            408,
            Later,
            false,
            Transport,
            "the request was not received in time; nothing was processed",
        ),
        (
            "HEADERS_TOO_LARGE",
            431,
            Never,
            false,
            Transport,
            "request headers exceed the limit",
        ),
        (
            "NOT_IMPLEMENTED",
            501,
            Never,
            false,
            Transport,
            "an HTTP feature the transport refuses (chunked bodies, Expect, Upgrade)",
        ),
        (
            "METHOD_NOT_ALLOWED",
            405,
            Never,
            false,
            Transport,
            "the path exists with other methods",
        ),
        (
            "UNSUPPORTED_MEDIA_TYPE",
            415,
            Never,
            false,
            Transport,
            "a body that is not application/json",
        ),
        // structured refusals of the service: nothing was written
        (
            "STALE_PREVIEW",
            409,
            AfterChange,
            false,
            Http,
            "the impact preview no longer matches; preview again",
        ),
        (
            "STALE_PLAN",
            409,
            AfterChange,
            false,
            Http,
            "the redaction or purge plan no longer matches; plan again",
        ),
        (
            "REVERT_CONFLICT",
            409,
            AfterChange,
            false,
            Http,
            "an affected memory changed after the commit; items name them",
        ),
        (
            "SUPPORT_NOT_VALID",
            409,
            AfterChange,
            false,
            Http,
            "a support or evidence target is not valid; items name it",
        ),
        (
            "DEPENDENCY_LIMIT_EXCEEDED",
            422,
            Never,
            false,
            Http,
            "the dependency graph would exceed its bound",
        ),
        (
            "RELATION_CYCLE",
            409,
            Never,
            false,
            Http,
            "the relation would create a cycle; items name it",
        ),
        (
            "POLICY_CHANGED",
            409,
            Later,
            false,
            Http,
            "the sharing policy changed during the request; repeat it",
        ),
        (
            "POLICY_CHANGING",
            409,
            Later,
            false,
            Http,
            "a sharing-policy change is in progress; repeat later",
        ),
        (
            "SHARING_POLICY_UNKNOWN",
            409,
            AfterChange,
            false,
            Http,
            "the destination of the request is unknown, so nothing is shared. Two causes: (a) an AGENT principal has no destination binding, or its bound destination is not a configured provider (whatever the request names); (b) ANY principal, user or agent, names a `destination` that is neither `local` nor a configured provider. For (b) correct the destination or omit it where the operation accepts one (handoff, context compile): a user then means `local`, an agent its binding. For (a) the workspace owner must register the provider and bind the principal (sharing/providers, sharing/bindings). A destination wider than the binding is a different refusal (403 FORBIDDEN)",
        ),
        (
            "AUTHORIZATION_CHANGED",
            403,
            Never,
            false,
            Http,
            "the grant was withdrawn while the request ran",
        ),
        (
            "PRINCIPAL_REVOKED",
            403,
            Never,
            false,
            Http,
            "the caller was revoked",
        ),
        (
            "CONSENT_NOT_CURRENT",
            403,
            AfterChange,
            false,
            Http,
            "the consent generation is not current; the owner must grant it again",
        ),
        (
            "DEPENDENCY_CHANGED",
            409,
            AfterChange,
            false,
            Http,
            "a support is no longer disclosable to the author; names nothing",
        ),
        (
            "REVIEW_REQUIRED",
            409,
            AfterChange,
            false,
            Http,
            "the change needs an explicit review decision first",
        ),
        (
            "HISTORY_LIMIT_EXCEEDED",
            409,
            Never,
            false,
            Http,
            "a history read would exceed its bound",
        ),
        (
            "BISECT_LIMIT",
            409,
            Never,
            false,
            Internal,
            "a bisect range exceeds its bound (internal capability)",
        ),
        (
            "MEMORY_REDACTED",
            409,
            Never,
            false,
            Http,
            "the record was redacted by its owner",
        ),
        (
            "REDACTION_PENDING",
            409,
            Later,
            false,
            Http,
            "an authorized redaction is not completed yet; nothing that could contain it is served",
        ),
        (
            "CONVERSATION_PURGED",
            409,
            Never,
            false,
            Http,
            "the conversation was purged; it is not captured again",
        ),
        (
            "SESSION_PURGED",
            409,
            Never,
            false,
            Http,
            "the session was purged",
        ),
        (
            "SESSION_ENDED",
            409,
            AfterChange,
            false,
            Http,
            "the session has ended; resume or create another",
        ),
        (
            "CHECKPOINT_NOT_WARRANTED",
            409,
            Never,
            false,
            Http,
            "nothing changed since the last checkpoint",
        ),
        (
            "CONTEXT_BUDGET_INSUFFICIENT",
            409,
            AfterChange,
            false,
            Http,
            "the mandatory context does not fit the budget",
        ),
        (
            "COMPILATION_STALE",
            409,
            AfterChange,
            false,
            Http,
            "the base context of a delta is stale; compile anew",
        ),
        (
            "DELIVERY_STATE_CONFLICT",
            409,
            Never,
            false,
            Http,
            "the delivery state transition is not allowed",
        ),
        (
            "EVENT_STATE_CONFLICT",
            409,
            Never,
            false,
            Http,
            "the event state transition is not allowed",
        ),
        (
            "CANDIDATE_STATE_CONFLICT",
            409,
            Never,
            false,
            Http,
            "the candidate was already decided",
        ),
        (
            "CAPTURE_CONFLICT",
            409,
            Never,
            false,
            Http,
            "the capture conflicts with what is recorded",
        ),
        (
            "STALE_CONFLICT",
            409,
            AfterChange,
            false,
            Http,
            "the reconciled state changed; read again",
        ),
        (
            "EVENT_QUOTA_EXCEEDED",
            429,
            AfterChange,
            false,
            Http,
            "too many pending or retained events (per principal / per workspace); clears only when events are processed or rejected, not by waiting",
        ),
        (
            "QUOTA_EXCEEDED",
            429,
            AfterChange,
            false,
            Http,
            "a count quota is used up; it does not clear by waiting",
        ),
        (
            "OPERATION_ID_CONFLICT",
            409,
            Never,
            false,
            Http,
            "the logical operation id was used with a different request",
        ),
        (
            "OPERATION_ID_EARLIER_AUTHORIZATION",
            409,
            Never,
            false,
            Http,
            "the operation id was completed under an earlier authorization or lineage; never a fresh write",
        ),
        (
            "OPERATION_ALREADY_COMMITTED",
            409,
            Never,
            false,
            Http,
            "the logical operation is durable, but its result may not be shown (any more); never resubmit it as new",
        ),
        (
            "OPERATION_ID_OTHER_CONVERSATION",
            409,
            Never,
            false,
            Http,
            "the operation id belongs to another conversation",
        ),
        (
            "LEDGER_STALE",
            409,
            Later,
            false,
            Http,
            "the purge ledger is behind; protected operations wait",
        ),
        (
            "LEDGER_DIVERGED",
            409,
            Never,
            false,
            Http,
            "the purge ledger and the vault disagree; owner action required",
        ),
        (
            "LEDGER_ROLLED_BACK",
            409,
            Never,
            false,
            Http,
            "the ledger lacks an anchored position; recovery required",
        ),
        (
            "LEDGER_UNRECONCILED",
            409,
            Never,
            false,
            OwnerOffline,
            "an authorized redaction cannot be applied at start; the vault is not opened",
        ),
        (
            "ANCHOR_UNESTABLISHED",
            409,
            Never,
            false,
            Http,
            "no ledger anchor yet (protected backup/restore refused)",
        ),
        (
            "ANCHOR_DEGRADED",
            409,
            Never,
            false,
            Http,
            "the anchor could not be kept current; owner re-establishment required",
        ),
        (
            "ANCHOR_LOST",
            409,
            Never,
            false,
            Http,
            "an established anchor is missing; owner re-establishment with evidence",
        ),
        (
            "ANCHOR_INVALID",
            409,
            Never,
            false,
            Http,
            "an anchor does not belong to this establishment",
        ),
        (
            "ANCHOR_LOCATION_UNSAFE",
            409,
            Never,
            false,
            Http,
            "the anchor location is inside or around a protected directory, not private, or unsupported",
        ),
        (
            "AUTHORITY_UNRESOLVED",
            409,
            Never,
            false,
            OwnerOffline,
            "no lineage is (provably) the one in use",
        ),
        (
            "AUTHORITY_CONFLICT",
            409,
            Never,
            false,
            OwnerOffline,
            "the authority reference names another lineage or changed concurrently",
        ),
        (
            "AUTHORITY_INVALID",
            409,
            Never,
            false,
            OwnerOffline,
            "the authority reference is unreadable",
        ),
        (
            "LINEAGE_NOT_AUTHORITATIVE",
            409,
            Never,
            false,
            OwnerOffline,
            "the reference vault is not the lineage in use",
        ),
        (
            "LINEAGE_DIVERGED",
            409,
            Never,
            false,
            OwnerOffline,
            "diverged lineages are never interchangeable",
        ),
        (
            "EVIDENCE_REQUIRED",
            409,
            AfterChange,
            false,
            OwnerOffline,
            "an owner receipt or anchor copy is required",
        ),
        (
            "EVIDENCE_REJECTED",
            409,
            Never,
            false,
            OwnerOffline,
            "the evidence does not match this lineage",
        ),
        (
            "FRESHNESS_UNVERIFIED",
            409,
            Never,
            false,
            OwnerOffline,
            "the live vault is not available to verify a restore",
        ),
        (
            "BRANCH_LIMIT",
            409,
            Never,
            false,
            Internal,
            "a branch bound is exceeded (internal capability)",
        ),
        (
            "BRANCH_NOT_OPEN",
            409,
            Never,
            false,
            Internal,
            "the branch is not open (internal capability)",
        ),
        (
            "MERGE_CONFLICTS",
            409,
            AfterChange,
            false,
            Internal,
            "a merge has conflicts (internal capability)",
        ),
        (
            "NOTHING_TO_MERGE",
            409,
            Never,
            false,
            Internal,
            "nothing to merge (internal capability)",
        ),
        (
            "INDEXING_NOT_RUNNING",
            409,
            Never,
            false,
            Http,
            "the indexing worker is not running in this daemon",
        ),
    ]
};

/// Capabilities that exist in the code but have NO HTTP surface (SDKs must not offer them).
pub const NOT_EXPOSED: &[(&str, &str)] = &[
    (
        "branches_and_merge",
        "internal experimental (M5-I, ADR-0054 Proposed)",
    ),
    (
        "historical_retrieval",
        "internal experimental (M5-H); hard caps count hidden records",
    ),
    (
        "dense_and_hybrid_search",
        "internal experimental; needs an end-to-end deadline and the independent v2 evaluation",
    ),
    (
        "protected_restore_lineage_ledger",
        "owner-offline CLI (`restore`, `lineage`, `ledger`), daemon stopped",
    ),
    (
        "agent_integration",
        "CLI (`connect`, `disconnect`, `integration`), writes client configuration",
    ),
    (
        "operation_journal_recovery",
        "CLI (`consent operations`, `consent recover`)",
    ),
    ("owner_token_reset", "CLI offline (`token reset-owner`)"),
    (
        "model_package_install",
        "CLI (`index create-space --package`, feature build); never automatic",
    ),
];

/// The version identities a client sees, and what each one means.
pub fn versions() -> Value {
    json!({
        "product": {"value": env!("CARGO_PKG_VERSION"), "source": "workspace crates; `health.version`", "meaning": "the build; not a release (none exists)"},
        "api": {"value": crate::API_VERSION, "source": "path prefix /v1; `health.api_version`", "meaning": "breaking changes need a new prefix"},
        "contract": {"value": crate::openapi::CONTRACT_VERSION, "source": "openapi.json info.version", "meaning": "the document of the v1 surface: additive changes bump the minor version and keep v1; corrections that change only descriptions or meanings (no shape, status, header or enum value) bump the patch version; adding a value to a closed response enum (for example EvidenceKindDto on EvidenceRecordDto.kind) can break strict generated clients and is treated as potentially breaking (reviewed, with SDK releases); an SDK may require a minimum; not a production release"},
        "schema": {"value": null, "source": "`health.schema_version`", "meaning": "the vault's migration level (internal; a daemon refuses a newer vault)"},
        "sdk": {"value": null, "source": "each SDK package", "meaning": "independent SemVer; declares the api and the minimum contract it supports"},
    })
}

/// The catalogue as generated JSON: operations joined with their OpenAPI facts, errors, versions.
/// Operations that return every visible item in one response: no `cursor`, no `limit`.
/// Documented, not changed (gap G6): a client must not assume a bound, and an SDK must not offer
/// automatic fetching ("fetch all") for them.
pub const UNBOUNDED_LISTS: &[&str] = &[
    "list_consents",
    "list_evidence",
    "list_projects",
    "list_relations",
    "list_spaces",
    "list_tags",
    "list_workspaces",
];

fn pagination(ops: &[Value]) -> Value {
    let with = |key: &str| -> Vec<&str> {
        ops.iter()
            .filter(|o| o[key] == json!(true))
            .filter_map(|o| o["operation_id"].as_str())
            .collect()
    };
    json!({
        "cursor_pages": with("cursor_pagination"),
        "unbounded_lists": UNBOUNDED_LISTS,
        "rules": [
            "a cursor page is {\"items\": [...], \"next_cursor\": string|null}; `next_cursor` is ALWAYS present, and `null` on the last page (never absent)",
            "`limit` is 1-200 (default 50); 0 or above 200 is 400; the cursor is opaque and valid only for the same query",
            "unbounded_lists have neither `cursor` nor `limit`: one response holds every item the caller may see, with no bound the client can rely on; they are excluded from automatic fetching and must not be paged by an SDK",
            "list_events, list_sessions, list_checkpoints and list_candidates take `limit` but no cursor: one bounded response, not a way to read everything"
        ],
    })
}

pub fn catalogue_json() -> String {
    let doc: Value = serde_json::from_str(&crate::openapi_json()).expect("generated");
    let mut ops = Vec::new();
    for (path, item) in doc["paths"].as_object().expect("paths") {
        for (method, op) in item.as_object().expect("path item") {
            let Some(id) = op["operationId"].as_str() else {
                continue;
            };
            let (auth, retry) = OPERATIONS
                .iter()
                .find(|o| o.0 == id)
                .map(|o| (json!(o.1), json!(o.2)))
                .unwrap_or((Value::Null, Value::Null));
            let params: Vec<&str> = op["parameters"]
                .as_array()
                .map(|a| a.iter().filter_map(|p| p["name"].as_str()).collect())
                .unwrap_or_default();
            let body = op["requestBody"]["content"]["application/json"]["schema"]["$ref"]
                .as_str()
                .and_then(|r| r.rsplit('/').next());
            let body_has = |field: &str| {
                body.is_some_and(|b| {
                    doc["components"]["schemas"][b]["properties"]
                        .get(field)
                        .is_some()
                })
            };
            let expected_revision = body.is_some_and(|b| {
                doc["components"]["schemas"][b]["required"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|x| x == "expected_revision"))
            });
            ops.push(json!({
                "operation_id": id,
                "method": method.to_uppercase(),
                "path": path,
                "tag": op["tags"][0],
                "auth": auth,
                "retry": retry,
                "idempotency_key": params.contains(&"Idempotency-Key"),
                "expected_revision_required": expected_revision,
                "cursor_pagination": params.contains(&"cursor") || body_has("cursor"),
                "bounded_limit": params.contains(&"limit") || body_has("limit"),
                "request": body,
            }));
        }
    }
    ops.sort_by(|a, b| a["operation_id"].as_str().cmp(&b["operation_id"].as_str()));
    let errors: Vec<Value> = ERRORS
        .iter()
        .map(|e| {
            json!({"code": e.0, "status": e.1, "retry": e.2, "outcome_unknown": e.3, "surface": e.4, "meaning": e.5})
        })
        .collect();
    let not_exposed: Vec<Value> = NOT_EXPOSED
        .iter()
        .map(|(c, w)| json!({"capability": c, "why": w}))
        .collect();
    let mut s = serde_json::to_string_pretty(&canonical(json!({
        "format": "kaiwen-api-catalogue/1",
        "generated_from": "memory-protocol (do not edit; run `cargo run -p memory-protocol --bin gen-openapi`)",
        "versions": versions(),
        "error_shape": {
            "body": "{\"error\": {\"code\", \"message\", \"field\"?, \"expected_revision\"?, \"current_revision\"?, \"items\"?}}",
            "rules": [
                "`code` is the stable machine identity; `message` is human-readable text and may change",
                "a client must accept codes it does not know: treat an unknown code by its HTTP status, never retry it automatically",
                "a lost response, a cancelled call or a connection error leaves a write's outcome unknown, exactly like TIMEOUT",
                "NOT_FOUND is also the answer for objects the caller may not see"
            ]
        },
        "pagination": pagination(&ops),
        "operations": ops,
        "errors": errors,
        "not_exposed": not_exposed,
    })))
    .expect("serialisable");
    s.push('\n');
    s
}

/// Objects with their keys in sorted order, whatever `serde_json` feature set the build unifies
/// (`preserve_order` keeps insertion order): the generated file must not depend on which other
/// crates are compiled together.
fn canonical(v: Value) -> Value {
    match v {
        Value::Object(o) => {
            let mut entries: Vec<(String, Value)> = o.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, canonical(v)))
                    .collect(),
            )
        }
        Value::Array(a) => Value::Array(a.into_iter().map(canonical).collect()),
        other => other,
    }
}
