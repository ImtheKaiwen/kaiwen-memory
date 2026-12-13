//! Kaiwen Memory local daemon: a thin HTTP adapter over `MemoryService`.
//!
//! Security posture (see docs/SECURITY-AND-PRIVACY and the M1/M2 reports):
//! * binds to 127.0.0.1 ONLY; the bind address is not configurable;
//! * every route except `GET /v1/health` needs a bearer token; no CORS headers are ever emitted and
//!   any request carrying an `Origin` header (a browser) or a foreign `Host` header is refused;
//! * the transport ([`transport`], ADR-0020) enforces real socket deadlines for headers and body,
//!   hard header/body/connection limits and rejects every request shape the API does not need;
//! * writes go through the storage crate's bounded queue (`503 QUEUE_FULL` instead of unbounded
//!   buffering) and acknowledgements time out;
//! * repeated failed authentication is throttled (tarpit + `429`), valid tokens are never blocked;
//! * logs are structured JSON lines with route templates, status and timing only: never tokens,
//!   query strings, bodies or memory content;
//! * the daemon owns the vault through an OS lock so only one daemon (or exclusive admin command)
//!   can run on a vault at a time;
//! * shutdown (API, `StopHandle`, Ctrl+C in foreground) stops accepting, lets in-flight requests
//!   finish and drains queued writes before the lock is released.
//!
//! Same-OS-user limit: any process running as the same OS user can read the token file and the
//! database. The token only separates principals and protects against other machines/users and web
//! pages, not against code already running as you.

mod routes_m3;

use memory_core::ids::new_id;
use memory_core::model::Principal;
use memory_core::operation::OperationContext;
use memory_core::{MemoryService, ServiceError, StoreError};
use memory_protocol::*;
use memory_storage::{SqliteStore, StoreOptions, VaultConfig, VaultPaths, acquire_daemon_lock};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use transport::{HttpRequest, ReadError, TransportLimits, read_request, write_response};

pub mod client;
pub mod probes;
pub mod transport;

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
    /// The background indexing worker. `None` (the default) starts no worker at all.
    pub index: Option<IndexSetup>,
}

/// How a caller asked for the background indexing worker (M5-G, WP-02).
pub enum IndexSetup {
    Enabled(Box<IndexOptions>),
    /// Indexing was asked for but cannot run (for example a build without the inference
    /// feature, or a configuration the caller refused): reported as `failed` with this stable
    /// code; the daemon serves lexically.
    Unavailable(&'static str),
}

/// A source of the model of ONE space, built from that space's stored identity. Construction
/// must be cheap: no model weights may be loaded here.
pub type MakeSource = Box<
    dyn FnOnce(
            &memory_core::index::SpaceSpec,
        )
            -> Result<Arc<dyn memory_core::index_scheduler::EmbedderSource>, &'static str>
        + Send,
>;

/// An explicitly enabled background indexing worker: which embedding space it fills, where its
/// model comes from (loaded lazily) and how it is paced.
pub struct IndexOptions {
    /// The space to fill; its stored identity is what the source must produce.
    pub space_id: String,
    pub make_source: MakeSource,
    pub config: memory_core::index_scheduler::SchedulerConfig,
    /// Where machine facts come from. `None` = [`probes::Prober`] of this crate (cached, bounded
    /// read-only measurements; anything it cannot measure stays unknown).
    pub probe: Option<memory_core::index_scheduler::Probe>,
}

/// The daemon's indexing worker as the admin routes see it.
enum Indexing {
    Disabled,
    /// Asked for, never started: the code says why.
    Failed(&'static str),
    Running(memory_core::index_scheduler::IndexScheduler),
}

impl DaemonOptions {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            port: None,
            log_stderr: false,
            tweak_store: None,
            index: None,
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

/// Failed-authentication throttle. Valid tokens are never blocked (so a local process cannot lock
/// the owner out); once `max_failures` bad attempts happened inside `window`, every further bad
/// attempt is delayed (tarpit, bounded by the connection cap) and answered `429` until the window
/// has passed.
struct AuthThrottle {
    max_failures: usize,
    window: Duration,
    tarpit: Duration,
    failures: Mutex<VecDeque<Instant>>,
}

impl AuthThrottle {
    /// Record a failed attempt; returns the `Retry-After` seconds when the caller is throttled.
    fn failed(&self) -> Option<u64> {
        let now = Instant::now();
        let mut f = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        while f
            .front()
            .is_some_and(|t| now.duration_since(*t) > self.window)
        {
            f.pop_front();
        }
        f.push_back(now);
        if f.len() > self.max_failures {
            let oldest = *f.front().expect("non-empty");
            let left = self.window.saturating_sub(now.duration_since(oldest));
            Some(left.as_secs().max(1))
        } else {
            None
        }
    }
}

struct Shared {
    svc: Arc<Svc>,
    limits: TransportLimits,
    max_connections: usize,
    port: u16,
    shutdown: AtomicBool,
    active: AtomicUsize,
    log: Logger,
    served: AtomicU64,
    throttle: AuthThrottle,
    agent_rate: RateLimit,
    indexing: Mutex<Indexing>,
}

/// Requests per minute allowed to one AGENT principal. Users are never limited, so a runaway client
/// cannot lock the owner out.
struct RateLimit {
    per_minute: u32,
    windows: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimit {
    /// `Some(retry_after_seconds)` when this request must be refused.
    fn exceeded(&self, principal_id: &str) -> Option<u64> {
        let now = Instant::now();
        let mut w = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let e = w.entry(principal_id.to_string()).or_insert((now, 0));
        if now.duration_since(e.0) >= Duration::from_secs(60) {
            *e = (now, 0);
        }
        if e.1 >= self.per_minute {
            return Some(
                60u64
                    .saturating_sub(now.duration_since(e.0).as_secs())
                    .max(1),
            );
        }
        e.1 += 1;
        None
    }
}

/// Clonable handle that requests a graceful stop (used by the Ctrl+C handler).
#[derive(Clone)]
pub struct StopHandle(Arc<Shared>);

impl StopHandle {
    pub fn stop(&self) {
        self.0.shutdown.store(true, Ordering::SeqCst);
    }
}

/// A running daemon. Use `stop()` or `wait()` to shut it down cleanly.
pub struct Daemon {
    addr: SocketAddr,
    shared: Arc<Shared>,
    store: Arc<SqliteStore>,
    accept: Option<JoinHandle<()>>,
    processor: Option<JoinHandle<()>>,
    lock: Option<File>,
    paths: VaultPaths,
}

struct ActiveGuard<'a>(&'a AtomicUsize);

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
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
            cfg.service_limits(),
            cfg.search_config()?,
        ));
        let port = opts.port.unwrap_or(cfg.daemon.port);
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| DaemonError::Io(format!("cannot bind 127.0.0.1:{port}: {e}")))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| DaemonError::Io(e.to_string()))?;
        let addr = listener
            .local_addr()
            .map_err(|e| DaemonError::Io(e.to_string()))?;
        std::fs::create_dir_all(paths.logs()).map_err(|e| DaemonError::Io(e.to_string()))?;
        let log_file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths.logs().join("daemon.log"))
            .ok();
        let deadline = Duration::from_millis(cfg.daemon.request_timeout_ms);
        let shared = Arc::new(Shared {
            svc,
            limits: TransportLimits {
                max_header_bytes: 16 * 1024,
                max_headers: 64,
                max_body_bytes: cfg.daemon.max_body_bytes,
                header_deadline: deadline.min(Duration::from_secs(10)),
                body_deadline: deadline,
                write_timeout: Duration::from_secs(5),
            },
            max_connections: cfg.daemon.max_connections,
            port: addr.port(),
            shutdown: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            log: Logger {
                file: Mutex::new(log_file),
                stderr: opts.log_stderr,
            },
            served: AtomicU64::new(0),
            throttle: AuthThrottle {
                max_failures: cfg.daemon.auth_max_failures,
                window: Duration::from_secs(cfg.daemon.auth_window_secs),
                tarpit: Duration::from_millis(cfg.daemon.auth_tarpit_ms),
                failures: Mutex::new(VecDeque::new()),
            },
            agent_rate: RateLimit {
                per_minute: cfg.daemon.agent_requests_per_minute,
                windows: Mutex::new(HashMap::new()),
            },
            indexing: Mutex::new(Indexing::Disabled),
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
            serde_json::json!({"address": addr.to_string(), "max_connections": cfg.daemon.max_connections}),
        );
        let s2 = shared.clone();
        let accept = std::thread::Builder::new()
            .name("kaiwen-accept".into())
            .spawn(move || accept_loop(listener, s2))
            .map_err(|e| DaemonError::Io(e.to_string()))?;
        // events left in `processing` by a crash are retried before anything new is claimed
        shared
            .svc
            .recover_events()
            .map_err(|e| DaemonError::Io(format!("event recovery failed: {e}")))?;
        let processor = match cfg.events.auto_process_ms {
            0 => None,
            ms => {
                let s = shared.clone();
                Some(
                    std::thread::Builder::new()
                        .name("kaiwen-events".into())
                        .spawn(move || processor_loop(&s, Duration::from_millis(ms)))
                        .map_err(|e| DaemonError::Io(e.to_string()))?,
                )
            }
        };
        // the indexing worker is opt-in; the daemon's own read of the workspace ids is internal
        let indexing = match opts.index {
            None => Indexing::Disabled,
            Some(IndexSetup::Unavailable(code)) => Indexing::Failed(code),
            Some(IndexSetup::Enabled(o)) => start_indexing(&store, &opts.dir, *o),
        };
        if let Indexing::Failed(code) = &indexing {
            shared.log.emit(
                "warn",
                "indexing_not_started",
                serde_json::json!({"code": code}),
            );
        }
        *shared.indexing.lock().unwrap_or_else(|e| e.into_inner()) = indexing;
        Ok(Daemon {
            processor,
            addr,
            shared,
            store,
            accept: Some(accept),
            lock: Some(lock),
            paths,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The state of the background indexing worker, as `GET /v1/admin/indexing` reports it.
    pub fn index_status(&self) -> IndexingStatusDto {
        indexing_status(&self.shared)
    }

    /// Pause or resume the indexing worker (no effect when none is running).
    pub fn pause_indexing(&self, paused: bool) {
        if let Indexing::Running(s) = &*self
            .shared
            .indexing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
        {
            if paused {
                s.pause();
            } else {
                s.resume();
            }
        }
    }

    pub fn requests_served(&self) -> u64 {
        self.shared.served.load(Ordering::Relaxed)
    }

    pub fn stop_handle(&self) -> StopHandle {
        StopHandle(self.shared.clone())
    }

    /// Ask the daemon to stop (what `POST /v1/admin/shutdown` does).
    pub fn request_stop(&self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
    }

    /// Block until shutdown was requested (by the API, `request_stop` or a `StopHandle`), then
    /// drain: no new connections, in-flight requests finish and are answered, queued writes
    /// commit, the runtime file is removed, the lock is released. An acknowledged mutation is
    /// always already durable (acknowledgement follows COMMIT); a request that was never
    /// acknowledged is either completed here or refused at the socket, never silently half-applied.
    pub fn wait(mut self) {
        if let Some(a) = self.accept.take() {
            let _ = a.join();
        }
        // in-flight handlers are bounded by the transport deadlines and the store ack timeout
        let limit = Instant::now() + Duration::from_secs(60);
        while self.shared.active.load(Ordering::SeqCst) > 0 && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(t) = self.processor.take() {
            let _ = t.join();
        }
        // the indexing worker finishes its batch and is joined BEFORE the store closes
        let taken = std::mem::replace(
            &mut *self
                .shared
                .indexing
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
            Indexing::Disabled,
        );
        if let Indexing::Running(s) = taken {
            let end = s.shutdown();
            self.shared.log.emit(
                "info",
                "indexing_stopped",
                serde_json::json!({"stored": end.stored, "loads": end.loads, "unloads": end.unloads}),
            );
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

/// Run in the foreground until `POST /v1/admin/shutdown` or the returned handle fires.
/// `ready` receives the bound address and a [`StopHandle`] (for a Ctrl+C handler).
pub fn run_foreground(
    opts: DaemonOptions,
    ready: impl FnOnce(SocketAddr, StopHandle),
) -> Result<(), DaemonError> {
    let d = Daemon::start(opts)?;
    ready(d.addr(), d.stop_handle());
    d.wait();
    Ok(())
}

// ----------------------------------------------------------------------------- event processor

/// Process accepted events and apply retention until shutdown. Logs counts only.
fn processor_loop(shared: &Shared, every: Duration) {
    let mut maintained: Option<Instant> = None;
    while !shared.shutdown.load(Ordering::SeqCst) {
        if maintained.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
            if let Err(e) = shared.svc.maintain(memory_core::time::now_us()) {
                shared.log.emit(
                    "warn",
                    "maintenance_failed",
                    serde_json::json!({"code": e.code()}),
                );
            }
            maintained = Some(Instant::now());
        }
        match shared.svc.process_pending(None, 50) {
            Ok(r) if r.claimed > 0 => shared.log.emit(
                "info",
                "events_processed",
                serde_json::json!({"claimed": r.claimed, "processed": r.processed, "committed": r.committed, "retried": r.retried, "quarantined": r.quarantined}),
            ),
            Ok(_) => {}
            Err(e) => shared.log.emit(
                "warn",
                "event_processing_failed",
                serde_json::json!({"code": e.code()}),
            ),
        }
        let until = Instant::now() + every;
        while Instant::now() < until && !shared.shutdown.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20).min(every));
        }
    }
}

// ----------------------------------------------------------------------------- connections

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut stream, peer)) => {
                if shared.active.load(Ordering::SeqCst) >= shared.max_connections {
                    let body = serde_json::to_vec(&simple_error(
                        "QUEUE_FULL",
                        "too many concurrent connections: retry with backoff",
                    ))
                    .unwrap_or_default();
                    write_response(
                        &mut stream,
                        503,
                        &[("Retry-After", "1".into())],
                        &body,
                        Duration::from_millis(200),
                    );
                    continue;
                }
                shared.active.fetch_add(1, Ordering::SeqCst);
                let s = shared.clone();
                let spawned = std::thread::Builder::new()
                    .name("kaiwen-conn".into())
                    .spawn(move || {
                        let _g = ActiveGuard(&s.active);
                        stream.set_nonblocking(false).ok();
                        serve_connection(stream, peer, &s);
                    });
                if spawned.is_err() {
                    shared.active.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // dropping the listener here closes the port: later connections are refused by the OS
}

enum Failure {
    Service(ServiceError),
    /// status, body, optional Retry-After seconds
    Raw(u16, Box<ErrorBody>, Option<u64>),
}

impl From<ServiceError> for Failure {
    fn from(e: ServiceError) -> Self {
        Failure::Service(e)
    }
}

type Outcome = Result<(u16, serde_json::Value), Failure>;

fn raw(status: u16, code: &str, message: &str) -> Failure {
    Failure::Raw(status, Box::new(simple_error(code, message)), None)
}

fn to_value<T: Serialize>(status: u16, v: &T) -> Outcome {
    Ok((
        status,
        serde_json::to_value(v).map_err(|e| ServiceError::Internal(e.to_string()))?,
    ))
}

fn serve_connection(mut stream: TcpStream, peer: SocketAddr, shared: &Shared) {
    let started = Instant::now();
    let request_id = new_id("req");
    let mut template = "(rejected)".to_string();
    let mut principal_id = None::<String>;
    let mut method = String::from("-");
    let mut retry_after = None;
    let outcome: Outcome = if !peer.ip().is_loopback() {
        Err(raw(403, "FORBIDDEN", "loopback connections only"))
    } else {
        match read_request(&mut stream, &shared.limits) {
            Err(ReadError::Closed) => return,
            Err(e) => {
                method = "-".into();
                Err(raw(e.status(), e.code(), &e.message()))
            }
            Ok(req) => {
                method = req.method.clone();
                guard(&req, shared, &mut template, &mut principal_id)
            }
        }
    };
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
        Err(Failure::Raw(s, b, ra)) => {
            retry_after = ra;
            (s, serde_json::to_value(b).unwrap_or_default())
        }
    };
    shared.served.fetch_add(1, Ordering::Relaxed);
    shared.log.emit(
        "info",
        "request",
        serde_json::json!({
            "request_id": request_id,
            "method": method,
            "route": template,
            "status": status,
            "ms": started.elapsed().as_millis() as u64,
            "principal": principal_id,
        }),
    );
    let mut extra = vec![("X-Request-Id", request_id)];
    if status == 401 {
        extra.push(("WWW-Authenticate", "Bearer".into()));
    }
    if let Some(s) = retry_after {
        extra.push(("Retry-After", s.to_string()));
    }
    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
    write_response(
        &mut stream,
        status,
        &extra,
        &bytes,
        shared.limits.write_timeout,
    );
}

fn host_allowed(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn guard(
    req: &HttpRequest,
    shared: &Shared,
    template: &mut String,
    principal_id: &mut Option<String>,
) -> Outcome {
    // 1. defence in depth against DNS rebinding and browser-originated requests (no CORS, ever)
    match req.header("Host") {
        Some(h) if host_allowed(h, shared.port) => {}
        _ => return Err(raw(403, "FORBIDDEN", "unexpected Host header")),
    }
    if req.header("Origin").is_some() {
        return Err(raw(
            403,
            "FORBIDDEN",
            "browser-originated requests are not allowed (no CORS)",
        ));
    }
    let (path, query) = match req.target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (req.target.as_str(), ""),
    };
    if path.contains('%') || path.contains("//") || path.len() > 300 {
        return Err(raw(404, "NOT_FOUND", "no such route"));
    }
    let method = req.method.as_str();
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    let is_health = method == "GET" && path == "/v1/health";
    // 2. authentication for everything but health (also for unknown routes: no route probing)
    let principal = if is_health {
        None
    } else {
        let token = req
            .header("Authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        let auth = match token {
            Some(t) => shared.svc.authenticate(t),
            None => Err(ServiceError::Unauthenticated),
        };
        match auth {
            Ok(p) => {
                *principal_id = Some(p.id.clone());
                if p.kind == memory_core::model::PrincipalKind::Agent
                    && let Some(secs) = shared.agent_rate.exceeded(&p.id)
                {
                    return Err(Failure::Raw(
                        429,
                        Box::new(simple_error("RATE_LIMITED", "too many requests")),
                        Some(secs),
                    ));
                }
                Some(p)
            }
            Err(ServiceError::Unauthenticated) => {
                if let Some(secs) = shared.throttle.failed() {
                    std::thread::sleep(shared.throttle.tarpit);
                    return Err(Failure::Raw(
                        429,
                        Box::new(simple_error(
                            "RATE_LIMITED",
                            "too many failed authentication attempts",
                        )),
                        Some(secs),
                    ));
                }
                return Err(ServiceError::Unauthenticated.into());
            }
            Err(e) => return Err(e.into()),
        }
    };
    // 3. content type (the body was already size-limited and deadline-bounded by the transport)
    if !req.body.is_empty()
        && !req
            .header("Content-Type")
            .unwrap_or("")
            .to_ascii_lowercase()
            .starts_with("application/json")
    {
        return Err(raw(
            415,
            "UNSUPPORTED_MEDIA_TYPE",
            "Content-Type must be application/json",
        ));
    }
    // 4. a logical operation of the MCP contract: a claim, verified by the writer. It is taken only
    // by the writes of that contract, and never mixed with another idempotency key.
    let idem = req.header("Idempotency-Key");
    let operation = match req.header(memory_core::operation::HEADER) {
        None => None,
        Some(h) => {
            let bad = |m: &str| ServiceError::invalid(memory_core::operation::HEADER, m);
            let op = OperationContext::parse(h).map_err(bad)?;
            let takes = matches!(
                (method, segs.as_slice()),
                (
                    "POST",
                    [
                        "v1",
                        "workspaces",
                        _,
                        "memories" | "relations" | "checkpoints" | "events"
                    ]
                ) | ("PATCH", ["v1", "workspaces", _, "memories", _])
            );
            if !takes {
                return Err(bad("this route takes no logical operation").into());
            }
            if idem.is_some_and(|k| k != op.key()) {
                return Err(bad("a different Idempotency-Key was given").into());
            }
            Some(op)
        }
    };
    route(
        shared,
        principal.as_ref(),
        method,
        &segs,
        query,
        &req.body,
        idem,
        operation.as_ref(),
        template,
    )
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

/// Start the configured worker, or say exactly why it did not start. Never loads a model.
fn start_indexing(store: &Arc<SqliteStore>, dir: &std::path::Path, o: IndexOptions) -> Indexing {
    let spec = match store.space_spec(&o.space_id) {
        Ok(Some(spec)) => spec,
        Ok(None) => return Indexing::Failed("SPACE_NOT_FOUND"),
        Err(_) => return Indexing::Failed("STORE_ERROR"),
    };
    let source = match (o.make_source)(&spec) {
        Ok(s) => s,
        Err(code) => return Indexing::Failed(code),
    };
    // the source must declare exactly the stored space: no other model or space is ever used
    if source.space() != spec {
        return Indexing::Failed("SPACE_MISMATCH");
    }
    let st = store.clone();
    let system = memory_core::Principal {
        id: "daemon-index-worker".into(),
        name: "daemon-index-worker".into(),
        kind: memory_core::PrincipalKind::User,
        is_admin: true,
    };
    let ids: memory_core::index_scheduler::Workspaces = Arc::new(move || {
        use memory_core::Store;
        st.list_workspaces(&system)
            .map(|w| w.into_iter().map(|w| w.id).collect())
    });
    let probe = o.probe.unwrap_or_else(|| {
        let p = probes::Prober::new(Some(dir.to_path_buf()), None);
        Arc::new(move || p.read())
    });
    match memory_core::index_scheduler::IndexScheduler::start(
        store.clone(),
        source,
        ids,
        probe,
        o.config,
    ) {
        Ok(s) => Indexing::Running(s),
        Err(_) => Indexing::Failed("SCHEDULER_START_FAILED"),
    }
}

/// The worker's state with nothing that a status reader should not see: no paths, no
/// credentials, no machine details beyond the reason codes.
fn indexing_status(shared: &Shared) -> IndexingStatusDto {
    let code = |v: serde_json::Value| v.as_str().unwrap_or("unknown").to_string();
    match &*shared.indexing.lock().unwrap_or_else(|e| e.into_inner()) {
        Indexing::Disabled => IndexingStatusDto {
            enabled: false,
            state: "disabled".into(),
            ..Default::default()
        },
        Indexing::Failed(why) => IndexingStatusDto {
            enabled: true,
            state: "failed".into(),
            reasons: vec![(*why).to_string()],
            ..Default::default()
        },
        Indexing::Running(s) => {
            let st = s.status();
            IndexingStatusDto {
                enabled: true,
                state: code(serde_json::to_value(st.state).unwrap_or_default()),
                reasons: st.reasons.iter().map(|r| r.to_string()).collect(),
                model: Some(code(serde_json::to_value(st.model).unwrap_or_default())),
                space_id: Some(st.space_id),
                pending: st.pending,
                batches: st.batches,
                claimed: st.claimed,
                stored: st.stored,
                obsolete: st.obsolete,
                failed: st.failed,
                lease_lost: st.lease_lost,
                loads: st.loads,
                unloads: st.unloads,
            }
        }
    }
}

/// The daemon-wide indexing worker is controlled by the vault's human administrators only.
fn indexing_admin(p: &Principal) -> Result<(), Failure> {
    if p.is_admin && p.kind == memory_core::PrincipalKind::User {
        Ok(())
    } else {
        Err(ServiceError::Forbidden(
            "the indexing worker is controlled by the vault owner or a human administrator".into(),
        )
        .into())
    }
}

#[allow(clippy::too_many_arguments)]
fn route(
    shared: &Shared,
    p: Option<&Principal>,
    method: &str,
    segs: &[&str],
    query: &str,
    body: &[u8],
    idem: Option<&str>,
    operation: Option<&OperationContext>,
    template: &mut String,
) -> Outcome {
    let svc = &shared.svc;
    // health is the only route without a principal
    let Some(p) = p else {
        *template = "/v1/health".into();
        let h = svc.health()?;
        return to_value(200, &HealthDto::from(&h));
    };
    let no_query = |q: &str| query_params(q, &[]).map(|_| ());
    if let Some(outcome) = routes_m3::route(svc, p, method, segs, query, body, operation, template)
    {
        return outcome;
    }
    let mut set = |t: &str| *template = t.to_string();
    match (method, segs) {
        ("GET", ["v1", "status"]) => {
            set("/v1/status");
            no_query(query)?;
            to_value(200, &StorageStatusDto::from(&svc.storage_status(p)?))
        }
        ("POST", ["v1", "workspaces"]) => {
            set("/v1/workspaces");
            let r: CreateWorkspaceRequest = parse_json(body)?;
            to_value(201, &WorkspaceDto::from(&svc.create_workspace(p, &r.name)?))
        }
        ("GET", ["v1", "workspaces"]) => {
            set("/v1/workspaces");
            no_query(query)?;
            let items = svc.list_workspaces(p)?.iter().map(Into::into).collect();
            to_value(200, &WorkspaceList { items })
        }
        ("POST", ["v1", "workspaces", ws, "projects"]) => {
            set("/v1/workspaces/{workspace_id}/projects");
            let r: CreateProjectRequest = parse_json(body)?;
            to_value(201, &ProjectDto::from(&svc.create_project(p, ws, &r.name)?))
        }
        ("GET", ["v1", "workspaces", ws, "projects"]) => {
            set("/v1/workspaces/{workspace_id}/projects");
            no_query(query)?;
            let items = svc.list_projects(p, ws)?.iter().map(Into::into).collect();
            to_value(200, &ProjectList { items })
        }
        ("POST", ["v1", "workspaces", ws, "memories"]) => {
            set("/v1/workspaces/{workspace_id}/memories");
            let r: CreateMemoryRequest = parse_json(body)?;
            let origin = r.origin_session_id.clone();
            let (req, origin) = (r.into_core()?, origin.as_deref());
            let w = match operation {
                Some(op) => svc.create_memory_operation(p, ws, req, origin, op)?,
                None => svc.create_memory_from(p, ws, req, idem, origin)?,
            };
            to_value(
                if w.replayed { 200 } else { 201 },
                &MemoryWriteResponse::from(&w),
            )
        }
        ("GET", ["v1", "workspaces", ws, "memories"]) => {
            set("/v1/workspaces/{workspace_id}/memories");
            let q = query_params(
                query,
                &["project_id", "status", "validity", "limit", "cursor"],
            )?;
            let validity = qget(&q, "validity")
                .map(parse_validity_filter)
                .transpose()?
                .unwrap_or_default();
            let status = qget(&q, "status").map(parse_status).transpose()?;
            let limit = qget(&q, "limit")
                .map(|v| {
                    v.parse::<usize>()
                        .map_err(|_| ServiceError::invalid("limit", "not a number"))
                })
                .transpose()?;
            let page = svc.list_memories_filtered(
                p,
                ws,
                qget(&q, "project_id"),
                status,
                validity,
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
        ("GET", ["v1", "workspaces", ws, "memories", id]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}");
            no_query(query)?;
            let (record, review) = svc.get_memory_reviewed(p, ws, id)?;
            to_value(200, &MemoryDto::reviewed(&record, &review))
        }
        ("PATCH", ["v1", "workspaces", ws, "memories", id]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}");
            let r: UpdateMemoryRequest = parse_json(body)?;
            let origin = r.origin_session_id.clone();
            let patch = r.into_core()?;
            let origin = origin.as_deref();
            let w = match operation {
                Some(op) => svc.update_memory_operation(p, ws, id, patch, origin, op)?,
                None => svc.update_memory_from(p, ws, id, patch, idem, origin)?,
            };
            to_value(200, &MemoryWriteResponse::from(&w))
        }
        ("POST", ["v1", "workspaces", ws, "memories", id, "archive"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/archive");
            let r: ArchiveMemoryRequest = parse_json(body)?;
            let w = svc.archive_memory_checked(
                p,
                ws,
                id,
                r.expected_revision,
                r.message,
                idem,
                r.impact_token,
            )?;
            to_value(200, &MemoryWriteResponse::from(&w))
        }
        ("GET", ["v1", "workspaces", ws, "memories", id, "history"]) => {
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
        ("POST", ["v1", "workspaces", ws, "search"]) => {
            set("/v1/workspaces/{workspace_id}/search");
            let r: SearchRequest = parse_json(body)?;
            let validity = r
                .validity
                .as_deref()
                .map(parse_validity_filter)
                .transpose()?
                .unwrap_or_default();
            let page = svc.search_reviewed(
                p,
                ws,
                &r.query,
                r.project_id.as_deref(),
                validity,
                r.limit,
                r.cursor.as_deref(),
            )?;
            to_value(
                200,
                &SearchPageDto {
                    items: page
                        .items
                        .iter()
                        .map(|(h, review)| SearchHitDto {
                            memory: MemoryDto::reviewed(&h.record, review),
                            score: h.score,
                        })
                        .collect(),
                    next_cursor: page.next_cursor,
                },
            )
        }
        ("GET", ["v1", "workspaces", ws, "commits"]) => {
            set("/v1/workspaces/{workspace_id}/commits");
            let q = query_params(query, &["memory_id", "limit", "cursor"])?;
            let limit = qget(&q, "limit")
                .map(|v| {
                    v.parse::<usize>()
                        .map_err(|_| ServiceError::invalid("limit", "not a number"))
                })
                .transpose()?;
            let page = svc.log(p, ws, qget(&q, "memory_id"), limit, qget(&q, "cursor"))?;
            to_value(
                200,
                &CommitPageDto {
                    items: page.items.iter().map(Into::into).collect(),
                    next_cursor: page.next_cursor,
                },
            )
        }
        ("GET", ["v1", "workspaces", ws, "commits", cref]) => {
            set("/v1/workspaces/{workspace_id}/commits/{commit_ref}");
            no_query(query)?;
            to_value(200, &CommitSummaryDto::from(&svc.show_commit(p, ws, cref)?))
        }
        ("GET", ["v1", "workspaces", ws, "commits", cref, "diff"]) => {
            set("/v1/workspaces/{workspace_id}/commits/{commit_ref}/diff");
            no_query(query)?;
            to_value(200, &CommitDiffDto::from(&svc.diff_commit(p, ws, cref)?))
        }
        ("POST", ["v1", "workspaces", ws, "commits", cref, "revert"]) => {
            set("/v1/workspaces/{workspace_id}/commits/{commit_ref}/revert");
            let r: RevertCommitRequest = parse_json(body)?;
            let c = svc.revert_commit(p, ws, cref, r.confirm, r.message, idem, r.impact_token)?;
            to_value(200, &CommitResultDto::from(&c))
        }
        ("GET", ["v1", "workspaces", ws, "memories", id, "diff"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/diff");
            let q = query_params(query, &["from", "to"])?;
            let num = |k: &str| {
                qget(&q, k)
                    .map(|v| {
                        v.parse::<u64>()
                            .map_err(|_| ServiceError::invalid(k, "not a number"))
                    })
                    .transpose()
            };
            let d = svc.diff_revisions(p, ws, id, num("from")?, num("to")?)?;
            to_value(200, &RevisionDiffDto::from(&d))
        }
        ("GET", ["v1", "workspaces", ws, "memories", id, "blame"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/blame");
            no_query(query)?;
            let items = svc.blame(p, ws, id)?.iter().map(Into::into).collect();
            to_value(200, &BlameResponse { items })
        }
        ("POST", ["v1", "workspaces", ws, "memories", id, "revert"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/revert");
            let r: RevertMemoryRequest = parse_json(body)?;
            let w = svc.revert_memory(
                p,
                ws,
                id,
                r.to_revision,
                r.expected_revision,
                r.confirm,
                r.message,
                idem,
                r.impact_token,
            )?;
            to_value(200, &MemoryWriteResponse::from(&w))
        }
        ("POST", ["v1", "workspaces", ws, "memories", id, "revalidate"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/revalidate");
            let r: RevalidateRequest = parse_json(body)?;
            let w = svc.revalidate_memory(p, ws, id, r.expected_revision, r.message, idem)?;
            to_value(200, &MemoryWriteResponse::from(&w))
        }
        ("POST", ["v1", "workspaces", ws, "memories", id, "impact"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/impact");
            let r: ImpactRequest = parse_json(body)?;
            let rep = svc.impact(p, ws, id, r.into_proposal()?)?;
            to_value(200, &ImpactReportDto::from(&rep))
        }
        ("POST", ["v1", "workspaces", ws, "tags"]) => {
            set("/v1/workspaces/{workspace_id}/tags");
            let r: CreateTagRequest = parse_json(body)?;
            let t = svc.create_tag(p, ws, &r.name, r.commit.as_deref(), r.message)?;
            to_value(201, &TagDto::from(&t))
        }
        ("GET", ["v1", "workspaces", ws, "tags"]) => {
            set("/v1/workspaces/{workspace_id}/tags");
            no_query(query)?;
            let items = svc.list_tags(p, ws)?.iter().map(Into::into).collect();
            to_value(200, &TagList { items })
        }
        ("POST", ["v1", "workspaces", ws, "memories", id, "evidence"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/evidence");
            let r: EvidenceRequest = parse_json(body)?;
            let w = svc.add_evidence(p, ws, id, r.into_core()?, idem)?;
            to_value(
                if w.replayed { 200 } else { 201 },
                &EvidenceWriteResponse {
                    evidence: (&w.value).into(),
                    commit: w.commit.as_ref().map(Into::into),
                    replayed: w.replayed,
                    validity_changes: w.validity.iter().map(Into::into).collect(),
                },
            )
        }
        ("GET", ["v1", "workspaces", ws, "memories", id, "evidence"]) => {
            set("/v1/workspaces/{workspace_id}/memories/{memory_id}/evidence");
            let q = query_params(query, &["revision"])?;
            let rev = qget(&q, "revision")
                .map(|v| {
                    v.parse::<u64>()
                        .map_err(|_| ServiceError::invalid("revision", "not a number"))
                })
                .transpose()?;
            let items = svc
                .list_evidence(p, ws, id, rev)?
                .iter()
                .map(Into::into)
                .collect();
            to_value(200, &EvidenceList { items })
        }
        ("POST", ["v1", "workspaces", ws, "evidence", eid, "verify"]) => {
            set("/v1/workspaces/{workspace_id}/evidence/{evidence_id}/verify");
            let r: VerifyEvidenceRequest = parse_json(body)?;
            let state = memory_core::EvidenceState::parse(&r.state).ok_or_else(|| {
                ServiceError::invalid("state", "must be one of: verified, user_approved, rejected")
            })?;
            let w = svc.verify_evidence(p, ws, eid, state, r.note, idem)?;
            to_value(
                200,
                &EvidenceWriteResponse {
                    evidence: (&w.value).into(),
                    commit: w.commit.as_ref().map(Into::into),
                    replayed: w.replayed,
                    validity_changes: w.validity.iter().map(Into::into).collect(),
                },
            )
        }
        ("POST", ["v1", "workspaces", ws, "relations"]) => {
            set("/v1/workspaces/{workspace_id}/relations");
            let r: RelationRequest = parse_json(body)?;
            let w = match operation {
                Some(op) => svc.add_relation_operation(p, ws, r.into_core()?, op)?,
                None => svc.add_relation(p, ws, r.into_core()?, idem)?,
            };
            to_value(
                if w.replayed { 200 } else { 201 },
                &RelationWriteResponse {
                    relation: (&w.value).into(),
                    commit: w.commit.as_ref().map(Into::into),
                    replayed: w.replayed,
                    validity_changes: w.validity.iter().map(Into::into).collect(),
                },
            )
        }
        ("GET", ["v1", "workspaces", ws, "relations"]) => {
            set("/v1/workspaces/{workspace_id}/relations");
            let q = query_params(query, &["memory_id", "include_removed"])?;
            let removed = match qget(&q, "include_removed") {
                None | Some("false") => false,
                Some("true") => true,
                Some(_) => {
                    return Err(ServiceError::invalid("include_removed", "true or false").into());
                }
            };
            let items = svc
                .list_relations(p, ws, qget(&q, "memory_id"), removed)?
                .iter()
                .map(Into::into)
                .collect();
            to_value(200, &RelationList { items })
        }
        ("DELETE", ["v1", "workspaces", ws, "relations", rid]) => {
            set("/v1/workspaces/{workspace_id}/relations/{relation_id}");
            no_query(query)?;
            let w = svc.remove_relation(p, ws, rid, idem)?;
            to_value(
                200,
                &RelationWriteResponse {
                    relation: (&w.value).into(),
                    commit: w.commit.as_ref().map(Into::into),
                    replayed: w.replayed,
                    validity_changes: w.validity.iter().map(Into::into).collect(),
                },
            )
        }
        ("POST", ["v1", "principals", pid, "expiry"]) => {
            set("/v1/principals/{principal_id}/expiry");
            let r: SetExpiryRequest = parse_json(body)?;
            let at = svc.set_token_expiry(p, pid, r.expires_in_seconds)?;
            to_value(
                200,
                &ExpiryDto {
                    principal_id: (*pid).to_string(),
                    expires_at: at.map(memory_core::time::rfc3339_from_us),
                },
            )
        }
        ("POST", ["v1", "principals", pid, "rotate-token"]) => {
            set("/v1/principals/{principal_id}/rotate-token");
            let r = svc.rotate_token(p, pid)?;
            to_value(
                200,
                &RotateTokenResponse {
                    principal_id: r.principal_id,
                    token: r.token,
                },
            )
        }
        ("POST", ["v1", "principals", pid, "revoke"]) => {
            set("/v1/principals/{principal_id}/revoke");
            svc.revoke_principal(p, pid)?;
            to_value(200, &Ack { ok: true })
        }
        ("GET", ["v1", "me"]) => {
            set("/v1/me");
            no_query(query)?;
            to_value(200, &PrincipalDto::from(p))
        }
        ("POST", ["v1", "principals"]) => {
            set("/v1/principals");
            let r: CreatePrincipalRequest = parse_json(body)?;
            let c = svc.create_principal(p, &r.name, parse_principal_kind(&r.kind)?, r.is_admin)?;
            to_value(201, &PrincipalCreatedDto::from(&c))
        }
        ("PUT", ["v1", "workspaces", ws, "grants", pid]) => {
            set("/v1/workspaces/{workspace_id}/grants/{principal_id}");
            let r: SetGrantRequest = parse_json(body)?;
            svc.set_grant(p, ws, pid, r.into_core())?;
            to_value(200, &Ack { ok: true })
        }
        ("POST", ["v1", "admin", "backup"]) => {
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
        ("GET", ["v1", "admin", "indexing"]) => {
            set("/v1/admin/indexing");
            no_query(query)?;
            indexing_admin(p)?;
            to_value(200, &indexing_status(shared))
        }
        ("POST", ["v1", "admin", "indexing", action @ ("pause" | "resume")]) => {
            set(if *action == "pause" {
                "/v1/admin/indexing/pause"
            } else {
                "/v1/admin/indexing/resume"
            });
            indexing_admin(p)?;
            match &*shared.indexing.lock().unwrap_or_else(|e| e.into_inner()) {
                Indexing::Running(s) if *action == "pause" => s.pause(),
                Indexing::Running(s) => s.resume(),
                _ => {
                    return Err(raw(
                        409,
                        "INDEXING_NOT_RUNNING",
                        "no indexing worker is running",
                    ));
                }
            }
            to_value(200, &indexing_status(shared))
        }
        ("GET", ["v1", "workspaces", ws, "index", "spaces"]) => {
            set("/v1/workspaces/{workspace_id}/index/spaces");
            no_query(query)?;
            let items = svc.index_status(p, ws)?.iter().map(Into::into).collect();
            to_value(200, &SpaceStatusList { items })
        }
        ("POST", ["v1", "workspaces", ws, "index", "spaces"]) => {
            set("/v1/workspaces/{workspace_id}/index/spaces");
            let r: SpaceSpecDto = parse_json(body)?;
            let st = svc.index_create_space(p, ws, &r.into_core())?;
            to_value(201, &SpaceStatusDto::from(&st))
        }
        ("POST", ["v1", "workspaces", ws, "index", "spaces", space, "activate"]) => {
            set("/v1/workspaces/{workspace_id}/index/spaces/{space_id}/activate");
            svc.index_activate(p, ws, space)?;
            to_value(200, &Ack { ok: true })
        }
        ("POST", ["v1", "admin", "shutdown"]) => {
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
            let known = routes_m3::known(segs)
                || matches!(
                    segs,
                    ["v1", "status" | "workspaces" | "principals" | "me"]
                        | ["v1", "workspaces", _, "projects" | "memories" | "search"]
                        | ["v1", "workspaces", _, "memories", _]
                        | [
                            "v1",
                            "workspaces",
                            _,
                            "memories",
                            _,
                            "archive"
                                | "history"
                                | "diff"
                                | "blame"
                                | "revert"
                                | "revalidate"
                                | "impact"
                                | "evidence"
                        ]
                        | ["v1", "workspaces", _, "commits"]
                        | ["v1", "workspaces", _, "commits", _]
                        | ["v1", "workspaces", _, "commits", _, "diff" | "revert"]
                        | ["v1", "workspaces", _, "tags" | "relations"]
                        | ["v1", "workspaces", _, "relations", _]
                        | ["v1", "workspaces", _, "evidence", _, "verify"]
                        | ["v1", "principals", _, "rotate-token" | "revoke" | "expiry"]
                        | ["v1", "workspaces", _, "grants", _]
                        | ["v1", "admin", "backup" | "shutdown" | "indexing"]
                        | ["v1", "admin", "indexing", "pause" | "resume"]
                        | ["v1", "workspaces", _, "index", "spaces"]
                        | ["v1", "workspaces", _, "index", "spaces", _, "activate"]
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
