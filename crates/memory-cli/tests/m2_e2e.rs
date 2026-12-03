//! End-to-end M2 scenario with the real `kaiwen-memory` binary and a detached daemon on a
//! temporary SYNTHETIC vault: decision, dependents, evidence, impact preview, guarded update,
//! affected memories, validity-aware recall, commit/diff/blame, safe revert, restart persistence.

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
            .unwrap_or_else(|e| panic!("not JSON ({e}): {} / {}", self.stdout, self.stderr))
    }
}

fn run_in(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Out {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kaiwen-memory"));
    c.args(args)
        .arg("--dir")
        .arg(dir)
        .env_remove("KAIWEN_MEMORY_TOKEN")
        .env_remove("KAIWEN_MEMORY_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());
    for (k, v) in envs {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into(),
        stderr: String::from_utf8_lossy(&o.stderr).into(),
    }
}

struct Vault {
    tmp: TempDir,
}

impl Vault {
    fn init() -> Vault {
        let v = Vault {
            tmp: TempDir::new().unwrap(),
        };
        assert_eq!(v.run(&["init"]).code, 0);
        v
    }
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("vault")
    }
    fn run(&self, args: &[&str]) -> Out {
        run_in(&self.dir(), args, &[])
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
        assert_eq!(self.run(&["stop"]).code, 0);
    }
}

impl Vault {
    /// Put a token file back at the default location so cleanup (`stop` on drop) can authenticate.
    fn start_with_token_file_fix(&self, good: &Path) {
        std::fs::copy(good, self.dir().join("credentials").join("owner.token")).unwrap();
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = run_in(&self.dir(), &["stop"], &[]);
    }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

#[test]
fn complete_version_evidence_dependency_scenario_with_daemon_restart() {
    let v = Vault::init();
    v.start();
    let ws = s(&v.ok(&["workspace", "create", "Codec Project"])["id"]);
    let w = ["--workspace", ws.as_str()];
    let cmd = |a: &[&str]| -> Value {
        let mut all: Vec<&str> = a.to_vec();
        all.extend(w);
        v.ok(&all)
    };

    // 1. a decision (user authority, confirmed)
    let decision = cmd(&[
        "remember",
        "--title",
        "Codec decision",
        "--content",
        "Use codec X for all audio.",
        "--kind",
        "decision",
        "--confirmed",
    ]);
    let did = s(&decision["memory"]["id"]);
    assert_eq!(decision["memory"]["verification"], "user_confirmed");
    // 2. dependent memories: token format depends on the decision, the benchmark on the token format,
    //    plus an unrelated fact and a mere neighbour
    let token = s(&cmd(&[
        "remember",
        "--title",
        "Token format",
        "--content",
        "Tokens follow codec X framing.",
    ])["memory"]["id"]);
    let bench = s(&cmd(&[
        "remember",
        "--title",
        "Benchmark",
        "--content",
        "Benchmark measured with the X token format.",
    ])["memory"]["id"]);
    let hw = s(&cmd(&[
        "remember",
        "--title",
        "Hardware",
        "--content",
        "Training uses one GPU.",
    ])["memory"]["id"]);
    let near = s(&cmd(&[
        "remember",
        "--title",
        "Neighbour",
        "--content",
        "Codec X was discussed on Monday.",
    ])["memory"]["id"]);
    let r1 = cmd(&[
        "relation",
        "add",
        "--kind",
        "depends_on",
        "--from",
        &token,
        "--to",
        &did,
    ]);
    assert_eq!(
        r1["relation"]["bound_revision"], 1,
        "dependencies bind the support's current revision by default"
    );
    cmd(&[
        "relation",
        "add",
        "--kind",
        "depends_on",
        "--from",
        &bench,
        "--to",
        &token,
    ]);
    cmd(&[
        "relation",
        "add",
        "--kind",
        "related_to",
        "--from",
        &near,
        "--to",
        &did,
    ]);
    // 3. evidence: the user approves the decision, a test result is attached and verified
    let ev_d = cmd(&[
        "evidence",
        "add",
        &did,
        "--kind",
        "user_decision",
        "--reference",
        "chat 2026-12-03 #41",
    ]);
    assert_eq!(ev_d["evidence"]["state"], "user_approved");
    let ev_t = cmd(&[
        "evidence",
        "add",
        &token,
        "--kind",
        "test_result",
        "--reference",
        "ci run 7",
        "--digest",
        &"ab".repeat(32),
    ]);
    assert_eq!(
        ev_t["evidence"]["state"], "asserted",
        "a digest alone proves nothing"
    );
    let evid = s(&ev_t["evidence"]["id"]);
    let verified = cmd(&[
        "evidence",
        "verify",
        &evid,
        "--state",
        "verified",
        "--note",
        "log checked",
    ]);
    assert_eq!(verified["evidence"]["state"], "verified");
    let got = cmd(&["get", &token]);
    assert_eq!(got["evidence_summary"]["tool_verified"], true);

    // 4. preview the change: read-only
    let before_log = cmd(&["log"])["items"].as_array().unwrap().len();
    let prev = cmd(&[
        "impact",
        &did,
        "--proposal",
        "update",
        "--expected-revision",
        "1",
        "--content",
        "Use codec Y for all audio.",
    ]);
    assert_eq!(prev["direct_dependents"].as_array().unwrap().len(), 1);
    assert_eq!(prev["direct_dependents"][0]["memory_id"], token.as_str());
    assert_eq!(
        prev["transitive_dependents"][0]["memory_id"],
        bench.as_str()
    );
    assert!(
        prev["proposed_validity_changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["to"] == "needs_review")
    );
    assert_eq!(
        cmd(&["log"])["items"].as_array().unwrap().len(),
        before_log,
        "preview wrote nothing"
    );
    let human = v.run(&[
        "impact",
        &did,
        "--proposal",
        "update",
        "--expected-revision",
        "1",
        "--content",
        "Use codec Y for all audio.",
        "--workspace",
        &ws,
    ]);
    assert_eq!(human.code, 0);
    assert!(
        human.stdout.contains("nothing was changed")
            && human.stdout.contains("transitive dependents (1)")
            && human.stdout.contains("state token"),
        "{}",
        human.stdout
    );
    let tok = s(&prev["state_token"]);

    // 5. the guarded update: a stale token is refused, the fresh one accepted
    let extra = s(&cmd(&[
        "remember",
        "--title",
        "Late dependent",
        "--content",
        "added after the preview",
    ])["memory"]["id"]);
    cmd(&[
        "relation",
        "add",
        "--kind",
        "depends_on",
        "--from",
        &extra,
        "--to",
        &did,
    ]);
    let stale = v.run(&[
        "update",
        &did,
        "--expected-revision",
        "1",
        "--content",
        "Use codec Y for all audio.",
        "--impact-token",
        &tok,
        "--workspace",
        &ws,
    ]);
    assert_eq!(stale.code, 1, "{}", stale.stderr);
    assert!(stale.stderr.contains("STALE_PREVIEW"), "{}", stale.stderr);
    let prev2 = cmd(&[
        "impact",
        &did,
        "--proposal",
        "update",
        "--expected-revision",
        "1",
        "--content",
        "Use codec Y for all audio.",
    ]);
    assert_eq!(prev2["direct_dependents"].as_array().unwrap().len(), 2);
    let upd = cmd(&[
        "update",
        &did,
        "--expected-revision",
        "1",
        "--content",
        "Use codec Y for all audio.",
        "--message",
        "switch codec",
        "--impact-token",
        &s(&prev2["state_token"]),
    ]);
    assert_eq!(upd["memory"]["revision"], 2);
    assert_eq!(
        upd["validity_changes"].as_array().unwrap().len(),
        3,
        "token format, benchmark and the late dependent"
    );
    assert_eq!(
        upd["memory"]["verification"], "unverified",
        "changing a confirmed decision withdraws the confirmation"
    );

    // 6. inspect the affected memories
    for id in [&token, &bench, &extra] {
        assert_eq!(cmd(&["get", id])["validity"], "needs_review", "{id}");
    }
    let flagged = cmd(&["get", &bench]);
    assert_eq!(
        flagged["validity_marks"][0]["reason"],
        "support_needs_review"
    );
    assert_eq!(
        flagged["validity_marks"][0]["path"]
            .as_array()
            .unwrap()
            .len(),
        3,
        "decision -> token format -> benchmark"
    );
    for id in [&hw, &near, &did] {
        assert_eq!(
            cmd(&["get", id])["validity"],
            "current",
            "{id}: unrelated records are untouched"
        );
    }
    assert_eq!(cmd(&["get", &bench])["body_unchanged"], Value::Null);
    assert_eq!(
        cmd(&["list", "--validity", "needs_review"])["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // 7. current retrieval does not present stale dependents as current facts
    let current: Vec<String> = cmd(&["recall", "codec"])["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| s(&h["memory"]["id"]))
        .collect();
    assert!(current.contains(&did) && current.contains(&near));
    assert!(
        !current.contains(&token) && !current.contains(&bench),
        "{current:?}"
    );
    let any = cmd(&["recall", "codec", "--validity", "any"])["items"]
        .as_array()
        .unwrap()
        .len();
    assert!(any > current.len());
    let human_get = v.run(&["get", &bench, "--workspace", &ws]);
    assert!(
        human_get.stdout.contains("validity: needs_review")
            && human_get.stdout.contains("support_needs_review"),
        "{}",
        human_get.stdout
    );

    // 8. commit, diff, blame
    let log = cmd(&["log", "--memory", &did]);
    let c_upd = s(&log["items"][0]["commit"]["commit_id"]);
    assert_eq!(log["items"][0]["commit"]["message"], "switch codec");
    let shown = cmd(&["show", &c_upd]);
    assert!(
        shown["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "validity_marked")
    );
    let cd = cmd(&["diff", "--commit", &c_upd]);
    assert_eq!(cd["memories"][0]["diff"]["semantic"], true);
    let md = cmd(&["diff", &did, "--from", "1", "--to", "2"]);
    assert!(
        md["diff"]["content_lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["op"] == "add" && l["text"].as_str().unwrap().contains("codec Y"))
    );
    let human_diff = v.run(&["diff", &did, "--workspace", &ws]);
    assert!(
        human_diff.stdout.contains("+ Use codec Y") && human_diff.stdout.contains("- Use codec X"),
        "{}",
        human_diff.stdout
    );
    let blame = cmd(&["blame", &did]);
    let content_blame = blame["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["field"] == "content")
        .unwrap();
    assert_eq!(
        (
            content_blame["revision"].as_u64(),
            content_blame["message"].as_str()
        ),
        (Some(2), Some("switch codec"))
    );
    cmd(&[
        "tag",
        "create",
        "after-switch",
        "--message",
        "codec switched",
    ]);
    assert_eq!(cmd(&["tag", "list"])["items"][0]["name"], "after-switch");
    assert_eq!(
        cmd(&["show", "after-switch"])["commit"]["seq"],
        cmd(&["show", "head"])["commit"]["seq"]
    );

    // 9. safe revert: a new commit, history intact, nothing silently overwritten
    let reverted = cmd(&[
        "revert",
        &did,
        "--to",
        "1",
        "--expected-revision",
        "2",
        "--message",
        "back to codec X",
    ]);
    assert_eq!(reverted["memory"]["revision"], 3);
    assert_eq!(reverted["memory"]["content"], "Use codec X for all audio.");
    assert_eq!(
        reverted["memory"]["verification"], "unverified",
        "the old confirmation does not come back by itself"
    );
    let hist = cmd(&["history", &did, "--content"]);
    assert_eq!(hist["items"].as_array().unwrap().len(), 3);
    assert_eq!(hist["items"][1]["content"], "Use codec Y for all audio.");
    // reverting the old update commit now conflicts (the decision moved on)
    let conflict = v.run(&["revert", "--commit", &c_upd, "--workspace", &ws]);
    assert_eq!(conflict.code, 1);
    assert!(
        conflict.stderr.contains("REVERT_CONFLICT"),
        "{}",
        conflict.stderr
    );
    // revalidation brings a reviewed dependent back (its support, the decision, is current again)
    let reval = cmd(&["revalidate", &token, "--expected-revision", "1"]);
    assert_eq!(reval["memory"]["validity"], "current");
    assert_eq!(
        cmd(&["get", &bench])["validity"],
        "needs_review",
        "its own dependents stay flagged until they are reviewed"
    );

    // 10. restart the daemon: everything persists
    let head_before = cmd(&["show", "head"])["commit"]["commit_id"].clone();
    v.stop();
    v.start();
    assert_eq!(cmd(&["show", "head"])["commit"]["commit_id"], head_before);
    assert_eq!(cmd(&["get", &did])["revision"], 3);
    assert_eq!(cmd(&["get", &bench])["validity"], "needs_review");
    assert_eq!(cmd(&["get", &token])["validity"], "current");
    assert_eq!(
        cmd(&["evidence", "list", &token, "--revision", "1"])["items"][0]["state"],
        "verified"
    );
    assert_eq!(
        cmd(&["relation", "list", "--memory", &token, "--removed"])["items"]
            .as_array()
            .unwrap()
            .len(),
        3,
        "two relation revisions after rebinding plus the dependency of the benchmark"
    );
    assert_eq!(cmd(&["tag", "list"])["items"].as_array().unwrap().len(), 1);
    // a stale revert (based on revision 2) is a conflict with its own exit code, after the restart too
    let stale = v.run(&[
        "revert",
        &did,
        "--to",
        "1",
        "--expected-revision",
        "2",
        "--workspace",
        &ws,
    ]);
    assert_eq!(stale.code, 3, "{}", stale.stderr);
}

#[test]
fn token_rotation_and_revocation_through_the_cli() {
    let v = Vault::init();
    v.start();
    let tf = v.dir().join("credentials").join("owner.token");
    let old = std::fs::read_to_string(&tf).unwrap();
    // rotating the owner's own token replaces the token file; the old token stops working at once
    let r = v.ok(&["token", "rotate"]);
    assert!(r["token_file"].as_str().is_some());
    let new = std::fs::read_to_string(&tf).unwrap();
    assert_ne!(old, new);
    assert!(
        !r.to_string().contains(new.trim()) && !r.to_string().contains(old.trim()),
        "tokens are never printed"
    );
    assert_eq!(
        v.run(&["workspace", "list"]).code,
        0,
        "the CLI uses the new token file"
    );
    let stale_file = v.tmp.path().join("old.token");
    std::fs::write(&stale_file, &old).unwrap();
    let denied = v.run(&[
        "workspace",
        "list",
        "--token-file",
        stale_file.to_str().unwrap(),
    ]);
    assert_eq!(denied.code, 1);
    assert!(denied.stderr.contains("UNAUTHENTICATED"));
    // rotate with the token supplied through the environment needs an explicit destination
    let o = run_in(
        &v.dir(),
        &["token", "rotate"],
        &[("KAIWEN_MEMORY_TOKEN", new.trim())],
    );
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("--token-out"));
    // a second principal: rotation by the owner into a new file, then revocation
    let tok = v.tmp.path().join("bob.token");
    let p = v.ok(&[
        "principal",
        "create",
        "bob",
        "--kind",
        "user",
        "--token-out",
        tok.to_str().unwrap(),
    ]);
    let bob = s(&p["principal_id"]);
    let bob_new = v.tmp.path().join("bob2.token");
    v.ok(&[
        "token",
        "rotate",
        "--principal",
        &bob,
        "--token-out",
        bob_new.to_str().unwrap(),
    ]);
    assert_eq!(
        v.run(&[
            "token",
            "rotate",
            "--principal",
            &bob,
            "--token-out",
            bob_new.to_str().unwrap()
        ])
        .code,
        1,
        "never overwrites an existing file"
    );
    assert_eq!(
        v.run(&["workspace", "list", "--token-file", tok.to_str().unwrap()])
            .code,
        1,
        "the first bob token is dead"
    );
    assert_eq!(
        v.run(&[
            "workspace",
            "list",
            "--token-file",
            bob_new.to_str().unwrap()
        ])
        .code,
        0
    );
    v.ok(&["principal", "revoke", &bob]);
    assert_eq!(
        v.run(&[
            "workspace",
            "list",
            "--token-file",
            bob_new.to_str().unwrap()
        ])
        .code,
        1
    );
    assert_eq!(v.run(&["principal", "revoke", &bob]).code, 1);
    // the owner cannot lock themselves out
    let me = v.ok(&[
        "token",
        "rotate",
        "--token-out",
        v.tmp.path().join("owner2.token").to_str().unwrap(),
    ]);
    assert!(me["principal_id"].as_str().is_some());
    // the default token file now holds a dead token (the new one went to --token-out): stop with the new one
    let owner2 = v.tmp.path().join("owner2.token");
    assert_eq!(
        v.run(&["stop"]).code,
        1,
        "stopping with the rotated-away token file is refused"
    );
    assert_eq!(
        v.run(&["stop", "--token-file", owner2.to_str().unwrap()])
            .code,
        0
    );
    v.start_with_token_file_fix(&owner2);
    // offline recovery: refused while the daemon runs, issues a new owner token when it is stopped
    v.start();
    assert_eq!(
        v.run(&["token", "reset-owner"]).code,
        1,
        "refused while the daemon runs"
    );
    v.stop();
    let before = std::fs::read_to_string(&tf).unwrap();
    let reset = v.ok(&["token", "reset-owner"]);
    assert!(reset["token_file"].as_str().is_some());
    let after = std::fs::read_to_string(&tf).unwrap();
    assert_ne!(before, after);
    assert!(!reset.to_string().contains(after.trim()));
    v.start();
    assert_eq!(
        v.run(&["workspace", "list"]).code,
        0,
        "the recovered owner token works"
    );
    assert_eq!(
        v.run(&[
            "workspace",
            "list",
            "--token-file",
            owner2.to_str().unwrap()
        ])
        .code,
        1,
        "the previous token is dead"
    );
    // doctor reports the credential permissions with the same-user caveat
    let d = v.run(&["doctor"]);
    assert!(d.stdout.contains("credential permissions"), "{}", d.stdout);
}
