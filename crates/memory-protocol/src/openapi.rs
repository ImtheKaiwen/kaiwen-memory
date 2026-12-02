//! The OpenAPI contract, generated from the DTOs in this crate. The functions below exist only to
//! carry `#[utoipa::path]` documentation; the daemon implements the routes.

#![allow(dead_code)]

use crate::*;
use utoipa::OpenApi;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};

#[utoipa::path(get, path = "/v1/health", summary = "Liveness and schema version (no authentication; contains no memory data).", tag = "system", responses((status = 200, description = "Success", body = HealthDto)), security(()))]
fn health() {}

#[utoipa::path(get, path = "/v1/status", summary = "Storage status (administrator).", tag = "admin", responses((status = 200, description = "Success", body = StorageStatusDto), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody)), security(("bearer" = [])))]
fn status() {}

#[utoipa::path(post, path = "/v1/workspaces", summary = "Create a workspace (administrator).", tag = "workspace", request_body = CreateWorkspaceRequest, responses((status = 201, description = "Success", body = WorkspaceDto), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody)), security(("bearer" = [])))]
fn create_workspace() {}

#[utoipa::path(get, path = "/v1/workspaces", summary = "List the workspaces the caller may see.", tag = "workspace", responses((status = 200, description = "Success", body = WorkspaceList), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody)), security(("bearer" = [])))]
fn list_workspaces() {}

#[utoipa::path(post, path = "/v1/workspaces/{workspace_id}/projects", summary = "Create a project in a workspace.", tag = "workspace", params(("workspace_id" = String, Path, description = "Workspace id")), request_body = CreateProjectRequest, responses((status = 201, description = "Success", body = ProjectDto), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody)), security(("bearer" = [])))]
fn create_project() {}

#[utoipa::path(get, path = "/v1/workspaces/{workspace_id}/projects", summary = "List projects of a workspace.", tag = "workspace", params(("workspace_id" = String, Path, description = "Workspace id")), responses((status = 200, description = "Success", body = ProjectList), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody)), security(("bearer" = [])))]
fn list_projects() {}

#[utoipa::path(post, path = "/v1/workspaces/{workspace_id}/memories", summary = "Create a memory (one atomic commit). Supports Idempotency-Key.", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id"), ("Idempotency-Key" = Option<String>, Header, description = "Client-chosen key (1-128 chars of A-Z a-z 0-9 . _ : -) making retries safe")), request_body = CreateMemoryRequest, responses((status = 201, description = "Success", body = MemoryWriteResponse), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody), (status = 413, description = "Payload too large", body = ErrorBody), (status = 422, description = "Idempotency key reused with a different request", body = ErrorBody), (status = 503, description = "Write queue full: retry with backoff", body = ErrorBody), (status = 504, description = "Timed out, outcome unknown: retry with the same Idempotency-Key", body = ErrorBody)), security(("bearer" = [])))]
fn create_memory() {}

#[utoipa::path(get, path = "/v1/workspaces/{workspace_id}/memories", summary = "List memories, newest first, keyset-paginated. Archived memories only with status=archived.", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id"), ("project_id" = Option<String>, Query, description = "Restrict to a project"), ("status" = Option<String>, Query, description = "active (default) or archived"), ("limit" = Option<usize>, Query, description = "Page size, 1-200, default 50"), ("cursor" = Option<String>, Query, description = "Opaque cursor from next_cursor")), responses((status = 200, description = "Success", body = MemoryPageDto), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody)), security(("bearer" = [])))]
fn list_memories() {}

#[utoipa::path(get, path = "/v1/workspaces/{workspace_id}/memories/{memory_id}", summary = "Get the current revision of a memory (archived memories included).", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id"), ("memory_id" = String, Path, description = "Memory id")), responses((status = 200, description = "Success", body = MemoryDto), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody)), security(("bearer" = [])))]
fn get_memory() {}

#[utoipa::path(patch, path = "/v1/workspaces/{workspace_id}/memories/{memory_id}", summary = "Update a memory. expected_revision is mandatory; a stale value yields 409. Supports Idempotency-Key.", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id"), ("memory_id" = String, Path, description = "Memory id"), ("Idempotency-Key" = Option<String>, Header, description = "Client-chosen key (1-128 chars of A-Z a-z 0-9 . _ : -) making retries safe")), request_body = UpdateMemoryRequest, responses((status = 200, description = "Success", body = MemoryWriteResponse), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody), (status = 413, description = "Payload too large", body = ErrorBody), (status = 422, description = "Idempotency key reused with a different request", body = ErrorBody), (status = 503, description = "Write queue full: retry with backoff", body = ErrorBody), (status = 504, description = "Timed out, outcome unknown: retry with the same Idempotency-Key", body = ErrorBody)), security(("bearer" = [])))]
fn update_memory() {}

#[utoipa::path(post, path = "/v1/workspaces/{workspace_id}/memories/{memory_id}/archive", summary = "Archive a memory (history is kept; this is not erasure). Supports Idempotency-Key.", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id"), ("memory_id" = String, Path, description = "Memory id"), ("Idempotency-Key" = Option<String>, Header, description = "Client-chosen key (1-128 chars of A-Z a-z 0-9 . _ : -) making retries safe")), request_body = ArchiveMemoryRequest, responses((status = 200, description = "Success", body = MemoryWriteResponse), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody), (status = 422, description = "Idempotency key reused with a different request", body = ErrorBody), (status = 503, description = "Write queue full: retry with backoff", body = ErrorBody), (status = 504, description = "Timed out, outcome unknown: retry with the same Idempotency-Key", body = ErrorBody)), security(("bearer" = [])))]
fn archive_memory() {}

#[utoipa::path(get, path = "/v1/workspaces/{workspace_id}/memories/{memory_id}/history", summary = "Immutable revision history, oldest first.", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id"), ("memory_id" = String, Path, description = "Memory id"), ("include_content" = Option<bool>, Query, description = "Include revision content (default false)")), responses((status = 200, description = "Success", body = HistoryResponse), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody)), security(("bearer" = [])))]
fn memory_history() {}

#[utoipa::path(post, path = "/v1/workspaces/{workspace_id}/search", summary = "Full-text recall (BM25). The query travels in the body, never in the URL.", tag = "memory", params(("workspace_id" = String, Path, description = "Workspace id")), request_body = SearchRequest, responses((status = 200, description = "Success", body = SearchPageDto), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody)), security(("bearer" = [])))]
fn search() {}

#[utoipa::path(post, path = "/v1/principals", summary = "Create a principal and return its token once (administrator).", tag = "admin", request_body = CreatePrincipalRequest, responses((status = 201, description = "Success", body = PrincipalCreatedDto), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody)), security(("bearer" = [])))]
fn create_principal() {}

#[utoipa::path(put, path = "/v1/workspaces/{workspace_id}/grants/{principal_id}", summary = "Set a principal's grants in a workspace (workspace admin).", tag = "admin", params(("workspace_id" = String, Path, description = "Workspace id"), ("principal_id" = String, Path, description = "Principal id")), request_body = SetGrantRequest, responses((status = 200, description = "Success", body = Ack), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 404, description = "Not found, or not visible to the caller", body = ErrorBody)), security(("bearer" = [])))]
fn set_grant() {}

#[utoipa::path(post, path = "/v1/admin/backup", summary = "Consistent online backup to a new file (administrator).", tag = "admin", request_body = BackupRequest, responses((status = 201, description = "Success", body = BackupResponse), (status = 400, description = "Invalid request", body = ErrorBody), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody), (status = 409, description = "Revision conflict or name already exists", body = ErrorBody)), security(("bearer" = [])))]
fn backup() {}

#[utoipa::path(post, path = "/v1/admin/shutdown", summary = "Graceful shutdown: drains in-flight writes (administrator).", tag = "admin", responses((status = 202, description = "Success", body = Ack), (status = 401, description = "Missing or invalid bearer token", body = ErrorBody), (status = 403, description = "Authenticated but not permitted", body = ErrorBody)), security(("bearer" = [])))]
fn shutdown() {}

struct BearerAuth;

impl utoipa::Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .description(Some("Principal token (kwn_...). Loopback only."))
                    .build(),
            ),
        );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Kaiwen Memory local API",
        version = "1.0.0",
        description = "Local-only, loopback HTTP API of the Kaiwen Memory daemon. All routes except /v1/health require a bearer token. Mutations are atomic commits; retries are safe with Idempotency-Key; updates require expected_revision."
    ),
    paths(health, status, create_workspace, list_workspaces, create_project, list_projects, create_memory, list_memories, get_memory, update_memory, archive_memory, memory_history, search, create_principal, set_grant, backup, shutdown),
    components(schemas(CreateWorkspaceRequest, CreateProjectRequest, CreatePrincipalRequest, SetGrantRequest, EvidenceDto, CreateMemoryRequest, UpdateMemoryRequest, ArchiveMemoryRequest, SearchRequest, BackupRequest, WorkspaceDto, ProjectDto, PrincipalDto, PrincipalCreatedDto, MemoryDto, CommitDto, MemoryWriteResponse, WorkspaceList, ProjectList, MemoryPageDto, SearchHitDto, SearchPageDto, RevisionDto, HistoryResponse, HealthDto, StorageStatusDto, BackupResponse, Ack, ErrorBody, ErrorDetail)),
    modifiers(&BearerAuth),
    tags((name = "memory"), (name = "workspace"), (name = "admin"), (name = "system"))
)]
pub struct ApiDoc;
