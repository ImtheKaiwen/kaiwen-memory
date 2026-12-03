//! CLI commands of the M2 features. Thin clients of the daemon API: no business rules here.

use crate::args::{UsageError, parse};
use crate::{
    CliError, Ctx, R, err1, fail, id_arg, idem_key, lines, one_line, s, safe, spec, urlenc,
    write_human,
};
use serde_json::{Value, json};

fn pretty_op(c: &Value) -> String {
    format!(
        "{} {} r{}->r{} \"{}\"",
        s(&c["op"]),
        s(&c["memory_id"]),
        c["before_revision"]
            .as_u64()
            .map_or("-".to_string(), |v| v.to_string()),
        c["after_revision"],
        one_line(s(&c["title"]), 50)
    )
}

fn commit_human(c: &Value) -> String {
    let k = &c["commit"];
    let mut t = format!(
        "commit {} (seq {}) by {} at {}\n    {}",
        s(&k["commit_id"]),
        k["seq"],
        s(&k["author"]),
        s(&k["created_at"]),
        one_line(s(&k["message"]), 100)
    );
    for ch in c["changes"].as_array().into_iter().flatten() {
        t += &format!("\n    * {}", pretty_op(ch));
    }
    for e in c["events"].as_array().into_iter().flatten() {
        let d = &e["detail"];
        let extra = match s(&e["kind"]) {
            "validity_marked" => format!(
                "{} ({}) {} -> {}",
                s(&d["reason"]),
                s(&d["kind"]),
                s(&d["from"]),
                s(&d["to"])
            ),
            "validity_cleared" => format!("{} {} -> {}", s(&d["why"]), s(&d["from"]), s(&d["to"])),
            "evidence_state" => format!("{} -> {}", s(&d["from"]), s(&d["to"])),
            "evidence_added" => format!("{} r{} {}", s(&d["kind"]), d["rev"], s(&d["state"])),
            _ => format!("{} {} -> {}", s(&d["kind"]), s(&d["src"]), s(&d["dst"])),
        };
        t += &format!(
            "\n    + {} {} {} {}",
            s(&e["kind"]),
            s(&e["ref_id"]),
            e["memory_id"].as_str().unwrap_or(""),
            extra
        );
    }
    t
}

pub fn cmd_log(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("memory", true),
            ("limit", true),
            ("cursor", true),
        ]),
    )?;
    p.exactly(0, "no positional arguments")?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let mut q = Vec::new();
    for (flag, key) in [
        ("memory", "memory_id"),
        ("limit", "limit"),
        ("cursor", "cursor"),
    ] {
        if let Some(v) = p.get(flag) {
            q.push(format!("{key}={}", urlenc(v)));
        }
    }
    let qs = if q.is_empty() {
        String::new()
    } else {
        format!("?{}", q.join("&"))
    };
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/commits{qs}"),
        None,
        None,
    )?;
    ctx.print(&r, || {
        let mut t = lines(&r["items"], commit_human);
        if let Some(c) = r["next_cursor"].as_str() {
            t += &format!("\n(more commits: --cursor {c})");
        }
        t
    });
    Ok(())
}

pub fn cmd_show(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("workspace", true)]))?;
    let cref = p.exactly(1, "a commit reference (sequence, id, tag or head)")?[0].clone();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/commits/{}", urlenc(&cref)),
        None,
        None,
    )?;
    ctx.print(&r, || commit_human(&r));
    Ok(())
}

fn diff_human(d: &Value) -> String {
    let mut t = String::new();
    for f in d["fields"].as_array().into_iter().flatten() {
        if s(&f["field"]) == "content" && d["content_lines"].is_array() {
            continue;
        }
        t += &format!(
            "  {}: {} -> {}\n",
            s(&f["field"]),
            one_line(&f["before"].to_string(), 60),
            one_line(&f["after"].to_string(), 60)
        );
    }
    if let Some(l) = d["content_lines"].as_array() {
        t += "  content:\n";
        for o in l {
            let mark = match s(&o["op"]) {
                "add" => "+",
                "remove" => "-",
                _ => " ",
            };
            t += &format!("    {mark} {}\n", safe(s(&o["text"])));
        }
    } else if d["content_lines_omitted"] == true {
        t += "  content: changed (too large for a line diff)\n";
    }
    t += &format!("  semantic change: {}", d["semantic"]);
    t
}

pub fn cmd_diff(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("commit", true),
            ("from", true),
            ("to", true),
        ]),
    )?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    if let Some(c) = p.get("commit") {
        p.exactly(0, "no memory id with --commit")?;
        let r = ctx.api(
            "GET",
            &format!("/v1/workspaces/{ws}/commits/{}/diff", urlenc(c)),
            None,
            None,
        )?;
        ctx.print(&r, || {
            let mut t = commit_human(&r["commit"]);
            for m in r["memories"].as_array().into_iter().flatten() {
                t += &format!(
                    "\n\n{} ({}) r{}->r{}\n{}",
                    s(&m["memory_id"]),
                    s(&m["op"]),
                    m["before_revision"]
                        .as_u64()
                        .map_or("-".to_string(), |v| v.to_string()),
                    m["after_revision"],
                    diff_human(&m["diff"])
                );
            }
            t
        });
        return Ok(());
    }
    let id = id_arg(
        &p.exactly(1, "a memory id (or --commit REF)")?[0],
        "memory id",
    )?
    .to_string();
    let mut q = Vec::new();
    for (flag, key) in [("from", "from"), ("to", "to")] {
        if let Some(v) = p.get(flag) {
            q.push(format!("{key}={}", urlenc(v)));
        }
    }
    let qs = if q.is_empty() {
        String::new()
    } else {
        format!("?{}", q.join("&"))
    };
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/memories/{id}/diff{qs}"),
        None,
        None,
    )?;
    ctx.print(&r, || {
        format!(
            "{} r{} -> r{}\n{}",
            s(&r["memory_id"]),
            r["from_revision"]
                .as_u64()
                .map_or("-".to_string(), |v| v.to_string()),
            r["to_revision"],
            diff_human(&r["diff"])
        )
    });
    Ok(())
}

pub fn cmd_blame(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("workspace", true)]))?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/memories/{id}/blame"),
        None,
        None,
    )?;
    ctx.print(&r, || {
        lines(&r["items"], |b| {
            format!(
                "{:<13} r{:<3} {} seq {} by {} \"{}\"",
                s(&b["field"]),
                b["revision"],
                s(&b["commit_id"]),
                b["commit_seq"],
                s(&b["author"]),
                one_line(s(&b["message"]), 40)
            )
        })
    });
    Ok(())
}

pub fn cmd_revert(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("commit", true),
            ("to", true),
            ("expected-revision", true),
            ("confirm", false),
            ("message", true),
            ("impact-token", true),
            ("idempotency-key", true),
        ]),
    )?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let key = idem_key(&p);
    let mut body = json!({"confirm": p.flag("confirm")});
    if let Some(m) = p.get("message") {
        body["message"] = json!(m);
    }
    if let Some(t) = p.get("impact-token") {
        body["impact_token"] = json!(t);
    }
    if let Some(c) = p.get("commit") {
        p.exactly(0, "no memory id with --commit")?;
        let r = ctx.api(
            "POST",
            &format!("/v1/workspaces/{ws}/commits/{}/revert", urlenc(c)),
            Some(body),
            Some(&key),
        )?;
        ctx.print(&r, || {
            let mut t = format!(
                "Reverted as new commit {} (seq {}){}",
                s(&r["commit"]["commit_id"]),
                r["commit"]["seq"],
                if r["replayed"] == true {
                    " [replayed]"
                } else {
                    ""
                }
            );
            for m in r["memories"].as_array().into_iter().flatten() {
                t += &format!(
                    "\n  {} now at revision {} ({})",
                    s(&m["id"]),
                    m["revision"],
                    s(&m["status"])
                );
            }
            t
        });
        return Ok(());
    }
    let id = id_arg(
        &p.exactly(1, "a memory id (or --commit REF)")?[0],
        "memory id",
    )?
    .to_string();
    let to = p
        .num::<u64>("to")?
        .ok_or_else(|| UsageError("--to REVISION is required".into()))?;
    let exp = p
        .num::<u64>("expected-revision")?
        .ok_or_else(|| UsageError("--expected-revision is required".into()))?;
    body["to_revision"] = json!(to);
    body["expected_revision"] = json!(exp);
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/memories/{id}/revert"),
        Some(body),
        Some(&key),
    )?;
    ctx.print(&r, || write_human(&r, "Reverted (new revision)"));
    Ok(())
}

pub fn cmd_revalidate(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("expected-revision", true),
            ("message", true),
            ("idempotency-key", true),
        ]),
    )?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let exp = p
        .num::<u64>("expected-revision")?
        .ok_or_else(|| UsageError("--expected-revision is required".into()))?;
    let mut body = json!({"expected_revision": exp});
    if let Some(m) = p.get("message") {
        body["message"] = json!(m);
    }
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/memories/{id}/revalidate"),
        Some(body),
        Some(&idem_key(&p)),
    )?;
    ctx.print(&r, || write_human(&r, "Revalidated"));
    Ok(())
}

pub fn cmd_tag(ctx: &Ctx, a: &[String]) -> R {
    match a.first().map(String::as_str) {
        Some("create") => {
            let p = parse(
                &a[1..],
                &spec(&[("workspace", true), ("commit", true), ("message", true)]),
            )?;
            let name = p.exactly(1, "a tag name")?[0].clone();
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let mut body = json!({"name": name});
            for (f, k) in [("commit", "commit"), ("message", "message")] {
                if let Some(v) = p.get(f) {
                    body[k] = json!(v);
                }
            }
            let r = ctx.api(
                "POST",
                &format!("/v1/workspaces/{ws}/tags"),
                Some(body),
                None,
            )?;
            ctx.print(&r, || {
                format!(
                    "Tag {} -> commit {} (seq {})",
                    s(&r["name"]),
                    s(&r["commit_id"]),
                    r["commit_seq"]
                )
            });
            Ok(())
        }
        Some("list") => {
            let p = parse(&a[1..], &spec(&[("workspace", true)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let r = ctx.api("GET", &format!("/v1/workspaces/{ws}/tags"), None, None)?;
            ctx.print(&r, || {
                lines(&r["items"], |t| {
                    format!(
                        "{:<24} seq {:<5} {}  {}",
                        s(&t["name"]),
                        t["commit_seq"],
                        s(&t["commit_id"]),
                        one_line(s(&t["message"]), 40)
                    )
                })
            });
            Ok(())
        }
        _ => Err(UsageError(
            "tag create <name> --workspace W [--commit REF] [--message M] | tag list --workspace W"
                .into(),
        )
        .into()),
    }
}

fn evidence_human(e: &Value) -> String {
    format!(
        "{}  r{} {:<16} {:<17} by {} (supplied by {}){}  {}",
        s(&e["id"]),
        e["revision"],
        s(&e["kind"]),
        s(&e["state"]),
        e["state_by"].as_str().unwrap_or("-"),
        s(&e["source_kind"]),
        e["digest_sha256"]
            .as_str()
            .map_or(String::new(), |d| format!(
                " sha256:{}",
                &d[..12.min(d.len())]
            )),
        one_line(s(&e["reference"]), 60)
    )
}

pub fn cmd_evidence(ctx: &Ctx, a: &[String]) -> R {
    match a.first().map(String::as_str) {
        Some("add") => {
            let p = parse(
                &a[1..],
                &spec(&[("workspace", true), ("kind", true), ("reference", true), ("revision", true), ("digest", true), ("content-file", true), ("note", true), ("idempotency-key", true)]),
            )?;
            let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let mut body = json!({"kind": p.require("kind")?, "reference": p.require("reference")?});
            if let Some(r) = p.num::<u64>("revision")? {
                body["revision"] = json!(r);
            }
            if let Some(d) = p.get("digest") {
                body["digest_sha256"] = json!(d);
            }
            if let Some(n) = p.get("note") {
                body["note"] = json!(n);
            }
            if let Some(f) = p.get("content-file") {
                let bytes = std::fs::read(f).map_err(|e| err1(format!("cannot read {f}: {e}")))?;
                body["content"] = json!(String::from_utf8(bytes).or_else(|_| fail("the content file is not valid UTF-8"))?);
            }
            let r = ctx.api("POST", &format!("/v1/workspaces/{ws}/memories/{id}/evidence"), Some(body), Some(&idem_key(&p)))?;
            ctx.print(&r, || format!("Evidence recorded: {}", evidence_human(&r["evidence"])));
            Ok(())
        }
        Some("list") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("revision", true)]))?;
            let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let qs = p.get("revision").map_or(String::new(), |r| format!("?revision={}", urlenc(r)));
            let r = ctx.api("GET", &format!("/v1/workspaces/{ws}/memories/{id}/evidence{qs}"), None, None)?;
            ctx.print(&r, || lines(&r["items"], evidence_human));
            Ok(())
        }
        Some("verify") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("state", true), ("note", true), ("idempotency-key", true)]))?;
            let id = id_arg(&p.exactly(1, "an evidence id")?[0], "evidence id")?.to_string();
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let mut body = json!({"state": p.require("state")?});
            if let Some(n) = p.get("note") {
                body["note"] = json!(n);
            }
            let r = ctx.api("POST", &format!("/v1/workspaces/{ws}/evidence/{id}/verify"), Some(body), Some(&idem_key(&p)))?;
            ctx.print(&r, || {
                let mut t = format!("Evidence now {}", evidence_human(&r["evidence"]));
                for v in r["validity_changes"].as_array().into_iter().flatten() {
                    t += &format!("\n  {} {} -> {} ({})", s(&v["memory_id"]), s(&v["from"]), s(&v["to"]), s(&v["reason"]));
                }
                t
            });
            Ok(())
        }
        _ => Err(UsageError("evidence add <memory> --kind K --reference R | evidence list <memory> | evidence verify <evidence> --state verified|user_approved|rejected".into()).into()),
    }
}

fn relation_human(r: &Value) -> String {
    format!(
        "{}  {} {} {}{}{}",
        s(&r["id"]),
        s(&r["src"]),
        s(&r["kind"]),
        s(&r["dst"]),
        r["bound_revision"]
            .as_u64()
            .map_or(String::new(), |b| format!(" @r{b}")),
        if r["removed_commit_id"].is_null() {
            ""
        } else {
            "  [removed]"
        }
    )
}

pub fn cmd_relation(ctx: &Ctx, a: &[String]) -> R {
    match a.first().map(String::as_str) {
        Some("add") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("kind", true), ("from", true), ("to", true), ("track", true), ("idempotency-key", true)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let mut body = json!({"kind": p.require("kind")?, "src": id_arg(p.require("from")?, "--from")?, "dst": id_arg(p.require("to")?, "--to")?});
            if let Some(t) = p.get("track") {
                body["track"] = json!(t);
            }
            let r = ctx.api("POST", &format!("/v1/workspaces/{ws}/relations"), Some(body), Some(&idem_key(&p)))?;
            ctx.print(&r, || {
                let mut t = format!("Relation added: {}", relation_human(&r["relation"]));
                for v in r["validity_changes"].as_array().into_iter().flatten() {
                    t += &format!("\n  {} {} -> {} ({})", s(&v["memory_id"]), s(&v["from"]), s(&v["to"]), s(&v["reason"]));
                }
                t
            });
            Ok(())
        }
        Some("list") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("memory", true), ("removed", false)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let mut q = Vec::new();
            if let Some(m) = p.get("memory") {
                q.push(format!("memory_id={}", urlenc(m)));
            }
            if p.flag("removed") {
                q.push("include_removed=true".into());
            }
            let qs = if q.is_empty() { String::new() } else { format!("?{}", q.join("&")) };
            let r = ctx.api("GET", &format!("/v1/workspaces/{ws}/relations{qs}"), None, None)?;
            ctx.print(&r, || lines(&r["items"], relation_human));
            Ok(())
        }
        Some("remove") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("idempotency-key", true)]))?;
            let id = id_arg(&p.exactly(1, "a relation id")?[0], "relation id")?.to_string();
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let r = ctx.api("DELETE", &format!("/v1/workspaces/{ws}/relations/{id}"), None, Some(&idem_key(&p)))?;
            ctx.print(&r, || {
                let mut t = format!("Relation removed: {}", relation_human(&r["relation"]));
                for v in r["validity_changes"].as_array().into_iter().flatten() {
                    t += &format!("\n  {} {} -> {} ({})", s(&v["memory_id"]), s(&v["from"]), s(&v["to"]), s(&v["reason"]));
                }
                t
            });
            Ok(())
        }
        _ => Err(UsageError("relation add --workspace W --kind K --from ID --to ID [--track revision|identity] | relation list --workspace W [--memory ID] [--removed] | relation remove <relation> --workspace W".into()).into()),
    }
}

fn node_line(n: &Value) -> String {
    format!(
        "  {}  {}  depth {}  {}{}{}",
        s(&n["memory_id"]),
        one_line(s(&n["title"]), 40),
        n["depth"],
        s(&n["reason"]),
        if n["protected"] == true {
            "  [protected: flagged, never rewritten]"
        } else {
            ""
        },
        if n["already_marked"] == true {
            "  [already flagged]"
        } else {
            ""
        }
    )
}

pub fn cmd_impact(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("proposal", true),
            ("expected-revision", true),
            ("title", true),
            ("content", true),
            ("kind", true),
            ("importance", true),
            ("pin", false),
            ("unpin", false),
            ("to", true),
            ("commit", true),
            ("confirm", false),
        ]),
    )?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let mut body = json!({"proposal": p.require("proposal")?, "confirm": p.flag("confirm")});
    if let Some(e) = p.num::<u64>("expected-revision")? {
        body["expected_revision"] = json!(e);
    }
    if let Some(t) = p.num::<u64>("to")? {
        body["to_revision"] = json!(t);
    }
    if let Some(c) = p.get("commit") {
        body["commit"] = json!(c);
    }
    let mut upd = json!({});
    for (f, k) in [("title", "title"), ("content", "content"), ("kind", "kind")] {
        if let Some(v) = p.get(f) {
            upd[k] = json!(v);
        }
    }
    if let Some(i) = p.num::<u8>("importance")? {
        upd["importance"] = json!(i);
    }
    if p.flag("pin") || p.flag("unpin") {
        upd["pinned"] = json!(p.flag("pin"));
    }
    if upd.as_object().is_some_and(|o| !o.is_empty()) {
        body["update"] = upd;
    }
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/memories/{id}/impact"),
        Some(body),
        None,
    )?;
    ctx.print(&r, || {
        let mut t = format!(
            "Impact preview of '{}' on {} (nothing was changed)\n  current revision {}, proposed {}; semantic change: {}",
            s(&r["proposal"]),
            s(&r["memory_id"]),
            r["current_revision"],
            r["proposed_revision"].as_u64().map_or("-".to_string(), |v| v.to_string()),
            r["semantic"]
        );
        let d: Vec<&Value> = r["direct_dependents"].as_array().into_iter().flatten().collect();
        let tr: Vec<&Value> = r["transitive_dependents"].as_array().into_iter().flatten().collect();
        t += &format!("\ndirect dependents ({}):", d.len());
        for n in d {
            t += &format!("\n{}", node_line(n));
        }
        t += &format!("\ntransitive dependents ({}):", tr.len());
        for n in tr {
            t += &format!("\n{}", node_line(n));
        }
        for u in r["unaffected_support"].as_array().into_iter().flatten() {
            t += &format!("\nindependent support kept for {}: {}", s(&u["dependent"]), u["supports"]);
        }
        let ev = r["evidence"].as_array().map_or(0, Vec::len);
        t += &format!("\nevidence on this revision: {ev}");
        for c in r["conflicts"].as_array().into_iter().flatten() {
            t += &format!("\nCONFLICT: {}", safe(s(c)));
        }
        for w in r["warnings"].as_array().into_iter().flatten() {
            t += &format!("\nwarning: {}", safe(s(w)));
        }
        t += &format!("\nstate token (use --impact-token when writing): {}", s(&r["state_token"]));
        t
    });
    Ok(())
}

pub fn cmd_token(ctx: &Ctx, a: &[String]) -> R {
    if a.first().map(String::as_str) == Some("reset-owner") {
        // offline recovery (no daemon may run): issues a new owner token into the token file
        parse(&a[1..], &spec(&[]))?.exactly(0, "no positional arguments")?;
        let path = memory_storage::reset_owner_token(&ctx.paths()).map_err(|e| {
            if memory_storage::lock_is_held(&ctx.paths()) {
                err1("the vault is in use by the daemon: run `kaiwen-memory stop` first")
            } else {
                err1(e)
            }
        })?;
        ctx.print(&json!({"token_file": path}), || {
            format!(
                "A new owner token was written to {} (the old one no longer works)",
                path.display()
            )
        });
        return Ok(());
    }
    if a.first().map(String::as_str) != Some("rotate") {
        return Err(UsageError(
            "token rotate [--principal ID] [--token-out FILE] | token reset-owner (offline)".into(),
        )
        .into());
    }
    let p = parse(&a[1..], &spec(&[("principal", true), ("token-out", true)]))?;
    p.exactly(0, "no positional arguments")?;
    let me = ctx.api("GET", "/v1/me", None, None)?;
    let target = p
        .get("principal")
        .map(str::to_string)
        .unwrap_or_else(|| s(&me["id"]).to_string());
    id_arg(&target, "--principal")?;
    let own = target == s(&me["id"]);
    // decide where the new token goes BEFORE rotating, so it can never be lost
    let dest: std::path::PathBuf = match (p.get("token-out"), own) {
        (Some(f), _) => std::path::PathBuf::from(f),
        (None, true) => {
            if std::env::var("KAIWEN_MEMORY_TOKEN").is_ok_and(|t| !t.trim().is_empty()) {
                return fail(
                    "the current token comes from KAIWEN_MEMORY_TOKEN: pass --token-out FILE so the new token is not lost",
                );
            }
            ctx.token_file
                .clone()
                .unwrap_or_else(|| ctx.paths().owner_token())
        }
        (None, false) => {
            return Err(UsageError(
                "--token-out FILE is required when rotating another principal's token".into(),
            )
            .into());
        }
    };
    let replace = p.get("token-out").is_none() && own;
    if !replace && dest.exists() {
        return fail(format!(
            "{} already exists: choose a new file",
            dest.display()
        ));
    }
    {
        // fail BEFORE rotating if the destination cannot be written: the old token dies at rotation
        let mut probe = dest.as_os_str().to_os_string();
        probe.push(".probe");
        let probe = std::path::PathBuf::from(probe);
        let _ = std::fs::remove_file(&probe);
        memory_storage::write_new_secret(&probe, "probe")
            .map_err(|e| err1(format!("cannot write next to {}: {e}", dest.display())))?;
        let _ = std::fs::remove_file(&probe);
    }
    let r = ctx.api(
        "POST",
        &format!("/v1/principals/{target}/rotate-token"),
        None,
        None,
    )?;
    let token = s(&r["token"]).to_string();
    let written = if replace {
        memory_storage::replace_secret(&dest, &token)
    } else {
        memory_storage::write_new_secret(&dest, &token)
    };
    if let Err(e) = written {
        // the old token is already dead: surface the new one rather than lose access
        eprintln!(
            "error: the token was rotated but could not be written to {}: {e}",
            dest.display()
        );
        eprintln!("The new token (shown once): {token}");
        return Err(CliError {
            message: "token written to the terminal because the file could not be written".into(),
            exit: 1,
        });
    }
    ctx.print(&json!({"principal_id": target, "token_file": dest}), || {
        format!(
            "Token rotated for {target}; the new token is in {} (the old one no longer works)",
            dest.display()
        )
    });
    Ok(())
}

pub fn principal_revoke(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[]))?;
    let id = id_arg(&p.exactly(1, "a principal id")?[0], "principal id")?.to_string();
    let r = ctx.api("POST", &format!("/v1/principals/{id}/revoke"), None, None)?;
    ctx.print(&r, || {
        format!("Principal {id} revoked: its token no longer works (history is kept)")
    });
    Ok(())
}
