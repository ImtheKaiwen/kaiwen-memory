//! CLI commands of the M3 features. Thin clients of the daemon API: no business rules here.
//! Structured input (events, checkpoints) is read from a JSON file or standard input, so content
//! never has to appear on a command line.

use crate::args::{Parsed, UsageError, parse};
use crate::{CliError, Ctx, R, err1, fail, id_arg, lines, one_line, s, safe, spec, urlenc};
use serde_json::{Value, json};
use std::io::Read;

const MAX_INPUT: u64 = 8 * 1024 * 1024;

fn json_input(p: &Parsed) -> R<Value> {
    let bytes = match (p.get("file"), p.flag("stdin")) {
        (Some(f), false) => {
            let mut b = Vec::new();
            std::fs::File::open(f)
                .map_err(|e| err1(format!("cannot read {f}: {e}")))?
                .take(MAX_INPUT)
                .read_to_end(&mut b)
                .map_err(err1)?;
            b
        }
        (None, true) => {
            let mut b = Vec::new();
            std::io::stdin()
                .take(MAX_INPUT)
                .read_to_end(&mut b)
                .map_err(err1)?;
            b
        }
        _ => {
            return Err(UsageError("give exactly one of --file or --stdin (JSON)".into()).into());
        }
    };
    // editors on Windows may prepend a byte-order mark
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(bytes).or_else(|_| fail("the input is not valid UTF-8 JSON"))
}

/// `--workspace W` plus one identifier.
fn ws_and_id<'a>(p: &'a Parsed, what: &str) -> R<(&'a str, &'a str)> {
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let id = id_arg(&p.positional[1], what)?;
    Ok((ws, id))
}

fn sub<'a>(p: &'a Parsed, usage: &str) -> R<&'a str> {
    p.positional
        .first()
        .map(String::as_str)
        .ok_or_else(|| CliError::from(UsageError(usage.to_string())))
}

fn arity(p: &Parsed, n: usize, usage: &str) -> R {
    if p.positional.len() == n {
        Ok(())
    } else {
        Err(UsageError(usage.to_string()).into())
    }
}

fn query(p: &Parsed, pairs: &[(&str, &str)]) -> String {
    let q: Vec<String> = pairs
        .iter()
        .filter_map(|(flag, key)| p.get(flag).map(|v| format!("{key}={}", urlenc(v))))
        .collect();
    if q.is_empty() {
        String::new()
    } else {
        format!("?{}", q.join("&"))
    }
}

// ----------------------------------------------------------------------------- events

fn event_line(e: &Value) -> String {
    format!(
        "{}  {}  {}{}",
        s(&e["id"]),
        s(&e["state"]),
        s(&e["event_type"]),
        e["reason"]
            .as_str()
            .map(|r| format!("  ({})", one_line(r, 100)))
            .unwrap_or_default()
    )
}

pub fn cmd_candidate(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "candidate list|approve <id>|reject <id> --workspace W [--state S]";
    let p = parse(
        a,
        &spec(&[("workspace", true), ("state", true), ("limit", true)]),
    )?;
    let action = sub(&p, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let base = format!("/v1/workspaces/{ws}/candidates");
    let line = |k: &Value| {
        format!(
            "{}  {}  {}/{} {}{}{}",
            s(&k["id"]),
            s(&k["state"]),
            s(&k["generator"]),
            s(&k["rules_version"]),
            s(&k["rule"]),
            k["memory_id"]
                .as_str()
                .map(|m| format!("  memory {m}"))
                .unwrap_or_default(),
            k["text"]
                .as_str()
                .map(|t| format!("\n    not memory, waiting: {}", one_line(t, 200)))
                .unwrap_or_default(),
        )
    };
    match action {
        "list" => {
            arity(&p, 1, U)?;
            let mut query = Vec::new();
            for key in ["state", "limit"] {
                if let Some(v) = p.get(key) {
                    query.push(format!("{key}={}", id_arg(v, key)?));
                }
            }
            let path = match query.is_empty() {
                true => base,
                false => format!("{base}?{}", query.join("&")),
            };
            let r = ctx.api("GET", &path, None, None)?;
            ctx.print(&r, || lines(&r["items"], line));
        }
        "approve" | "reject" => {
            arity(&p, 2, U)?;
            let id = id_arg(&p.positional[1], "candidate id")?;
            let r = ctx.api(
                "POST",
                &format!("{base}/{id}"),
                Some(json!({"action": action})),
                None,
            )?;
            ctx.print(&r, || line(&r));
        }
        _ => return Err(UsageError(format!("usage: {U}")).into()),
    }
    Ok(())
}

pub fn cmd_event(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "event submit|status <id>|list|process|resolve <id> --workspace W";
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("file", true),
            ("stdin", false),
            ("state", true),
            ("limit", true),
            ("action", true),
        ]),
    )?;
    let action = sub(&p, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let base = format!("/v1/workspaces/{ws}/events");
    match action {
        "submit" => {
            arity(&p, 1, U)?;
            // accepts one event, an array of events, or {"events": [...]}
            let v = json_input(&p)?;
            let body = if v.get("events").is_some() {
                v
            } else if v.is_array() {
                json!({"events": v})
            } else {
                json!({"events": [v]})
            };
            // the per-event idempotency key makes a resubmission safe
            let r = ctx.api("POST", &base, Some(body), None)?;
            ctx.print(&r, || {
                lines(&r["events"], |e| {
                    format!(
                        "{}  {}{}",
                        s(&e["event_id"]),
                        s(&e["state"]),
                        if e["duplicate"] == true {
                            " [duplicate: already stored]"
                        } else {
                            " (durably stored, not yet processed)"
                        }
                    )
                })
            });
        }
        "list" => {
            arity(&p, 1, U)?;
            let qs = query(&p, &[("state", "state"), ("limit", "limit")]);
            let r = ctx.api("GET", &format!("{base}{qs}"), None, None)?;
            ctx.print(&r, || lines(&r["items"], event_line));
        }
        "status" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "event id")?;
            let r = ctx.api("GET", &format!("{base}/{id}"), None, None)?;
            ctx.print(&r, || event_line(&r));
        }
        "process" => {
            arity(&p, 1, U)?;
            let limit = p.num::<usize>("limit")?;
            let r = ctx.api(
                "POST",
                &format!("{base}/process"),
                Some(json!({"limit": limit})),
                None,
            )?;
            ctx.print(&r, || {
                format!(
                    "claimed {}, processed {}, committed {}, retried {}, quarantined {}",
                    r["claimed"], r["processed"], r["committed"], r["retried"], r["quarantined"]
                )
            });
        }
        "resolve" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "event id")?;
            let r = ctx.api(
                "POST",
                &format!("{base}/{id}/resolve"),
                Some(json!({"action": p.require("action")?})),
                None,
            )?;
            ctx.print(&r, || event_line(&r));
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

pub fn cmd_capture(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("workspace", true), ("session", true)]))?;
    let path = p.exactly(1, "one transcript file")?[0].clone();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let session = id_arg(p.require("session")?, "--session")?;
    let abs = std::path::absolute(&path).map_err(err1)?;
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/capture"),
        Some(json!({"session_id": session, "path": abs.to_string_lossy()})),
        None,
    )?;
    ctx.print(&r, || {
        format!(
            "accepted {}, duplicates {}, quarantined {}, skipped by policy {}; offset {}, unread bytes {}{}{}",
            r["accepted"],
            r["duplicates"],
            r["quarantined"],
            r["skipped_by_policy"],
            r["offset"],
            r["unread_bytes"],
            r["reset"]
                .as_str()
                .map(|x| format!("; file was {x}, restarted"))
                .unwrap_or_default(),
            if r["more"] == true { "; run again for more" } else { "" }
        )
    });
    Ok(())
}

// ----------------------------------------------------------------------------- sessions

fn session_line(x: &Value) -> String {
    format!(
        "{}  {}  epoch {}  revision {}  {}{}",
        s(&x["id"]),
        s(&x["state"]),
        x["epoch"],
        x["revision"],
        one_line(s(&x["client_type"]), 40),
        if x["checkpoint_recommended"] == true {
            "  [checkpoint recommended]"
        } else {
            ""
        }
    )
}

pub fn cmd_session(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "session create|list|get|resume|end|reset|purge <id> --workspace W [--conversation REF,..] [--dry-run | --confirm TOKEN]";
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("project", true),
            ("client-type", true),
            ("interrupted", false),
            ("dry-run", false),
            ("confirm", true),
            ("conversation", true),
            ("limit", true),
        ]),
    )?;
    let action = sub(&p, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let base = format!("/v1/workspaces/{ws}/sessions");
    let r = match action {
        "create" => {
            arity(&p, 1, U)?;
            let body = json!({
                "project_id": p.get("project"),
                "client_type": p.get("client-type").unwrap_or("cli"),
            });
            ctx.api("POST", &base, Some(body), None)?
        }
        "list" => {
            arity(&p, 1, U)?;
            let qs = query(&p, &[("limit", "limit")]);
            let r = ctx.api("GET", &format!("{base}{qs}"), None, None)?;
            ctx.print(&r, || lines(&r["items"], session_line));
            return Ok(());
        }
        "purge" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "session id")?;
            let mut body = purge_body(p.flag("dry-run"), p.get("confirm"))?;
            body["conversations"] = json!(crate::agent::conversations_for(
                ctx,
                id,
                p.get("conversation")
            ));
            let r = ctx.api("POST", &format!("{base}/{id}/purge"), Some(body), None)?;
            return report_redaction(ctx, ws, &r);
        }
        "get" | "resume" | "end" | "reset" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "session id")?;
            match action {
                "get" => ctx.api("GET", &format!("{base}/{id}"), None, None)?,
                "resume" => ctx.api("POST", &format!("{base}/{id}/resume"), None, None)?,
                "reset" => ctx.api("POST", &format!("{base}/{id}/reset-context"), None, None)?,
                _ => ctx.api(
                    "POST",
                    &format!("{base}/{id}/end"),
                    Some(json!({"interrupted": p.flag("interrupted")})),
                    None,
                )?,
            }
        }
        _ => return Err(UsageError(U.into()).into()),
    };
    ctx.print(&r, || session_line(&r));
    Ok(())
}

// ----------------------------------------------------------------------------- checkpoints

fn checkpoint_human(c: &Value) -> String {
    let list = |label: &str, v: &Value| {
        v.as_array()
            .into_iter()
            .flatten()
            .map(|x| format!("\n  {label}: {}", safe(s(x))))
            .collect::<String>()
    };
    format!(
        "{}  #{} ({}, {})\n  task: {}{}{}{}{}",
        s(&c["id"]),
        c["number"],
        s(&c["trigger"]),
        s(&c["created_at"]),
        safe(s(&c["task"])),
        list("done", &c["completed"]),
        list("remaining", &c["remaining"]),
        list("blocker", &c["blockers"]),
        c["next_action"]
            .as_str()
            .map(|n| format!("\n  next: {}", safe(n)))
            .unwrap_or_default()
    )
}

pub fn cmd_checkpoint(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "checkpoint create|get <id>|list --workspace W";
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("session", true),
            ("project", true),
            ("file", true),
            ("stdin", false),
            ("limit", true),
        ]),
    )?;
    let action = sub(&p, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let base = format!("/v1/workspaces/{ws}/checkpoints");
    match action {
        "create" => {
            arity(&p, 1, U)?;
            let mut body = json_input(&p)?;
            if !body.is_object() {
                return fail("the checkpoint must be a JSON object");
            }
            if let Some(session) = p.get("session") {
                body["session_id"] = json!(id_arg(session, "--session")?);
            }
            let r = ctx.api("POST", &base, Some(body), None)?;
            ctx.print(&r, || {
                format!(
                    "{}{}",
                    if r["created"] == true {
                        ""
                    } else {
                        "nothing changed; latest checkpoint: "
                    },
                    checkpoint_human(&r["checkpoint"])
                )
            });
        }
        "get" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "checkpoint id")?;
            let r = ctx.api("GET", &format!("{base}/{id}"), None, None)?;
            ctx.print(&r, || {
                let mut t = checkpoint_human(&r["checkpoint"]);
                if r["outdated"] == true {
                    t += &format!("\n  OUTDATED: {}", lines(&r["reasons"], |x| safe(s(x))));
                }
                t
            });
        }
        "list" => {
            arity(&p, 1, U)?;
            let qs = query(
                &p,
                &[
                    ("session", "session_id"),
                    ("project", "project_id"),
                    ("limit", "limit"),
                ],
            );
            let r = ctx.api("GET", &format!("{base}{qs}"), None, None)?;
            ctx.print(&r, || lines(&r["items"], checkpoint_human));
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

pub fn cmd_handoff(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("workspace", true), ("destination", true)]))?;
    let id = p.exactly(1, "a checkpoint id")?[0].clone();
    let id = id_arg(&id, "checkpoint id")?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/checkpoints/{id}/handoff"),
        Some(json!({"destination": p.get("destination")})),
        None,
    )?;
    ctx.print(&r, || safe(s(&r["text"])));
    Ok(())
}

// ----------------------------------------------------------------------------- sharing

pub fn cmd_sharing(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "sharing show | provider <name> trusted|external|none | bind <principal> local|<provider>|none | label <memory> local_only|trusted_agents|shareable | default <principal> local_only|trusted_agents|shareable";
    let p = parse(a, &spec(&[("workspace", true)]))?;
    let action = sub(&p, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let base = format!("/v1/workspaces/{ws}/sharing");
    let r = match action {
        "show" => {
            arity(&p, 1, U)?;
            let r = ctx.api("GET", &base, None, None)?;
            ctx.print(&r, || r.to_string());
            return Ok(());
        }
        "provider" => {
            arity(&p, 3, U)?;
            ctx.api(
                "PUT",
                &format!("{base}/providers"),
                Some(json!({"name": p.positional[1], "level": p.positional[2]})),
                None,
            )?
        }
        "bind" => {
            arity(&p, 3, U)?;
            ctx.api(
                "PUT",
                &format!("{base}/bindings"),
                Some(json!({"principal_id": p.positional[1], "destination": p.positional[2]})),
                None,
            )?
        }
        "label" => {
            arity(&p, 3, U)?;
            let (_, id) = ws_and_id(&p, "memory id")?;
            ctx.api(
                "PUT",
                &format!("{base}/memories/{id}"),
                Some(json!({"privacy": p.positional[2]})),
                None,
            )?
        }
        "default" => {
            arity(&p, 3, U)?;
            ctx.api(
                "PUT",
                &format!("{base}/defaults"),
                Some(json!({"principal_id": p.positional[1], "privacy": p.positional[2]})),
                None,
            )?
        }
        _ => return Err(UsageError(U.into()).into()),
    };
    ctx.print(&r, || {
        format!("sharing policy is now at revision {}", r["revision"])
    });
    Ok(())
}

// ----------------------------------------------------------------------------- context

fn receipt_human(r: &Value) -> String {
    let mut t = format!(
        "{}  {} {}  delivery {}  destination {}\n  {} item(s), {} bytes, ~{} tokens ({}), complete: {}",
        s(&r["context_id"]),
        s(&r["profile"]),
        s(&r["kind"]),
        s(&r["delivery_state"]),
        s(&r["destination"]),
        r["items"].as_array().map_or(0, Vec::len),
        r["bytes"],
        r["estimated_tokens"],
        s(&r["estimator"]),
        r["complete"]
    );
    if let Some(f) = r["fallback_reason"].as_str() {
        t += &format!("\n  full package because: {}", safe(f));
    }
    for i in r["items"].as_array().into_iter().flatten() {
        t += &format!(
            "\n  + {} r{} {} ({})",
            s(&i["memory_id"]),
            i["revision"],
            s(&i["label"]),
            s(&i["reason"])
        );
    }
    for e in r["exclusions"].as_array().into_iter().flatten() {
        t += &format!("\n  - {} ({})", s(&e["memory_id"]), s(&e["reason"]));
    }
    t
}

pub fn cmd_context(ctx: &Ctx, a: &[String]) -> R {
    const U: &str =
        "context compile|delta|receipt <id>|replay <id>|delivery <id> --state S --workspace W";
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("session", true),
            ("query", true),
            ("project", true),
            ("profile", true),
            ("budget-tokens", true),
            ("max-bytes", true),
            ("destination", true),
            ("historical", false),
            ("base", true),
            ("state", true),
        ]),
    )?;
    let action = sub(&p, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let base = format!("/v1/workspaces/{ws}/context");
    match action {
        "compile" | "delta" => {
            arity(&p, 1, U)?;
            let previous = if action == "delta" {
                Some(id_arg(p.require("base")?, "--base")?)
            } else {
                None
            };
            let body = json!({
                "session_id": id_arg(p.require("session")?, "--session")?,
                "query": p.get("query"),
                "project_id": p.get("project"),
                "profile": p.get("profile"),
                "budget_tokens": p.num::<usize>("budget-tokens")?,
                "max_bytes": p.num::<usize>("max-bytes")?,
                "destination": p.get("destination"),
                "include_historical": p.flag("historical"),
                "base_context_id": previous,
            });
            let r = ctx.api("POST", &base, Some(body), None)?;
            ctx.print(&r, || {
                format!("{}\n{}", receipt_human(&r["receipt"]), safe(s(&r["text"])))
            });
        }
        "receipt" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "context id")?;
            let r = ctx.api("GET", &format!("{base}/{id}"), None, None)?;
            ctx.print(&r, || receipt_human(&r));
        }
        "replay" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "context id")?;
            let r = ctx.api("GET", &format!("{base}/{id}/replay"), None, None)?;
            ctx.print(&r, || {
                format!(
                    "fidelity: {}{}\n{}",
                    s(&r["fidelity"]),
                    r["reasons"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|x| format!("\n  {}", safe(s(x))))
                        .collect::<String>(),
                    safe(s(&r["text"]))
                )
            });
        }
        "delivery" => {
            arity(&p, 2, U)?;
            let (_, id) = ws_and_id(&p, "context id")?;
            let r = ctx.api(
                "POST",
                &format!("{base}/{id}/delivery"),
                Some(json!({"state": p.require("state")?})),
                None,
            )?;
            ctx.print(&r, || {
                format!(
                    "{}  delivery {}",
                    s(&r["context_id"]),
                    s(&r["delivery_state"])
                )
            });
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

fn purge_body(dry_run: bool, confirm: Option<&str>) -> R<Value> {
    if dry_run == confirm.is_some() {
        return Err(UsageError(
            "give --dry-run to see the plan, or --confirm TOKEN to apply it".into(),
        )
        .into());
    }
    Ok(json!({"dry_run": dry_run, "confirm": confirm}))
}

/// Also blocks the client conversations on this machine, whichever command redacted them.
fn report_redaction(ctx: &Ctx, ws: &str, r: &Value) -> R {
    if r["dry_run"] != json!(true) {
        // the purged conversations are blocked first, whatever happens to the journals
        for id in r["sessions"].as_array().into_iter().flatten() {
            crate::agent::block_purged(ctx, s(id))?;
        }
        crate::agent::scrub_journals(ctx, ws)?;
    }
    ctx.print(r, || {
        let warning = if r["unidentified_sessions"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            format!(
                "
WARNING: no client conversation is known for {}: it is NOT blocked from being captured again. Name it with --conversation (see `consent list --json`).",
                r["unidentified_sessions"]
            )
        } else {
            String::new()
        };
        let head = if r["dry_run"] == json!(true) {
            format!("plan (apply with --confirm {})", s(&r["token"]))
        } else if r["cleaned"] == json!(true) {
            "redacted".to_string()
        } else {
            "redacted; restart the daemon to finish cleaning up".to_string()
        };
        format!(
            "{head}\nsessions {}  events {}  checkpoints {}  memories {}  commits {}  stored results {}  tags {}\nNOT redacted unless named: memories {}  events {}  checkpoints {}\nmarked for review: {}\nBackups are not changed (`backups list`); run `compact` with the daemon stopped.{warning}",
            r["sessions"],
            r["events"],
            r["checkpoints"],
            r["memories"],
            r["commits"],
            r["operations"],
            r["tags"],
            r["derived_memories"],
            r["candidate_events"],
            r["candidate_checkpoints"],
            r["dependents"],
        )
    });
    Ok(())
}

pub fn cmd_redact(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "redact --workspace W [--session ID] [--conversation REF,..] [--memories ID,..] [--events ID,..] [--checkpoints ID,..] [--tags NAME,..] (--dry-run | --confirm TOKEN)";
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("session", true),
            ("conversation", true),
            ("memories", true),
            ("events", true),
            ("checkpoints", true),
            ("tags", true),
            ("dry-run", false),
            ("confirm", true),
        ]),
    )?;
    arity(&p, 0, U)?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let list = |key: &str| -> Vec<&str> {
        p.get(key)
            .map(|v| v.split(',').filter(|x| !x.is_empty()).collect())
            .unwrap_or_default()
    };
    let mut body = purge_body(p.flag("dry-run"), p.get("confirm"))?;
    body["session_id"] = json!(p.get("session"));
    body["conversations"] = json!(match p.get("session") {
        Some(id) => crate::agent::conversations_for(ctx, id, p.get("conversation")),
        None => list("conversation")
            .into_iter()
            .map(str::to_string)
            .collect(),
    });
    body["memory_ids"] = json!(list("memories"));
    body["event_ids"] = json!(list("events"));
    body["checkpoint_ids"] = json!(list("checkpoints"));
    body["tags"] = json!(list("tags"));
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/redactions"),
        Some(body),
        None,
    )?;
    report_redaction(ctx, ws, &r)
}
