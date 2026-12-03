//! Which conversation made an MCP tool call. MCP does not say, so the client's `PreToolUse` hook
//! of an authorized session leaves a claim carrying the client's own **call id**, and the MCP
//! server takes the claim only if the request it received carries that same id. Matching
//! arguments, timing or "the latest session" are never proof: without the id on both sides the
//! call is unbound.
//!
//! Limits: claims are files of the owner's OS user, so any process of that user can write one.

use crate::{Layout, unique_id, write_atomic};
use memory_core::ids::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// Long enough for a permission prompt to be answered.
const TTL_US: i64 = 10 * 60 * 1_000_000;
const MAX_CLAIMS: usize = 200;
/// Shorter strings are too likely to occur by chance.
const MIN_ID: usize = 8;

/// What a claim is valid for. The client kind is the claim directory.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub workspace_id: &'a str,
    pub project_id: Option<&'a str>,
    pub principal_id: &'a str,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    workspace_id: String,
    project_id: Option<String>,
    principal_id: String,
    pub session_id: String,
    /// The authorization this claim depends on.
    pub consent: String,
    tool: String,
    args_sha256: String,
    tool_use_id: String,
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
        // a marker outlives every claim it could be confused with
        if path.extension().is_some_and(|x| x == "taken") {
            let age = path.metadata().and_then(|m| m.modified()).ok();
            if age
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|a| a.as_micros() > 2 * TTL_US as u128)
            {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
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

/// Record that this session is about to make the call `tool_use_id`. Without an id nothing is
/// recorded, because nothing could prove which request it belongs to.
pub fn claim(
    layout: &Layout,
    scope: Scope<'_>,
    session_id: &str,
    consent: &str,
    tool: &str,
    args: &Value,
    tool_use_id: Option<&str>,
) -> std::io::Result<()> {
    let Some(tool_use_id) = tool_use_id.filter(|i| i.len() >= MIN_ID) else {
        return Err(std::io::Error::other("the client gave no call id"));
    };
    if live(layout).len() >= MAX_CLAIMS {
        return Err(std::io::Error::other("too many pending tool claims"));
    }
    let claim = Claim {
        workspace_id: scope.workspace_id.into(),
        project_id: scope.project_id.map(str::to_string),
        principal_id: scope.principal_id.into(),
        session_id: session_id.into(),
        consent: consent.into(),
        tool: tool.into(),
        args_sha256: digest(args),
        tool_use_id: tool_use_id.into(),
        expires_us: memory_core::time::now_us() + TTL_US,
    };
    let bytes = serde_json::to_vec(&claim)?;
    write_atomic(&dir(layout).join(format!("{}.claim", unique_id())), &bytes)
}

fn mentions(meta: &Value, id: &str) -> bool {
    match meta {
        Value::String(s) => s == id,
        Value::Array(a) => a.iter().any(|v| mentions(v, id)),
        Value::Object(m) => m.values().any(|v| mentions(v, id)),
        _ => false,
    }
}

/// The claim of the request whose `_meta` is `meta`, consumed. `None` unless exactly one session
/// announced a call with an id that the request itself carries, for the same tool, arguments and
/// scope.
pub fn take(
    layout: &Layout,
    scope: Scope<'_>,
    tool: &str,
    args: &Value,
    meta: &Value,
) -> Option<Claim> {
    let sha = digest(args);
    let mut found = live(layout)
        .into_iter()
        .filter(|(_, c)| {
            c.workspace_id == scope.workspace_id
                && c.project_id.as_deref() == scope.project_id
                && c.principal_id == scope.principal_id
                && c.tool == tool
                && c.args_sha256 == sha
                && mentions(meta, &c.tool_use_id)
        })
        .collect::<Vec<_>>();
    let first = found.first()?.1.session_id.clone();
    if found.iter().any(|(_, c)| c.session_id != first) {
        return None;
    }
    let (path, claim) = found.swap_remove(0);
    // Creating the marker is the consumption: exclusive creation succeeds for exactly one of
    // several server processes. (Deleting does not: Windows lets concurrent deletes all succeed.)
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path.with_extension("taken"))
        .ok()?;
    let _ = std::fs::remove_file(path);
    Some(claim)
}

/// Drop the claims of a finished call (`tool_use_id`) or of an ended session.
pub fn release(layout: &Layout, session_id: Option<&str>, tool_use_id: Option<&str>) {
    for (path, c) in live(layout) {
        if session_id == Some(c.session_id.as_str()) || tool_use_id == Some(c.tool_use_id.as_str())
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientKind;
    use serde_json::json;

    const A: &str = "toolu_aaaaaaaa";
    const B: &str = "toolu_bbbbbbbb";

    fn layout(name: &str) -> Layout {
        let d = std::env::temp_dir().join(format!("kaiwen-bind-{name}-{}", unique_id()));
        Layout::new(d, ClientKind::ClaudeCode)
    }

    fn scope() -> Scope<'static> {
        Scope {
            workspace_id: "ws",
            project_id: Some("prj"),
            principal_id: "pr",
        }
    }

    fn put(l: &Layout, session: &str, id: &str) {
        claim(
            l,
            scope(),
            session,
            "k",
            "memory_recall",
            &json!({"q": 1}),
            Some(id),
        )
        .unwrap();
    }

    fn get(l: &Layout, meta: Value) -> Option<String> {
        take(l, scope(), "memory_recall", &json!({"q": 1}), &meta).map(|c| c.session_id)
    }

    fn by(id: &str) -> Value {
        json!({"claudecode/toolUseId": id})
    }

    fn count(l: &Layout) -> usize {
        std::fs::read_dir(dir(l)).map_or(0, |d| {
            d.filter(|e| e.as_ref().unwrap().path().extension().unwrap() == "claim")
                .count()
        })
    }

    #[test]
    fn only_the_call_id_binds_identical_calls_and_each_claim_is_used_once() {
        let l = layout("id");
        put(&l, "ses_a", A);
        put(&l, "ses_b", B);
        // no id, another id, or the same arguments alone prove nothing
        assert_eq!(get(&l, Value::Null), None);
        assert_eq!(get(&l, by("toolu_cccccccc")), None);
        assert_eq!(count(&l), 2);
        assert_eq!(get(&l, by(B)).as_deref(), Some("ses_b"));
        assert_eq!(get(&l, by(B)), None, "replay");
        assert_eq!(
            get(&l, json!({"any": {"nested": [A]}})).as_deref(),
            Some("ses_a")
        );
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }

    #[test]
    fn a_leftover_claim_is_never_inherited_and_is_released() {
        // a denied call, or a background session whose call never ran
        let l = layout("left");
        put(&l, "ses_background", A);
        // an identical call of a conversation whose own hook did not run
        assert_eq!(get(&l, by(B)), None);
        assert_eq!(get(&l, Value::Null), None);
        release(&l, None, Some(A));
        assert_eq!(count(&l), 0);
        put(&l, "ses_background", A);
        release(&l, Some("ses_background"), None);
        assert_eq!(count(&l), 0);
        assert!(claim(&l, scope(), "s", "k", "memory_recall", &json!({}), None).is_err());
        assert!(
            claim(
                &l,
                scope(),
                "s",
                "k",
                "memory_recall",
                &json!({}),
                Some("1")
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }

    #[test]
    fn workspace_project_principal_tool_arguments_and_client_are_isolated() {
        let l = layout("scope");
        put(&l, "ses_a", A);
        let q = json!({"q": 1});
        let other = [
            Scope {
                workspace_id: "ws2",
                ..scope()
            },
            Scope {
                project_id: Some("prj2"),
                ..scope()
            },
            Scope {
                project_id: None,
                ..scope()
            },
            Scope {
                principal_id: "pr2",
                ..scope()
            },
        ];
        for s in other {
            assert!(take(&l, s, "memory_recall", &q, &by(A)).is_none());
        }
        assert!(take(&l, scope(), "memory_get", &q, &by(A)).is_none());
        assert!(take(&l, scope(), "memory_recall", &json!({"q": 2}), &by(A)).is_none());
        let codex = Layout::new(l.data_dir.clone(), ClientKind::Codex);
        assert!(take(&codex, scope(), "memory_recall", &q, &by(A)).is_none());
        assert_eq!(get(&l, by(A)).as_deref(), Some("ses_a"));
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }

    #[test]
    fn concurrent_servers_consume_a_claim_once_and_expiry_is_final() {
        let l = layout("race");
        for _ in 0..20 {
            put(&l, "ses_a", A);
            let wins: usize = std::thread::scope(|s| {
                let threads: Vec<_> = (0..8)
                    .map(|_| s.spawn(|| usize::from(get(&l, by(A)).is_some())))
                    .collect();
                threads.into_iter().map(|t| t.join().unwrap()).sum()
            });
            assert!(wins <= 1, "{wins} consumers");
            release(&l, Some("ses_a"), None);
        }
        put(&l, "ses_a", A);
        let file = std::fs::read_dir(dir(&l))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().unwrap() == "claim")
            .unwrap();
        let mut c: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        c["expires_us"] = json!(1);
        std::fs::write(&file, c.to_string()).unwrap();
        std::fs::write(dir(&l).join("x.claim"), "not json").unwrap();
        assert_eq!(get(&l, by(A)), None);
        assert_eq!(count(&l), 0);
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }
}
