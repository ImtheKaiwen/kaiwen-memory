//! End-to-end tests of the real `kaiwen-memory` binary against temporary SYNTHETIC vaults.
//! Every command goes CLI -> loopback daemon (a real detached process) -> service -> SQLite.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Out {
    fn json(&self) -> Value {
        serde_json::from_str(self.stdout.trim())
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.stdout))
    }
}

fn run_in(dir: &Path, args: &[&str]) -> Out {
    run_with_stdin(dir, args, None)
}

fn run_with_stdin(dir: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"));
    c.args(args)
        .arg("--dir")
        .arg(dir)
        .env_remove("KAIWEN_MEMORY_TOKEN")
        .env_remove("KAIWEN_MEMORY_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = c.spawn().unwrap();
    if let Some(s) = stdin {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    }
    let o = child.wait_with_output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into(),
        stderr: String::from_utf8_lossy(&o.stderr).into(),
    }
}

/// A synthetic vault with a (possibly running) daemon; stops the daemon on drop.
struct Vault {
    tmp: TempDir,
}

impl Vault {
    fn init() -> Vault {
        let tmp = TempDir::new().unwrap();
        let v = Vault { tmp };
        let o = v.run(&["init"]);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
        v
    }
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("vault")
    }
    fn run(&self, args: &[&str]) -> Out {
        run_in(&self.dir(), args)
    }
    fn ok(&self, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(&a);
        assert_eq!(
            o.code, 0,
            "{args:?}\nstdout: {}\nstderr: {}",
            o.stdout, o.stderr
        );
        o.json()
    }
    fn start(&self) {
        let o = self.run(&["start"]);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    }
    fn stop(&self) {
        let o = self.run(&["stop"]);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    }
    fn token(&self) -> String {
        std::fs::read_to_string(self.dir().join("credentials").join("owner.token")).unwrap()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = run_in(&self.dir(), &["stop"]);
    }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

#[test]
fn complete_end_to_end_flow_with_daemon_restart() {
    let v = Vault::init();
    assert!(v.dir().join("vault.db").is_file());
    assert_eq!(v.ok(&["status"])["running"], false);

    v.start();
    let st = v.ok(&["status"]);
    assert_eq!(st["running"], true);
    assert_eq!(st["health"]["status"], "ok");
    assert!(st["address"].as_str().unwrap().starts_with("127.0.0.1:"));

    // workspace + project
    let ws = s(&v.ok(&["workspace", "create", "Project Alpha"])["id"]);
    assert_eq!(v.ok(&["workspace", "list"])["items"][0]["id"], ws.as_str());
    let proj = s(&v.ok(&["project", "create", "backend", "--workspace", &ws])["id"]);
    assert_eq!(
        v.ok(&["project", "list", "--workspace", &ws])["items"][0]["id"],
        proj.as_str()
    );

    // create
    let created = v.ok(&[
        "remember",
        "--workspace",
        &ws,
        "--project",
        &proj,
        "--title",
        "Use SQLite",
        "--content",
        "WAL mode, synchronous FULL, single writer.",
        "--kind",
        "decision",
        "--importance",
        "80",
        "--pin",
    ]);
    let id = s(&created["memory"]["id"]);
    assert_eq!(
        (
            created["memory"]["revision"].as_u64(),
            created["commit"]["seq"].as_u64()
        ),
        (Some(1), Some(1))
    );

    // retrieve
    let got = v.ok(&["get", &id, "--workspace", &ws]);
    assert_eq!(
        (
            got["title"].as_str(),
            got["pinned"].as_bool(),
            got["verification"].as_str()
        ),
        (Some("Use SQLite"), Some(true), Some("unverified"))
    );

    // update with the expected revision
    let upd = v.ok(&[
        "update",
        &id,
        "--workspace",
        &ws,
        "--expected-revision",
        "1",
        "--content",
        "WAL mode, FULL sync, one writer thread.",
        "--message",
        "clarify",
    ]);
    assert_eq!(upd["memory"]["revision"], 2);
    assert_eq!(
        upd["commit"]["parent_commit_id"],
        created["commit"]["commit_id"]
    );

    // a stale update is a conflict with its own exit code and changes nothing
    let stale = v.run(&[
        "update",
        &id,
        "--workspace",
        &ws,
        "--expected-revision",
        "1",
        "--content",
        "stale",
    ]);
    assert_eq!(stale.code, 3, "{}", stale.stderr);
    assert!(stale.stderr.contains("CONFLICT"));

    // search (new text found, replaced text gone)
    let hits = v.ok(&["recall", "writer", "thread", "--workspace", &ws]);
    assert_eq!(hits["items"].as_array().unwrap().len(), 1);
    assert_eq!(hits["items"][0]["memory"]["id"], id.as_str());
    assert!(
        v.ok(&["recall", "synchronous", "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // list + history
    assert_eq!(
        v.ok(&["list", "--workspace", &ws, "--project", &proj])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let h = v.ok(&["history", &id, "--workspace", &ws, "--content"]);
    let items = h["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0]["content"],
        "WAL mode, synchronous FULL, single writer."
    );
    assert_eq!(items[1]["commit"]["message"], "clarify");

    // restart the daemon and verify persistence
    v.stop();
    assert_eq!(v.ok(&["status"])["running"], false);
    assert_ne!(
        v.run(&["get", &id, "--workspace", &ws]).code,
        0,
        "memory commands need a running daemon"
    );
    v.start();
    let again = v.ok(&["get", &id, "--workspace", &ws]);
    assert_eq!(
        (again["revision"].as_u64(), again["content"].as_str()),
        (Some(2), Some("WAL mode, FULL sync, one writer thread."))
    );
    assert_eq!(
        v.ok(&["history", &id, "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        v.ok(&["recall", "writer", "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let next = v.ok(&[
        "update",
        &id,
        "--workspace",
        &ws,
        "--expected-revision",
        "2",
        "--title",
        "Use SQLite (WAL)",
    ]);
    assert_eq!(
        next["commit"]["seq"], 3,
        "the commit chain continues after the restart"
    );

    // archive: hidden from recall and default listing, visible on request, history keeps everything
    let arch = v.ok(&[
        "archive",
        &id,
        "--workspace",
        &ws,
        "--expected-revision",
        "3",
        "--message",
        "superseded",
    ]);
    assert_eq!(arch["memory"]["status"], "archived");
    assert!(
        v.ok(&["recall", "writer", "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        v.ok(&["list", "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        v.ok(&["list", "--workspace", &ws, "--archived"])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        v.ok(&["history", &id, "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let status = v.ok(&["status"]);
    assert_eq!(
        (
            status["storage"]["memories"].as_u64(),
            status["storage"]["commits"].as_u64()
        ),
        (Some(1), Some(4))
    );
    assert_eq!(
        status["storage"]["synchronous"]
            .as_str()
            .map(|x| x.starts_with("FULL")),
        Some(true)
    );
    v.stop();
    assert!(!v.dir().join("runtime.json").exists());
}

#[test]
fn human_output_is_readable_and_terminal_safe() {
    let v = Vault::init();
    v.start();
    let ws = s(&v.ok(&["workspace", "create", "w"])["id"]);
    // content with an ANSI escape sequence and a title with control characters
    let evil = "line one\n\u{1b}[2J\u{1b}[31mRED\u{7}bell";
    v.ok(&[
        "remember",
        "--workspace",
        &ws,
        "--title",
        "plain title",
        "--content",
        evil,
    ]);
    let list = v.run(&["list", "--workspace", &ws]);
    assert_eq!(list.code, 0);
    let id = list.stdout.split_whitespace().next().unwrap().to_string();
    for out in [
        v.run(&["get", &id, "--workspace", &ws]),
        v.run(&["recall", "bell", "--workspace", &ws]),
        v.run(&["history", &id, "--workspace", &ws, "--content"]),
    ] {
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert!(
            !out.stdout.contains('\u{1b}') && !out.stdout.contains('\u{7}'),
            "stored content must not be able to drive the terminal: {:?}",
            out.stdout
        );
        assert!(out.stdout.contains("plain title") || out.stdout.contains("RED"));
    }
    let got = v.run(&["get", &id, "--workspace", &ws]);
    assert!(
        got.stdout
            .contains("verification: unverified (asserted by user)")
    );
    assert_eq!(
        v.run(&["recall", "zzzznothing", "--workspace", &ws])
            .stdout
            .trim(),
        "No matches."
    );
    // JSON mode returns the content byte-exact (it is data, not terminal output)
    assert_eq!(v.ok(&["get", &id, "--workspace", &ws])["content"], evil);
}

#[test]
fn input_from_files_and_stdin_and_unicode_round_trip() {
    let v = Vault::init();
    v.start();
    let ws = s(&v.ok(&["workspace", "create", "w"])["id"]);
    let text = "İstanbul'da çalışan ığdır şirketi: ÖĞRENCİ ışık 日本語 😀";
    let f = v.tmp.path().join("note.txt");
    std::fs::write(&f, text).unwrap();
    let a = v.ok(&[
        "remember",
        "--workspace",
        &ws,
        "--title",
        "dosya",
        "--content-file",
        f.to_str().unwrap(),
    ]);
    assert_eq!(
        v.ok(&[
            "get",
            a["memory"]["id"].as_str().unwrap(),
            "--workspace",
            &ws
        ])["content"],
        text
    );
    let o = run_with_stdin(
        &v.dir(),
        &[
            "remember",
            "--workspace",
            &ws,
            "--title",
            "stdin",
            "--stdin",
            "--json",
        ],
        Some(text),
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        v.ok(&[
            "get",
            o.json()["memory"]["id"].as_str().unwrap(),
            "--workspace",
            &ws
        ])["content"],
        text
    );
    assert_eq!(
        v.run(&[
            "remember",
            "--workspace",
            &ws,
            "--title",
            "x",
            "--content",
            "a",
            "--stdin"
        ])
        .code,
        2,
        "sources are mutually exclusive"
    );
    std::fs::write(&f, [0xff, 0xfe, 0xfd]).unwrap();
    assert_eq!(
        v.run(&[
            "remember",
            "--workspace",
            &ws,
            "--title",
            "x",
            "--content-file",
            f.to_str().unwrap()
        ])
        .code,
        1
    );
}

#[test]
fn idempotency_key_makes_a_cli_retry_a_no_op() {
    let v = Vault::init();
    v.start();
    let ws = s(&v.ok(&["workspace", "create", "w"])["id"]);
    let args = [
        "remember",
        "--workspace",
        &ws,
        "--title",
        "once",
        "--content",
        "x",
        "--idempotency-key",
        "same-key",
    ];
    let a = v.ok(&args);
    let b = v.ok(&args);
    assert_eq!(
        (a["replayed"].as_bool(), b["replayed"].as_bool()),
        (Some(false), Some(true))
    );
    assert_eq!(a["memory"]["id"], b["memory"]["id"]);
    assert_eq!(
        v.ok(&["list", "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let different = v.run(&[
        "remember",
        "--workspace",
        &ws,
        "--title",
        "other",
        "--content",
        "x",
        "--idempotency-key",
        "same-key",
    ]);
    assert_eq!(different.code, 1);
    assert!(different.stderr.contains("IDEMPOTENCY_MISMATCH"));
}

#[test]
fn secrets_never_travel_on_the_command_line_or_into_output() {
    let v = Vault::init();
    let token = v.token();
    for flag in ["--token", "--password", "--api-key"] {
        let o = v.run(&["workspace", "list", flag, "kwn_whatever"]);
        assert_eq!(o.code, 2, "{flag}");
        assert!(o.stderr.contains("unknown option"));
    }
    v.start();
    for args in [
        &["init"][..],
        &["status"],
        &["doctor"],
        &["workspace", "list"],
        &["start"],
    ] {
        let o = v.run(args);
        assert!(
            !o.stdout.contains(&token) && !o.stderr.contains(&token),
            "{args:?} printed the owner token"
        );
    }
    // a token from the environment works, a wrong one is refused, and neither is echoed
    let mut c = Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"));
    c.args(["workspace", "list", "--dir"])
        .arg(v.dir())
        .env("KAIWEN_MEMORY_TOKEN", &token)
        .env_remove("KAIWEN_MEMORY_DIR");
    assert!(c.output().unwrap().status.success());
    let mut c = Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"));
    c.args(["workspace", "list", "--dir"])
        .arg(v.dir())
        .env("KAIWEN_MEMORY_TOKEN", "kwn_wrong")
        .env_remove("KAIWEN_MEMORY_DIR");
    let o = c.output().unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("UNAUTHENTICATED"));
    assert!(!String::from_utf8_lossy(&o.stderr).contains("kwn_wrong"));
    // missing credentials produce an actionable error
    let o = v.run(&[
        "workspace",
        "list",
        "--token-file",
        v.tmp.path().join("nope").to_str().unwrap(),
    ]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("no credentials"));
    // the daemon log has no token either
    v.stop();
    let log = std::fs::read_to_string(v.dir().join("logs").join("daemon.log")).unwrap();
    assert!(!log.contains(&token));
}

#[test]
fn principals_and_grants_via_cli_enforce_workspace_isolation() {
    let v = Vault::init();
    v.start();
    let w1 = s(&v.ok(&["workspace", "create", "one"])["id"]);
    let w2 = s(&v.ok(&["workspace", "create", "two"])["id"]);
    let tf = v.tmp.path().join("bob.token");
    let p = v.ok(&[
        "principal",
        "create",
        "bob",
        "--kind",
        "user",
        "--token-out",
        tf.to_str().unwrap(),
    ]);
    assert!(
        !p.to_string().contains("kwn_"),
        "with --token-out the token is not printed"
    );
    v.ok(&[
        "grant",
        "--workspace",
        &w2,
        "--principal",
        p["principal_id"].as_str().unwrap(),
        "--read",
        "--write",
    ]);
    v.ok(&[
        "remember",
        "--workspace",
        &w1,
        "--title",
        "owner secret",
        "--content",
        "zebra",
    ]);
    let as_bob = |args: &[&str]| {
        let mut a = args.to_vec();
        a.extend(["--token-file", tf.to_str().unwrap()]);
        v.run(&a)
    };
    assert_eq!(as_bob(&["list", "--workspace", &w1]).code, 1);
    assert!(
        as_bob(&["list", "--workspace", &w1])
            .stderr
            .contains("NOT_FOUND")
    );
    assert_eq!(as_bob(&["recall", "zebra", "--workspace", &w1]).code, 1);
    assert_eq!(
        as_bob(&["remember", "--workspace", &w2, "--title", "mine"]).code,
        0
    );
    assert_eq!(
        as_bob(&["recall", "zebra", "--workspace", &w2, "--json"]).json()["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        as_bob(&["workspace", "create", "x"]).code,
        1,
        "only administrators create workspaces"
    );
    assert!(
        as_bob(&["workspace", "create", "x"])
            .stderr
            .contains("FORBIDDEN")
    );
    assert_eq!(
        as_bob(&["stop"]).code,
        1,
        "a non-admin cannot stop the daemon"
    );
    assert_eq!(v.ok(&["status"])["running"], true);
    // an agent principal cannot forge a decision
    let at = v.tmp.path().join("agent.token");
    let ap = v.ok(&[
        "principal",
        "create",
        "codex",
        "--kind",
        "agent",
        "--token-out",
        at.to_str().unwrap(),
    ]);
    v.ok(&[
        "grant",
        "--workspace",
        &w1,
        "--principal",
        ap["principal_id"].as_str().unwrap(),
        "--read",
        "--write",
        "--verify",
    ]);
    v.ok(&[
        "sharing",
        "bind",
        ap["principal_id"].as_str().unwrap(),
        "local",
        "--workspace",
        &w1,
    ]);
    let forged = v.run(&[
        "remember",
        "--workspace",
        &w1,
        "--title",
        "forged",
        "--kind",
        "decision",
        "--token-file",
        at.to_str().unwrap(),
    ]);
    assert_eq!(forged.code, 1);
    assert!(forged.stderr.contains("FORBIDDEN"));
    let proposal = v.run(&[
        "remember",
        "--workspace",
        &w1,
        "--title",
        "idea",
        "--kind",
        "proposal",
        "--json",
        "--token-file",
        at.to_str().unwrap(),
    ]);
    assert_eq!(proposal.json()["memory"]["source_kind"], "agent");
}

#[test]
fn usage_errors_are_reported_with_exit_code_2_and_change_nothing() {
    let v = Vault::init();
    v.start();
    let ws = s(&v.ok(&["workspace", "create", "w"])["id"]);
    for args in [
        vec!["nonsense"],
        vec!["remember", "--workspace", &ws],
        vec!["remember", "--title", "t"],
        vec!["get"],
        vec!["get", "../etc/passwd", "--workspace", &ws],
        vec!["get", "mem_x", "--workspace", "../x"],
        vec!["update", "mem_x", "--workspace", &ws],
        vec![
            "update",
            "mem_x",
            "--workspace",
            &ws,
            "--expected-revision",
            "abc",
        ],
        vec!["archive", "mem_x", "--workspace", &ws],
        vec!["recall", "--workspace", &ws],
        vec!["list", "--workspace", &ws, "--bogus"],
        vec!["workspace"],
        vec!["principal", "create", "x"],
        vec!["init", "--normalization", "klingon"],
    ] {
        let o = v.run(&args);
        assert_eq!(o.code, 2, "{args:?}: {}", o.stderr);
        assert!(
            o.stderr.starts_with("error: usage:"),
            "{args:?}: {}",
            o.stderr
        );
    }
    assert!(
        v.ok(&["list", "--workspace", &ws])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn init_start_and_doctor_behave_safely() {
    let v = Vault::init();
    // never reinitialise an existing vault
    let again = v.run(&["init"]);
    assert_eq!(again.code, 1);
    assert!(again.stderr.contains("already"));
    // synchronised folders are refused unless explicitly allowed
    let synced = TempDir::new()
        .unwrap()
        .path()
        .join("OneDrive")
        .join("kaiwen");
    let o = run_in(&synced, &["init"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(o.stderr.contains("synchronised"));
    assert!(!synced.exists());
    // start without a vault
    let empty = TempDir::new().unwrap();
    let o = run_in(&empty.path().join("none"), &["start"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("init"));
    // doctor, offline and while running
    let d = v.run(&["doctor"]);
    assert_eq!(d.code, 0, "{}{}", d.stdout, d.stderr);
    assert!(d.stdout.contains("[PASS] integrity_check") && d.stdout.contains("Result: healthy."));
    v.start();
    assert_eq!(v.run(&["doctor"]).code, 0);
    // starting twice is a no-op, and a second daemon cannot own the vault
    let second = v.ok(&["start"]);
    assert_eq!(second["already"], true);
    // exclusive commands refuse to run under a live daemon
    assert_eq!(v.run(&["reindex"]).code, 1);
    assert!(v.run(&["reindex"]).stderr.contains("stop"));
    v.stop();
    assert_eq!(
        v.run(&["stop"]).code,
        0,
        "stopping a stopped daemon is fine"
    );
    assert_eq!(v.ok(&["reindex"])["reindexed"], 0);
}

#[test]
fn backup_and_restore_through_the_cli_never_overwrite() {
    let v = Vault::init();
    v.start();
    let ws = s(&v.ok(&["workspace", "create", "w"])["id"]);
    for i in 0..5 {
        v.ok(&[
            "remember",
            "--workspace",
            &ws,
            "--title",
            &format!("m{i}"),
            "--content",
            &format!("backup zebra {i}"),
        ]);
    }
    let backup = v.tmp.path().join("snap.kwbackup");
    let b = v.ok(&["backup", backup.to_str().unwrap()]);
    assert!(b["bytes"].as_u64().unwrap() > 0);
    assert_eq!(
        v.run(&["backup", backup.to_str().unwrap()]).code,
        1,
        "an existing backup is never overwritten"
    );
    v.stop();
    // offline backup works as well
    let offline = v.tmp.path().join("offline.kwbackup");
    assert_eq!(v.run(&["backup", offline.to_str().unwrap()]).code, 0);

    // restoring over the active vault is refused, nothing changes
    let o = v.run(&[
        "restore",
        backup.to_str().unwrap(),
        "--to",
        v.dir().to_str().unwrap(),
    ]);
    assert_eq!(o.code, 1);
    assert!(
        o.stderr.contains("active vault")
            || o.stderr.contains("never overwritten")
            || o.stderr.contains("already"),
        "{}",
        o.stderr
    );

    // restore into a new directory with fresh credentials
    let new_dir = v.tmp.path().join("restored");
    let r = v.run(&[
        "restore",
        backup.to_str().unwrap(),
        "--to",
        new_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert_eq!(r.json()["purge_safety"], "verified_against_live_vault");
    // the unprotected flag no longer exists and nothing replaced it
    let gone = v.run(&[
        "restore",
        backup.to_str().unwrap(),
        "--to",
        v.tmp.path().join("never").to_str().unwrap(),
        "--no-purge-ledger",
    ]);
    assert_eq!(gone.code, 1);
    assert!(gone.stderr.contains("removed"), "{}", gone.stderr);
    let new_token =
        std::fs::read_to_string(new_dir.join("credentials").join("owner.token")).unwrap();
    assert_ne!(new_token, v.token());
    let started = run_in(&new_dir, &["start"]);
    assert_eq!(started.code, 0, "{}{}", started.stdout, started.stderr);
    let list = run_in(&new_dir, &["recall", "zebra", "--workspace", &ws, "--json"]);
    assert_eq!(list.code, 0, "{}", list.stderr);
    assert_eq!(list.json()["items"].as_array().unwrap().len(), 5);
    // the old token does not work against the restored vault
    let old = v.tmp.path().join("old.token");
    std::fs::write(&old, v.token()).unwrap();
    let denied = run_in(
        &new_dir,
        &["workspace", "list", "--token-file", old.to_str().unwrap()],
    );
    assert_eq!(denied.code, 1);
    assert!(denied.stderr.contains("UNAUTHENTICATED"));
    assert_eq!(run_in(&new_dir, &["stop"]).code, 0);
    // restoring into a populated directory is refused
    let o = run_in(
        &new_dir,
        &[
            "restore",
            backup.to_str().unwrap(),
            "--to",
            new_dir.to_str().unwrap(),
        ],
    );
    assert_eq!(o.code, 1);
    // corrupt backup
    let mut bytes = std::fs::read(&backup).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    let bad = v.tmp.path().join("bad.kwbackup");
    std::fs::write(&bad, bytes).unwrap();
    std::fs::copy(
        backup.with_extension("kwbackup.manifest.json"),
        bad.with_extension("kwbackup.manifest.json"),
    )
    .ok();
    let target = v.tmp.path().join("from-bad");
    let o = v.run(&[
        "restore",
        bad.to_str().unwrap(),
        "--to",
        target.to_str().unwrap(),
    ]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("checksum"), "{}", o.stderr);
    assert!(!target.join("vault.db").exists());
}

#[test]
fn ledger_commands_report_a_historical_receipt_and_never_claim_freshness() {
    let v = Vault::init();
    let st = v.ok(&["ledger", "status"]);
    assert_eq!(st["format"], "kaiwen-purge-ledger/2");
    // a new vault's ledger holds its lineage's establishment and authority selection (ADR-0053)
    assert_eq!(st["seq"], 2);
    assert_eq!(st["recorded"], 0);
    assert_eq!(st["behind"], 0);
    assert!(
        st["receipt"]["lineage_id"].is_string(),
        "a receipt names its lineage"
    );
    let up = v.ok(&["ledger", "upgrade"]);
    assert_eq!(up["written"], false, "nothing to record");
    // a receipt verifies against a ledger file; with no ledger file the command fails cleanly
    let receipt = v.tmp.path().join("receipt.json");
    std::fs::write(&receipt, st["receipt"].to_string()).unwrap();
    let missing = v.tmp.path().join("none.jsonl");
    let o = v.run(&[
        "ledger",
        "verify",
        missing.to_str().unwrap(),
        "--receipt",
        receipt.to_str().unwrap(),
    ]);
    assert_eq!(o.code, 1);
    assert_eq!(v.run(&["ledger", "bogus"]).code, 2);
}

/// WP-05B owner workflow through the real binary: an anchor directory inside the vault is refused
/// at `init`; `lineage status` reports the identity; a restore is a new lineage that is not the
/// vault in use until `lineage adopt`, which is refused while the daemon owns the vault.
#[test]
fn lineage_owner_workflow_through_the_cli() {
    let bin = env!("CARGO_BIN_EXE_kaiwen-memory");
    let t = TempDir::new().unwrap();
    // an anchor root inside the vault directory: refused, nothing is made a vault
    let bad = t.path().join("bad");
    let o = Command::new(bin)
        .args(["init", "--json", "--dir"])
        .arg(&bad)
        .env("KAIWEN_ANCHOR_DIR", bad.join("anchors"))
        .env_remove("KAIWEN_MEMORY_DIR")
        .output()
        .unwrap();
    assert_ne!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stderr).contains("ANCHOR_LOCATION_UNSAFE"));
    // the normal case
    let live = t.path().join("live");
    assert_eq!(run_in(&live, &["init", "--json"]).code, 0);
    let s = run_in(&live, &["lineage", "status", "--json"]).json();
    assert_eq!(s["identity"]["origin"], "init");
    assert_eq!(s["state"]["state"], "consistent");
    assert_eq!(s["authority"]["authority"], "authoritative");
    let backup = t.path().join("b.kwbackup");
    let o = run_in(&live, &["backup", backup.to_str().unwrap()]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let restored = t.path().join("restored");
    let o = run_in(
        &live,
        &[
            "restore",
            backup.to_str().unwrap(),
            "--to",
            restored.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let p = o.json();
    assert_eq!(
        p["protection"]["parent_lineage_id"],
        s["identity"]["lineage_id"]
    );
    let rs = run_in(&restored, &["lineage", "status", "--json"]).json();
    assert_eq!(rs["identity"]["origin"], "restore");
    assert_eq!(rs["authority"]["authority"], "not_authoritative");
    // adoption needs the vault in use stopped: refused while something owns it
    let held =
        memory_storage::acquire_daemon_lock(&memory_storage::VaultPaths::new(&live)).unwrap();
    let o = run_in(
        &restored,
        &[
            "lineage",
            "adopt",
            "--from",
            live.to_str().unwrap(),
            "--json",
        ],
    );
    assert_ne!(o.code, 0);
    drop(held);
    let o = run_in(
        &restored,
        &[
            "lineage",
            "adopt",
            "--from",
            live.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.json()["from_lineage_id"], s["identity"]["lineage_id"]);
    let rs = run_in(&restored, &["lineage", "status", "--json"]).json();
    assert_eq!(rs["authority"]["authority"], "authoritative");
    let ls = run_in(&live, &["lineage", "status", "--json"]).json();
    assert_eq!(ls["authority"]["authority"], "not_authoritative");
}

/// WP-06C: the version identities are printed without a vault or a daemon.
#[test]
fn version_reports_product_api_contract_and_schema_without_a_vault() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"))
        .args(["version", "--json"])
        .env("KAIWEN_MEMORY_DIR", "Z:/definitely/not/a/vault")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["product"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["api"], "v1");
    assert_eq!(v["contract"], memory_protocol::openapi::CONTRACT_VERSION);
    assert_eq!(v["schema"], memory_storage::migrate::latest());
    let plain = std::process::Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&plain.stdout).starts_with("kaiwen-memory "));
}
