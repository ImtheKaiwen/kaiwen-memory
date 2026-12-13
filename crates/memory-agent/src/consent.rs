//! Per-conversation authorization, fail closed. Neither client says reliably whether a session is a
//! conversation the user is having, a background suggestion, a scheduled task or a subagent, so
//! nothing is inferred: the owner allows a session explicitly. A connected, trusted directory or a
//! shared client credential is not enough.
//!
//! Two permissions are separate: **capture** (store what the conversation says and let it write
//! memory) and **read** (give it memory). Every `allow` creates a new generation, so whatever was
//! queued under an earlier authorization stays unauthorized after a revoke and a new allow.
//!
//! The AUTHORITY is the vault's consent registry (ADR-0052 B): it issues the generation, and checks
//! it again in the transaction of every write of the MCP contract. These files are the adapter's
//! copy. They can only withhold: a file that names a generation the vault does not hold as current
//! authorizes no such write.
//!
//! Limit: these are files of the owner's OS user, so any process of that user can write them. What
//! the hooks capture is authorized by them alone.

use crate::{Layout, unique_id, write_atomic};
use memory_core::ids::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;

const MAX_PENDING: usize = 200;
const MIN_PREFIX: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Capture,
    Read,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    /// What `allow` and `revoke` take.
    pub code: String,
    pub workspace_id: String,
    pub native_session: String,
    pub first_seen: String,
    /// Nothing written before this moment is captured, whatever a transcript still holds.
    #[serde(default)]
    pub authorized_at: Option<String>,
    /// Changes with every `allow`.
    #[serde(default)]
    pub generation: String,
    /// Authorizations written before the two permissions existed were for capture only.
    #[serde(default = "yes")]
    pub capture: bool,
    #[serde(default)]
    pub read: bool,
}

fn yes() -> bool {
    true
}

impl Entry {
    /// What queued events and claims carry: this authorization and no later one.
    pub fn token(&self) -> String {
        format!("{}:{}", self.code, self.generation)
    }

    pub fn has(&self, access: Access) -> bool {
        match access {
            Access::Capture => self.capture,
            Access::Read => self.read,
        }
    }
}

/// The key of one client conversation in one workspace.
pub fn key(workspace_id: &str, native_session: &str) -> String {
    sha256_hex(format!("{workspace_id}\n{native_session}").as_bytes())[..32].to_string()
}

fn dir(layout: &Layout, kind: &str) -> PathBuf {
    layout.sessions().join(kind)
}

fn file(layout: &Layout, kind: &str, key: &str) -> PathBuf {
    dir(layout, kind).join(format!("{key}.json"))
}

fn entries(layout: &Layout, kind: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir(layout, kind))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect();
    out.sort_by(|a, b| a.first_seen.cmp(&b.first_seen));
    out
}

pub fn pending(layout: &Layout) -> Vec<Entry> {
    entries(layout, "pending")
}

pub fn allowed(layout: &Layout) -> Vec<Entry> {
    entries(layout, "authorized")
}

/// The current authorization of one conversation. Missing or unreadable means none.
pub fn current(layout: &Layout, key: &str) -> Option<Entry> {
    let bytes = std::fs::read(file(layout, "authorized", key)).ok()?;
    serde_json::from_slice::<Entry>(&bytes)
        .ok()
        .filter(|e| e.code == key)
}

/// Whether `token` still names the current authorization and that includes `access`.
pub fn permits(layout: &Layout, token: &str, access: Access) -> bool {
    let Some((key, _)) = token.split_once(':') else {
        return false;
    };
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    current(layout, key).is_some_and(|e| e.token() == token && e.has(access))
}

fn lock_file(layout: &Layout, key: &str) -> std::io::Result<File> {
    let d = dir(layout, "locks");
    std::fs::create_dir_all(&d)?;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(d.join(format!("{key}.lock")))
}

/// Held while something is checked against an authorization and then sent. A revoke waits for it,
/// so once `revoke` returns nothing of that authorization is still on its way. `None` (cannot
/// lock) must be treated as not authorized. Never take it twice in one call chain.
pub fn guard(layout: &Layout, token: &str) -> Option<File> {
    let key = token.split_once(':')?.0;
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let f = lock_file(layout, key).ok()?;
    f.lock_shared().ok()?;
    Some(f)
}

fn exclusive(layout: &Layout, key: &str) -> Result<File, String> {
    let f = lock_file(layout, key).map_err(|e| e.to_string())?;
    f.lock().map_err(|e| e.to_string())?;
    Ok(f)
}

fn now() -> String {
    memory_core::time::rfc3339_from_us(memory_core::time::now_us())
}

/// A purged conversation can never be authorized again.
pub fn is_blocked(layout: &Layout, key: &str) -> bool {
    file(layout, "blocked", key).exists()
}

/// Remember that an unauthorized session exists: identifiers only.
pub fn note_pending(layout: &Layout, workspace_id: &str, native_session: &str) -> String {
    let code = key(workspace_id, native_session);
    let path = file(layout, "pending", &code);
    if !path.exists() && !is_blocked(layout, &code) && pending(layout).len() < MAX_PENDING {
        let entry = Entry {
            code: code.clone(),
            workspace_id: workspace_id.into(),
            native_session: native_session.into(),
            first_seen: now(),
            authorized_at: None,
            generation: String::new(),
            capture: false,
            read: false,
        };
        if let Ok(bytes) = serde_json::to_vec(&entry) {
            let _ = write_atomic(&path, &bytes);
        }
    }
    code
}

/// The one entry named by a full native session id or by at least eight characters of its code.
fn find(list: Vec<Entry>, which: &str) -> Result<Entry, String> {
    let mut hits = list.into_iter().filter(|e| {
        e.native_session == which || (which.len() >= MIN_PREFIX && e.code.starts_with(which))
    });
    match (hits.next(), hits.next()) {
        (Some(e), None) => Ok(e),
        (None, _) => Err("no such session".into()),
        _ => Err("more than one session matches: give the whole code".into()),
    }
}

/// [`allow_as`] with a generation no vault knows: the hooks and reads of the conversation work,
/// every write of the MCP contract is refused by the vault. For tests without a daemon.
#[doc(hidden)]
pub fn allow(layout: &Layout, which: &str, capture: bool, read: bool) -> Result<Entry, String> {
    allow_as(layout, which, capture, read, |_| Ok(unique_id()))
}

/// The owner's explicit decision about one session, from now on. `register` has the vault record
/// it and returns the generation; only then is the local copy written. If it fails (or its answer
/// is lost) the copy names an older generation or none, and both sides refuse.
pub fn allow_as(
    layout: &Layout,
    which: &str,
    capture: bool,
    read: bool,
    register: impl FnOnce(&Entry) -> Result<String, String>,
) -> Result<Entry, String> {
    if !capture && !read {
        return Err("nothing to allow".into());
    }
    let mut entry = find(pending(layout), which).or_else(|_| find(allowed(layout), which))?;
    let _lock = exclusive(layout, &entry.code)?;
    if is_blocked(layout, &entry.code) {
        return Err("this conversation was purged and cannot be allowed again".into());
    }
    entry.authorized_at = Some(now());
    entry.capture = capture;
    entry.read = read;
    entry.generation = register(&entry)?;
    let bytes = serde_json::to_vec(&entry).map_err(|e| e.to_string())?;
    write_atomic(&file(layout, "authorized", &entry.code), &bytes).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(file(layout, "pending", &entry.code));
    // the grant ended whatever was current before it
    let _ = std::fs::remove_file(file(layout, "unconfirmed", &entry.code));
    Ok(entry)
}

/// Withdraw both permissions. Returns after anything already being sent has finished.
pub fn revoke(layout: &Layout, which: &str) -> Result<Entry, String> {
    let entry = find(allowed(layout), which)?;
    let _lock = exclusive(layout, &entry.code)?;
    std::fs::remove_file(file(layout, "authorized", &entry.code)).map_err(|e| e.to_string())?;
    Ok(entry)
}

/// Revocations the vault has not confirmed.
pub fn unconfirmed(layout: &Layout) -> Vec<Entry> {
    entries(layout, "unconfirmed")
}

/// [`revoke`], with the vault told FIRST: what reaches its writer from then on is refused, however
/// long the local lock takes. The local copy goes in any case. `Err` with the vault unreachable
/// leaves a note, so that repeating the command finishes it.
pub fn revoke_as(
    layout: &Layout,
    which: &str,
    withdraw_from_vault: impl FnOnce(&Entry) -> Result<(), String>,
) -> Result<Entry, String> {
    let entry = find(allowed(layout), which)
        .or_else(|e| find(unconfirmed(layout), which).map_err(|_| e))?;
    let told = withdraw_from_vault(&entry);
    if told.is_err() {
        let bytes = serde_json::to_vec(&entry).map_err(|e| e.to_string())?;
        write_atomic(&file(layout, "unconfirmed", &entry.code), &bytes)
            .map_err(|e| e.to_string())?;
    }
    {
        let _lock = exclusive(layout, &entry.code)?;
        match std::fs::remove_file(file(layout, "authorized", &entry.code)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    match told {
        Ok(()) => {
            let _ = std::fs::remove_file(file(layout, "unconfirmed", &entry.code));
            Ok(entry)
        }
        Err(e) => Err(format!(
            "revoked here, but the vault did not confirm it ({e}): repeat this command when the daemon runs"
        )),
    }
}

/// Fail closed after a local error: remove the authorization without waiting for the lock.
pub(crate) fn withdraw(layout: &Layout, key: &str) {
    let _ = std::fs::remove_file(file(layout, "authorized", key));
}

/// Return once everything currently being sent under this conversation has finished.
pub(crate) fn drain(layout: &Layout, key: &str) {
    drop(exclusive(layout, key));
}

/// This conversation can never be authorized again. Takes no lock: it is called when the service
/// refuses a purged conversation, which can happen while this process holds the conversation's
/// shared [`guard`], and waiting for the exclusive lock there would never return. It only ever
/// removes permission, and the service refuses the conversation regardless.
pub(crate) fn block(layout: &Layout, key: &str) -> Result<(), String> {
    write_atomic(&file(layout, "blocked", key), b"{}").map_err(|e| e.to_string())?;
    for kind in ["authorized", "pending"] {
        let _ = std::fs::remove_file(file(layout, kind, key));
    }
    Ok(())
}

/// The conversations this machine has recorded as belonging to `session_id`. This is the only
/// reliable identity for a session that was created without one; none is ever guessed.
pub fn conversations_of(layout: &Layout, session_id: &str) -> Vec<String> {
    std::fs::read_dir(layout.sessions())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter(|p| {
            std::fs::read(p)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .is_some_and(|v| v["session_id"] == session_id)
        })
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect()
}

/// Revoke for good every conversation whose Kaiwen session is `session_id`, so that neither new
/// events nor its transcript can bring purged content back. Returns how many were blocked.
pub fn block_session(layout: &Layout, session_id: &str) -> Result<usize, String> {
    let mut blocked = 0;
    for path in std::fs::read_dir(layout.sessions())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
    {
        let state: serde_json::Value = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let Some(key) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if state["session_id"] != session_id {
            continue;
        }
        block(layout, key)?;
        // and nothing already being sent for it is still on its way
        drain(layout, key);
        // the hashes of captured messages go with them
        write_atomic(
            &path,
            serde_json::json!({"session_id": session_id})
                .to_string()
                .as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        blocked += 1;
    }
    Ok(blocked)
}
