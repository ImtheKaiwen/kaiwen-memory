//! Bounded local holding area for events the daemon could not take. A spooled event is NOT
//! accepted: it counts only once the daemon acknowledges it. Entries are redacted before they are
//! written. When the spool is full the NEW event is refused and said so; older ones are kept.

use crate::consent::{Access, guard, permits};
use crate::{Api, ApiError, unique_id, write_atomic};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MAX_ENTRIES: usize = 500;
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Upper bound of one flush, so a hook never works through a long backlog at once.
const FLUSH_BATCH: usize = 20;

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    v.sort();
    v
}

pub fn len(dir: &Path) -> usize {
    entries(dir).len()
}

fn push(dir: &Path, workspace_id: &str, consent: &str, event: &Value) -> Result<(), String> {
    let have = entries(dir);
    let bytes: u64 = have
        .iter()
        .filter_map(|p| p.metadata().ok())
        .map(|m| m.len())
        .sum();
    let text =
        json!({"workspace_id": workspace_id, "consent": consent, "event": event}).to_string();
    if have.len() >= MAX_ENTRIES || bytes + text.len() as u64 > MAX_BYTES {
        return Err("the spool is full".into());
    }
    // fixed-width time first so that name order is arrival order
    let name = format!("{:020}-{}.json", memory_core::time::now_us(), unique_id());
    write_atomic(&dir.join(name), text.as_bytes()).map_err(|e| e.to_string())
}

/// The session of the conversation `token` belongs to, created if it has none yet. No captured
/// event is sent without it: a session purge could not find such an event. After an error for
/// which [`worth_waiting`] the event waits; after any other it is destroyed.
fn session_for(
    api: &Api,
    workspace_id: Option<&str>,
    event: &Value,
    token: &str,
) -> Result<String, ApiError> {
    let code = token.split(':').next().unwrap_or_default();
    let root = crate::Root {
        dir: PathBuf::new(),
        workspace_id: workspace_id.unwrap_or_default().to_string(),
        project_id: event["project_id"].as_str().map(str::to_string),
        transcripts_since: None,
    };
    let state = api.layout.sessions().join(format!("{code}.json"));
    let mut known: Value = std::fs::read(&state)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if let Some(id) = known["session_id"].as_str() {
        return Ok(id.to_string());
    }
    let id = crate::create_session(api, &root, code)?;
    known["session_id"] = json!(id);
    let _ = write_atomic(&state, known.to_string().as_bytes());
    Ok(id)
}

/// A session quota answers like a rate limit but does not clear by waiting: holding such events
/// would keep their text on disk and stall every conversation queued behind them.
fn worth_waiting(e: &ApiError) -> bool {
    e.transient() && e.code() != "QUOTA_EXCEEDED"
}

fn submit(api: &Api, workspace_id: &str, event: &Value) -> Result<(), ApiError> {
    api.call(
        "POST",
        &format!("/v1/workspaces/{workspace_id}/events"),
        Some(&json!({"events": [event]})),
        None,
    )
    .map(|_| ())
}

/// A writer that was killed leaves its temporary file behind, possibly with captured text. One
/// that old is not being written any more.
fn sweep_temporary(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let stale = entry
            .file_name()
            .to_string_lossy()
            .starts_with(".kaiwen-tmp-")
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age >= Duration::from_secs(60));
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Authorization is checked again before anything leaves the spool: every waiting or refused
/// entry without a current authorization is destroyed.
pub fn discard_unauthorized(api: &Api) {
    let dir = api.layout.spool();
    sweep_temporary(&dir);
    sweep_temporary(&dir.join("refused"));
    sweep_temporary(&api.layout.sessions());
    for path in entries(&dir)
        .into_iter()
        .chain(entries(&dir.join("refused")))
    {
        let allowed = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["consent"].as_str().map(str::to_string))
            .is_some_and(|k| permits(&api.layout, &k, Access::Capture));
        if !allowed {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Send spooled events in arrival order. Stops at the first transient failure. An event the daemon
/// permanently refuses is moved to `refused/` (bounded) so it cannot block the rest.
pub fn flush(api: &Api) -> Result<usize, ApiError> {
    let dir = api.layout.spool();
    let mut sent = 0;
    discard_unauthorized(api);
    for path in entries(&dir).into_iter().take(FLUSH_BATCH) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue; // another process took it
        };
        let entry: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let token = entry["consent"].as_str().unwrap_or_default();
        // an event queued before its conversation had a session gets one now, so that a purged
        // conversation is refused here by the service
        let mut event = entry["event"].clone();
        if event["session_id"].is_null() {
            match session_for(api, entry["workspace_id"].as_str(), &event, token) {
                Ok(id) => event["session_id"] = json!(id),
                Err(e) if worth_waiting(&e) => return Err(e),
                // refused for good (purged, quota, permission): nothing of it is kept
                Err(_) => {
                    let _ = std::fs::remove_file(&path);
                    continue;
                }
            }
        }
        // checked and sent under the same lock, so a revoke cannot fall between them
        let _lock = guard(&api.layout, token);
        if _lock.is_none() || !permits(&api.layout, token, Access::Capture) {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let result = match entry["workspace_id"].as_str() {
            Some(ws) => submit(api, ws, &event),
            None => Err(ApiError::Refused {
                status: 400,
                code: "CORRUPT".into(),
                message: String::new(),
                body: Value::Null,
            }),
        };
        let held = json!({"workspace_id": entry["workspace_id"], "consent": token, "event": event});
        match result {
            Ok(()) => {
                let _ = std::fs::remove_file(&path);
                sent += 1;
            }
            Err(e) if e.transient() => return Err(e),
            // nothing of a purged session is kept for later inspection
            Err(e) if ["SESSION_PURGED", "CONVERSATION_PURGED"].contains(&e.code()) => {
                let _ = std::fs::remove_file(&path);
                let _ = crate::consent::block(&api.layout, token.split(':').next().unwrap_or(""));
            }
            Err(_) => {
                let refused = dir.join("refused");
                let _ = std::fs::create_dir_all(&refused);
                if entries(&refused).len() < MAX_ENTRIES
                    && let Some(name) = path.file_name()
                {
                    let _ = write_atomic(&refused.join(name), held.to_string().as_bytes());
                }
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(sent)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The daemon acknowledged durable storage.
    Accepted,
    /// Held locally, not yet accepted.
    Spooled,
    /// Neither accepted nor held.
    Lost(String),
}

/// Submit one event, preserving order behind anything already waiting.
pub fn deliver(api: &Api, workspace_id: &str, consent: &str, mut event: Value) -> Delivery {
    memory_core::redact::redact_json(&mut event["payload"]);
    let dir = api.layout.spool();
    // before taking the lock: `flush` locks per entry
    let backlog = flush(api).is_err() || !entries(&dir).is_empty();
    let _lock = guard(&api.layout, consent);
    if _lock.is_none() || !permits(&api.layout, consent, Access::Capture) {
        return Delivery::Lost("CAPTURE_NOT_AUTHORIZED".into());
    }
    if !backlog {
        let ready = !event["session_id"].is_null()
            || match session_for(api, Some(workspace_id), &event, consent) {
                Ok(id) => {
                    event["session_id"] = json!(id);
                    true
                }
                Err(e) if worth_waiting(&e) => false,
                Err(e) => return Delivery::Lost(e.code().to_string()),
            };
        // without a session the event waits; `flush` gives it one before sending
        if ready {
            match submit(api, workspace_id, &event) {
                Ok(()) => return Delivery::Accepted,
                Err(e) if !e.transient() => return Delivery::Lost(e.code().to_string()),
                Err(_) => {}
            }
        }
    }
    match push(&dir, workspace_id, consent, &event) {
        Ok(()) => Delivery::Spooled,
        Err(e) => Delivery::Lost(e),
    }
}
