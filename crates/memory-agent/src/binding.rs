//! Which conversation made an MCP tool call. MCP does not say, so the client's `PreToolUse` hook
//! of an authorized session leaves a claim carrying the client's own **call id**, and the MCP
//! server takes the claim only if the request it received carries that same id. Matching
//! arguments, timing or "the latest session" are never proof: without the id on both sides the
//! call is unbound.
//!
//! Limits: claims are files of the owner's OS user, so any process of that user can write one.

use crate::{ClientKind, Layout, unique_id, write_atomic};
use memory_core::ids::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// Long enough for a permission prompt to be answered.
const TTL_US: i64 = 10 * 60 * 1_000_000;
const MAX_CLAIMS: usize = 200;
/// A consumed call id stays unusable this long.
const MARKER_TTL_US: u128 = 24 * 3600 * 1_000_000;
const MAX_ID: usize = 200;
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
                .is_some_and(|a| a.as_micros() > MARKER_TTL_US)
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
    let Some(tool_use_id) = tool_use_id.filter(|i| valid_id(i)) else {
        return Err(std::io::Error::other("the client gave no usable call id"));
    };
    if marker(layout, scope, tool_use_id).exists() {
        return Err(std::io::Error::other("this call id was already used"));
    }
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

/// The `_meta` field in which each client puts its tool call id. Neither is a published contract:
/// Claude Code's was found in the installed binary, Codex's in its public source; neither is
/// verified live. Any other field, shape or placement is not an id.
fn meta_key(client: ClientKind) -> &'static str {
    match client {
        ClientKind::ClaudeCode => "claudecode/toolUseId",
        ClientKind::Codex => "callId",
    }
}

fn valid_id(id: &str) -> bool {
    (MIN_ID..=MAX_ID).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_graphic())
}

fn call_id(client: ClientKind, meta: &Value) -> Option<&str> {
    let meta = meta.as_object()?;
    let other = match client {
        ClientKind::ClaudeCode => ClientKind::Codex,
        ClientKind::Codex => ClientKind::ClaudeCode,
    };
    // both clients' fields at once would be ambiguous
    if meta.contains_key(meta_key(other)) {
        return None;
    }
    meta.get(meta_key(client))?.as_str().filter(|i| valid_id(i))
}

/// One per logical call, whatever number of claim files announced it.
fn marker(layout: &Layout, scope: Scope<'_>, id: &str) -> PathBuf {
    let key = format!(
        "{}\n{}\n{}\n{id}",
        scope.workspace_id,
        scope.project_id.unwrap_or_default(),
        scope.principal_id
    );
    dir(layout).join(format!("{}.taken", &sha256_hex(key.as_bytes())[..32]))
}

fn same_call(c: &Claim, scope: Scope<'_>, id: &str) -> bool {
    c.workspace_id == scope.workspace_id
        && c.project_id.as_deref() == scope.project_id
        && c.principal_id == scope.principal_id
        && c.tool_use_id == id
}

/// The claim of the request whose `_meta` is `meta`, consumed. `None` unless the client's own id
/// field names a call that exactly one session announced, for the same tool, arguments and scope,
/// and that call id was never consumed before.
pub fn take(
    layout: &Layout,
    scope: Scope<'_>,
    tool: &str,
    args: &Value,
    meta: &Value,
) -> Option<Claim> {
    let id = call_id(layout.client, meta)?;
    let sha = digest(args);
    let same: Vec<(PathBuf, Claim)> = live(layout)
        .into_iter()
        .filter(|(_, c)| same_call(c, scope, id))
        .collect();
    let session = same.first()?.1.session_id.clone();
    // one id announced by several sessions identifies none of them
    if same.iter().any(|(_, c)| c.session_id != session) {
        return None;
    }
    let claim = same
        .iter()
        .position(|(_, c)| c.tool == tool && c.args_sha256 == sha)?;
    // Creating the marker is the consumption: exclusive creation succeeds for exactly one of
    // several server processes. (Deleting does not: Windows lets concurrent deletes all succeed.)
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker(layout, scope, id))
        .ok()?;
    let mut same = same;
    let (path, claim) = same.swap_remove(claim);
    let _ = std::fs::remove_file(path);
    for (duplicate, _) in same {
        let _ = std::fs::remove_file(duplicate);
    }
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
        // only the client's own field, as a plain string, is an id
        for meta in [
            json!({"any": {"nested": [A]}}),
            json!({"progressToken": A}),
            json!({"callId": A}),
            json!({"claudecode/toolUseId": [A]}),
            json!({"claudecode/toolUseId": {"id": A}}),
            json!({"claudecode/toolUseId": A, "callId": A}),
            json!([A]),
            json!(A),
        ] {
            assert_eq!(get(&l, meta.clone()), None, "{meta}");
        }
        assert_eq!(get(&l, by(A)).as_deref(), Some("ses_a"));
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
        for n in 0..20 {
            let id = &format!("toolu_race{n:04}");
            put(&l, "ses_a", id);
            let wins: usize = std::thread::scope(|s| {
                let threads: Vec<_> = (0..8)
                    .map(|_| s.spawn(|| usize::from(get(&l, by(id)).is_some())))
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

    #[test]
    fn duplicate_announcements_are_consumed_once_and_never_again() {
        let l = layout("dup");
        for _ in 0..3 {
            put(&l, "ses_a", A);
        }
        assert_eq!(count(&l), 3);
        let wins: usize = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8)
                .map(|_| s.spawn(|| usize::from(get(&l, by(A)).is_some())))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(wins, 1);
        assert_eq!(count(&l), 0);
        // a repeated PreToolUse cannot revive the call
        assert!(
            claim(
                &l,
                scope(),
                "ses_a",
                "k",
                "memory_recall",
                &json!({}),
                Some(A)
            )
            .is_err()
        );
        // the same id from two sessions, even for different arguments, binds nothing
        put(&l, "ses_a", B);
        claim(&l, scope(), "ses_b", "k", "memory_get", &json!({}), Some(B)).unwrap();
        assert_eq!(get(&l, by(B)), None);
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }

    /// Several server PROCESSES race for duplicate claims of one call.
    #[test]
    fn separate_processes_consume_one_logical_call_once() {
        const ENV: &str = "KAIWEN_TEST_CLAIM_DIR";
        if let Ok(d) = std::env::var(ENV) {
            let l = Layout::new(d, ClientKind::ClaudeCode);
            while !l.data_dir.join("go").exists() {
                std::thread::yield_now();
            }
            if get(&l, by(A)).is_some() {
                println!("CONSUMED");
            }
            return;
        }
        let l = layout("proc");
        for _ in 0..4 {
            put(&l, "ses_a", A);
        }
        let children: Vec<_> = (0..6)
            .map(|_| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "separate_processes_consume_one_logical_call_once",
                        "--nocapture",
                        "--test-threads=1",
                    ])
                    .env(ENV, &l.data_dir)
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        std::fs::write(l.data_dir.join("go"), "").unwrap();
        let wins: usize = children
            .into_iter()
            .map(|c| {
                let out = c.wait_with_output().unwrap();
                assert!(out.status.success());
                String::from_utf8_lossy(&out.stdout)
                    .matches("CONSUMED")
                    .count()
            })
            .sum();
        assert_eq!(wins, 1);
        let _ = std::fs::remove_dir_all(&l.data_dir);
    }
}
