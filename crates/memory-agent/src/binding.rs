//! Which conversation made an MCP tool call. The MCP protocol does not say, so the client's
//! `PreToolUse` hook (which knows its conversation) leaves a short-lived claim naming the tool and
//! its arguments, and the MCP server takes the claim that matches the call it receives. A call is
//! bound only when the claims point at exactly one conversation; otherwise it is unbound. There is
//! no "latest session" fallback. Session ids never come from tool arguments.
//!
//! Limits: claims are files of the owner's OS user, so any process of that user can write one; and
//! a claim left by a call that never ran could be taken by an identical call from a conversation
//! without the hook, until it expires.

use crate::{Layout, unique_id, write_atomic};
use memory_core::ids::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;

/// Long enough for a permission prompt to be answered.
const TTL_US: i64 = 10 * 60 * 1_000_000;
const MAX_CLAIMS: usize = 200;

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Claim {
    workspace_id: String,
    session_id: String,
    tool: String,
    args_sha256: String,
    #[serde(default)]
    tool_use_id: Option<String>,
    expires_us: i64,
}

fn dir(layout: &Layout) -> PathBuf {
    layout.sessions().join("claims")
}

/// JSON with object keys in a fixed order, so that both sides digest the same bytes.
fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", Value::from(k.as_str()), canonical(&m[k.as_str()])))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

fn digest(args: &Value) -> String {
    if args.is_null() {
        sha256_hex(b"{}")
    } else {
        sha256_hex(canonical(args).as_bytes())
    }
}

/// The claims that have not expired. Expired and unreadable files are removed.
fn live(layout: &Layout) -> Vec<(PathBuf, Claim)> {
    let now = memory_core::time::now_us();
    let Ok(entries) = std::fs::read_dir(dir(layout)) else {
        return Vec::new();
    };
    let mut claims = Vec::new();
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|x| x != "claim") {
            continue;
        }
        let claim = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Claim>(&b).ok())
            .filter(|c| c.expires_us > now);
        match claim {
            Some(c) => claims.push((path, c)),
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    claims
}

/// Record that this conversation is about to call `tool` with `args`.
pub fn claim(
    layout: &Layout,
    workspace_id: &str,
    session_id: &str,
    tool: &str,
    args: &Value,
    tool_use_id: Option<&str>,
) -> std::io::Result<()> {
    if live(layout).len() >= MAX_CLAIMS {
        return Err(std::io::Error::other("too many pending tool claims"));
    }
    let claim = Claim {
        workspace_id: workspace_id.into(),
        session_id: session_id.into(),
        tool: tool.into(),
        args_sha256: digest(args),
        tool_use_id: tool_use_id.map(str::to_string),
        expires_us: memory_core::time::now_us() + TTL_US,
    };
    let bytes = serde_json::to_vec(&claim)?;
    write_atomic(&dir(layout).join(format!("{}.claim", unique_id())), &bytes)
}

/// The conversation that made this call, consuming its claim. `None` when no conversation, or
/// more than one, could have made it.
pub fn take(
    layout: &Layout,
    workspace_id: &str,
    tool: &str,
    args: &Value,
    tool_use_id: Option<&str>,
) -> Option<String> {
    let sha = digest(args);
    let mut found: Vec<(PathBuf, Claim)> = live(layout)
        .into_iter()
        .filter(|(_, c)| c.workspace_id == workspace_id && c.tool == tool && c.args_sha256 == sha)
        .collect();
    // a call id, where the client sends one on both sides, is exact; a claim for another call id
    // is never taken
    if let Some(id) = tool_use_id {
        if found
            .iter()
            .any(|(_, c)| c.tool_use_id.as_deref() == Some(id))
        {
            found.retain(|(_, c)| c.tool_use_id.as_deref() == Some(id));
        } else {
            found.retain(|(_, c)| c.tool_use_id.is_none());
        }
    }
    let sessions: HashSet<&str> = found.iter().map(|(_, c)| c.session_id.as_str()).collect();
    if sessions.len() != 1 {
        return None;
    }
    let (path, claim) = found.first()?;
    // another server process may have taken it first
    std::fs::remove_file(path).ok()?;
    Some(claim.session_id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientKind;
    use serde_json::json;

    fn layout(name: &str) -> Layout {
        let d = std::env::temp_dir().join(format!("kaiwen-bind-{name}-{}", unique_id()));
        Layout::new(d, ClientKind::ClaudeCode)
    }

    fn put(l: &Layout, session: &str, args: Value, id: Option<&str>) {
        claim(l, "ws", session, "memory_remember", &args, id).unwrap();
    }

    fn get(l: &Layout, args: Value, id: Option<&str>) -> Option<String> {
        take(l, "ws", "memory_remember", &args, id)
    }

    #[test]
    fn a_call_is_bound_only_to_the_one_conversation_that_announced_it() {
        let l = layout("one");
        assert_eq!(get(&l, json!({"a": 1}), None), None);
        put(&l, "ses_a", json!({"title": "Ölü mektuplar", "n": 1}), None);
        put(&l, "ses_b", json!({"title": "other"}), None);
        // key order does not matter; arguments, tool and workspace do
        assert_eq!(get(&l, json!({"title": "changed"}), None), None);
        assert_eq!(
            take(
                &l,
                "ws2",
                "memory_remember",
                &json!({"title": "other"}),
                None
            ),
            None
        );
        assert_eq!(
            take(&l, "ws", "memory_update", &json!({"title": "other"}), None),
            None
        );
        let a = json!({"n": 1, "title": "Ölü mektuplar"});
        assert_eq!(get(&l, a.clone(), None).as_deref(), Some("ses_a"));
        // used once
        assert_eq!(get(&l, a, None), None);
        assert_eq!(
            get(&l, json!({"title": "other"}), None).as_deref(),
            Some("ses_b")
        );
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }

    #[test]
    fn identical_calls_of_two_conversations_stay_unbound_unless_the_call_id_decides() {
        let l = layout("two");
        let args = json!({"action": "latest"});
        put(&l, "ses_a", args.clone(), Some("tu_a"));
        put(&l, "ses_b", args.clone(), Some("tu_b"));
        assert_eq!(get(&l, args.clone(), None), None);
        assert_eq!(get(&l, args.clone(), Some("tu_other")), None);
        assert_eq!(
            get(&l, args.clone(), Some("tu_b")).as_deref(),
            Some("ses_b")
        );
        assert_eq!(get(&l, args, None).as_deref(), Some("ses_a"));
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }

    #[test]
    fn expired_and_damaged_claims_are_ignored() {
        let l = layout("old");
        put(&l, "ses_a", json!({}), None);
        let file = std::fs::read_dir(dir(&l))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut c: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        c["expires_us"] = json!(1);
        std::fs::write(&file, c.to_string()).unwrap();
        std::fs::write(dir(&l).join("x.claim"), "not json").unwrap();
        assert_eq!(get(&l, Value::Null, None), None);
        assert_eq!(std::fs::read_dir(dir(&l)).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }
}
