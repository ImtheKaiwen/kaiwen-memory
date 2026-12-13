//! Agent integrations. Everything here is an ADAPTER: it talks to the local daemon over the
//! authenticated API with a restricted agent token, and never opens the database. The agent's
//! token is read from a protected file; it is never an argument, never written to client
//! configuration and never printed.

pub mod binding;
pub mod consent;
pub mod hooks;
pub mod install;
pub mod journal;
pub mod mcp;
pub mod spool;
pub mod transcript;

use memory_core::operation::OperationContext;
use memory_daemon::client::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientKind {
    ClaudeCode,
    Codex,
}

impl ClientKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude-code" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
        }
    }
    /// Name of the sharing-policy provider that receives what this client is given.
    pub fn provider(self) -> &'static str {
        match self {
            Self::ClaudeCode => "anthropic",
            Self::Codex => "openai",
        }
    }
}

/// A connected directory. Hooks and tools do nothing outside connected directories.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Root {
    pub dir: PathBuf,
    pub workspace_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    /// Set when the owner authorized transcript reading for this directory; older lines are
    /// never taken.
    #[serde(default)]
    pub transcripts_since: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub principal_id: String,
    pub roots: Vec<Root>,
    #[serde(default = "yes")]
    pub capture_prompts: bool,
    #[serde(default = "yes")]
    pub capture_assistant: bool,
    #[serde(default = "yes")]
    pub capture_tools: bool,
    /// Exact tool names whose input and output may be stored. Empty (the default): only the tool
    /// name and sizes are recorded. Connector results can hold private account data.
    #[serde(default)]
    pub tool_content: Vec<String>,
    /// Further tool names to treat as external, besides other MCP servers and web tools. After an
    /// external tool is used, replies and agent writes of that conversation are not stored.
    #[serde(default)]
    pub external_tools: Vec<String>,
    #[serde(default = "budget")]
    pub context_budget_tokens: usize,
    /// The client's own transcript directory; nothing outside it is ever opened.
    #[serde(default)]
    pub transcript_root: Option<PathBuf>,
}

fn yes() -> bool {
    true
}
fn budget() -> usize {
    800
}

/// Files of one client's integration inside the vault data directory.
#[derive(Clone, Debug)]
pub struct Layout {
    pub data_dir: PathBuf,
    pub client: ClientKind,
}

impl Layout {
    pub fn new(data_dir: impl Into<PathBuf>, client: ClientKind) -> Self {
        Self {
            data_dir: data_dir.into(),
            client,
        }
    }
    fn integrations(&self) -> PathBuf {
        self.data_dir.join("integrations")
    }
    pub fn profile(&self) -> PathBuf {
        self.integrations()
            .join(format!("{}.json", self.client.as_str()))
    }
    pub fn token(&self) -> PathBuf {
        self.data_dir
            .join("credentials")
            .join(format!("{}.token", self.client.as_str()))
    }
    pub fn spool(&self) -> PathBuf {
        self.integrations().join("spool").join(self.client.as_str())
    }
    pub fn sessions(&self) -> PathBuf {
        self.integrations()
            .join("sessions")
            .join(self.client.as_str())
    }
    pub fn load_profile(&self) -> Result<Profile, String> {
        let text = std::fs::read_to_string(self.profile())
            .map_err(|_| format!("{} is not connected", self.client.as_str()))?;
        serde_json::from_str(&text).map_err(|e| format!("integration profile is invalid: {e}"))
    }
}

/// A new Kaiwen session for one client conversation. A purged conversation is refused by the
/// service; it is then blocked here too.
pub(crate) fn create_session(
    api: &Api,
    root: &Root,
    conversation: &str,
) -> Result<String, ApiError> {
    let body = serde_json::json!({
        "client_type": api.layout.client.as_str(),
        "project_id": root.project_id,
        "conversation": conversation,
    });
    let path = format!("/v1/workspaces/{}/sessions", root.workspace_id);
    match api.call("POST", &path, Some(&body), None) {
        Ok(v) => v["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| ApiError::Unavailable("no session id".into())),
        Err(e) => {
            if e.code() == "CONVERSATION_PURGED" {
                let _ = consent::block(&api.layout, conversation);
            }
            Err(e)
        }
    }
}

/// The connected root containing `cwd`. Both sides are canonicalised, so links, junctions and
/// `..` cannot move a directory into a root it is not really inside. The most specific root wins.
pub fn resolve_root<'a>(profile: &'a Profile, cwd: &Path) -> Option<&'a Root> {
    let cwd = std::fs::canonicalize(cwd).ok()?;
    profile
        .roots
        .iter()
        .filter_map(|r| {
            let dir = std::fs::canonicalize(&r.dir).ok()?;
            cwd.starts_with(&dir).then(|| (dir.components().count(), r))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, r)| r)
}

#[derive(Debug)]
pub enum ApiError {
    /// Nothing is known to have been stored: retry later.
    Unavailable(String),
    /// The request never left this process (no daemon, no address, no credential, no
    /// connection): certainly nothing was stored.
    NotSent(String),
    Refused {
        status: u16,
        code: String,
        message: String,
        body: Value,
    },
}

impl ApiError {
    pub fn code(&self) -> &str {
        match self {
            Self::Unavailable(_) | Self::NotSent(_) => "DAEMON_UNAVAILABLE",
            Self::Refused { code, .. } => code,
        }
    }
    pub fn message(&self) -> &str {
        match self {
            Self::Unavailable(m) | Self::NotSent(m) => m,
            Self::Refused { message, .. } => message,
        }
    }
    /// Worth retrying with the same idempotency key.
    pub fn transient(&self) -> bool {
        match self {
            Self::Unavailable(_) | Self::NotSent(_) => true,
            Self::Refused { status, .. } => *status == 429 || *status == 401 || *status >= 500,
        }
    }
}

/// Access to the daemon with the client's restricted token.
#[derive(Clone)]
pub struct Api {
    pub layout: Layout,
    pub timeout: Duration,
    /// True only if a daemon really owns the vault, so the token is never sent to whatever else
    /// happens to listen on a stale port.
    pub daemon_alive: fn(&Path) -> bool,
}

impl Api {
    fn client(&self) -> Result<Client, ApiError> {
        let down = |m: &str| ApiError::NotSent(m.to_string());
        if !(self.daemon_alive)(&self.layout.data_dir) {
            return Err(down("the Kaiwen Memory daemon is not running"));
        }
        let runtime: Value = std::fs::read_to_string(self.layout.data_dir.join("runtime.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .ok_or_else(|| down("the daemon has not published its address"))?;
        let addr: SocketAddr = runtime["address"]
            .as_str()
            .and_then(|a| a.parse().ok())
            .filter(|a: &SocketAddr| a.ip().is_loopback())
            .ok_or_else(|| down("the daemon address is invalid"))?;
        let token = std::fs::read_to_string(self.layout.token())
            .map_err(|_| down("the client credential file cannot be read"))?;
        let mut c = Client::new(addr, Some(token.trim().to_string()));
        c.timeout = self.timeout;
        Ok(c)
    }

    pub fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        idempotency_key: Option<&str>,
    ) -> Result<Value, ApiError> {
        let extra: Vec<(&str, &str)> = idempotency_key
            .map(|k| ("Idempotency-Key", k))
            .into_iter()
            .collect();
        self.exchange(method, path, body, &extra)
    }

    /// A write of the MCP contract. The context is a claim the vault verifies when it writes.
    pub fn call_operation(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        op: &OperationContext,
    ) -> Result<Value, ApiError> {
        let context = serde_json::to_string(op).map_err(|e| ApiError::NotSent(e.to_string()))?;
        let key = op.key();
        let extra = [
            ("Idempotency-Key", key.as_str()),
            (memory_core::operation::HEADER, context.as_str()),
        ];
        self.exchange(method, path, Some(body), &extra)
    }

    fn exchange(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        extra: &[(&str, &str)],
    ) -> Result<Value, ApiError> {
        let r = self
            .client()?
            .send(method, path, body, extra)
            .map_err(
                |e| match e.starts_with(memory_daemon::client::NOT_CONNECTED) {
                    true => ApiError::NotSent(e),
                    false => ApiError::Unavailable(e),
                },
            )?;
        let j = r.json();
        if r.status < 400 {
            return Ok(j);
        }
        Err(ApiError::Refused {
            status: r.status,
            code: j["error"]["code"].as_str().unwrap_or("ERROR").to_string(),
            message: j["error"]["message"]
                .as_str()
                .unwrap_or("request failed")
                .to_string(),
            body: j["error"].clone(),
        })
    }
}

/// Unique enough for idempotency keys and file names: time, process and a counter.
pub fn unique_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "{:x}-{:x}-{:x}",
        memory_core::time::now_us(),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// Said when the summary being resumed is older than later captured activity.
pub const UNSUMMARISED_NOTE: &str = "Kaiwen Memory: there was activity after the last summary (see the newer automatic recovery checkpoint). The summary below does not describe current progress.";

/// The checkpoint to resume from, out of a newest-first list: the newest summary, else the newest
/// recovery point. The flag is true if a recovery point is newer than the summary returned.
pub fn resumable_checkpoint(list: &Value) -> Option<(&str, bool)> {
    let items = list["items"].as_array()?;
    let summary = items
        .iter()
        .position(|c| c["task"] != memory_core::event::RECOVERY_CHECKPOINT_TASK);
    let id = items.get(summary.unwrap_or(0))?["id"].as_str()?;
    Some((id, summary.is_some_and(|i| i > 0)))
}

/// Replace a file atomically (write a sibling, then rename).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".kaiwen-tmp-{}", unique_id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
