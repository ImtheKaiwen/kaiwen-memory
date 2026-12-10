//! ADR-0052 part B: the adapter-side operation journal. A durable, minimal record that a logical
//! write (named by the caller's `operation_id`) was started under a given authorization, written
//! and flushed BEFORE the first send, so a retry after a lost response, a timeout or a restart can
//! be recognised and an identity can never silently become a different write.
//!
//! What it stores (data minimisation): the operation key (a digest of tool, conversation and
//! operation id), a family digest (tool and operation id only), the tool name, workspace,
//! principal, conversation (session) and consent generation, a digest of the canonical payload
//! (a digest is NOT an anonymisation guarantee: a guessable payload can be confirmed against it),
//! a state and timestamps. Never raw content, results, transcripts, credentials or tokens, and
//! never the operation id itself.
//!
//! The journal cannot rebuild a payload, so it never recovers anything by itself: the authorized
//! caller must present the same request again.
//!
//! Expiry never frees an identity: an entry older than the retention becomes a **tombstone** (key
//! and consent generation only) that keeps refusing the id. The journal is bounded in entries; when
//! it is full a new identity is refused (fail closed), never an old one forgotten. An unreadable
//! journal refuses every write that names an `operation_id`; it is not repaired automatically.

use crate::{Layout, unique_id};
use memory_core::ids::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

pub const FORMAT: &str = "kaiwen.operation-journal/1";
/// Provisional default (maintainer, 2026-12-10); configurable per server.
pub const DEFAULT_RETENTION_DAYS: u64 = 30;
/// Live (not yet expired) entries.
pub const MAX_ENTRIES: usize = 5_000;
/// Tombstones (compact: key, family and generation). Beyond this a new identity is refused.
pub const MAX_TOMBSTONES: usize = 20_000;
/// A shorter retention would expire an entry before a genuine retry can arrive.
pub const MIN_RETENTION_DAYS: u64 = 1;
const DAY_US: i64 = 86_400_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Recorded before sending; the outcome is not known.
    Pending,
    /// The daemon accepted it (or replayed it).
    Done,
    /// The daemon refused it with a status that a retry cannot change; the id cannot be reused for
    /// another write.
    Refused,
    /// Past the retention: only the identity remains.
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub family: String,
    pub tool: String,
    pub workspace_id: String,
    pub principal_id: String,
    pub session_id: String,
    pub generation: String,
    pub payload_digest: String,
    pub state: State,
    pub created_us: i64,
    pub updated_us: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct File_ {
    #[serde(default)]
    format: String,
    #[serde(default)]
    entries: Vec<Entry>,
}

/// Why an operation id was not accepted. Every variant is decided before anything is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Used under an earlier authorization of the conversation.
    EarlierAuthorization,
    /// Used in another conversation of the same principal and workspace.
    OtherConversation,
    /// Same id, different request.
    Conflict,
    /// The id's record expired; it is never a fresh write.
    Expired,
    /// The journal cannot be read or is full: fail closed.
    Unavailable(String),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::EarlierAuthorization => "OPERATION_ID_EARLIER_AUTHORIZATION",
            Refusal::OtherConversation => "OPERATION_ID_OTHER_CONVERSATION",
            Refusal::Conflict => "OPERATION_ID_CONFLICT",
            Refusal::Expired => "OPERATION_ID_EXPIRED",
            Refusal::Unavailable(_) => "OPERATION_JOURNAL_UNAVAILABLE",
        }
    }
    pub fn status(&self) -> u16 {
        match self {
            Refusal::Unavailable(_) => 503,
            _ => 409,
        }
    }
    pub fn message(&self) -> String {
        match self {
            Refusal::EarlierAuthorization => "this operation_id was used under an earlier authorization of this conversation: choose a new operation_id for a new write".into(),
            Refusal::OtherConversation => "this operation_id was used in another conversation: choose a new operation_id".into(),
            Refusal::Conflict => "this operation_id was already used for a different request: repeat the original arguments, or choose a new operation_id".into(),
            Refusal::Expired => "this operation_id is past its retention and can no longer be used: choose a new operation_id".into(),
            Refusal::Unavailable(why) => format!("the operation journal is not usable ({why}); no write that names an operation_id is sent"),
        }
    }
}

/// Who is asking: the whole scope an identity lives in.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub workspace_id: &'a str,
    pub principal_id: &'a str,
    pub session_id: &'a str,
    pub generation: &'a str,
}

fn path(layout: &Layout) -> PathBuf {
    layout
        .integrations()
        .join("journal")
        .join(layout.client.as_str())
        .join("operations.json")
}

fn marker(layout: &Layout) -> PathBuf {
    path(layout).with_file_name("operations.initialized")
}

fn lock(layout: &Layout) -> std::io::Result<File> {
    let p = path(layout).with_file_name("operations.lock");
    std::fs::create_dir_all(p.parent().unwrap_or(std::path::Path::new(".")))?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(p)?;
    f.lock()?;
    Ok(f)
}

fn load(layout: &Layout) -> Result<File_, String> {
    match std::fs::read(path(layout)) {
        Ok(b) => {
            let f: File_ = serde_json::from_slice(&b).map_err(|e| format!("corrupt: {e}"))?;
            if f.format != FORMAT {
                return Err("unknown journal format".into());
            }
            Ok(f)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // a journal that once existed and is gone is not an empty journal: every identity
            // and tombstone would be silently forgotten
            if marker(layout).exists() {
                return Err("the journal file is missing although it existed before".into());
            }
            Ok(File_ {
                format: FORMAT.into(),
                entries: Vec::new(),
            })
        }
        Err(e) => Err(format!("unreadable: {e}")),
    }
}

/// Written and flushed before the caller is allowed to send. On Windows the rename is not
/// written through (no directory flush), so a power loss right after can roll back the latest
/// entry; the daemon still catches same-conversation reuse. Documented residual.
fn store(layout: &Layout, f: &File_) -> Result<(), String> {
    let p = path(layout);
    let dir = p.parent().unwrap_or(std::path::Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".journal-tmp-{}", unique_id()));
    let bytes = serde_json::to_vec(f).map_err(|e| e.to_string())?;
    let r = (|| -> std::io::Result<()> {
        let mut t = std::fs::File::create(&tmp)?;
        t.write_all(&bytes)?;
        t.sync_all()?;
        drop(t);
        std::fs::rename(&tmp, &p)?;
        if !marker(layout).exists() {
            std::fs::write(marker(layout), b"1")?;
        }
        #[cfg(unix)]
        std::fs::File::open(dir)?.sync_all()?;
        Ok(())
    })();
    r.inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
    .map_err(|e| e.to_string())
}

/// The digest of a payload that does not depend on the order of its keys.
pub fn canonical_digest(v: &serde_json::Value) -> String {
    fn write(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                out.push('{');
                for (i, k) in keys.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::Value::String(k.clone()).to_string());
                    out.push(':');
                    write(&m[k], out);
                }
                out.push('}');
            }
            serde_json::Value::Array(a) => {
                out.push('[');
                for (i, x) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(x, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut s = String::new();
    write(v, &mut s);
    sha256_hex(format!("kaiwen-operation-payload/1\n{s}").as_bytes())
}

/// The key family of an id: tool and operation id, whatever the conversation.
pub fn family(tool: &str, operation_id: &str) -> String {
    let h = sha256_hex(format!("kaiwen-operation-family/1\n{tool}\n{operation_id}").as_bytes());
    h[..32].to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Began {
    /// First use: recorded durably, the caller may send.
    Fresh,
    /// A retry of the same request under the same authorization: the caller may send again; the
    /// daemon replays or completes it under the same key.
    Retry(State),
}

#[allow(clippy::too_many_arguments)]
pub fn begin(
    layout: &Layout,
    scope: Scope,
    key: &str,
    family: &str,
    tool: &str,
    payload_digest: &str,
    now_us: i64,
    retention_days: u64,
) -> Result<Began, Refusal> {
    let _lock = lock(layout).map_err(|e| Refusal::Unavailable(e.to_string()))?;
    let mut f = load(layout).map_err(Refusal::Unavailable)?;
    // expiry turns an entry into a tombstone: the identity stays, the details go
    let limit = (retention_days.clamp(MIN_RETENTION_DAYS, 3650) as i64).saturating_mul(DAY_US);
    let mut changed = false;
    for e in &mut f.entries {
        if e.state != State::Expired && now_us.saturating_sub(e.updated_us) > limit {
            e.state = State::Expired;
            e.payload_digest.clear();
            e.session_id.clear();
            e.principal_id.clear();
            e.updated_us = now_us;
            changed = true;
        }
    }
    let same_scope =
        |e: &Entry| e.workspace_id == scope.workspace_id && e.principal_id == scope.principal_id;
    let verdict = if let Some(e) = f.entries.iter().find(|e| e.key == key) {
        if e.state == State::Expired {
            Err(Refusal::Expired)
        } else if e.workspace_id != scope.workspace_id || e.principal_id != scope.principal_id {
            Err(Refusal::Conflict)
        } else if e.generation != scope.generation {
            Err(Refusal::EarlierAuthorization)
        } else if e.payload_digest != payload_digest {
            Err(Refusal::Conflict)
        } else {
            Ok(Began::Retry(e.state))
        }
    } else if let Some(e) = f.entries.iter().find(|e| {
        e.family == family
            && e.session_id != scope.session_id
            && (e.state == State::Expired || same_scope(e))
    }) {
        // the same id and tool under another conversation: another write by identity
        Err(if e.state == State::Expired {
            Refusal::Expired
        } else {
            Refusal::OtherConversation
        })
    } else if f
        .entries
        .iter()
        .filter(|e| e.state != State::Expired)
        .count()
        >= MAX_ENTRIES
        || f.entries
            .iter()
            .filter(|e| e.state == State::Expired)
            .count()
            >= MAX_TOMBSTONES
    {
        Err(Refusal::Unavailable("the journal is full".into()))
    } else {
        f.entries.push(Entry {
            key: key.to_string(),
            family: family.to_string(),
            tool: tool.to_string(),
            workspace_id: scope.workspace_id.to_string(),
            principal_id: scope.principal_id.to_string(),
            session_id: scope.session_id.to_string(),
            generation: scope.generation.to_string(),
            payload_digest: payload_digest.to_string(),
            state: State::Pending,
            created_us: now_us,
            updated_us: now_us,
        });
        changed = true;
        Ok(Began::Fresh)
    };
    if changed {
        store(layout, &f).map_err(Refusal::Unavailable)?;
    }
    verdict
}

/// Record how an attempt ended. Best effort: a failure here leaves the entry `Pending`, which is
/// the safe reading (outcome unknown).
pub fn finish(layout: &Layout, key: &str, state: State, now_us: i64) {
    let Ok(_lock) = lock(layout) else { return };
    let Ok(mut f) = load(layout) else { return };
    if let Some(e) = f.entries.iter_mut().find(|e| e.key == key)
        && e.state != State::Expired
        && e.state != State::Done
    {
        e.state = state;
        e.updated_us = now_us;
        let _ = store(layout, &f);
    }
}

/// Minimum metadata of the operations of ONE conversation under its current authorization, for
/// inspection and recovery. Nothing from another principal, workspace, conversation or earlier
/// authorization, and no payload digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PendingView {
    pub key: String,
    pub tool: String,
    pub state: State,
    pub created_us: i64,
}

pub fn pending(layout: &Layout, scope: Scope) -> Result<Vec<PendingView>, String> {
    let _lock = lock(layout).map_err(|e| e.to_string())?;
    let f = load(layout)?;
    Ok(f.entries
        .iter()
        .filter(|e| {
            e.state == State::Pending
                && e.workspace_id == scope.workspace_id
                && e.principal_id == scope.principal_id
                && e.session_id == scope.session_id
                && e.generation == scope.generation
        })
        .map(|e| PendingView {
            key: e.key.clone(),
            tool: e.tool.clone(),
            state: e.state,
            created_us: e.created_us,
        })
        .collect())
}

/// What the owner's CLI shows: identities and states only (no payload digest, no principal).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InspectView {
    pub key: String,
    pub tool: String,
    pub workspace_id: String,
    pub session_id: String,
    pub state: State,
    pub created_us: i64,
    pub updated_us: i64,
}

/// For the local owner, who already holds every file of this directory. Read only: nothing is
/// repaired, resent or deleted here.
pub fn inspect(layout: &Layout) -> Result<Vec<InspectView>, String> {
    let _lock = lock(layout).map_err(|e| e.to_string())?;
    let f = load(layout)?;
    Ok(f.entries
        .iter()
        .map(|e| InspectView {
            key: e.key.clone(),
            tool: e.tool.clone(),
            workspace_id: e.workspace_id.clone(),
            session_id: e.session_id.clone(),
            state: e.state,
            created_us: e.created_us,
            updated_us: e.updated_us,
        })
        .collect())
}
