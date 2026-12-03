//! Reversible client installation. A plan lists the exact before/after of every file; applying it
//! first verifies nothing changed since planning, keeps a backup of each replaced file, writes
//! atomically and restores everything if any write fails. Only entries carrying the managed marker
//! are ever added, replaced or removed. Malformed files and unmanaged name clashes stop the plan.
//! No client trust or permission setting is ever written: the user approves in the client.

use crate::{ClientKind, unique_id, write_atomic};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const MARKER: &str = "--managed-by=kaiwen-memory";
const NAME: &str = "kaiwen-memory";
const SKILL_MARKER: &str = "<!-- managed-by=kaiwen-memory: generated, do not edit -->";
const TOML_BEGIN: &str = "# >>> kaiwen-memory managed (do not edit) >>>";
const TOML_END: &str = "# <<< kaiwen-memory managed <<<";

/// The one canonical skill source (`skills/`), embedded so every client layout comes from it.
pub const SKILLS: &[(&str, &str)] = &[
    (
        "kaiwen-memory",
        include_str!("../../../skills/kaiwen-memory/SKILL.md"),
    ),
    (
        "kaiwen-memory-setup",
        include_str!("../../../skills/kaiwen-memory-setup/SKILL.md"),
    ),
    (
        "kaiwen-memory-doctor",
        include_str!("../../../skills/kaiwen-memory-doctor/SKILL.md"),
    ),
    (
        "kaiwen-memory-import",
        include_str!("../../../skills/kaiwen-memory-import/SKILL.md"),
    ),
];

pub fn rendered_skill(source: &str) -> String {
    format!(
        "{}\n\n{SKILL_MARKER}\n",
        source.replace("\r\n", "\n").trim_end()
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Project,
    User,
}

#[derive(Clone, Debug)]
pub struct Target {
    pub client: ClientKind,
    pub scope: Scope,
    /// Project directory (project scope) or home directory (user scope).
    pub base: PathBuf,
    pub exe: PathBuf,
    pub data_dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub before: Option<String>,
    /// `None` removes the file.
    pub after: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Steps only the user can perform.
    pub manual: Vec<String>,
}

/// A path as written into client configuration: forward slashes work in Git Bash, PowerShell and
/// cmd. Characters that any of those could interpret are refused rather than escaped.
pub fn config_path(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or("path is not valid Unicode")?;
    let s = s.strip_prefix(r"\\?\").unwrap_or(s).replace('\\', "/");
    if s.is_empty()
        || s.chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\'' | '$' | '`' | '%' | '!'))
    {
        return Err(format!(
            "the path {s:?} contains characters that cannot be written safely into a client command"
        ));
    }
    Ok(s)
}

fn word(s: &str) -> String {
    let plain = s
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '/' | ':' | '.' | '_' | '-' | '~' | '='));
    if plain {
        s.to_string()
    } else {
        format!("\"{s}\"")
    }
}

impl Target {
    fn hook_command(&self) -> Result<String, String> {
        Ok(format!(
            "{} agent-hook {} --dir {} {MARKER}",
            word(&config_path(&self.exe)?),
            self.client.as_str(),
            word(&config_path(&self.data_dir)?)
        ))
    }

    fn mcp_args(&self) -> Result<Vec<String>, String> {
        Ok(vec![
            "mcp-serve".into(),
            self.client.as_str().into(),
            "--dir".into(),
            config_path(&self.data_dir)?,
            MARKER.into(),
        ])
    }

    /// `(event, timeout seconds)`.
    fn events(&self) -> &'static [(&'static str, u64)] {
        match self.client {
            ClientKind::ClaudeCode => &[
                ("SessionStart", 15),
                ("UserPromptSubmit", 15),
                ("PreToolUse", 10),
                ("PostToolUse", 10),
                ("PostToolUseFailure", 10),
                ("Stop", 10),
                ("PreCompact", 10),
                ("SessionEnd", 5),
            ],
            ClientKind::Codex => &[
                ("SessionStart", 15),
                ("UserPromptSubmit", 15),
                ("PreToolUse", 10),
                ("PostToolUse", 10),
                ("Stop", 10),
                ("PreCompact", 10),
                ("PostCompact", 10),
                ("SessionEnd", 3),
            ],
        }
    }

    fn hooks_file(&self) -> PathBuf {
        match (self.client, self.scope) {
            (ClientKind::ClaudeCode, Scope::Project) => {
                self.base.join(".claude").join("settings.local.json")
            }
            (ClientKind::ClaudeCode, Scope::User) => {
                self.base.join(".claude").join("settings.json")
            }
            (ClientKind::Codex, _) => self.base.join(".codex").join("hooks.json"),
        }
    }

    pub fn skills_dir(&self) -> PathBuf {
        match self.client {
            ClientKind::ClaudeCode => self.base.join(".claude").join("skills"),
            ClientKind::Codex => self.base.join(".agents").join("skills"),
        }
    }
}

fn read(path: &Path) -> Result<Option<String>, String> {
    // never follow a link out of the place the user pointed at
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{} is a link: not modified", path.display()));
    }
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn parse_object(path: &Path, text: Option<&str>) -> Result<Map<String, Value>, String> {
    let text = text.unwrap_or("").trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(format!(
            "{} is not a JSON object: not modified",
            path.display()
        )),
    }
}

fn pretty(v: &Value) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(v).expect("serialisable")
    )
}

fn managed(handler: &Value) -> bool {
    handler["command"]
        .as_str()
        .is_some_and(|c| c.contains(MARKER))
}

fn bad_shape(path: &Path) -> String {
    format!("{}: unexpected shape: not modified", path.display())
}

/// Remove our handlers; drop groups, events and the `hooks` object only if that emptied them.
fn strip_hooks(path: &Path, root: &mut Map<String, Value>) -> Result<(), String> {
    let Some(hooks) = root.get_mut("hooks") else {
        return Ok(());
    };
    let hooks = hooks.as_object_mut().ok_or_else(|| bad_shape(path))?;
    let mut removed_any = false;
    let mut empty_events = Vec::new();
    for (event, groups) in hooks.iter_mut() {
        let groups = groups.as_array_mut().ok_or_else(|| bad_shape(path))?;
        let mut emptied = Vec::new();
        for (i, g) in groups.iter_mut().enumerate() {
            let list = g["hooks"].as_array_mut().ok_or_else(|| bad_shape(path))?;
            let before = list.len();
            list.retain(|h| !managed(h));
            if list.len() != before {
                removed_any = true;
                if list.is_empty() {
                    emptied.push(i);
                }
            }
        }
        let had = !emptied.is_empty();
        for i in emptied.into_iter().rev() {
            groups.remove(i);
        }
        if had && groups.is_empty() {
            empty_events.push(event.clone());
        }
    }
    for e in empty_events {
        hooks.remove(&e);
    }
    if removed_any && hooks.is_empty() {
        root.remove("hooks");
    }
    Ok(())
}

fn change_json(
    path: PathBuf,
    edit: impl FnOnce(&Path, &mut Map<String, Value>) -> Result<(), String>,
) -> Result<Option<Change>, String> {
    let before = read(&path)?;
    let original = parse_object(&path, before.as_deref())?;
    let mut root = original.clone();
    edit(&path, &mut root)?;
    // unchanged content keeps the user's formatting
    if root == original {
        return Ok(None);
    }
    let after = (!root.is_empty()).then(|| pretty(&Value::Object(root)));
    Ok(Some(Change {
        path,
        before,
        after,
    }))
}

/// The pre-tool hook only identifies calls to our own MCP server, so it runs for nothing else.
fn group(event: &str, handler: Value) -> Value {
    if event == "PreToolUse" {
        json!({"matcher": "mcp__.*kaiwen.*", "hooks": [handler]})
    } else {
        json!({"hooks": [handler]})
    }
}

fn hooks_change(t: &Target, install: bool) -> Result<Option<Change>, String> {
    let command = t.hook_command()?;
    change_json(t.hooks_file(), |path, root| {
        strip_hooks(path, root)?;
        if !install {
            return Ok(());
        }
        let hooks = root
            .entry("hooks")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| bad_shape(path))?;
        for (event, timeout) in t.events() {
            let mut handler = json!({"type": "command", "command": command, "timeout": timeout});
            if t.client == ClientKind::Codex && cfg!(windows) {
                handler["commandWindows"] = json!(command);
            }
            hooks
                .entry(*event)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or_else(|| bad_shape(path))?
                .push(group(event, handler));
        }
        Ok(())
    })
}

fn claude_mcp_change(t: &Target, install: bool) -> Result<Option<Change>, String> {
    let exe = config_path(&t.exe)?;
    let args = t.mcp_args()?;
    change_json(t.base.join(".mcp.json"), |path, root| {
        if !install && !root.contains_key("mcpServers") {
            return Ok(());
        }
        let servers = root
            .entry("mcpServers")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| bad_shape(path))?;
        let foreign = servers.get(NAME).is_some_and(|v| {
            !v["args"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == MARKER))
        });
        if foreign {
            if install {
                return Err(format!(
                    "{}: an MCP server named {NAME} exists that this tool did not create",
                    path.display()
                ));
            }
            return Ok(());
        }
        if install {
            servers.insert(NAME.into(), json!({"command": exe, "args": args}));
        } else if servers.remove(NAME).is_some() && servers.is_empty() {
            root.remove("mcpServers");
        }
        Ok(())
    })
}

fn codex_toml_change(t: &Target, install: bool) -> Result<Option<Change>, String> {
    let path = t.base.join(".codex").join("config.toml");
    let before = read(&path)?;
    let text = before.clone().unwrap_or_default();
    let mut kept = String::new();
    let (mut inside, mut found) = (false, false);
    for line in text.split_inclusive('\n') {
        match line.trim() {
            TOML_BEGIN if !inside => (inside, found) = (true, true),
            TOML_END if inside => inside = false,
            _ if !inside => kept.push_str(line),
            _ => {}
        }
    }
    if inside {
        return Err(format!(
            "{}: the managed block is not terminated: not modified",
            path.display()
        ));
    }
    if install {
        let clash = kept.lines().any(|l| {
            !l.trim_start().starts_with('#') && l.contains("mcp_servers") && l.contains(NAME)
        });
        if clash {
            return Err(format!(
                "{}: an MCP server named {NAME} exists that this tool did not create",
                path.display()
            ));
        }
        let args = t
            .mcp_args()?
            .iter()
            .map(|a| format!("'{a}'"))
            .collect::<Vec<_>>()
            .join(", ");
        if !kept.is_empty() && !kept.ends_with('\n') {
            kept.push('\n');
        }
        kept.push_str(&format!(
            "{TOML_BEGIN}\n[mcp_servers.{NAME}]\ncommand = '{}'\nargs = [{args}]\n{TOML_END}\n",
            config_path(&t.exe)?
        ));
    } else if !found {
        return Ok(None);
    }
    let after = (!kept.is_empty()).then_some(kept);
    Ok((after != before).then_some(Change {
        path,
        before,
        after,
    }))
}

fn skill_changes(t: &Target, install: bool) -> Result<Vec<Change>, String> {
    let mut out = Vec::new();
    for (name, source) in SKILLS {
        let path = t.skills_dir().join(name).join("SKILL.md");
        let before = read(&path)?;
        let ours = before.as_deref().is_some_and(|b| b.contains(SKILL_MARKER));
        if before.is_some() && !ours {
            if install {
                return Err(format!(
                    "{}: a skill with this name exists that this tool did not create",
                    path.display()
                ));
            }
            continue;
        }
        let after = install.then(|| rendered_skill(source));
        if after != before {
            out.push(Change {
                path,
                before,
                after,
            });
        }
    }
    Ok(out)
}

pub fn plan(t: &Target, install: bool) -> Result<Plan, String> {
    let mut plan = Plan::default();
    plan.changes.extend(hooks_change(t, install)?);
    match (t.client, t.scope) {
        (ClientKind::ClaudeCode, Scope::Project) => {
            plan.changes.extend(claude_mcp_change(t, install)?);
        }
        // user-scope MCP servers live in the client's own state file, which is left alone
        (ClientKind::ClaudeCode, Scope::User) => plan.manual.push(if install {
            let args = t
                .mcp_args()?
                .iter()
                .map(|a| word(a))
                .collect::<Vec<_>>()
                .join(" ");
            format!(
                "claude mcp add --scope user {NAME} -- {} {args}",
                word(&config_path(&t.exe)?)
            )
        } else {
            format!("claude mcp remove --scope user {NAME}")
        }),
        (ClientKind::Codex, _) => plan.changes.extend(codex_toml_change(t, install)?),
    }
    plan.changes.extend(skill_changes(t, install)?);
    if install {
        plan.manual.push(match t.client {
            ClientKind::ClaudeCode => "Start Claude Code in the project and approve the workspace and the kaiwen-memory MCP server when asked.".into(),
            ClientKind::Codex => "Trust the project in Codex, then review and trust the new hooks (/hooks). Untrusted hooks do not run.".into(),
        });
    }
    Ok(plan)
}

fn put(path: &Path, content: Option<&str>) -> Result<(), String> {
    let r = match content {
        Some(c) => write_atomic(path, c.as_bytes()),
        None => std::fs::remove_file(path),
    };
    r.map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Apply all changes or none. Backups of replaced files stay in `backup_dir`; the returned list
/// names them.
pub fn apply(changes: &[Change], backup_dir: &Path) -> Result<Vec<PathBuf>, String> {
    for c in changes {
        if read(&c.path)? != c.before {
            return Err(format!(
                "{} changed since the plan was made: run again",
                c.path.display()
            ));
        }
    }
    let mut backups = Vec::new();
    let stamp = unique_id();
    for (i, c) in changes.iter().enumerate() {
        if let Some(before) = &c.before {
            let name = c
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file");
            let backup = backup_dir.join(format!("{stamp}-{i}-{name}.bak"));
            write_atomic(&backup, before.as_bytes())
                .map_err(|e| format!("cannot back up {}: {e}", c.path.display()))?;
            backups.push(backup);
        }
    }
    for (i, c) in changes.iter().enumerate() {
        if let Err(e) = put(&c.path, c.after.as_deref()) {
            let failed: Vec<String> = changes[..i]
                .iter()
                .filter(|done| put(&done.path, done.before.as_deref()).is_err())
                .map(|done| done.path.display().to_string())
                .collect();
            return Err(if failed.is_empty() {
                format!("{e}; all earlier changes were rolled back")
            } else {
                format!(
                    "{e}; rollback FAILED for {} (backups are in {})",
                    failed.join(", "),
                    backup_dir.display()
                )
            });
        }
    }
    Ok(backups)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Ok,
    Missing,
    Drifted,
}

/// Compare what is installed with what this build would install: a file the installer would still
/// change is drifted if it carries our entries and missing if it does not.
pub fn verify(t: &Target) -> Result<Vec<(String, Check)>, String> {
    let wanted = plan(t, true)?;
    let present = plan(t, false)?;
    let mut paths: Vec<PathBuf> = vec![t.hooks_file()];
    match (t.client, t.scope) {
        (ClientKind::ClaudeCode, Scope::Project) => paths.push(t.base.join(".mcp.json")),
        (ClientKind::ClaudeCode, Scope::User) => {}
        (ClientKind::Codex, _) => paths.push(t.base.join(".codex").join("config.toml")),
    }
    paths.extend(
        SKILLS
            .iter()
            .map(|(n, _)| t.skills_dir().join(n).join("SKILL.md")),
    );
    Ok(paths
        .into_iter()
        .map(|p| {
            let installed = present.changes.iter().any(|c| c.path == p);
            let differs = wanted.changes.iter().any(|c| c.path == p);
            let state = match (installed, differs) {
                (false, _) => Check::Missing,
                (true, true) => Check::Drifted,
                (true, false) => Check::Ok,
            };
            (p.display().to_string(), state)
        })
        .collect())
}

fn require_empty(out: &Path) -> Result<(), String> {
    if std::fs::read_dir(out).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} is not empty", out.display()));
    }
    Ok(())
}

/// Hooks, MCP server and the canonical skills in the layout both plugin formats share.
fn plugin_files(t: &Target, root: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let command = t.hook_command()?;
    let hooks: Map<String, Value> = t
        .events()
        .iter()
        .map(|(e, timeout)| {
            let mut handler = json!({"type": "command", "command": command, "timeout": timeout});
            if t.client == ClientKind::Codex && cfg!(windows) {
                handler["commandWindows"] = json!(command);
            }
            (e.to_string(), json!([group(e, handler)]))
        })
        .collect();
    let mut files = vec![
        (
            root.join("hooks").join("hooks.json"),
            pretty(&json!({"hooks": hooks})),
        ),
        (
            root.join(".mcp.json"),
            pretty(
                &json!({"mcpServers": {NAME: {"command": config_path(&t.exe)?, "args": t.mcp_args()?}}}),
            ),
        ),
    ];
    for (name, source) in SKILLS {
        files.push((
            root.join("skills").join(name).join("SKILL.md"),
            rendered_skill(source),
        ));
    }
    Ok(files)
}

fn write_all(files: Vec<(PathBuf, String)>) -> Result<Vec<PathBuf>, String> {
    for (path, content) in &files {
        put(path, Some(content))?;
    }
    Ok(files.into_iter().map(|f| f.0).collect())
}

const DESCRIPTION: &str = "Local, versioned project memory (hooks, MCP server and skills).";

/// A local Claude Code plugin directory generated from the same sources.
pub fn claude_plugin(t: &Target, out: &Path) -> Result<Vec<PathBuf>, String> {
    require_empty(out)?;
    let mut files = plugin_files(t, out)?;
    files.push((
        out.join(".claude-plugin").join("plugin.json"),
        pretty(&json!({
            "name": NAME,
            "version": env!("CARGO_PKG_VERSION"),
            "description": DESCRIPTION,
        })),
    ));
    write_all(files)
}

pub const CODEX_MARKETPLACE: &str = "kaiwen-local";

/// A local Codex marketplace holding one plugin. Installing it, and trusting its hooks, stay the
/// user's actions in the client: nothing here touches the client's configuration.
pub fn codex_plugin(t: &Target, out: &Path) -> Result<Vec<PathBuf>, String> {
    require_empty(out)?;
    let root = out.join("plugins").join(NAME);
    let mut files = plugin_files(t, &root)?;
    files.push((
        root.join(".codex-plugin").join("plugin.json"),
        pretty(&json!({
            "name": NAME,
            "version": env!("CARGO_PKG_VERSION"),
            "description": DESCRIPTION,
            "skills": "./skills/",
            "mcpServers": "./.mcp.json",
            "hooks": "./hooks/hooks.json",
        })),
    ));
    files.push((
        out.join(".agents").join("plugins").join("marketplace.json"),
        pretty(&json!({
            "name": CODEX_MARKETPLACE,
            "interface": {"displayName": "Kaiwen Memory (local)"},
            "plugins": [{
                "name": NAME,
                "source": {"source": "local", "path": format!("./plugins/{NAME}")},
                "policy": {"installation": "AVAILABLE", "authentication": "ON_INSTALL"},
                "category": "Productivity",
            }],
        })),
    ));
    write_all(files)
}
