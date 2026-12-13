//! `connect`, `disconnect`, `integration`, `mcp-serve` and `agent-hook`. Administration uses the
//! owner token through the daemon API; the running integration uses only the client's own
//! restricted, expiring token.

use crate::args::{UsageError, parse};
use crate::{Ctx, R, err1, fail, spec};
use memory_agent::install::{self, Change, Scope, Target};
use memory_agent::{
    Api, ClientKind, Layout, Profile, Root, consent, hooks, journal, mcp, resolve_root, spool,
};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEFAULT_TOKEN_DAYS: u64 = 90;

fn daemon_alive(data_dir: &Path) -> bool {
    memory_storage::lock_is_held(&memory_storage::VaultPaths::new(data_dir))
}

fn api(ctx: &Ctx, client: ClientKind, timeout: Duration) -> Api {
    Api {
        layout: Layout::new(&ctx.dir, client),
        timeout,
        daemon_alive,
    }
}

fn client_kind(name: Option<&String>, usage: &str) -> Result<ClientKind, UsageError> {
    name.and_then(|n| ClientKind::parse(n))
        .ok_or_else(|| UsageError(usage.into()))
}

fn home(explicit: Option<&str>) -> R<PathBuf> {
    match explicit
        .map(str::to_string)
        .or_else(|| std::env::var("USERPROFILE").ok())
        .or_else(|| std::env::var("HOME").ok())
    {
        Some(h) => Ok(PathBuf::from(h)),
        None => fail("cannot find the home directory: pass --home"),
    }
}

fn existing_dir(p: &str) -> R<PathBuf> {
    let full = std::fs::canonicalize(p).map_err(|e| err1(format!("{p}: {e}")))?;
    if !full.is_dir() {
        return fail(format!("{p} is not a directory"));
    }
    // drop the Windows verbatim prefix so stored and written paths stay readable
    let s = full.to_string_lossy();
    Ok(PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)))
}

fn target(ctx: &Ctx, client: ClientKind, scope: Scope, base: PathBuf) -> R<Target> {
    Ok(Target {
        client,
        scope,
        base,
        exe: std::env::current_exe().map_err(err1)?,
        data_dir: std::path::absolute(&ctx.dir).map_err(err1)?,
    })
}

fn describe(changes: &[Change]) -> Vec<Value> {
    changes
        .iter()
        .map(|c| {
            let action = match (&c.before, &c.after) {
                (None, _) => "create",
                (_, None) => "delete",
                _ => "modify",
            };
            json!({"path": c.path, "action": action, "after": c.after})
        })
        .collect()
}

fn print_plan(ctx: &Ctx, v: &Value) {
    ctx.print(v, || {
        let mut s = String::new();
        for c in v["changes"].as_array().into_iter().flatten() {
            s.push_str(&format!(
                "{} {}\n",
                c["action"].as_str().unwrap_or(""),
                c["path"].as_str().unwrap_or("")
            ));
            if v["dry_run"] == json!(true)
                && let Some(a) = c["after"].as_str()
            {
                for line in a.lines() {
                    s.push_str(&format!("    {line}\n"));
                }
            }
        }
        for m in v["manual"].as_array().into_iter().flatten() {
            s.push_str(&format!("TO DO BY YOU: {}\n", m.as_str().unwrap_or("")));
        }
        if v["dry_run"] == json!(true) {
            s.push_str("Dry run: nothing was changed.");
        }
        s
    });
}

fn load_profile_optional(layout: &Layout) -> R<Option<Profile>> {
    if !layout.profile().exists() {
        return Ok(None);
    }
    layout.load_profile().map(Some).map_err(err1)
}

pub fn cmd_connect(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "connect claude-code|codex --workspace W --project-dir DIR [--project P] [--scope project|user] [--trust external|trusted] [--share-new LABEL] [--token-days N] [--home DIR] [--plugin] [--experimental-transcripts] [--transcript-root DIR] [--capture-tool-content TOOL]... [--dry-run]";
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("project", true),
            ("project-dir", true),
            ("scope", true),
            ("trust", true),
            ("share-new", true),
            ("token-days", true),
            ("home", true),
            ("plugin", false),
            ("experimental-transcripts", false),
            ("transcript-root", true),
            ("capture-tool-content", true),
            ("dry-run", false),
        ]),
    )?;
    let client = client_kind(p.positional.first(), U)?;
    let ws = crate::id_arg(p.require("workspace")?, "--workspace")?.to_string();
    let project = match p.get("project") {
        Some(v) => Some(crate::id_arg(v, "--project")?.to_string()),
        None => None,
    };
    let dir = existing_dir(p.require("project-dir")?)?;
    let scope = match p.get("scope").unwrap_or("project") {
        "project" => Scope::Project,
        "user" => Scope::User,
        _ => return Err(UsageError(U.into()).into()),
    };
    // fail closed: without an explicit choice the provider is merely external
    let trust = p.get("trust").unwrap_or("external");
    if !matches!(trust, "external" | "trusted") {
        return Err(UsageError(U.into()).into());
    }
    let days: u64 = match p.get("token-days") {
        Some(v) => v.parse().map_err(|_| UsageError(U.into()))?,
        None => DEFAULT_TOKEN_DAYS,
    };
    if !(1..=365).contains(&days) {
        return fail("--token-days must be 1-365");
    }
    let base = match scope {
        Scope::Project => dir.clone(),
        Scope::User => home(p.get("home"))?,
    };
    let t = target(ctx, client, scope, base)?;
    // with a plugin the client loads hooks, MCP server and skills itself: register the credential
    // and the directory only, so nothing is installed twice
    let plan = if p.flag("plugin") {
        install::Plan {
            manual: vec!["Install the plugin made by `integration package` in the client, then review and trust its hooks.".into()],
            ..install::Plan::default()
        }
    } else {
        install::plan(&t, true).map_err(err1)?
    };
    let layout = Layout::new(&ctx.dir, client);
    let dry = p.flag("dry-run");
    // reading transcripts is authorized per directory and only by saying so
    let transcript_root = if p.flag("experimental-transcripts") {
        Some(match p.get("transcript-root") {
            Some(d) => existing_dir(d)?,
            None => {
                let h = home(p.get("home"))?;
                match client {
                    ClientKind::ClaudeCode => h.join(".claude").join("projects"),
                    ClientKind::Codex => h.join(".codex").join("sessions"),
                }
            }
        })
    } else {
        None
    };
    let report = json!({
        "dry_run": dry,
        "client": client.as_str(),
        "changes": describe(&plan.changes),
        "manual": plan.manual,
        "transcripts": transcript_root,
        "memory": {
            "principal": "a new agent principal with read and write only (no verify, no admin)",
            "token_expires_in_days": days,
            "sharing_provider": client.provider(),
            "provider_level": trust,
            "new_record_label": p.get("share-new").unwrap_or("local_only"),
        },
    });
    if dry {
        print_plan(ctx, &report);
        return Ok(());
    }

    let mut profile = load_profile_optional(&layout)?;
    let principal_id = match &profile {
        Some(existing) => existing.principal_id.clone(),
        None => {
            let created = ctx.api(
                "POST",
                "/v1/principals",
                Some(json!({"name": format!("{}-integration", client.as_str()), "kind": "agent"})),
                None,
            )?;
            let id = crate::s(&created["principal"]["id"]).to_string();
            let token = crate::s(&created["token"]);
            let path = layout.token();
            memory_agent::write_atomic(&path, token.as_bytes()).map_err(err1)?;
            memory_storage::acl::protect(&path, false).map_err(err1)?;
            id
        }
    };
    ctx.api(
        "POST",
        &format!("/v1/principals/{principal_id}/expiry"),
        Some(json!({"expires_in_seconds": days * 86_400})),
        None,
    )?;
    let w = format!("/v1/workspaces/{ws}");
    ctx.api(
        "PUT",
        &format!("{w}/grants/{principal_id}"),
        Some(json!({"read": true, "write": true, "verify": false, "admin": false})),
        None,
    )?;
    ctx.api(
        "PUT",
        &format!("{w}/sharing/providers"),
        Some(json!({"name": client.provider(), "level": trust})),
        None,
    )?;
    ctx.api(
        "PUT",
        &format!("{w}/sharing/bindings"),
        Some(json!({"principal_id": principal_id, "destination": client.provider()})),
        None,
    )?;
    if let Some(label) = p.get("share-new") {
        ctx.api(
            "PUT",
            &format!("{w}/sharing/defaults"),
            Some(json!({"principal_id": principal_id, "privacy": label})),
            None,
        )?;
    }

    let root = Root {
        dir: dir.clone(),
        workspace_id: ws,
        project_id: project,
        transcripts_since: transcript_root
            .is_some()
            .then(|| memory_core::time::rfc3339_from_us(memory_core::time::now_us())),
    };
    let profile = match profile.take() {
        Some(mut existing) => {
            existing.roots.retain(|r| r.dir != root.dir);
            existing.roots.push(root);
            existing
        }
        None => Profile {
            principal_id,
            roots: vec![root],
            capture_prompts: true,
            capture_assistant: true,
            capture_tools: true,
            tool_content: Vec::new(),
            external_tools: Vec::new(),
            context_budget_tokens: 800,
            transcript_root: None,
        },
    };
    let mut profile = profile;
    if transcript_root.is_some() {
        profile.transcript_root = transcript_root;
    }
    // exactly what this command names: leaving the option out turns content capture off again
    profile.tool_content = p.all("capture-tool-content");
    let text = serde_json::to_string_pretty(&profile).map_err(err1)?;
    memory_agent::write_atomic(&layout.profile(), text.as_bytes()).map_err(err1)?;
    let backups = install::apply(&plan.changes, &ctx.dir.join("integrations").join("backups"))
        .map_err(err1)?;
    let mut report = report;
    report["backups"] = json!(backups);
    print_plan(ctx, &report);
    Ok(())
}

pub fn cmd_disconnect(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "disconnect claude-code|codex --project-dir DIR [--scope project|user] [--home DIR] [--dry-run]";
    let p = parse(
        a,
        &spec(&[
            ("project-dir", true),
            ("scope", true),
            ("home", true),
            ("dry-run", false),
        ]),
    )?;
    let client = client_kind(p.positional.first(), U)?;
    let dir = existing_dir(p.require("project-dir")?)?;
    let scope = match p.get("scope").unwrap_or("project") {
        "project" => Scope::Project,
        "user" => Scope::User,
        _ => return Err(UsageError(U.into()).into()),
    };
    let base = match scope {
        Scope::Project => dir.clone(),
        Scope::User => home(p.get("home"))?,
    };
    let t = target(ctx, client, scope, base)?;
    let mut plan = install::plan(&t, false).map_err(err1)?;
    // user-scope configuration is shared: it stays while other directories are still connected
    if scope == Scope::User
        && load_profile_optional(&Layout::new(&ctx.dir, client))?
            .is_some_and(|p| p.roots.iter().any(|r| r.dir != dir))
    {
        plan = install::Plan::default();
    }
    let dry = p.flag("dry-run");
    let mut report =
        json!({"dry_run": dry, "changes": describe(&plan.changes), "manual": plan.manual});
    if dry {
        print_plan(ctx, &report);
        return Ok(());
    }
    install::apply(&plan.changes, &ctx.dir.join("integrations").join("backups")).map_err(err1)?;
    let layout = Layout::new(&ctx.dir, client);
    if let Some(mut profile) = load_profile_optional(&layout)? {
        profile.roots.retain(|r| r.dir != dir);
        if profile.roots.is_empty() {
            // the last directory: end the credential; memory records are never touched
            ctx.api(
                "POST",
                &format!("/v1/principals/{}/revoke", profile.principal_id),
                Some(json!({})),
                None,
            )?;
            std::fs::remove_file(layout.token()).map_err(err1)?;
            std::fs::remove_file(layout.profile()).map_err(err1)?;
            report["credential"] = json!("revoked");
        } else {
            let text = serde_json::to_string_pretty(&profile).map_err(err1)?;
            memory_agent::write_atomic(&layout.profile(), text.as_bytes()).map_err(err1)?;
        }
    }
    print_plan(ctx, &report);
    Ok(())
}

pub fn cmd_integration(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "integration doctor claude-code|codex [--home DIR] [--scope project|user] | integration package claude-code|codex --out DIR | integration rotate claude-code|codex [--token-days N]";
    let p = parse(
        a,
        &spec(&[
            ("home", true),
            ("scope", true),
            ("out", true),
            ("token-days", true),
        ]),
    )?;
    let action = p.positional.first().cloned().unwrap_or_default();
    let client = client_kind(p.positional.get(1), U)?;
    match action.as_str() {
        "package" => {
            let out = std::path::absolute(p.require("out")?).map_err(err1)?;
            let t = target(ctx, client, Scope::Project, out.clone())?;
            let files = match client {
                ClientKind::ClaudeCode => install::claude_plugin(&t, &out),
                ClientKind::Codex => install::codex_plugin(&t, &out),
            }
            .map_err(err1)?;
            ctx.print(&json!({"files": files}), || {
                format!("Wrote a local plugin to {}", out.display())
            });
        }
        "rotate" => {
            let layout = Layout::new(&ctx.dir, client);
            let profile = layout.load_profile().map_err(err1)?;
            let days: u64 = match p.get("token-days") {
                Some(v) => v.parse().map_err(|_| UsageError(U.into()))?,
                None => DEFAULT_TOKEN_DAYS,
            };
            let id = &profile.principal_id;
            let r = ctx.api(
                "POST",
                &format!("/v1/principals/{id}/rotate-token"),
                Some(json!({})),
                None,
            )?;
            memory_agent::write_atomic(&layout.token(), crate::s(&r["token"]).as_bytes())
                .map_err(err1)?;
            memory_storage::acl::protect(&layout.token(), false).map_err(err1)?;
            ctx.api(
                "POST",
                &format!("/v1/principals/{id}/expiry"),
                Some(json!({"expires_in_seconds": days * 86_400})),
                None,
            )?;
            ctx.print(
                &json!({"principal_id": id, "expires_in_days": days}),
                || format!("Rotated the credential; it expires in {days} days"),
            );
        }
        "doctor" => doctor(ctx, client, p.get("scope"), p.get("home"))?,
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

fn doctor(ctx: &Ctx, client: ClientKind, scope: Option<&str>, home_dir: Option<&str>) -> R {
    let layout = Layout::new(&ctx.dir, client);
    let mut checks: Vec<Value> = Vec::new();
    let mut add = |name: &str, status: &str, detail: String| {
        checks.push(json!({"check": name, "status": status, "detail": detail}));
    };
    let alive = daemon_alive(&ctx.dir);
    add(
        "daemon",
        if alive { "ok" } else { "failed" },
        if alive { "running" } else { "not running" }.into(),
    );
    match layout.load_profile() {
        Err(e) => add("profile", "failed", e),
        Ok(profile) => {
            add(
                "profile",
                "ok",
                format!("{} directories", profile.roots.len()),
            );
            let a = api(ctx, client, Duration::from_secs(5));
            match a.call("GET", "/v1/me", None, None) {
                Ok(_) => add("credential", "ok", "accepted by the daemon".into()),
                Err(e) => add("credential", "failed", e.code().into()),
            }
            for root in &profile.roots {
                let base = match scope {
                    Some("user") => home(home_dir)?,
                    _ => root.dir.clone(),
                };
                let s = if scope == Some("user") {
                    Scope::User
                } else {
                    Scope::Project
                };
                let t = target(ctx, client, s, base)?;
                match install::verify(&t) {
                    Err(e) => add("configuration", "failed", e),
                    Ok(files) => {
                        for (path, state) in files {
                            let status = match state {
                                install::Check::Ok => "ok",
                                install::Check::Missing => "failed",
                                install::Check::Drifted => "degraded",
                            };
                            add("configuration", status, format!("{path}: {state:?}"));
                        }
                    }
                }
            }
        }
    }
    let waiting = spool::len(&layout.spool());
    add(
        "spool",
        if waiting == 0 { "ok" } else { "degraded" },
        format!("{waiting} events not yet accepted"),
    );
    add(
        "client runtime",
        "unverified",
        "whether the client runs the hooks and delivers context cannot be checked from here".into(),
    );
    let report = json!({"client": client.as_str(), "checks": checks});
    ctx.print(&report, || {
        report["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                format!(
                    "{:<10} {:<14} {}",
                    c["status"].as_str().unwrap_or(""),
                    c["check"].as_str().unwrap_or(""),
                    c["detail"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(())
}

/// Always succeeds towards the client: a memory problem must not block the user's work.
pub fn cmd_hook(ctx: &Ctx, a: &[String]) -> R {
    let Some(client) = a.first().and_then(|n| ClientKind::parse(n)) else {
        return Err(UsageError("agent-hook claude-code|codex".into()).into());
    };
    let a_ = api(ctx, client, Duration::from_millis(1500));
    let profile = match a_.layout.load_profile() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("kaiwen-memory: {e}");
            return Ok(());
        }
    };
    let mut input = Vec::new();
    if std::io::stdin()
        .take(hooks::MAX_STDIN_BYTES)
        .read_to_end(&mut input)
        .is_err()
    {
        return Ok(());
    }
    let r = hooks::run(&a_, &profile, &input);
    for n in &r.notes {
        eprintln!("kaiwen-memory: {n}");
    }
    if let Some(out) = &r.stdout {
        let mut stdout = std::io::stdout();
        if writeln!(stdout, "{out}")
            .and_then(|_| stdout.flush())
            .is_ok()
        {
            for (ws, id) in &r.dispatched {
                hooks::report_dispatched(&a_, ws, id);
            }
        }
    }
    Ok(())
}

/// What the local adapters know about a session's client conversation, plus what the owner named.
pub fn conversations_for(ctx: &Ctx, session_id: &str, named: Option<&str>) -> Vec<String> {
    let mut all: Vec<String> = named
        .into_iter()
        .flat_map(|v| v.split(','))
        .filter(|x| !x.is_empty())
        .map(str::to_string)
        .collect();
    for client in [ClientKind::ClaudeCode, ClientKind::Codex] {
        all.extend(consent::conversations_of(
            &Layout::new(&ctx.dir, client),
            session_id,
        ));
    }
    all.sort();
    all.dedup();
    all
}

/// After a redaction or purge: no adapter journal keeps the digest of a request whose content may
/// be what was redacted. Finished operations lose theirs at once (they are not repeated); one in
/// doubt only if the vault says its own digest went, since without one it cannot be repeated.
pub fn scrub_journals(ctx: &Ctx, ws: &str) -> R {
    for client in [ClientKind::ClaudeCode, ClientKind::Codex] {
        let layout = Layout::new(&ctx.dir, client);
        if !layout.profile().exists() {
            continue;
        }
        // asked before the journal is locked, so that MCP writes do not wait for these requests
        let (entries, _) = journal::inspect(&layout).map_err(err1)?;
        let redacted: Vec<String> = (entries.iter())
            .filter(|o| o.workspace_id == ws && o.state == journal::State::Pending)
            .filter_map(|o| journal::recorded(&layout, &o.operation, Some(ws)).ok())
            .filter(|e| {
                ctx.api("GET", &operation_path(e, client), None, None)
                    .is_ok_and(|v| v["redacted"] == json!(true))
            })
            .map(|e| e.id)
            .collect();
        journal::scrub(&layout, ws, |e| {
            e.state != journal::State::Pending || redacted.contains(&e.id)
        })
        .map_err(|e| {
            err1(format!(
                "redacted, but an operation journal could not be cleaned: {e}"
            ))
        })?;
    }
    Ok(())
}

/// After a purge: the client conversation can never be allowed again and its queued events go.
pub fn block_purged(ctx: &Ctx, session_id: &str) -> R {
    for client in [ClientKind::ClaudeCode, ClientKind::Codex] {
        let layout = Layout::new(&ctx.dir, client);
        if let Err(e) = consent::block_session(&layout, session_id) {
            return fail(format!(
                "purged, but the conversation could not be blocked: {e}"
            ));
        }
        spool::discard_unauthorized(&api(ctx, client, Duration::from_secs(2)));
    }
    Ok(())
}

/// The path of one recorded operation in the owner's API.
fn operation_path(e: &journal::Entry, client: ClientKind) -> String {
    format!(
        "/v1/workspaces/{}/operations/{}?principal_id={}&client={}&conversation={}",
        e.workspace_id,
        e.id,
        e.principal_id,
        client.as_str(),
        e.conversation
    )
}

/// Whether the authorization an operation was started under is still this machine's current one.
fn locally_current(layout: &Layout, conversation: &str, generation: &str) -> bool {
    consent::current(layout, conversation).is_some_and(|c| c.generation == generation && c.capture)
}

/// The original tool arguments, from a file or standard input: never from the command line, which
/// shells keep in their history.
fn read_request(from: Option<&str>) -> R<serde_json::Map<String, Value>> {
    let mut text = Vec::new();
    if let Some(from) = from {
        std::fs::File::open(from)
            .map_err(|e| err1(format!("{from}: {e}")))?
            .take(mcp::MAX_LINE_BYTES)
            .read_to_end(&mut text)
            .map_err(err1)?;
    } else {
        std::io::stdin()
            .take(mcp::MAX_LINE_BYTES)
            .read_to_end(&mut text)
            .map_err(err1)?;
    }
    // PowerShell may put a byte order mark in front
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
    serde_json::from_slice(text)
        .map_err(|_| err1("the request must be the JSON object of the original tool arguments"))
}

/// `--file F` or `--stdin` (`None`), exactly one.
fn source<'a>(p: &'a crate::args::Parsed, usage: &str) -> Result<Option<&'a str>, UsageError> {
    match (p.get("file"), p.flag("stdin")) {
        (Some(f), false) => Ok(Some(f)),
        (None, true) => Ok(None),
        _ => Err(UsageError(usage.into())),
    }
}

/// Repeat the request of a recorded operation under its recorded identity. The owner's credential
/// opens it; the write itself is the agent's, with the agent's credential and permissions, and is
/// checked like its first attempt.
fn recover(
    ctx: &Ctx,
    client: ClientKind,
    which: &str,
    workspace: Option<&str>,
    from: Option<&str>,
) -> R {
    let layout = Layout::new(&ctx.dir, client);
    let entry = journal::recorded(&layout, which, workspace).map_err(err1)?;
    let profile = layout.load_profile().map_err(err1)?;
    if entry.principal_id != profile.principal_id {
        return fail("that operation belongs to an earlier connection of this client");
    }
    let status = ctx.api("GET", &operation_path(&entry, client), None, None)?;
    if status["current_generation"] != json!(entry.generation)
        || !locally_current(&layout, &entry.conversation, &entry.generation)
    {
        return fail(
            "the authorization this operation was started under has ended: it cannot be repeated. If the write is still wanted, it is a new one",
        );
    }
    let session = ctx.api(
        "GET",
        &format!(
            "/v1/workspaces/{}/sessions/{}",
            entry.workspace_id, entry.session_id
        ),
        None,
        None,
    )?;
    let Some(root) = profile.roots.iter().find(|r| {
        r.workspace_id == entry.workspace_id
            && r.project_id.as_deref() == session["project_id"].as_str()
    }) else {
        return fail("the directory of that conversation is not connected any more");
    };
    let args = read_request(from)?;
    let before = status["recorded"] == json!(true);
    match mcp::recover(
        api(ctx, client, Duration::from_secs(15)),
        root.clone(),
        &entry,
        &args,
    ) {
        Ok(v) => {
            ctx.print(
                &json!({"operation": entry.id, "tool": entry.tool, "already_recorded": before, "result": v}),
                || {
                    let now = match entry.tool.as_str() {
                        "memory_batch" => "accepted now; it is committed when it is processed",
                        _ => "committed now",
                    };
                    format!(
                        "{}: {} ({})",
                        &entry.id[..12],
                        if before {
                            "had been recorded; nothing was written again"
                        } else {
                            now
                        },
                        entry.tool
                    )
                },
            );
            Ok(())
        }
        Err(e) => fail(format!("{}: {}", e.code(), e.message())),
    }
}

/// The owner decides which client sessions are captured. Looking at it needs no daemon; a decision
/// is recorded by the vault, as the owner, before it counts here.
pub fn cmd_consent(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "consent list claude-code|codex | consent allow claude-code|codex SESSION [--read-only|--capture-only] | consent revoke claude-code|codex SESSION | consent operations claude-code|codex [OPERATION] [--pending] [--workspace W] | consent recover claude-code|codex OPERATION [--workspace W] (--file F | --stdin)";
    let p = parse(
        a,
        &spec(&[
            ("read-only", false),
            ("capture-only", false),
            ("pending", false),
            ("file", true),
            ("stdin", false),
            ("workspace", true),
        ]),
    )?;
    let action = p.positional.first().cloned().unwrap_or_default();
    let client = client_kind(p.positional.get(1), U)?;
    let layout = Layout::new(&ctx.dir, client);
    let which = p.positional.get(2);
    match (action.as_str(), which) {
        ("list", None) => {
            let (pending, allowed) = (consent::pending(&layout), consent::allowed(&layout));
            let unconfirmed = consent::unconfirmed(&layout);
            ctx.print(
                &json!({"pending": pending, "authorized": allowed, "revocation_unconfirmed": unconfirmed}),
                || {
                    let line = |state: &str, e: &consent::Entry| {
                        format!(
                            "{state}  {}  session {}  first seen {}",
                            &e.code[..12],
                            e.native_session,
                            e.first_seen
                        )
                    };
                    let mut out: Vec<String> =
                        pending.iter().map(|e| line("pending   ", e)).collect();
                    out.extend(allowed.iter().map(|e| line("authorized", e)));
                    out.extend(
                        (unconfirmed.iter())
                            .map(|e| line("revoked here only: repeat `consent revoke`", e)),
                    );
                    out.join("\n")
                },
            );
        }
        ("operations", None) => {
            let (mut ops, usage) = match journal::inspect(&layout) {
                Ok(o) => o,
                Err(e) => return fail(format!("the operation journal is not readable: {e}")),
            };
            if p.flag("pending") {
                ops.retain(|o| o.state == journal::State::Pending);
            }
            let authorized = |o: &journal::InspectView| match locally_current(
                &layout,
                &o.conversation,
                &o.generation,
            ) {
                true => "current",
                false => "ended",
            };
            let items: Vec<Value> = (ops.iter())
                .map(|o| {
                    let mut v = json!(o);
                    v["authorization"] = json!(authorized(o));
                    v
                })
                .collect();
            ctx.print(&json!({"operations": items, "usage": usage}), || {
                let mut out: Vec<String> = (ops.iter())
                    .map(|o| {
                        format!(
                            "{:<8} {}  {}  authorization {}  session {}",
                            format!("{:?}", o.state).to_lowercase(),
                            &o.operation[..o.operation.len().min(12)],
                            o.tool,
                            authorized(o),
                            o.session_id
                        )
                    })
                    .collect();
                out.push(format!(
                    "{} of {} operations, {} of {} retired ids",
                    usage.entries, usage.max_entries, usage.tombstones, usage.max_tombstones
                ));
                out.join("\n")
            });
        }
        ("operations", Some(which)) => {
            let e = journal::recorded(&layout, which, p.get("workspace")).map_err(err1)?;
            let vault = ctx.api("GET", &operation_path(&e, client), None, None)?;
            let current = vault["current_generation"] == json!(e.generation)
                && locally_current(&layout, &e.conversation, &e.generation);
            let v = json!({
                "operation": e.id, "tool": e.tool, "workspace_id": e.workspace_id,
                "session_id": e.session_id, "state": e.state,
                "authorization": if current { "current" } else { "ended" },
                "vault": vault,
            });
            ctx.print(&v, || {
                format!(
                    "{}  {}\nvault: {}\nauthorization: {}",
                    &e.id[..12],
                    e.tool,
                    v["vault"]["state"]
                        .as_str()
                        .unwrap_or("nothing was written under this operation"),
                    match current {
                        true => "current: the same request can be repeated with `consent recover`",
                        false => "ended: it cannot be repeated",
                    }
                )
            });
        }
        ("recover", Some(which)) => {
            recover(ctx, client, which, p.get("workspace"), source(&p, U)?)?
        }
        ("allow" | "revoke", Some(which)) => {
            let principal =
                || -> Result<String, String> { Ok(layout.load_profile()?.principal_id) };
            let vault = |e: &consent::Entry, path: &str, body: Value| -> Result<Value, String> {
                ctx.api(
                    "POST",
                    &format!("/v1/workspaces/{}/{path}", e.workspace_id),
                    Some(body),
                    None,
                )
                .map_err(|e| e.message)
            };
            let done = if action == "allow" {
                let (read_only, capture_only) = (p.flag("read-only"), p.flag("capture-only"));
                if read_only && capture_only {
                    return fail(U);
                }
                consent::allow_as(&layout, which, !read_only, !capture_only, |e| {
                    let body = json!({"principal_id": principal()?, "client": client.as_str(),
                        "conversation": e.code, "capture": e.capture, "read": e.read});
                    vault(e, "consents", body)?["generation"]
                        .as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "the daemon returned no generation".into())
                })
            } else {
                consent::revoke_as(&layout, which, |e| {
                    let body = json!({"principal_id": principal()?, "client": client.as_str(),
                        "conversation": e.code});
                    vault(e, "consents/revoke", body).map(drop)
                })
            };
            if action == "revoke" {
                // in any case: the local authorization is gone
                spool::discard_unauthorized(&api(ctx, client, Duration::from_secs(2)));
            }
            let entry = match done {
                Ok(e) => e,
                Err(e) => return fail(&e),
            };
            ctx.print(&json!({"action": action, "session": entry}), || {
                format!("{action}: session {}", entry.native_session)
            });
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

pub fn cmd_mcp(ctx: &Ctx, a: &[String]) -> R {
    let Some(client) = a.first().and_then(|n| ClientKind::parse(n)) else {
        return Err(UsageError("mcp-serve claude-code|codex".into()).into());
    };
    let a_ = api(ctx, client, Duration::from_secs(15));
    let profile = a_.layout.load_profile().map_err(err1)?;
    let cwd = std::env::var_os("CLAUDE_PROJECT_DIR")
        .map(PathBuf::from)
        .map_or_else(std::env::current_dir, Ok)
        .map_err(err1)?;
    let Some(root) = resolve_root(&profile, &cwd) else {
        return fail("this directory is not connected to Kaiwen Memory");
    };
    let server = mcp::Server::new(a_, root.clone(), profile.principal_id.clone());
    mcp::serve(
        server,
        std::io::BufReader::new(std::io::stdin()),
        std::io::stdout(),
    )
    .map_err(err1)
}
