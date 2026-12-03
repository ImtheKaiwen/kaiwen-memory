//! Capture authorization, fail closed. Neither client says reliably whether a session is a
//! conversation the user is having, a background suggestion, a scheduled task or a subagent, so
//! nothing is inferred: a session is captured only after the owner allowed that session. A
//! connected, trusted directory is not enough. Until then nothing of it is stored, spooled, read
//! or injected; only its identifier is noted so that it can be allowed.
//!
//! Limit: these are files of the owner's OS user, so any process of that user can write them.

use crate::{Layout, write_atomic};
use memory_core::ids::sha256_hex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const MAX_PENDING: usize = 200;
const MIN_PREFIX: usize = 8;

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

pub fn is_allowed(layout: &Layout, key: &str) -> bool {
    file(layout, "authorized", key).is_file()
}

pub fn authorized_at(layout: &Layout, key: &str) -> Option<String> {
    let bytes = std::fs::read(file(layout, "authorized", key)).ok()?;
    serde_json::from_slice::<Entry>(&bytes).ok()?.authorized_at
}

fn now() -> String {
    memory_core::time::rfc3339_from_us(memory_core::time::now_us())
}

/// Remember that an unauthorized session exists: identifiers only.
pub fn note_pending(layout: &Layout, workspace_id: &str, native_session: &str) -> String {
    let code = key(workspace_id, native_session);
    let path = file(layout, "pending", &code);
    if !path.exists() && pending(layout).len() < MAX_PENDING {
        let entry = Entry {
            code: code.clone(),
            workspace_id: workspace_id.into(),
            native_session: native_session.into(),
            first_seen: now(),
            authorized_at: None,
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

/// The owner's explicit decision to capture one session, from now on.
pub fn allow(layout: &Layout, which: &str) -> Result<Entry, String> {
    let mut entry = find(pending(layout), which)?;
    entry.authorized_at = Some(now());
    let bytes = serde_json::to_vec(&entry).map_err(|e| e.to_string())?;
    write_atomic(&file(layout, "authorized", &entry.code), &bytes).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(file(layout, "pending", &entry.code));
    Ok(entry)
}

/// Stop capturing a session. Its waiting events are discarded at the next flush.
pub fn revoke(layout: &Layout, which: &str) -> Result<Entry, String> {
    let entry = find(allowed(layout), which)?;
    std::fs::remove_file(file(layout, "authorized", &entry.code)).map_err(|e| e.to_string())?;
    Ok(entry)
}
