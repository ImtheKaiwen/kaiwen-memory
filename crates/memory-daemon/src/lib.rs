//! Kaiwen Memory local daemon: a thin HTTP adapter over `MemoryService`.
//!
//! Security posture (see docs/SECURITY-MODEL and the M1 report):
//! * binds to 127.0.0.1 ONLY; the bind address is not configurable;
//! * every route except `GET /v1/health` needs a bearer token; no CORS headers are ever emitted and
//!   any request carrying an `Origin` header (a browser) or a foreign `Host` header is refused;
//! * request bodies are size-limited before they are read; writes go through the storage crate's
//!   bounded queue (`503 QUEUE_FULL` instead of unbounded buffering) and acknowledgements time out;
//! * logs are structured JSON lines with route templates, status and timing only: never tokens,
//!   query strings, bodies or memory content;
//! * the daemon owns the vault through an OS lock so only one daemon (or exclusive admin command)
//!   can run on a vault at a time.
//!
//! Same-OS-user limit: any process running as the same OS user can read the token file and the
//! database. The token only separates principals and protects against other machines/users and web
//! pages, not against code already running as you.

use memory_core::ids::new_id;
use memory_core::model::Principal;
use memory_core::{Limits, MemoryService, ServiceError, StoreError};
use memory_protocol::*;
use memory_storage::{SqliteStore, StoreOptions, VaultConfig, VaultPaths, acquire_daemon_lock};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs::File;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server};

pub mod client;

/// Test hook that adjusts storage options before the store opens.
pub type StoreTweak = Box<dyn FnOnce(&mut StoreOptions) + Send>;

pub type Svc = MemoryService<SqliteStore>;

#[derive(Debug)]
pub enum DaemonError {
    Store(StoreError),
    Io(String),
}

impl std::fmt::Display for DaemonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DaemonError::Store(e) => write!(f, "{e}"),
            DaemonError::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for DaemonError {}

impl From<StoreError> for DaemonError {
    fn from(e: StoreError) -> Self {
        DaemonError::Store(e)
    }
}

/// How the daemon is started. Production callers use `DaemonOptions::new(dir)`.
pub struct DaemonOptions {
    pub dir: PathBuf,
    /// Overrides `daemon.port` of the vault configuration (0 = pick a free port).
    pub port: Option<u16>,
    /// Also write log lines to stderr (foreground mode).
    pub log_stderr: bool,
    /// Test hook adjusting storage options (queue sizes, artificial delays).
    pub tweak_store: Option<StoreTweak>,
}

impl DaemonOptions {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            port: None,
            log_stderr: false,
            tweak_store: None,
        }
    }
}

struct Logger {
    file: Mutex<Option<File>>,
    stderr: bool,
}

impl Logger {
    fn emit(&self, level: &str, event: &str, fields: serde_json::Value) {
        let mut line = serde_json::json!({
            "ts": memory_core::time::rfc3339_from_us(memory_core::time::now_us()),
            "level": level,
            "event": event,
        });
        if let (Some(l), Some(f)) = (line.as_object_mut(), fields.as_object()) {
            for (k, v) in f {
                l.insert(k.clone(), v.clone());
            }
        }
        let text = format!("{line}\n");
        if let Ok(mut g) = self.file.lock()
            && let Some(f) = g.as_mut()
        {
            let _ = f.write_all(text.as_bytes());
        }
        if self.stderr {
            let _ = std::io::stderr().write_all(text.as_bytes());
        }
    }
}

struct Shared {
    svc: Arc<Svc>,
    max_body: usize,
    port: u16,
    shutdown: AtomicBool,
    log: Logger,
    served: AtomicU64,
}

/// A running daemon. Use `stop()` or `wait()` to shut it down cleanly.
pub struct Daemon {
    addr: SocketAddr,
    shared: Arc<Shared>,
    store: Arc<SqliteStore>,
    threads: Vec<JoinHandle<()>>,
    lock: Option<File>,
    paths: VaultPaths,
}

impl Daemon {
    pub fn start(opts: DaemonOptions) -> Result<Daemon, DaemonError> {
        let paths = VaultPaths::new(&opts.dir);
        let cfg = VaultConfig::load(&paths.config())?;
        let lock = acquire_daemon_lock(&paths)?;
        let mut so = StoreOptions::new(&opts.dir, &cfg)?;
        if let Some(t) = opts.tweak_store {
            t(&mut so);
        }
        let store = Arc::new(SqliteStore::open(so)?);
        let svc = Arc::new(MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config()?,
        ));
        let port = opts.port.unwrap_or(cfg.daemon.port);
        let server = Server::http(("127.0.0.1", port))
            .map_err(|e| DaemonError::Io(format!("cannot bind 127.0.0.1:{port}: {e}")))?;
        let addr = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| DaemonError::Io("unexpected listen address".into()))?;
        std::fs::create_dir_all(paths.logs()).map_err(|e| DaemonError::Io(e.to_string()))?;
        let log_file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths.logs().join("daemon.log"))
            .ok();
        let shared = Arc::new(Shared {
            svc,
            max_body: cfg.daemon.max_body_bytes,
            port: addr.port(),
            shutdown: AtomicBool::new(false),
            log: Logger {
                file: Mutex::new(log_file),
                stderr: opts.log_stderr,
            },
            served: AtomicU64::new(0),
        });
        // runtime.json is written only AFTER the socket is bound, and never contains a secret.
        let runtime = serde_json::json!({
            "pid": std::process::id(),
            "address": addr.to_string(),
            "port": addr.port(),
            "version": env!("CARGO_PKG_VERSION"),
            "started_at": memory_core::time::rfc3339_from_us(memory_core::time::now_us()),
        });
        std::fs::write(paths.runtime(), format!("{runtime}\n"))
            .map_err(|e| DaemonError::Io(format!("cannot write runtime.json: {e}")))?;
        shared.log.emit(
            "info",
            "daemon_started",
            serde_json::json!({"address": addr.to_string(), "workers": cfg.daemon.workers}),
        );
        let server = Arc::new(server);
        let mut threads = Vec::new();
        for i in 0..cfg.daemon.workers {
            let (server, shared) = (server.clone(), shared.clone());
            threads.push(
                std::thread::Builder::new()
                    .name(format!("kaiwen-http-{i}"))
                    .spawn(move || worker(&server, &shared))
                    .map_err(|e| DaemonError::Io(e.to_string()))?,
            );
        }
        Ok(Daemon {
            addr,
            shared,
            store,
            threads,
            lock: Some(lock),
            paths,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn requests_served(&self) -> u64 {
        self.shared.served.load(Ordering::Relaxed)
    }

    /// Ask the daemon to stop (what `POST /v1/admin/shutdown` does).
    pub fn request_stop(&self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
    }

    /// Block until shutdown was requested (by the API or `request_stop`), then drain: in-flight
    /// requests finish, queued writes commit, the runtime file is removed, the lock is released.
    pub fn wait(mut self) {
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.store.close();
        let _ = std::fs::remove_file(self.paths.runtime());
        self.shared.log.emit(
            "info",
            "daemon_stopped",
            serde_json::json!({"requests": self.requests_served()}),
        );
        if let Some(l) = self.lock.take() {
            let _ = l.unlock();
        }
    }

    pub fn stop(self) {
        self.request_stop();
        self.wait();
    }
}

/// Run in the foreground until `POST /v1/admin/shutdown`. `ready` receives the bound address.
pub fn run_foreground(
    opts: DaemonOptions,
    ready: impl FnOnce(SocketAddr),
) -> Result<(), DaemonError> {
    let d = Daemon::start(opts)?;
    ready(d.addr());
    d.wait();
    Ok(())
}

// ----------------------------------------------------------------------------- HTTP plumbing

fn worker(server: &Server, shared: &Shared) {
    while !shared.shutdown.load(Ordering::SeqCst) {
        match server.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(req)) => handle(req, shared),
            Ok(None) => {}
            Err(_) => break,
        }
    }
}

fn header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn json_response(
    status: u16,
    body: &impl Serialize,
    request_id: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let mut r = Response::from_data(bytes).with_status_code(status);
    for (k, v) in [
        ("Content-Type", "application/json"),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Request-Id", request_id),
    ] {
        if let Ok(h) = Header::from_bytes(k, v) {
            r = r.with_header(h);
        }
    }
    if status == 401
        && let Ok(h) = Header::from_bytes("WWW-Authenticate", "Bearer")
    {
        r = r.with_header(h);
    }
    r
}

enum Failure {
    Service(ServiceError),
    Raw(u16, ErrorBody),
}

impl From<ServiceError> for Failure {
    fn from(e: ServiceError) -> Self {
        Failure::Service(e)
    }
}

type Outcome = Result<(u16, serde_json::Value), Failure>;

fn raw(status: u16, code: &str, message: &str) -> Failure {
    Failure::Raw(status, simple_error(code, message))
}

fn to_value<T: Serialize>(status: u16, v: &T) -> Outcome {
    Ok((
        status,
        serde_json::to_value(v).map_err(|e| ServiceError::Internal(e.to_string()))?,
    ))
}

fn handle(mut req: Request, shared: &Shared) {
    let started = Instant::now();
    let request_id = new_id("req");
    let method = req.method().clone();
    let url = req.url().to_string();
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (url.clone(), String::new()),
    };
    let mut template = "(rejected)".to_string();
    let mut principal_id = None::<String>;
    let outcome = guard(
        &mut req,
        shared,
        &method,
        &path,
        &query,
        &mut template,
        &mut principal_id,
    );
    let (status, body) = match outcome {
        Ok((s, v)) => (s, v),
        Err(Failure::Service(e)) => {
            if let ServiceError::Internal(detail) = &e {
                // the detail stays in the (private) log; the client only sees "internal error"
                shared.log.emit(
                    "error",
                    "internal_error",
                    serde_json::json!({"request_id": request_id, "detail": detail}),
                );
            }
            (
                http_status(&e),
                serde_json::to_value(error_body(&e)).unwrap_or_default(),
            )
        }
        Err(Failure::Raw(s, b)) => (s, serde_json::to_value(b).unwrap_or_default()),
    };
    shared.served.fetch_add(1, Ordering::Relaxed);
    shared.log.emit(
        "info",
        "request",
        serde_json::json!({
            "request_id": request_id,
            "method": method.as_str(),
            "route": template,
            "status": status,
            "ms": started.elapsed().as_millis() as u64,
            "principal": principal_id,
        }),
    );
    let mut resp = json_response(status, &body, &request_id);
    if status == 413
        && let Ok(h) = Header::from_bytes("Connection", "close")
    {
        resp = resp.with_header(h);
    }
    let _ = req.respond(resp);
}

fn host_allowed(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn guard(
    req: &mut Request,
    shared: &Shared,
    method: &Method,
    path: &str,
    query: &str,
    template: &mut String,
    principal_id: &mut Option<String>,
) -> Outcome {
    // 1. defence in depth against DNS rebinding and browser-originated requests (no CORS, ever)
    if !req.remote_addr().is_none_or(|a| a.ip().is_loopback()) {
        return Err(raw(403, "FORBIDDEN", "loopback connections only"));
    }
    match header(req, "Host") {
        Some(h) if host_allowed(h, shared.port) => {}
        _ => return Err(raw(403, "FORBIDDEN", "unexpected Host header")),
    }
    if header(req, "Origin").is_some() {
        return Err(raw(
            403,
            "FORBIDDEN",
            "browser-originated requests are not allowed (no CORS)",
        ));
    }
    if path.contains('%') || path.contains("//") || path.len() > 300 {
        return Err(raw(404, "NOT_FOUND", "no such route"));
    }
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    let is_health = *method == Method::Get && path == "/v1/health";
    // 2. authentication for everything but health (also for unknown routes: no route probing)
    let principal = if is_health {
        None
    } else {
        let token = header(req, "Authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .ok_or(ServiceError::Unauthenticated)?;
        let p = shared.svc.authenticate(token)?;
        *principal_id = Some(p.id.clone());
        Some(p)
    };
    // 3. body, size-limited BEFORE it is read
    let body = if matches!(method, Method::Post | Method::Put | Method::Patch) {
        read_body(req, shared.max_body)?
    } else {
        Vec::new()
    };
    let idem = header(req, "Idempotency-Key").map(str::to_string);
    route(
        shared,
        principal.as_ref(),
        method,
        &segs,
        query,
        &body,
        idem.as_deref(),
        template,
    )
}

fn read_body(req: &mut Request, max: usize) -> Result<Vec<u8>, Failure> {
    if req.body_length().is_some_and(|n| n > max) {
        return Err(Failure::Service(ServiceError::PayloadTooLarge(format!(
            "request body exceeds {max} bytes"
        ))));
    }
    let ct = header(req, "Content-Type")
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut buf = Vec::new();
    req.as_reader()
        .take(max as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| raw(400, "INVALID_ARGUMENT", "cannot read the request body"))?;
    if buf.len() > max {
        return Err(Failure::Service(ServiceError::PayloadTooLarge(format!(
            "request body exceeds {max} bytes"
        ))));
    }
    if !buf.is_empty() && !ct.starts_with("application/json") {
        return Err(raw(
            415,
            "UNSUPPORTED_MEDIA_TYPE",
            "Content-Type must be application/json",
        ));
    }
    Ok(buf)
}

fn parse_json<T: DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    let src: &[u8] = if body.is_empty() { b"{}" } else { body };
    serde_json::from_slice(src)
        .map_err(|e| Failure::Service(ServiceError::invalid("body", &e.to_string())))
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Strict query parsing: only the listed keys are accepted.
fn query_params(q: &str, allowed: &[&str]) -> Result<Vec<(String, String)>, ServiceError> {
    let mut out = Vec::new();
    if q.is_empty() {
        return Ok(out);
    }
    if q.len() > 1000 {
        return Err(ServiceError::invalid("query", "query string too long"));
    }
    for pair in q.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let (k, v) = (
            percent_decode(k).ok_or_else(|| ServiceError::invalid("query", "bad encoding"))?,
            percent_decode(v).ok_or_else(|| ServiceError::invalid("query", "bad encoding"))?,
        );
        if !allowed.contains(&k.as_str()) {
            return Err(ServiceError::invalid(
                "query",
                &format!("unknown parameter {k:?}"),
            ));
        }
        out.push((k, v));
    }
    Ok(out)
}

fn qget<'a>(p: &'a [(String, String)], k: &str) -> Option<&'a str> {
    p.iter()
        .rev()
        .find(|(a, _)| a == k)
        .map(|(_, v)| v.as_str())
}

#[allow(clippy::too_many_arguments)]
fn route(
    shared: &Shared,
    p: Option<&Principal>,
    method: &Method,
    segs: &[&str],
    query: &str,
    body: &[u8],
    idem: Option<&str>,
    template: &mut String,
) -> Outcome {
    use Method::{Get, Patch, Post, Put};
    let svc = &shared.svc;
    let mut set = |t: &str| *template = t.to_string();
    // health is the only route without a principal
    let Some(p) = p else {
        set("/v1/health");
        let h = svc.health()?;
        return to_value(200, &HealthDto::from(&h));
    };
    let no_query = |q: &str| query_params(q, &[]).map(|_| ());
    match (method, segs) {
        (Get, ["v1", "status"]) => {
            set("/v1/status");
            no_query(query)?;
            to_value(200, &StorageStatusDto::from(&svc.storage_status(p)?))
        }
        (Post, ["v1", "workspaces"]) => {
            set("/v1/workspaces");
            let r: CreateWorkspaceRequest = parse_json(body)?;
            to_value(201, &WorkspaceDto::from(&svc.create_workspace(p, &r.name)?))
        }
        (Get, ["v1", "workspaces"]) => {
            set("/v1/workspaces");
            no_query(query)?;
            let items = svc.list_workspaces(p)?.iter().map(Into::into).collect();
            to_value(200, &WorkspaceList { items })
        }
        (Post, ["v1", "workspaces", ws, "projects"]) => {
            set("/v1/workspaces/{workspace_id}/projects");
            let r: CreateProjectRequest = parse_json(body)?;
            to_value(201, &ProjectDto::from(&svc.create_project(p, ws, &r.name)?))
        }
        (Get, ["v1", "workspaces", ws, "projects"]) => {
            set("/v1/workspaces/{workspace_id}/projects");
            no_query(query)?;
            let items = svc.list_projects(p, ws)?.iter().map(Into::into).collect();
            to_value(200, &ProjectList { items })
        }
        (Post, ["v1", "workspaces", ws, "memories"]) => {
            set("/v1/workspaces/{workspace_id}/memories");
            let r: CreateMemoryRequest = parse_json(body)?;
            let w = svc.create_memory(p, ws, r.into_core()?, idem)?;
            to_value(
                if w.replayed { 200 } else { 201 },
                &MemoryWriteResponse::from(&w),
            )
        }
        (Get, ["v1", "workspaces", ws, "memories"]) => {
            set("/v1/workspaces/{workspace_id}/memories");
            let q = query_params(query, &["project_id", "status", "limit", "cursor"])?;
            let status = qget(&q, "status").map(parse_status).transpose()?;
            let limit = qget(&q, "limit")
                .map(|v| {
                    v.parse::<usize>()
                        .map_err(|_| ServiceError::invalid("limit", "not a number"))
                })
                .transpose()?;
            let page = svc.list_memories(
                p,
                ws,
                qget(&q, "project_id"),
                status,
                limit,
                qget(&q, "cursor"),
            )?;
            to_value(
                200,
                &MemoryPageDto {
                    items: page.items.iter().map(Into::into).collect(),
                    next_cursor: page.next_cursor,
                },
            )
        }
        (Get, ["v1", "workspaces", ws, "memories", id]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}");
            no_query(query)?;
            to_value(200, &MemoryDto::from(&svc.get_memory(p, ws, id)?))
        }
        (Patch, ["v1", "workspaces", ws, "memories", id]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}");
            let r: UpdateMemoryRequest = parse_json(body)?;
            let w = svc.update_memory(p, ws, id, r.into_core()?, idem)?;
            to_value(200, &MemoryWriteResponse::from(&w))
        }
        (Post, ["v1", "workspaces", ws, "memories", id, "archive"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/archive");
            let r: ArchiveMemoryRequest = parse_json(body)?;
            let w = svc.archive_memory(p, ws, id, r.expected_revision, r.message, idem)?;
            to_value(200, &MemoryWriteResponse::from(&w))
        }
        (Get, ["v1", "workspaces", ws, "memories", id, "history"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/history");
            let q = query_params(query, &["include_content"])?;
            let inc = match qget(&q, "include_content") {
                None | Some("false") => false,
                Some("true") => true,
                Some(_) => {
                    return Err(ServiceError::invalid("include_content", "true or false").into());
                }
            };
            let items = svc
                .history(p, ws, id, inc)?
                .iter()
                .map(Into::into)
                .collect();
            to_value(200, &HistoryResponse { items })
        }
        (Post, ["v1", "workspaces", ws, "search"]) => {
            set("/v1/workspaces/{workspace_id}/search");
            let r: SearchRequest = parse_json(body)?;
            let page = svc.search(
                p,
                ws,
                &r.query,
                r.project_id.as_deref(),
                r.limit,
                r.cursor.as_deref(),
            )?;
            to_value(
                200,
                &SearchPageDto {
                    items: page
                        .items
                        .iter()
                        .map(|h| SearchHitDto {
                            memory: (&h.record).into(),
                            score: h.score,
                        })
                        .collect(),
                    next_cursor: page.next_cursor,
                },
            )
        }
        (Post, ["v1", "principals"]) => {
            set("/v1/principals");
            let r: CreatePrincipalRequest = parse_json(body)?;
            let c = svc.create_principal(p, &r.name, parse_principal_kind(&r.kind)?, r.is_admin)?;
            to_value(201, &PrincipalCreatedDto::from(&c))
        }
        (Put, ["v1", "workspaces", ws, "grants", pid]) => {
            set("/v1/workspaces/{workspace_id}/grants/{principal_id}");
            let r: SetGrantRequest = parse_json(body)?;
            svc.set_grant(p, ws, pid, r.into_core())?;
            to_value(200, &Ack { ok: true })
        }
        (Post, ["v1", "admin", "backup"]) => {
            set("/v1/admin/backup");
            if !p.is_admin {
                return Err(
                    ServiceError::Forbidden("administrator permission required".into()).into(),
                );
            }
            let r: BackupRequest = parse_json(body)?;
            let dest = PathBuf::from(&r.path);
            if !dest.is_absolute() {
                return Err(ServiceError::invalid("path", "must be an absolute path").into());
            }
            let info = svc.backup(p, &dest)?;
            to_value(201, &BackupResponse::new(&r.path, &info))
        }
        (Post, ["v1", "admin", "shutdown"]) => {
            set("/v1/admin/shutdown");
            if !p.is_admin {
                return Err(
                    ServiceError::Forbidden("administrator permission required".into()).into(),
                );
            }
            shared.shutdown.store(true, Ordering::SeqCst);
            to_value(202, &Ack { ok: true })
        }
        _ => {
            // Known path with the wrong method -> 405, otherwise 404.
            set("(unmatched)");
            let known = matches!(
                segs,
                ["v1", "status" | "workspaces" | "principals"]
                    | ["v1", "workspaces", _, "projects" | "memories" | "search"]
                    | ["v1", "workspaces", _, "memories", _]
                    | ["v1", "workspaces", _, "memories", _, "archive" | "history"]
                    | ["v1", "workspaces", _, "grants", _]
                    | ["v1", "admin", "backup" | "shutdown"]
            );
            if known {
                Err(raw(
                    405,
                    "METHOD_NOT_ALLOWED",
                    "method not allowed for this route",
                ))
            } else {
                Err(raw(404, "NOT_FOUND", "no such route"))
            }
        }
    }
}
