//! Dry-run configuration patcher, validated ONLY on synthetic files in temporary directories.
//! It never reads or writes a real Claude, Codex or Antigravity configuration.
//!
//! Safety rules: parse before touching anything; refuse malformed or unexpected shapes; only ever
//! add or update entries carrying the managed marker; never overwrite an unmanaged entry
//! (conflict); installs are idempotent; every write is preceded by a verified backup and an
//! unchanged-since-plan check; uninstall removes managed entries only.

use crate::adapters::Client;
use crate::shellquote::{QuoteError, posix_command_string, windows_command_string};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const MANAGED: &str = "--managed-by=kaiwen-memory";
pub const MANAGED_KEY: &str = "kaiwen-memory";
pub const TOML_BEGIN: &str = "# >>> kaiwen-memory managed (do not edit) >>>";
pub const TOML_END: &str = "# <<< kaiwen-memory managed <<<";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    ClaudeSettings,
    CodexHooks,
    AntigravityHooks,
    ClaudeMcp,
    AntigravityMcp,
    CodexMcpToml,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub exe: String,
    pub args: Vec<String>,
    /// Quote command strings for Windows (true) or POSIX (false).
    pub windows: bool,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub target: Target,
    pub before: String,
    pub after: String,
    pub changed: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub requires_user_action: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstallError {
    Malformed(String),
    UnsupportedShape(String),
    Conflict(String),
    Unsafe(String),
}

impl From<QuoteError> for InstallError {
    fn from(e: QuoteError) -> Self {
        InstallError::Unsafe(format!("{e:?}"))
    }
}

fn parse_root(existing: Option<&str>) -> Result<Map<String, Value>, InstallError> {
    let text = existing.unwrap_or("").trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(InstallError::UnsupportedShape(
            "top-level value is not an object".into(),
        )),
        Err(e) => Err(InstallError::Malformed(e.to_string())),
    }
}

fn render(m: Map<String, Value>) -> String {
    let mut s = serde_json::to_string_pretty(&Value::Object(m)).expect("serialisable");
    s.push('\n');
    s
}

fn handler_is_managed(h: &Value) -> bool {
    h.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(MANAGED))
        || h.get("args")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(MANAGED)))
}

struct EventDef {
    name: &'static str,
    matcher: Option<&'static str>,
    timeout: u64,
}

fn events(client: Client) -> Vec<EventDef> {
    let e = |name, matcher, timeout| EventDef {
        name,
        matcher,
        timeout,
    };
    match client {
        // SessionEnd budgets are ~1-1.5 s by default (Claude) or 1 s up to 3 s (Codex)
        Client::ClaudeCode => vec![
            e("SessionStart", Some("startup|resume|clear|compact"), 20),
            e("UserPromptSubmit", None, 10),
            e("PostToolUse", Some("*"), 10),
            e("Stop", None, 10),
            e("PreCompact", None, 10),
            e("PostCompact", None, 10),
            e("SessionEnd", None, 2),
        ],
        Client::Codex => vec![
            e("SessionStart", Some("startup|resume|clear|compact"), 20),
            e("UserPromptSubmit", None, 10),
            e("PostToolUse", None, 10),
            e("Stop", None, 10),
            e("PreCompact", None, 10),
            e("PostCompact", None, 10),
            e("SessionEnd", None, 2),
        ],
        Client::Antigravity => vec![
            e("SessionStart", None, 10),
            e("PreInvocation", None, 10),
            e("PostToolUse", Some(""), 10),
            e("Stop", None, 10),
        ],
    }
}

fn handler(client: Client, spec: &Spec, timeout: u64) -> Result<Value, InstallError> {
    let mut args = spec.args.clone();
    args.push("--client".into());
    args.push(client.name().into());
    args.push(MANAGED.into());
    // Fail closed for every client: whether Claude Code runs `command` + `args` without a shell is
    // not verified, so a path or argument that cmd.exe would interpret is rejected everywhere.
    windows_command_string(&spec.exe, &args)?;
    Ok(match client {
        // Claude Code documents an `args` array: no shell quoting needed at all.
        Client::ClaudeCode => {
            json!({"type": "command", "command": spec.exe, "args": args, "timeout": timeout})
        }
        // Codex and Antigravity document a single command string.
        _ => {
            let cmd = if spec.windows {
                windows_command_string(&spec.exe, &args)?
            } else {
                posix_command_string(&spec.exe, &args)?
            };
            json!({"type": "command", "command": cmd, "timeout": timeout})
        }
    })
}

/// Install into a Claude settings.json or Codex hooks.json (same `hooks` shape).
fn install_matcher_hooks(
    target: Target,
    client: Client,
    existing: Option<&str>,
    spec: &Spec,
) -> Result<Plan, InstallError> {
    let mut root = parse_root(existing)?;
    let mut added = Vec::new();
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(hooks) = hooks else {
        return Err(InstallError::UnsupportedShape(
            "\"hooks\" is not an object".into(),
        ));
    };
    for ev in events(client) {
        let arr = hooks
            .entry(ev.name)
            .or_insert_with(|| Value::Array(Vec::new()));
        let Value::Array(groups) = arr else {
            return Err(InstallError::UnsupportedShape(format!(
                "hooks.{} is not an array",
                ev.name
            )));
        };
        let new_h = handler(client, spec, ev.timeout)?;
        let mut found = false;
        for g in groups.iter_mut() {
            let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) else {
                continue;
            };
            for h in hs.iter_mut() {
                if handler_is_managed(h) {
                    found = true;
                    if *h != new_h {
                        *h = new_h.clone(); // managed entry upgrade
                        added.push(format!("{} (updated)", ev.name));
                    }
                }
            }
        }
        if !found {
            let mut group = Map::new();
            if let Some(m) = ev.matcher {
                group.insert("matcher".into(), json!(m));
            }
            group.insert("hooks".into(), json!([new_h]));
            groups.push(Value::Object(group));
            added.push(ev.name.to_string());
        }
    }
    finish(target, existing, render(root), added, vec![], client)
}

fn install_antigravity_hooks(existing: Option<&str>, spec: &Spec) -> Result<Plan, InstallError> {
    let mut root = parse_root(existing)?;
    if let Some(cur) = root.get(MANAGED_KEY) {
        let managed = cur.as_object().is_some_and(|o| {
            o.values().filter_map(Value::as_array).flatten().any(|h| {
                handler_is_managed(h)
                    || h.get("hooks")
                        .and_then(Value::as_array)
                        .is_some_and(|hs| hs.iter().any(handler_is_managed))
            })
        });
        if !managed {
            return Err(InstallError::Conflict(format!(
                "hooks.json already has an unmanaged group named {MANAGED_KEY:?}"
            )));
        }
    }
    let mut group = Map::new();
    for ev in events(Client::Antigravity) {
        let h = handler(Client::Antigravity, spec, ev.timeout)?;
        let entry = match ev.matcher {
            Some(m) => json!([{"matcher": m, "hooks": [h]}]),
            None => json!([h]), // documented simpler shape for SessionStart/PreInvocation/Stop
        };
        group.insert(ev.name.into(), entry);
    }
    let new = Value::Object(group);
    let added = if root.get(MANAGED_KEY) == Some(&new) {
        vec![]
    } else {
        vec![MANAGED_KEY.to_string()]
    };
    root.insert(MANAGED_KEY.into(), new);
    finish(
        Target::AntigravityHooks,
        existing,
        render(root),
        added,
        vec![],
        Client::Antigravity,
    )
}

fn install_mcp_json(
    target: Target,
    existing: Option<&str>,
    spec: &Spec,
) -> Result<Plan, InstallError> {
    let mut root = parse_root(existing)?;
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else {
        return Err(InstallError::UnsupportedShape(
            "\"mcpServers\" is not an object".into(),
        ));
    };
    let mut args = spec.args.clone();
    args.push(MANAGED.into());
    let new = json!({"command": spec.exe, "args": args});
    let mut added = Vec::new();
    match servers.get(MANAGED_KEY) {
        None => {
            servers.insert(MANAGED_KEY.into(), new);
            added.push(MANAGED_KEY.to_string());
        }
        Some(cur) if handler_is_managed(cur) => {
            if *cur != new {
                servers.insert(MANAGED_KEY.into(), new);
                added.push(format!("{MANAGED_KEY} (updated)"));
            }
        }
        Some(_) => {
            return Err(InstallError::Conflict(format!(
                "an unmanaged MCP server named {MANAGED_KEY:?} already exists"
            )));
        }
    }
    let client = if target == Target::ClaudeMcp {
        Client::ClaudeCode
    } else {
        Client::Antigravity
    };
    finish(target, existing, render(root), added, vec![], client)
}

fn toml_string(s: &str) -> Result<String, InstallError> {
    if s.chars().any(|c| c.is_control()) {
        return Err(InstallError::Unsafe(
            "control character in TOML string".into(),
        ));
    }
    Ok(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// Text-level, append-only patch of a Codex config.toml. No TOML parser is available (no new
/// dependency), so only structural sanity checks are possible: in production prefer
/// `codex mcp add`, the documented CLI.
fn install_codex_mcp(existing: Option<&str>, spec: &Spec) -> Result<Plan, InstallError> {
    let text = existing.unwrap_or("");
    if text.contains("\"\"\"") || text.contains("'''") {
        return Err(InstallError::UnsupportedShape(
            "multi-line TOML strings: cannot patch textually".into(),
        ));
    }
    for (i, l) in text.lines().enumerate() {
        let t = l.trim();
        if t.starts_with('[') && !t.contains(']') {
            return Err(InstallError::Malformed(format!(
                "line {}: unterminated table header",
                i + 1
            )));
        }
        let unescaped_quotes = t
            .split('#')
            .next()
            .unwrap_or("")
            .replace("\\\"", "")
            .matches('"')
            .count();
        if unescaped_quotes % 2 == 1 {
            return Err(InstallError::Malformed(format!(
                "line {}: unbalanced quotes",
                i + 1
            )));
        }
    }
    let begins = text.lines().filter(|l| l.trim() == TOML_BEGIN).count();
    let ends = text.lines().filter(|l| l.trim() == TOML_END).count();
    if begins != ends || begins > 1 {
        return Err(InstallError::Malformed(
            "unbalanced kaiwen managed markers".into(),
        ));
    }
    let has_table = text.lines().any(|l| {
        matches!(
            l.trim(),
            "[mcp_servers.kaiwen-memory]" | "[mcp_servers.\"kaiwen-memory\"]"
        )
    });
    let mut args = spec.args.clone();
    args.push(MANAGED.into());
    let arr = args
        .iter()
        .map(|a| toml_string(a))
        .collect::<Result<Vec<_>, _>>()?
        .join(", ");
    let block = format!(
        "{TOML_BEGIN}\n[mcp_servers.kaiwen-memory]\ncommand = {}\nargs = [{arr}]\n{TOML_END}\n",
        toml_string(&spec.exe)?
    );
    if begins == 1 {
        let (mut out, mut inside) = (String::new(), false);
        let mut replaced = false;
        for l in text.lines() {
            if l.trim() == TOML_BEGIN {
                inside = true;
                out.push_str(&block);
                replaced = true;
            } else if l.trim() == TOML_END {
                inside = false;
            } else if !inside {
                out.push_str(l);
                out.push('\n');
            }
        }
        debug_assert!(replaced);
        let changed = out != text;
        return Ok(Plan {
            target: Target::CodexMcpToml,
            before: text.to_string(),
            after: out,
            changed,
            added: if changed {
                vec![format!("{MANAGED_KEY} (updated)")]
            } else {
                vec![]
            },
            removed: vec![],
            requires_user_action: vec![],
        });
    }
    if has_table {
        return Err(InstallError::Conflict(
            "an unmanaged [mcp_servers.kaiwen-memory] table already exists".into(),
        ));
    }
    let mut after = text.to_string();
    if !after.is_empty() && !after.ends_with('\n') {
        after.push('\n');
    }
    if !after.is_empty() {
        after.push('\n');
    }
    after.push_str(&block);
    Ok(Plan {
        target: Target::CodexMcpToml,
        before: text.to_string(),
        after,
        changed: true,
        added: vec![MANAGED_KEY.to_string()],
        removed: vec![],
        requires_user_action: vec![],
    })
}

fn finish(
    target: Target,
    existing: Option<&str>,
    after: String,
    added: Vec<String>,
    removed: Vec<String>,
    client: Client,
) -> Result<Plan, InstallError> {
    let before = existing.unwrap_or("").to_string();
    let mut notes = Vec::new();
    if client == Client::Codex && !added.is_empty() {
        notes.push("Codex: new or changed hooks are skipped until the user reviews and trusts them (/hooks); installation alone does not enable them".to_string());
    }
    // normalise: an unchanged install must not rewrite the file
    let changed = !added.is_empty() || !removed.is_empty();
    Ok(Plan {
        target,
        before: before.clone(),
        after: if changed { after } else { before },
        changed,
        added,
        removed,
        requires_user_action: notes,
    })
}

pub fn plan_install(
    target: Target,
    existing: Option<&str>,
    spec: &Spec,
) -> Result<Plan, InstallError> {
    match target {
        Target::ClaudeSettings => install_matcher_hooks(target, Client::ClaudeCode, existing, spec),
        Target::CodexHooks => install_matcher_hooks(target, Client::Codex, existing, spec),
        Target::AntigravityHooks => install_antigravity_hooks(existing, spec),
        Target::ClaudeMcp | Target::AntigravityMcp => install_mcp_json(target, existing, spec),
        Target::CodexMcpToml => install_codex_mcp(existing, spec),
    }
}

/// Remove managed entries only; user entries and keys are left byte-for-byte equivalent
/// (modulo the documented JSON re-serialisation).
pub fn plan_uninstall(target: Target, existing: &str) -> Result<Plan, InstallError> {
    if target == Target::CodexMcpToml {
        let begins = existing.lines().filter(|l| l.trim() == TOML_BEGIN).count();
        let ends = existing.lines().filter(|l| l.trim() == TOML_END).count();
        if begins != ends {
            return Err(InstallError::Malformed(
                "unbalanced kaiwen managed markers".into(),
            ));
        }
        if begins == 0 {
            return Ok(Plan {
                target,
                before: existing.into(),
                after: existing.into(),
                changed: false,
                added: vec![],
                removed: vec![],
                requires_user_action: vec![],
            });
        }
        let (mut out, mut inside) = (String::new(), false);
        for l in existing.lines() {
            if l.trim() == TOML_BEGIN {
                inside = true;
            } else if l.trim() == TOML_END {
                inside = false;
            } else if !inside {
                out.push_str(l);
                out.push('\n');
            }
        }
        let after =
            out.trim_end_matches('\n').to_string() + if out.trim().is_empty() { "" } else { "\n" };
        return Ok(Plan {
            target,
            before: existing.into(),
            after,
            changed: true,
            added: vec![],
            removed: vec![MANAGED_KEY.into()],
            requires_user_action: vec![],
        });
    }
    let mut root = parse_root(Some(existing))?;
    let mut removed = Vec::new();
    match target {
        Target::ClaudeSettings | Target::CodexHooks => {
            if let Some(Value::Object(hooks)) = root.get_mut("hooks") {
                let names: Vec<String> = hooks.keys().cloned().collect();
                for name in names {
                    let Some(Value::Array(groups)) = hooks.get_mut(&name) else {
                        continue;
                    };
                    let before_len = groups.len();
                    for g in groups.iter_mut() {
                        if let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                            let n = hs.len();
                            hs.retain(|h| !handler_is_managed(h));
                            if hs.len() != n {
                                removed.push(name.clone());
                            }
                        }
                    }
                    // drop only groups that BECAME empty because of us
                    groups.retain(|g| {
                        g.get("hooks")
                            .and_then(Value::as_array)
                            .is_none_or(|hs| !hs.is_empty())
                    });
                    if groups.is_empty() && before_len > 0 {
                        hooks.remove(&name);
                    }
                }
                if hooks.is_empty() && !removed.is_empty() {
                    root.remove("hooks");
                }
            }
        }
        Target::AntigravityHooks => {
            if root.get(MANAGED_KEY).is_some() {
                root.remove(MANAGED_KEY);
                removed.push(MANAGED_KEY.into());
            }
        }
        Target::ClaudeMcp | Target::AntigravityMcp => {
            if let Some(Value::Object(servers)) = root.get_mut("mcpServers")
                && servers.get(MANAGED_KEY).is_some_and(handler_is_managed)
            {
                servers.remove(MANAGED_KEY);
                removed.push(MANAGED_KEY.into());
                if servers.is_empty() {
                    root.remove("mcpServers");
                }
            }
        }
        Target::CodexMcpToml => unreachable!(),
    }
    removed.dedup();
    let changed = !removed.is_empty();
    Ok(Plan {
        target,
        before: existing.into(),
        after: if changed {
            render(root)
        } else {
            existing.into()
        },
        changed,
        added: vec![],
        removed,
        requires_user_action: vec![],
    })
}

// ------------------------------------------------------------------------------ apply / rollback

#[derive(Debug, PartialEq, Eq)]
pub enum ApplyError {
    ChangedSincePlanned,
    Io(String),
}

impl From<std::io::Error> for ApplyError {
    fn from(e: std::io::Error) -> Self {
        ApplyError::Io(e.to_string())
    }
}

#[derive(Debug)]
pub struct Applied {
    pub path: PathBuf,
    /// `None` when the file did not exist before (rollback then deletes it, if untouched).
    pub backup: Option<PathBuf>,
    pub written: bool,
}

fn sha8(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .take(4)
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("kaiwen-tmp");
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path)
}

pub fn apply(plan: &Plan, path: &Path) -> Result<Applied, ApplyError> {
    if !plan.changed {
        return Ok(Applied {
            path: path.into(),
            backup: None,
            written: false,
        });
    }
    let current = std::fs::read_to_string(path).ok();
    if current.as_deref().unwrap_or("") != plan.before {
        return Err(ApplyError::ChangedSincePlanned); // someone edited it after the dry run
    }
    let backup = match &current {
        Some(c) => {
            let b = path.with_file_name(format!(
                "{}.kaiwen-backup-{}",
                path.file_name().unwrap().to_string_lossy(),
                sha8(c.as_bytes())
            ));
            std::fs::write(&b, c)?;
            if std::fs::read_to_string(&b)? != *c {
                return Err(ApplyError::Io("backup verification failed".into()));
            }
            Some(b)
        }
        None => None,
    };
    write_atomic(path, &plan.after)?;
    Ok(Applied {
        path: path.into(),
        backup,
        written: true,
    })
}

/// Restore the pre-install state. Refuses to delete a file we created if the user edited it since.
pub fn rollback(applied: &Applied, plan: &Plan) -> Result<(), ApplyError> {
    if !applied.written {
        return Ok(());
    }
    match &applied.backup {
        Some(b) => {
            let original = std::fs::read_to_string(b)?;
            write_atomic(&applied.path, &original)?;
        }
        None => {
            if std::fs::read_to_string(&applied.path)? == plan.after {
                std::fs::remove_file(&applied.path)?;
            } else {
                return Err(ApplyError::ChangedSincePlanned);
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------ version policy

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Level {
    Unsupported,
    /// Documented but never runtime-verified by Kaiwen: installs only with an explicit warning.
    Degraded,
    /// Reserved: not produced in M0-C because no hook capability was verified at runtime.
    Supported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessment {
    pub level: Level,
    pub reason: String,
}

fn nums(v: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = v
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse().ok())
        .collect();
    parts.filter(|p| !p.is_empty())
}

pub fn assess_version(client: Client, version: Option<&str>) -> Assessment {
    let Some(n) = version.and_then(nums) else {
        return Assessment {
            level: Level::Unsupported,
            reason: "client version unknown or unparseable: use MCP-only/manual setup".into(),
        };
    };
    let floor_ok = match client {
        Client::ClaudeCode => n[0] >= 2,
        Client::Codex => n[0] >= 26, // observed desktop package 26.x; no CLI version was available
        Client::Antigravity => n[0] >= 2, // observed IDE 2.6.0
    };
    if !floor_ok {
        return Assessment {
            level: Level::Unsupported,
            reason: "older than any version covered by the documentation read in M0-C".into(),
        };
    }
    Assessment {
        level: Level::Degraded,
        reason: "hook behaviour is documented but was not runtime-verified for this version".into(),
    }
}
