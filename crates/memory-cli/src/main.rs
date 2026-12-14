//! `kaiwen-memory`: administration and a thin client of the local daemon.
//!
//! Memory commands never touch the database: they call the authenticated local daemon API, so the
//! CLI is subject to exactly the same authorization, validation and atomicity as every other
//! client. Only `init`, `restore`, `reindex` and an offline `backup` use exclusive access to the
//! vault (they refuse to run while a daemon owns it).
//!
//! Secrets: tokens are read from the owner token file (default `<data dir>/credentials/owner.token`,
//! override with `--token-file` or the `KAIWEN_MEMORY_TOKEN` environment variable) and are NEVER
//! accepted as command-line arguments or printed (except once, by `principal create`).

mod agent;
mod args;
mod detach;
mod indexing;
mod m2;
mod m3;

use args::{Parsed, UsageError, parse};
use memory_core::ids::{is_valid_id, new_id};
use memory_core::search::Normalization;
use memory_daemon::client::Client;
use memory_daemon::{DaemonOptions, run_foreground};
use memory_storage::{
    CheckStatus, InitOptions, Receipt, RestoreRequest, VaultConfig, VaultPaths,
    acquire_daemon_lock, backup_database, compact, default_data_dir, delete_managed_backup,
    diagnose, init_vault, ledger_status, ledger_upgrade, ledger_verify_receipt, lock_is_held,
    managed_backups, rebuild_index, restore_protected,
};
use serde_json::{Value, json};
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const GLOBAL: &[(&str, bool)] = &[("dir", true), ("json", false), ("token-file", true)];

struct CliError {
    message: String,
    exit: u8,
}

impl From<UsageError> for CliError {
    fn from(e: UsageError) -> Self {
        CliError {
            message: format!("usage: {}", e.0),
            exit: 2,
        }
    }
}

/// "agent", or "agent, revised by user".
fn attribution(m: &serde_json::Value) -> String {
    let (origin, last) = (s(&m["source_kind"]), s(&m["revision_author_kind"]));
    if last.is_empty() || last == origin {
        origin.to_string()
    } else {
        format!("{origin}, revised by {last}")
    }
}

fn fail<T>(m: impl Into<String>) -> Result<T, CliError> {
    Err(CliError {
        message: m.into(),
        exit: 1,
    })
}

fn err1(e: impl std::fmt::Display) -> CliError {
    CliError {
        message: e.to_string(),
        exit: 1,
    }
}

type R<T = ()> = Result<T, CliError>;

struct Ctx {
    dir: PathBuf,
    json: bool,
    token_file: Option<PathBuf>,
}

impl Ctx {
    fn paths(&self) -> VaultPaths {
        VaultPaths::new(&self.dir)
    }

    fn token(&self) -> R<String> {
        if let Ok(t) = std::env::var("KAIWEN_MEMORY_TOKEN")
            && !t.trim().is_empty()
        {
            return Ok(t.trim().to_string());
        }
        let path = self
            .token_file
            .clone()
            .unwrap_or_else(|| self.paths().owner_token());
        match std::fs::read_to_string(&path) {
            Ok(t) if !t.trim().is_empty() => Ok(t.trim().to_string()),
            _ => fail(format!(
                "no credentials: cannot read the token file {} (run `kaiwen-memory init`, or pass --token-file)",
                path.display()
            )),
        }
    }

    fn runtime(&self) -> Option<(SocketAddr, u32)> {
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(self.paths().runtime()).ok()?).ok()?;
        Some((
            v["address"].as_str()?.parse().ok()?,
            v["pid"].as_u64()? as u32,
        ))
    }

    fn client(&self) -> R<Client> {
        let Some((addr, _)) = self.runtime() else {
            return fail("the daemon is not running: start it with `kaiwen-memory start`");
        };
        if !lock_is_held(&self.paths()) {
            return fail(
                "the daemon is not running (stale runtime file): start it with `kaiwen-memory start`",
            );
        }
        Ok(Client::new(addr, Some(self.token()?)))
    }

    /// Call the daemon. Retryable failures (`QUEUE_FULL`, `TIMEOUT`) are retried with the SAME
    /// idempotency key, so a retry can never duplicate a commit.
    fn api(&self, method: &str, path: &str, body: Option<Value>, idem: Option<&str>) -> R<Value> {
        let client = self.client()?;
        let extra: Vec<(&str, &str)> = idem.map(|k| ("Idempotency-Key", k)).into_iter().collect();
        let mut delay = Duration::from_millis(100);
        for attempt in 0..4 {
            let r = client
                .send(method, path, body.as_ref(), &extra)
                .map_err(err1)?;
            let j = r.json();
            if r.status < 400 {
                return Ok(j);
            }
            let code = j["error"]["code"].as_str().unwrap_or("ERROR").to_string();
            let retryable = matches!(code.as_str(), "QUEUE_FULL" | "TIMEOUT") && idem.is_some();
            if retryable && attempt < 3 {
                std::thread::sleep(delay);
                delay *= 2;
                continue;
            }
            let msg = j["error"]["message"].as_str().unwrap_or("request failed");
            return Err(CliError {
                message: format!("{code}: {msg}"),
                exit: if code == "CONFLICT" { 3 } else { 1 },
            });
        }
        fail("request failed")
    }

    fn print(&self, json: &Value, human: impl FnOnce() -> String) {
        if self.json {
            println!("{json}");
        } else {
            let h = human();
            if !h.is_empty() {
                println!("{h}");
            }
        }
    }
}

// ----------------------------------------------------------------------------- helpers

/// Terminal-safe text: control characters (including ANSI escapes) from stored content are
/// neutralised so a memory cannot rewrite the user's terminal.
fn safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

fn one_line(s: &str, max: usize) -> String {
    let flat: String = safe(s).replace(['\n', '\t'], " ");
    if flat.chars().count() > max {
        let mut t: String = flat.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    } else {
        flat
    }
}

fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn id_arg<'a>(v: &'a str, what: &str) -> R<&'a str> {
    if is_valid_id(v) {
        Ok(v)
    } else {
        Err(UsageError(format!("{what} is not a valid identifier")).into())
    }
}

fn spec(extra: &[(&'static str, bool)]) -> Vec<(&'static str, bool)> {
    GLOBAL.iter().chain(extra).copied().collect()
}

fn read_content(p: &Parsed) -> R<Option<String>> {
    let given = [
        p.get("content").is_some(),
        p.get("content-file").is_some(),
        p.flag("stdin"),
    ];
    if given.iter().filter(|g| **g).count() > 1 {
        return Err(UsageError("use only one of --content, --content-file, --stdin".into()).into());
    }
    if let Some(c) = p.get("content") {
        return Ok(Some(c.to_string()));
    }
    if let Some(f) = p.get("content-file") {
        let bytes = std::fs::read(f).map_err(|e| err1(format!("cannot read {f}: {e}")))?;
        return String::from_utf8(bytes)
            .map(Some)
            .or_else(|_| fail("the content file is not valid UTF-8"));
    }
    if p.flag("stdin") {
        let mut b = Vec::new();
        std::io::stdin()
            .take(1024 * 1024)
            .read_to_end(&mut b)
            .map_err(err1)?;
        return String::from_utf8(b)
            .map(Some)
            .or_else(|_| fail("standard input is not valid UTF-8"));
    }
    Ok(None)
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn memory_human(m: &Value) -> String {
    format!(
        "{}  (revision {}, {} / {}, importance {}{})\nverification: {} (asserted by {}); validity: {}{}\nevidence on this revision: {} (verified {}, user-approved {}, integrity-checked {}, asserted {}, rejected {}){}\ntitle: {}\n\n{}",
        s(&m["id"]),
        m["revision"],
        s(&m["kind"]),
        s(&m["status"]),
        m["importance"],
        if m["pinned"] == true { ", pinned" } else { "" },
        s(&m["verification"]),
        attribution(m),
        s(&m["validity"]),
        m["validity_marks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|k| format!(
                " [{}: {} via {}]",
                s(&k["kind"]),
                s(&k["reason"]),
                k["trigger_memory_id"].as_str().unwrap_or("-")
            ))
            .collect::<String>(),
        m["evidence_summary"]["total"],
        m["evidence_summary"]["verified"],
        m["evidence_summary"]["user_approved"],
        m["evidence_summary"]["integrity_checked"],
        m["evidence_summary"]["asserted"],
        m["evidence_summary"]["rejected"],
        if m["evidence_summary"]["tool_verified"] == true {
            "; tool-verified"
        } else {
            ""
        },
        safe(s(&m["title"])),
        safe(s(&m["content"]))
    )
}

fn write_human(r: &Value, verb: &str) -> String {
    format!(
        "{verb} {} at revision {} (commit {}, seq {}){}",
        s(&r["memory"]["id"]),
        r["memory"]["revision"],
        s(&r["commit"]["commit_id"]),
        r["commit"]["seq"],
        if r["replayed"] == true {
            " [replayed: already applied]"
        } else {
            ""
        }
    ) + &r["validity_changes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| {
            format!(
                "\n  review: {} {} -> {} ({})",
                s(&v["memory_id"]),
                s(&v["from"]),
                s(&v["to"]),
                s(&v["reason"])
            )
        })
        .collect::<String>()
}

fn lines(v: &Value, f: impl Fn(&Value) -> String) -> String {
    v.as_array()
        .map(|a| a.iter().map(f).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

// ----------------------------------------------------------------------------- administration

fn cmd_init(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("allow-synced-dir", false),
            ("allow-in-repository", false),
            ("normalization", true),
            ("prefix-len", true),
            ("port", true),
        ]),
    )?;
    p.exactly(0, "no positional arguments")?;
    let mut cfg = VaultConfig::default();
    if let Some(n) = p.get("normalization") {
        if Normalization::parse(n).is_none() {
            return Err(
                UsageError("--normalization must be none, turkic or turkic_ascii".into()).into(),
            );
        }
        cfg.search.normalization = n.into();
    }
    if let Some(n) = p.num::<u8>("prefix-len")? {
        cfg.search.prefix_len = n;
    }
    if let Some(n) = p.num::<u16>("port")? {
        cfg.daemon.port = n;
    }
    let init = init_vault(
        &ctx.dir,
        &InitOptions {
            allow_synced_dir: p.flag("allow-synced-dir"),
            allow_in_repository: p.flag("allow-in-repository"),
            config: cfg,
        },
    )
    .map_err(err1)?;
    ctx.print(
        &json!({"data_dir": ctx.dir, "vault_id": init.vault_id, "token_file": init.token_path}),
        || {
            format!(
                "Initialised a new vault in {}\nOwner token file: {}\nThe token is stored only in that file (and as a hash in the vault). Keep the directory private.\nNext: kaiwen-memory start",
                ctx.dir.display(),
                init.token_path.display()
            )
        },
    );
    Ok(())
}

fn cmd_serve(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("port", true)]))?;
    let mut o = DaemonOptions::new(&ctx.dir);
    o.port = p.num::<u16>("port")?;
    // the indexing worker exists only if config.json enables it (lexical-only otherwise)
    let cfg = VaultConfig::load(&ctx.paths().config()).map_err(err1)?;
    o.index = indexing::daemon_setup(&ctx.dir, &cfg.indexing);
    run_foreground(o, |addr, stop| {
        eprintln!("kaiwen-memory daemon listening on http://{addr} (Ctrl+C stops it gracefully)");
        // Ctrl+C / SIGTERM request the same graceful drain as `kaiwen-memory stop`
        if let Err(e) = ctrlc::set_handler(move || stop.stop()) {
            eprintln!("warning: cannot install the Ctrl+C handler: {e}");
        }
    })
    .map_err(err1)
}

fn cmd_start(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("port", true)]))?;
    p.exactly(0, "no positional arguments")?;
    let paths = ctx.paths();
    if !paths.db().is_file() {
        return fail("no vault here: run `kaiwen-memory init` first");
    }
    if lock_is_held(&paths) {
        let addr = ctx.runtime().map(|r| r.0.to_string()).unwrap_or_default();
        ctx.print(
            &json!({"running": true, "already": true, "address": addr}),
            || format!("Already running at http://{addr}"),
        );
        return Ok(());
    }
    std::fs::create_dir_all(paths.logs()).ok();
    let err_path = paths.logs().join("daemon-start.err");
    let err_file = std::fs::File::create(&err_path).map_err(err1)?;
    let exe = std::env::current_exe().map_err(err1)?;
    let mut cmd = Command::new(exe);
    cmd.arg("serve").arg("--dir").arg(&ctx.dir);
    if let Some(port) = p.get("port") {
        cmd.arg("--port").arg(port);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(err_file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | DETACHED_PROCESS: the daemon outlives this terminal.
        cmd.creation_flags(0x0800_0000 | 0x0000_0008);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    if let Err(e) = detach::make_std_handles_non_inheritable() {
        eprintln!("warning: {e}; the daemon may keep this terminal's output open");
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| err1(format!("cannot start the daemon: {e}")))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let why = std::fs::read_to_string(&err_path).unwrap_or_default();
            return fail(format!(
                "the daemon exited during start ({status}): {}",
                why.trim()
            ));
        }
        if let Some((addr, pid)) = ctx.runtime()
            && pid == child.id()
            && Client::new(addr, None)
                .send("GET", "/v1/health", None, &[])
                .is_ok_and(|r| r.status == 200)
        {
            ctx.print(
                &json!({"running": true, "address": addr.to_string(), "pid": pid}),
                || format!("Started: http://{addr} (pid {pid})"),
            );
            return Ok(());
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            return fail("the daemon did not become ready within 20 seconds");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn cmd_stop(ctx: &Ctx, a: &[String]) -> R {
    parse(a, &spec(&[]))?.exactly(0, "no positional arguments")?;
    let paths = ctx.paths();
    if !lock_is_held(&paths) {
        ctx.print(&json!({"running": false}), || {
            "The daemon is not running.".into()
        });
        return Ok(());
    }
    ctx.api("POST", "/v1/admin/shutdown", None, None)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while lock_is_held(&paths) {
        if Instant::now() > deadline {
            return fail(
                "the daemon acknowledged the shutdown but is still draining after 20 seconds",
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    ctx.print(&json!({"running": false, "stopped": true}), || {
        "Stopped.".into()
    });
    Ok(())
}

fn cmd_status(ctx: &Ctx, a: &[String]) -> R {
    parse(a, &spec(&[]))?.exactly(0, "no positional arguments")?;
    let paths = ctx.paths();
    let initialised = paths.db().is_file();
    let running = initialised && lock_is_held(&paths);
    let mut out = json!({"data_dir": ctx.dir, "initialised": initialised, "running": running});
    if running && let Some((addr, pid)) = ctx.runtime() {
        out["address"] = json!(addr.to_string());
        out["pid"] = json!(pid);
        if let Ok(r) = Client::new(addr, None).send("GET", "/v1/health", None, &[]) {
            out["health"] = r.json();
        }
        if let Ok(t) = ctx.token()
            && let Ok(r) = Client::new(addr, Some(t)).send("GET", "/v1/status", None, &[])
            && r.status == 200
        {
            out["storage"] = r.json();
        }
    }
    ctx.print(&out, || {
        let mut t = format!(
            "data dir:    {}\ninitialised: {}\nrunning:     {}",
            ctx.dir.display(),
            initialised,
            running
        );
        if let Some(a) = out["address"].as_str() {
            t += &format!("\naddress:     http://{a} (pid {})", out["pid"]);
        }
        if let Some(h) = out.get("health") {
            t += &format!(
                "\nhealth:      {} (schema {})",
                s(&h["status"]),
                h["schema_version"]
            );
        }
        if let Some(st) = out.get("storage") {
            t += &format!(
                "\nstorage:     {} workspaces, {} memories, {} commits, journal {}, synchronous {}, integrity {}",
                st["workspaces"],
                st["memories"],
                st["commits"],
                s(&st["journal_mode"]),
                s(&st["synchronous"]),
                s(&st["integrity"])
            );
        }
        t
    });
    Ok(())
}

fn cmd_doctor(ctx: &Ctx, a: &[String]) -> R {
    parse(a, &spec(&[]))?.exactly(0, "no positional arguments")?;
    let checks = diagnose(&ctx.dir);
    let failed = checks.iter().any(|c| c.status == CheckStatus::Fail);
    ctx.print(&json!({"ok": !failed, "checks": checks}), || {
        let mut t = String::new();
        for c in &checks {
            let tag = match c.status {
                CheckStatus::Pass => "PASS",
                CheckStatus::Warn => "WARN",
                CheckStatus::Fail => "FAIL",
            };
            t += &format!("[{tag}] {}: {}\n", c.name, safe(&c.detail));
        }
        t.push_str(if failed {
            "Result: problems found."
        } else {
            "Result: healthy."
        });
        t
    });
    if failed {
        fail("doctor found problems")
    } else {
        Ok(())
    }
}

/// Advice only (ADR-0037, proposed): what this machine reports, the profile and budgets it would
/// support, the indexing pace right now, and whether a named model would fit. Nothing is applied
/// or downloaded; unknown values are reported as unknown and never count as enough.
fn cmd_resources(ctx: &Ctx, a: &[String]) -> R {
    use memory_core::resources::{Settings, Thresholds, model_fit, recommend, schedule};
    let p = parse(
        a,
        &spec(&[("model-package-mb", true), ("model-ram-mb", true)]),
    )?;
    p.exactly(0, "no positional arguments")?;
    let num = |name: &str| -> R<Option<u64>> {
        p.get(name)
            .map(|v| {
                v.parse::<u64>()
                    .map_err(|_| err1(format!("--{name} must be a whole number of megabytes")))
            })
            .transpose()
    };
    let (package, runtime) = (num("model-package-mb")?, num("model-ram-mb")?);
    // measured with the platform probes, for the volume of this vault; unknown stays unknown
    let vault = ctx.dir.is_dir().then(|| ctx.dir.clone());
    let mut probes = memory_daemon::probes::Prober::new(vault, None).read();
    // no inference backend is probed here: without one the recommendation is Lite and says so
    probes.cpu_backend = None;
    let (settings, thresholds) = (Settings::default(), Thresholds::default());
    let rec = recommend(&probes, &settings, &thresholds);
    let pace = schedule(&probes, &settings, &thresholds);
    let fit = (package.is_some() || runtime.is_some())
        .then(|| model_fit(&rec.budgets, &probes, package, runtime, &thresholds));
    ctx.print(
        &json!({
            "advice_only": true,
            "thresholds": "provisional and uncalibrated",
            "probes": probes,
            "recommendation": rec,
            "indexing": pace,
            "model_fit": fit,
        }),
        || {
            format!(
                "Advice only, nothing was changed. Profile {:?} (reasons: {}). Indexing: {:?}.",
                rec.profile,
                rec.reasons.join(", "),
                pace.pace
            )
        },
    );
    Ok(())
}

fn exclusive(ctx: &Ctx) -> R<std::fs::File> {
    acquire_daemon_lock(&ctx.paths())
        .map_err(|_| err1("the vault is in use by the daemon: run `kaiwen-memory stop` first"))
}

fn cmd_reindex(ctx: &Ctx, a: &[String]) -> R {
    parse(a, &spec(&[]))?.exactly(0, "no positional arguments")?;
    // rebuild_index takes the exclusive vault lock itself and fails while a daemon owns it
    let cfg = VaultConfig::load(&ctx.paths().config()).map_err(err1)?;
    let n = rebuild_index(&ctx.paths(), cfg.search_config().map_err(err1)?).map_err(|e| {
        if lock_is_held(&ctx.paths()) {
            err1("the vault is in use by the daemon: run `kaiwen-memory stop` first")
        } else {
            err1(e)
        }
    })?;
    ctx.print(&json!({"reindexed": n}), || {
        format!("Rebuilt the search index for {n} memories.")
    });
    Ok(())
}

fn cmd_compact(ctx: &Ctx, a: &[String]) -> R {
    parse(a, &spec(&[]))?.exactly(0, "no positional arguments")?;
    let _check = exclusive(ctx)?;
    drop(_check);
    let cfg = VaultConfig::load(&ctx.paths().config()).map_err(err1)?;
    compact(&ctx.paths(), cfg.search_config().map_err(err1)?).map_err(err1)?;
    ctx.print(&json!({"compacted": true}), || {
        "Log emptied, index and database rebuilt. This is not forensic erasure.".to_string()
    });
    Ok(())
}

fn cmd_backups(ctx: &Ctx, a: &[String]) -> R {
    const U: &str = "backups list | backups delete <name> --confirm <name>";
    let p = parse(a, &spec(&[("confirm", true)]))?;
    let words: Vec<&str> = p.positional.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["list"] => {
            let list = managed_backups(&ctx.paths()).map_err(err1)?;
            let items: Vec<_> = list
                .iter()
                .map(|b| json!({"name": b.name, "created_at_us": b.created_at_us, "predates_redaction": b.predates_redaction}))
                .collect();
            ctx.print(&json!({"items": items}), || {
                let mut out: Vec<String> = list
                    .iter()
                    .map(|b| {
                        let old = if b.predates_redaction {
                            "  may hold redacted text"
                        } else {
                            ""
                        };
                        format!("{}{old}", b.name)
                    })
                    .collect();
                out.push("Only files in the vault's backups directory are known.".into());
                out.join("\n")
            });
        }
        ["delete", name] => {
            if p.get("confirm") != Some(*name) {
                return fail("repeat the name with --confirm to delete this backup");
            }
            delete_managed_backup(&ctx.paths(), name).map_err(err1)?;
            ctx.print(&json!({"deleted": name}), || format!("Deleted {name}."));
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

fn cmd_backup(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[]))?;
    let dest = p.exactly(1, "a destination file")?[0].clone();
    let abs = std::path::absolute(&dest).map_err(err1)?;
    if lock_is_held(&ctx.paths()) {
        let r = ctx.api("POST", "/v1/admin/backup", Some(json!({"path": abs})), None)?;
        ctx.print(&r, || {
            format!(
                "Backup written to {} ({} bytes, sha256 {})",
                abs.display(),
                r["bytes"],
                s(&r["sha256"])
            )
        });
    } else {
        let _lock = exclusive(ctx)?;
        let info =
            backup_database(&ctx.paths().db(), &abs, Duration::from_secs(5)).map_err(err1)?;
        ctx.print(
            &json!({"path": abs, "bytes": info.bytes, "sha256": info.sha256}),
            || {
                format!(
                    "Backup written to {} ({} bytes, offline)",
                    abs.display(),
                    info.bytes
                )
            },
        );
    }
    eprintln!("note: backups contain your memory content but no credentials; keep them private.");
    Ok(())
}

fn cmd_restore(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("to", true),
            ("allow-synced-dir", false),
            ("allow-in-repository", false),
            ("purge-ledger", true),
            ("no-purge-ledger", false),
        ]),
    )?;
    if p.flag("no-purge-ledger") {
        return fail(
            "--no-purge-ledger was removed: a restore always verifies the purge ledger against the live vault. An unprotected recovery is a separate workflow that does not exist yet",
        );
    }
    let backup = p.exactly(1, "a backup file")?[0].clone();
    let target = PathBuf::from(p.require("to")?);
    // never into the vault this CLI is pointed at, nor one that is in use
    if std::path::absolute(&target).ok() == std::path::absolute(&ctx.dir).ok()
        && ctx.paths().db().exists()
    {
        return fail("refusing to restore over the active vault: choose a NEW directory with --to");
    }
    // the vault this CLI is pointed at is the authoritative freshness reference
    let explicit = p.get("purge-ledger").map(PathBuf::from);
    let (r, protection) = restore_protected(
        &RestoreRequest {
            backup: Path::new(&backup),
            target: &target,
            live_vault: &ctx.dir,
            ledger: explicit.as_deref(),
        },
        &InitOptions {
            allow_synced_dir: p.flag("allow-synced-dir"),
            allow_in_repository: p.flag("allow-in-repository"),
            config: VaultConfig::default(),
        },
    )
    .map_err(err1)?;
    ctx.print(
        &json!({"data_dir": target, "token_file": r.token_path, "vault_id": r.vault_id,
                "purge_safety": protection.purge_safety, "protection": protection}),
        || {
            format!(
                "Purge ledger verified against the live vault (lineage {}, the one in use) through ledger record {} ({} redaction(s) in the vault at the snapshot); {} redaction(s) applied to the restore. Redactions made after that ledger position are NOT included.{} Ledger durability: {}.
The restored directory is a NEW lineage {} and is NOT the vault in use until you adopt it: kaiwen-memory lineage adopt --dir <restored dir> --from <vault in use>
Restored into {}
New owner token file: {} (credentials are never restored; all old tokens are invalid)
Next: kaiwen-memory start --dir {}",
                protection.reference_lineage_id,
                protection.ledger_seq,
                protection.live_redaction_count,
                protection.applied_from_ledger,
                if protection.reference_is_restored_copy {
                    " WARNING: the reference vault is itself a restored copy: confirm it is the vault in use, an older copy would pass every check."
                } else {
                    ""
                },
                protection.ledger_durability,
                protection.lineage_id,
                target.display(),
                r.token_path.display(),
                target.display()
            )
        },
    );
    Ok(())
}

fn read_receipt(file: &str) -> Result<Receipt, CliError> {
    serde_json::from_slice(&std::fs::read(file).map_err(|e| err1(e.to_string()))?)
        .map_err(|e| err1(format!("receipt unreadable: {e}")))
}

/// ADR-0053: lineage identity, anchor and authority. Everything but `status` is an owner command
/// run with the vault's daemon stopped (it takes the ownership lock); none has an HTTP route.
fn cmd_lineage(ctx: &Ctx, a: &[String]) -> R {
    use memory_storage::{anchor, lineage};
    const U: &str = "lineage status | lineage select [--receipt F] | lineage adopt --from <vault in use> | lineage add-anchor <dir> | lineage reestablish --lineage ID [--receipt F | --anchor-copy F]";
    let p = parse(
        a,
        &spec(&[
            ("receipt", true),
            ("anchor-copy", true),
            ("from", true),
            ("lineage", true),
        ]),
    )?;
    let words: Vec<&str> = p.positional.iter().map(String::as_str).collect();
    let show = |s: &anchor::Assessment| {
        ctx.print(&json!(s), || {
            let id = s.identity.as_ref();
            format!(
                "vault {} lineage {} (instance {}, origin {}{})
anchor: {:?}; authority: {:?}
ledger record {} ; anchored record {}",
                id.map_or("-", |i| i.vault_id.as_str()),
                id.map_or("-", |i| i.lineage_id.as_str()),
                id.map_or("-", |i| i.instance_id.as_str()),
                id.map_or("-", |i| i.origin.as_str()),
                id.and_then(|i| i.parent_lineage_id.as_deref())
                    .map_or(String::new(), |p| format!(", restored from lineage {p}")),
                s.state,
                s.authority,
                s.ledger_seq,
                s.anchor_seq.map_or("-".to_string(), |x| x.to_string())
            )
        });
    };
    match words.as_slice() {
        ["status"] => show(&anchor::status(&ctx.dir).map_err(err1)?),
        ["select"] => {
            let r = p.get("receipt").map(read_receipt).transpose()?;
            let sel = lineage::select(&ctx.dir, r.as_ref()).map_err(err1)?;
            if let Some(d) = sel.authority_durability {
                eprintln!("authority reference written ({d})");
            }
            show(&sel.assessment);
        }
        ["add-anchor", dir] => {
            show(&lineage::add_location(&ctx.dir, Path::new(dir)).map_err(err1)?);
        }
        ["reestablish"] => {
            let evidence = match (p.get("receipt"), p.get("anchor-copy")) {
                (Some(_), Some(_)) => return fail("give --receipt or --anchor-copy, not both"),
                (Some(r), None) => Some(lineage::Evidence::Receipt(read_receipt(r)?)),
                (None, Some(f)) => Some(lineage::Evidence::AnchorCopy(PathBuf::from(f))),
                (None, None) => None,
            };
            show(&lineage::reestablish(&ctx.dir, p.require("lineage")?, evidence).map_err(err1)?);
        }
        ["adopt"] => {
            let from = PathBuf::from(p.require("from")?);
            let r = lineage::adopt(&ctx.dir, &from).map_err(err1)?;
            ctx.print(&json!(r), || {
                if r.already {
                    format!("lineage {} is already the one in use", r.lineage_id)
                } else {
                    format!(
                        "lineage {} is now the one in use (it replaced {}). {} redaction(s) only the previous lineage knew were recorded, {} applied here; {} operation identities retired.",
                        r.lineage_id, r.from_lineage_id, r.imported, r.applied, r.retired_operations
                    )
                }
            });
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

fn cmd_ledger(ctx: &Ctx, a: &[String]) -> R {
    const U: &str =
        "ledger status | ledger upgrade | ledger verify <ledger file> --receipt <receipt file>";
    let p = parse(a, &spec(&[("receipt", true)]))?;
    let words: Vec<&str> = p.positional.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["status"] => {
            let s = ledger_status(&ctx.dir).map_err(err1)?;
            ctx.print(&json!(s), || {
                format!(
                    "purge ledger {}: {} record(s), {} redaction(s) recorded; {} in the vault not yet recorded, {} only in a legacy ledger.
Receipt (a historical lower bound, NOT proof of current freshness): vault {} seq {} head {}",
                    s.format, s.seq, s.recorded, s.behind, s.legacy_unimported, s.receipt.vault_id, s.receipt.seq, s.receipt.head
                )
            });
        }
        ["upgrade"] => {
            let (s, durability) = ledger_upgrade(&ctx.dir).map_err(err1)?;
            ctx.print(&json!({"status": s, "written": durability.is_some(), "ledger_durability": durability}), || {
                format!(
                    "purge ledger {}: {} record(s), {} redaction(s) recorded{}",
                    s.format,
                    s.seq,
                    s.recorded,
                    durability.map_or(String::new(), |d| format!(" (ledger durability: {d})"))
                )
            });
        }
        ["verify", file] => {
            let receipt_file = p.require("receipt")?;
            let receipt = read_receipt(receipt_file)?;
            let c = ledger_verify_receipt(Path::new(file), &receipt).map_err(err1)?;
            ctx.print(&json!(c), || {
                format!(
                    "chain intact; receipt {} by this ledger (ledger has {} record(s)). Current freshness is NOT established: a receipt cannot authorize a restore.",
                    if c.covers_receipt { "covered" } else { "NOT covered" },
                    c.ledger_seq
                )
            });
            if !c.covers_receipt {
                return Err(err1("the ledger does not cover this receipt".to_string()));
            }
        }
        _ => return Err(UsageError(U.into()).into()),
    }
    Ok(())
}

fn cmd_principal(ctx: &Ctx, a: &[String]) -> R {
    if a.first().map(String::as_str) == Some("revoke") {
        return m2::principal_revoke(ctx, &a[1..]);
    }
    if a.first().map(String::as_str) != Some("create") {
        return Err(UsageError(
            "principal create <name> --kind user|agent [--admin] [--token-out FILE] | principal revoke <id>".into(),
        )
        .into());
    }
    let p = parse(
        &a[1..],
        &spec(&[("kind", true), ("admin", false), ("token-out", true)]),
    )?;
    let name = p.exactly(1, "a principal name")?[0].clone();
    let r = ctx.api(
        "POST",
        "/v1/principals",
        Some(json!({"name": name, "kind": p.require("kind")?, "is_admin": p.flag("admin")})),
        None,
    )?;
    let token = s(&r["token"]).to_string();
    let id = s(&r["principal"]["id"]).to_string();
    if let Some(out) = p.get("token-out") {
        let mut f = std::fs::OpenOptions::new();
        f.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            f.mode(0o600);
        }
        use std::io::Write;
        f.open(out)
            .and_then(|mut f| f.write_all(token.as_bytes()))
            .map_err(|e| err1(format!("cannot write the token file {out}: {e}")))?;
        ctx.print(&json!({"principal_id": id, "token_file": out}), || {
            format!("Created principal {id}; token written to {out}")
        });
    } else {
        ctx.print(&json!({"principal_id": id, "token": token}), || {
            format!("Created principal {id}\nToken (shown once, store it safely): {token}")
        });
    }
    Ok(())
}

fn cmd_grant(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("principal", true),
            ("read", false),
            ("write", false),
            ("verify", false),
            ("admin", false),
        ]),
    )?;
    p.exactly(0, "no positional arguments")?;
    let (ws, pid) = (
        id_arg(p.require("workspace")?, "--workspace")?,
        id_arg(p.require("principal")?, "--principal")?,
    );
    let body = json!({"read": p.flag("read"), "write": p.flag("write"), "verify": p.flag("verify"), "admin": p.flag("admin")});
    let r = ctx.api(
        "PUT",
        &format!("/v1/workspaces/{ws}/grants/{pid}"),
        Some(body.clone()),
        None,
    )?;
    ctx.print(&r, || format!("Grants for {pid} in {ws}: {body}"));
    Ok(())
}

// ----------------------------------------------------------------------------- workspaces / projects

fn name_line(w: &Value) -> String {
    format!("{}  {}", s(&w["id"]), one_line(s(&w["name"]), 60))
}

fn cmd_workspace(ctx: &Ctx, a: &[String]) -> R {
    match a.first().map(String::as_str) {
        Some("create") => {
            let p = parse(&a[1..], &spec(&[]))?;
            let name = p.exactly(1, "a workspace name")?[0].clone();
            let r = ctx.api("POST", "/v1/workspaces", Some(json!({"name": name})), None)?;
            ctx.print(&r, || {
                format!(
                    "Created workspace {} ({})",
                    safe(s(&r["name"])),
                    s(&r["id"])
                )
            });
            Ok(())
        }
        Some("list") => {
            parse(&a[1..], &spec(&[]))?.exactly(0, "no positional arguments")?;
            let r = ctx.api("GET", "/v1/workspaces", None, None)?;
            ctx.print(&r, || lines(&r["items"], name_line));
            Ok(())
        }
        _ => Err(UsageError("workspace create <name> | workspace list".into()).into()),
    }
}

fn cmd_project(ctx: &Ctx, a: &[String]) -> R {
    match a.first().map(String::as_str) {
        Some("create") => {
            let p = parse(&a[1..], &spec(&[("workspace", true)]))?;
            let name = p.exactly(1, "a project name")?[0].clone();
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let r = ctx.api(
                "POST",
                &format!("/v1/workspaces/{ws}/projects"),
                Some(json!({"name": name})),
                None,
            )?;
            ctx.print(&r, || {
                format!("Created project {} ({})", safe(s(&r["name"])), s(&r["id"]))
            });
            Ok(())
        }
        Some("list") => {
            let p = parse(&a[1..], &spec(&[("workspace", true)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let r = ctx.api("GET", &format!("/v1/workspaces/{ws}/projects"), None, None)?;
            ctx.print(&r, || lines(&r["items"], name_line));
            Ok(())
        }
        _ => Err(UsageError(
            "project create <name> --workspace W | project list --workspace W".into(),
        )
        .into()),
    }
}

// ----------------------------------------------------------------------------- memories

fn idem_key(p: &Parsed) -> String {
    p.get("idempotency-key")
        .map(str::to_string)
        .unwrap_or_else(|| new_id("cli"))
}

fn cmd_remember(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("title", true),
            ("content", true),
            ("content-file", true),
            ("stdin", false),
            ("project", true),
            ("kind", true),
            ("importance", true),
            ("pin", false),
            ("message", true),
            ("idempotency-key", true),
            ("confirmed", false),
            ("valid-from", true),
            ("valid-to", true),
        ]),
    )?;
    p.exactly(0, "no positional arguments")?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let mut body =
        json!({"title": p.require("title")?, "content": read_content(&p)?.unwrap_or_default()});
    for (flag, key) in [
        ("project", "project_id"),
        ("kind", "kind"),
        ("message", "message"),
        ("valid-from", "valid_from"),
        ("valid-to", "valid_to"),
    ] {
        if let Some(v) = p.get(flag) {
            body[key] = json!(v);
        }
    }
    if let Some(i) = p.num::<u8>("importance")? {
        body["importance"] = json!(i);
    }
    if p.flag("pin") {
        body["pinned"] = json!(true);
    }
    if p.flag("confirmed") {
        body["verification"] = json!("user_confirmed");
    }
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/memories"),
        Some(body),
        Some(&idem_key(&p)),
    )?;
    ctx.print(&r, || write_human(&r, "Remembered"));
    Ok(())
}

fn cmd_get(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("workspace", true)]))?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/memories/{id}"),
        None,
        None,
    )?;
    ctx.print(&r, || memory_human(&r));
    Ok(())
}

fn cmd_list(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("project", true),
            ("archived", false),
            ("validity", true),
            ("limit", true),
            ("cursor", true),
        ]),
    )?;
    p.exactly(0, "no positional arguments")?;
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let mut q = Vec::new();
    if let Some(v) = p.get("validity") {
        q.push(format!("validity={}", urlenc(v)));
    }
    if let Some(v) = p.get("project") {
        q.push(format!("project_id={}", urlenc(v)));
    }
    if p.flag("archived") {
        q.push("status=archived".into());
    }
    if let Some(v) = p.get("limit") {
        q.push(format!("limit={}", urlenc(v)));
    }
    if let Some(v) = p.get("cursor") {
        q.push(format!("cursor={}", urlenc(v)));
    }
    let qs = if q.is_empty() {
        String::new()
    } else {
        format!("?{}", q.join("&"))
    };
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/memories{qs}"),
        None,
        None,
    )?;
    ctx.print(&r, || {
        let mut t = lines(&r["items"], |m| {
            format!(
                "{}  r{:<3} {:<12} i{:<3} {}",
                s(&m["id"]),
                m["revision"],
                s(&m["kind"]),
                m["importance"],
                one_line(s(&m["title"]), 60)
            )
        });
        if let Some(c) = r["next_cursor"].as_str() {
            t += &format!("\n(more results: --cursor {c})");
        }
        t
    });
    Ok(())
}

fn cmd_update(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("expected-revision", true),
            ("title", true),
            ("content", true),
            ("content-file", true),
            ("stdin", false),
            ("kind", true),
            ("importance", true),
            ("pin", false),
            ("unpin", false),
            ("message", true),
            ("idempotency-key", true),
            ("impact-token", true),
            ("confirmed", false),
        ]),
    )?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let rev = p.num::<u64>("expected-revision")?.ok_or_else(|| {
        UsageError("--expected-revision is required (updates are never blind)".into())
    })?;
    let mut body = json!({"expected_revision": rev});
    for (flag, key) in [("title", "title"), ("kind", "kind"), ("message", "message")] {
        if let Some(v) = p.get(flag) {
            body[key] = json!(v);
        }
    }
    if let Some(c) = read_content(&p)? {
        body["content"] = json!(c);
    }
    if let Some(i) = p.num::<u8>("importance")? {
        body["importance"] = json!(i);
    }
    if p.flag("pin") && p.flag("unpin") {
        return Err(UsageError("--pin and --unpin conflict".into()).into());
    }
    if p.flag("pin") || p.flag("unpin") {
        body["pinned"] = json!(p.flag("pin"));
    }
    if p.flag("confirmed") {
        body["verification"] = json!("user_confirmed");
    }
    if let Some(t) = p.get("impact-token") {
        body["impact_token"] = json!(t);
    }
    let r = ctx.api(
        "PATCH",
        &format!("/v1/workspaces/{ws}/memories/{id}"),
        Some(body),
        Some(&idem_key(&p)),
    )?;
    ctx.print(&r, || write_human(&r, "Updated"));
    Ok(())
}

fn cmd_archive(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("expected-revision", true),
            ("message", true),
            ("idempotency-key", true),
            ("impact-token", true),
        ]),
    )?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let rev = p
        .num::<u64>("expected-revision")?
        .ok_or_else(|| UsageError("--expected-revision is required".into()))?;
    let mut body = json!({"expected_revision": rev});
    if let Some(m) = p.get("message") {
        body["message"] = json!(m);
    }
    if let Some(t) = p.get("impact-token") {
        body["impact_token"] = json!(t);
    }
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/memories/{id}/archive"),
        Some(body),
        Some(&idem_key(&p)),
    )?;
    ctx.print(&r, || write_human(&r, "Archived"));
    Ok(())
}

fn cmd_recall(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(
        a,
        &spec(&[
            ("workspace", true),
            ("project", true),
            ("validity", true),
            ("limit", true),
            ("cursor", true),
        ]),
    )?;
    if p.positional.is_empty() {
        return Err(UsageError("recall needs a query".into()).into());
    }
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let mut body = json!({"query": p.positional.join(" ")});
    if let Some(v) = p.get("project") {
        body["project_id"] = json!(v);
    }
    if let Some(n) = p.num::<usize>("limit")? {
        body["limit"] = json!(n);
    }
    if let Some(v) = p.get("validity") {
        body["validity"] = json!(v);
    }
    if let Some(c) = p.get("cursor") {
        body["cursor"] = json!(c);
    }
    let r = ctx.api(
        "POST",
        &format!("/v1/workspaces/{ws}/search"),
        Some(body),
        None,
    )?;
    ctx.print(&r, || {
        let mut t = lines(&r["items"], |h| {
            let m = &h["memory"];
            format!(
                "{:>7.3}  {}  [{} | {} | by {}]  {}\n         {}",
                h["score"].as_f64().unwrap_or(0.0),
                s(&m["id"]),
                s(&m["kind"]),
                s(&m["verification"]),
                attribution(m),
                one_line(s(&m["title"]), 60),
                one_line(s(&m["content"]), 100)
            )
        });
        if t.is_empty() {
            t = "No matches.".into();
        }
        if let Some(c) = r["next_cursor"].as_str() {
            t += &format!("\n(more results: --cursor {c})");
        }
        t
    });
    Ok(())
}

fn cmd_history(ctx: &Ctx, a: &[String]) -> R {
    let p = parse(a, &spec(&[("workspace", true), ("content", false)]))?;
    let id = id_arg(&p.exactly(1, "a memory id")?[0], "memory id")?.to_string();
    let ws = id_arg(p.require("workspace")?, "--workspace")?;
    let inc = if p.flag("content") {
        "?include_content=true"
    } else {
        ""
    };
    let r = ctx.api(
        "GET",
        &format!("/v1/workspaces/{ws}/memories/{id}/history{inc}"),
        None,
        None,
    )?;
    ctx.print(&r, || {
        lines(&r["items"], |e| {
            let mut t = format!(
                "r{} {:<7} {}  commit {} (seq {}) by {}  \"{}\"\n    title: {}",
                e["revision"],
                s(&e["op"]),
                s(&e["commit"]["created_at"]),
                s(&e["commit"]["commit_id"]),
                e["commit"]["seq"],
                s(&e["commit"]["author"]),
                one_line(s(&e["commit"]["message"]), 60),
                one_line(s(&e["title"]), 80)
            );
            if p.flag("content") {
                t += &format!("\n    content: {}", one_line(s(&e["content"]), 200));
            }
            t
        })
    });
    Ok(())
}

fn usage() -> &'static str {
    "kaiwen-memory: local, private memory for AI agents

Usage: kaiwen-memory <command> [options]

Setup:      init [--normalization none|turkic|turkic_ascii] [--prefix-len N]
Daemon:     start [--port N] | stop | status | doctor | resources [--model-package-mb N] [--model-ram-mb N] | serve (foreground)
Indexing:   index status|pause|resume | index spaces --workspace W | index activate --workspace W --space S
            index create-space --workspace W --package DIR   (needs a build with --features inference)
Admin:      principal create <name> --kind user|agent [--admin] [--token-out FILE]
            grant --workspace W --principal ID [--read] [--write] [--verify] [--admin]
            session purge <id> --workspace W [--conversation REF,..] --dry-run | --confirm <token>
            redact --workspace W [--session ID] [--memories ID,..] ... --dry-run | --confirm <token>
            candidate list|approve <id>|reject <id> --workspace W [--state pending]
            reindex | compact | backup <file> | backups list|delete <name> --confirm <name>
            restore <file> --to <new dir> [--purge-ledger <file>]   (verified against the vault given by --dir)
            ledger status | ledger upgrade | ledger verify <file> --receipt <file>
            lineage status | select [--receipt F] | adopt --from <vault in use> | add-anchor <dir>
            lineage reestablish --lineage ID [--receipt F | --anchor-copy F]   (owner, daemon stopped)
Structure:  workspace create <name> | workspace list
            project create <name> --workspace W | project list --workspace W
Memory:     remember --workspace W --title T [--content C | --content-file F | --stdin]
                     [--project P] [--kind K] [--importance N] [--pin] [--confirmed]
            get <id> --workspace W
            list --workspace W [--project P] [--archived] [--limit N] [--cursor C]
            update <id> --workspace W --expected-revision N [--title T] [--content C] ...
            archive <id> --workspace W --expected-revision N
            recall <query...> --workspace W [--project P] [--limit N]
            history <id> --workspace W [--content]
Versions:   log --workspace W [--memory ID] | show <commit> | diff <id>|--commit REF | blame <id>
            revert <id> --to N --expected-revision R | revert --commit REF   (always a NEW commit)
            tag create <name> [--commit REF] | tag list
Evidence:   evidence add <id> --kind K --reference R | evidence list <id> | evidence verify <ev> --state S
Relations:  relation add --kind K --from ID --to ID [--track revision|identity] | list | remove <rel>
Validity:   impact <id> --proposal update|archive|revert|revalidate|revert_commit ...  (read-only preview)
            revalidate <id> --expected-revision N     (--impact-token T on update/archive/revert)
            list/recall accept --validity current|needs_review|disputed|superseded|any
Events:     event submit (--file F | --stdin) | status <id> | list [--state S] | process | resolve <id> --action retry|reject
            capture <file> --session S   (only inside capture.allowed_roots)
Sessions:   session create [--project P] [--client-type T] | list | get|resume|reset <id> | end <id> [--interrupted]
            checkpoint create --session S (--file F | --stdin) | get <id> | list [--session S]
            handoff <checkpoint> [--destination D]
Context:    context compile --session S [--query Q] [--project P] [--profile NAME] [--budget-tokens N]
                    [--max-bytes N] [--destination D] [--historical]
            context delta --base <context> --session S ... | receipt <id> | replay <id>
            context delivery <id> --state dispatched|confirmed|unknown
Sharing:    sharing show | provider <name> <level> | bind <principal> <destination> | label <memory> <privacy>
Tokens:     token rotate [--principal ID] [--token-out FILE] | token reset-owner (offline recovery)
            principal revoke <id>

Agents:     connect|disconnect claude-code|codex ... [--dry-run]
            consent list|allow|revoke claude-code|codex [SESSION]   (nothing is captured until allowed)
            consent operations claude-code|codex [OPERATION] [--pending]
            consent recover claude-code|codex OPERATION (--file F | --stdin)   (the original tool arguments, as JSON)
            integration doctor|rotate|package claude-code|codex
Info:       version [--json]   (also --version; no vault or daemon needed)
Global:     --dir <path>   --json   --token-file <path>
Environment: KAIWEN_MEMORY_DIR, KAIWEN_MEMORY_TOKEN
The data directory defaults to the per-user application data folder; tokens are never accepted as arguments."
}

fn globals(rest: &[String]) -> (Option<String>, bool, Option<String>) {
    let (mut dir, mut json, mut token_file) = (None, false, None);
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--dir" => dir = rest.get(i + 1).cloned(),
            "--token-file" => token_file = rest.get(i + 1).cloned(),
            "--json" => json = true,
            a if a.starts_with("--dir=") => dir = Some(a[6..].to_string()),
            a if a.starts_with("--token-file=") => token_file = Some(a[13..].to_string()),
            _ => {}
        }
        i += 1;
    }
    (dir, json, token_file)
}

fn run() -> R {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else {
        println!("{}", usage());
        return Ok(());
    };
    if matches!(cmd.as_str(), "help" | "--help" | "-h") {
        println!("{}", usage());
        return Ok(());
    }
    // version identities, without touching a vault or a daemon (WP-06C compatibility contract)
    if matches!(cmd.as_str(), "version" | "--version" | "-V") {
        let v = json!({
            "product": env!("CARGO_PKG_VERSION"),
            "api": memory_protocol::API_VERSION,
            "contract": memory_protocol::openapi::CONTRACT_VERSION,
            "schema": memory_storage::migrate::latest(),
            "target": std::env::consts::ARCH.to_string() + "-" + std::env::consts::OS,
        });
        if argv.iter().any(|a| a == "--json") {
            println!("{v}");
        } else {
            println!(
                "kaiwen-memory {} (api {}, contract {}, vault schema {})",
                v["product"].as_str().unwrap_or(""),
                v["api"].as_str().unwrap_or(""),
                v["contract"].as_str().unwrap_or(""),
                v["schema"]
            );
        }
        return Ok(());
    }
    let rest = &argv[1..];
    let (dir, json, token_file) = globals(rest);
    let dir = match dir.or_else(|| std::env::var("KAIWEN_MEMORY_DIR").ok()) {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => default_data_dir().map_err(err1)?,
    };
    let ctx = Ctx {
        dir,
        json,
        token_file: token_file.map(PathBuf::from),
    };
    match cmd.as_str() {
        "init" => cmd_init(&ctx, rest),
        "serve" => cmd_serve(&ctx, rest),
        "start" => cmd_start(&ctx, rest),
        "stop" => cmd_stop(&ctx, rest),
        "status" => cmd_status(&ctx, rest),
        "doctor" => cmd_doctor(&ctx, rest),
        "resources" => cmd_resources(&ctx, rest),
        "index" => indexing::cmd_index(&ctx, rest),
        "reindex" => cmd_reindex(&ctx, rest),
        "backup" => cmd_backup(&ctx, rest),
        "restore" => cmd_restore(&ctx, rest),
        "ledger" => cmd_ledger(&ctx, rest),
        "lineage" => cmd_lineage(&ctx, rest),
        "principal" => cmd_principal(&ctx, rest),
        "grant" => cmd_grant(&ctx, rest),
        "workspace" => cmd_workspace(&ctx, rest),
        "project" => cmd_project(&ctx, rest),
        "remember" => cmd_remember(&ctx, rest),
        "get" => cmd_get(&ctx, rest),
        "list" => cmd_list(&ctx, rest),
        "update" => cmd_update(&ctx, rest),
        "archive" => cmd_archive(&ctx, rest),
        "recall" => cmd_recall(&ctx, rest),
        "history" => cmd_history(&ctx, rest),
        "log" => m2::cmd_log(&ctx, rest),
        "show" => m2::cmd_show(&ctx, rest),
        "diff" => m2::cmd_diff(&ctx, rest),
        "blame" => m2::cmd_blame(&ctx, rest),
        "revert" => m2::cmd_revert(&ctx, rest),
        "revalidate" => m2::cmd_revalidate(&ctx, rest),
        "tag" => m2::cmd_tag(&ctx, rest),
        "evidence" => m2::cmd_evidence(&ctx, rest),
        "relation" => m2::cmd_relation(&ctx, rest),
        "impact" => m2::cmd_impact(&ctx, rest),
        "token" => m2::cmd_token(&ctx, rest),
        "event" => m3::cmd_event(&ctx, rest),
        "candidate" => m3::cmd_candidate(&ctx, rest),
        "capture" => m3::cmd_capture(&ctx, rest),
        "session" => m3::cmd_session(&ctx, rest),
        "redact" => m3::cmd_redact(&ctx, rest),
        "compact" => cmd_compact(&ctx, rest),
        "backups" => cmd_backups(&ctx, rest),
        "checkpoint" => m3::cmd_checkpoint(&ctx, rest),
        "handoff" => m3::cmd_handoff(&ctx, rest),
        "sharing" => m3::cmd_sharing(&ctx, rest),
        "context" => m3::cmd_context(&ctx, rest),
        "connect" => agent::cmd_connect(&ctx, rest),
        "disconnect" => agent::cmd_disconnect(&ctx, rest),
        "integration" => agent::cmd_integration(&ctx, rest),
        "consent" => agent::cmd_consent(&ctx, rest),
        "agent-hook" => agent::cmd_hook(&ctx, rest),
        "mcp-serve" => agent::cmd_mcp(&ctx, rest),
        other => Err(UsageError(format!(
            "unknown command {other:?}; run `kaiwen-memory help`"
        ))
        .into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", safe(&e.message));
            ExitCode::from(e.exit)
        }
    }
}
