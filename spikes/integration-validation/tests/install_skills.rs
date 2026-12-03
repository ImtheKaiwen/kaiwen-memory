//! Installation safety on SYNTHETIC configuration files, shell quoting, version policy, and the
//! canonical skill source with generated client layouts. Nothing here touches a real client
//! configuration.

use kaiwen_integration_spike::adapters::Client;
use kaiwen_integration_spike::installer::{
    ApplyError, InstallError, Level, MANAGED, Spec, Target, apply, assess_version, plan_install,
    plan_uninstall, rollback,
};
use kaiwen_integration_spike::shellquote::{
    QuoteError, parse_windows_cmdline, posix_command_string, quote_posix_arg, quote_windows_arg,
    windows_command_string,
};
use kaiwen_integration_spike::skills::{
    Drift, Layout, check_drift, generate, list_skill_dirs, parse_frontmatter, source_digest,
    validate_skill_dir,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn spec() -> Spec {
    Spec {
        exe: "C:\\Program Files\\Kaiwen Memory\\kaiwen memory.exe".into(),
        args: vec!["hook".into()],
        windows: true,
    }
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn managed_count(v: &Value) -> usize {
    v.to_string().matches(MANAGED).count()
}

// ------------------------------------------------------------------ quoting

#[test]
fn windows_quoting_round_trips_for_awkward_arguments() {
    let args: Vec<String> = [
        "plain",
        "has space",
        "C:\\Program Files\\Kaiwen Memory\\x.exe",
        "trailing\\",
        "trailing space\\",
        "two\\\\",
        "say \"hi\"",
        "back\\\\\"quote",
        "",
        "tab\there",
        "ünïcödé ışık",
        "a=b",
        "--flag=value with space",
    ]
    .map(String::from)
    .to_vec();
    let line = args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(parse_windows_cmdline(&line), args);
    let cmd = windows_command_string(
        "C:\\Program Files\\Kaiwen Memory\\kaiwen memory.exe",
        &["hook".into(), "--client".into(), "codex".into()],
    )
    .unwrap();
    assert_eq!(
        parse_windows_cmdline(&cmd),
        [
            "C:\\Program Files\\Kaiwen Memory\\kaiwen memory.exe",
            "hook",
            "--client",
            "codex"
        ]
    );
    assert!(cmd.starts_with("\"C:\\Program Files"));
}

#[test]
fn shell_metacharacters_fail_closed_instead_of_being_escaped() {
    for bad in [
        "C:\\a&b\\x.exe",
        "x | y",
        "a>b",
        "100%",
        "^caret",
        "bang!",
        "line\nbreak",
        "nul\0byte",
    ] {
        assert!(windows_command_string(bad, &[]).is_err(), "{bad:?}");
        assert!(
            windows_command_string("ok.exe", &[bad.to_string()]).is_err(),
            "{bad:?} as an argument"
        );
    }
    assert_eq!(
        windows_command_string("a&b.exe", &[]),
        Err(QuoteError::ShellMetacharacter('&'))
    );
    assert_eq!(windows_command_string("", &[]), Err(QuoteError::Empty));
}

#[test]
fn posix_quoting_handles_spaces_and_single_quotes() {
    assert_eq!(quote_posix_arg("plain/path-1.0"), "plain/path-1.0");
    assert_eq!(quote_posix_arg("a b"), "'a b'");
    assert_eq!(quote_posix_arg("it's"), "'it'\\''s'");
    assert_eq!(
        posix_command_string(
            "/opt/Kaiwen Memory/bin",
            &["hook".into(), "$(rm -rf /)".into()]
        )
        .unwrap(),
        "'/opt/Kaiwen Memory/bin' hook '$(rm -rf /)'"
    );
    assert_eq!(
        posix_command_string("x", &["a\nb".into()]),
        Err(QuoteError::ControlCharacter)
    );
}

// ------------------------------------------------------------------ hooks: Claude / Codex / Antigravity

const CLAUDE_EXISTING: &str = r#"{
  "permissions": {"allow": ["Bash(git status)"]},
  "hooks": {
    "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "user-policy.sh"}]}],
    "SessionStart": [{"matcher": "startup", "hooks": [{"type": "command", "command": "user-init.sh", "timeout": 5}]}]
  },
  "model": "synthetic"
}"#;

#[test]
fn claude_install_preserves_existing_hooks_and_key_order() {
    let before = parse(CLAUDE_EXISTING);
    let plan = plan_install(Target::ClaudeSettings, Some(CLAUDE_EXISTING), &spec()).unwrap();
    assert!(plan.changed && plan.added.contains(&"SessionStart".to_string()));
    let after = parse(&plan.after);
    // user entries untouched
    assert_eq!(after["permissions"], before["permissions"]);
    assert_eq!(after["model"], before["model"]);
    assert_eq!(after["hooks"]["PreToolUse"], before["hooks"]["PreToolUse"]);
    assert_eq!(
        after["hooks"]["SessionStart"][0],
        before["hooks"]["SessionStart"][0]
    );
    assert_eq!(
        after["hooks"]["SessionStart"].as_array().unwrap().len(),
        2,
        "managed group appended, user group kept"
    );
    // key order preserved (permissions, hooks, model) and the new events come after the user's
    let keys: Vec<&String> = after.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["permissions", "hooks", "model"]);
    let ev: Vec<&String> = after["hooks"].as_object().unwrap().keys().collect();
    assert_eq!(&ev[..2], ["PreToolUse", "SessionStart"]);
    // args form with a path that contains spaces: no shell quoting involved
    let h = &after["hooks"]["SessionStart"][1]["hooks"][0];
    assert_eq!(
        h["command"],
        "C:\\Program Files\\Kaiwen Memory\\kaiwen memory.exe"
    );
    assert!(h["args"].as_array().unwrap().iter().any(|a| a == MANAGED));
    assert_eq!(h["timeout"], 20);
    assert_eq!(
        after["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"], 2,
        "SessionEnd must fit its tiny budget"
    );
}

#[test]
fn installs_are_idempotent_and_uninstall_restores_the_original_semantics() {
    for (target, existing) in [
        (Target::ClaudeSettings, CLAUDE_EXISTING),
        (
            Target::CodexHooks,
            "{\"description\":\"mine\",\"hooks\":{\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"user-stop.py\"}]}]}}",
        ),
        (Target::ClaudeSettings, "{}"),
        (
            Target::AntigravityHooks,
            "{\"my-linter\":{\"PostToolUse\":[{\"matcher\":\"run_command\",\"hooks\":[{\"command\":\"./lint.sh\"}]}]}}",
        ),
    ] {
        let first = plan_install(target, Some(existing), &spec()).unwrap();
        assert!(first.changed);
        let second = plan_install(target, Some(&first.after), &spec()).unwrap();
        assert!(
            !second.changed && second.after == first.after && second.added.is_empty(),
            "{target:?}: second install must be a no-op"
        );
        let un = plan_uninstall(target, &first.after).unwrap();
        assert!(un.changed);
        assert_eq!(
            parse(&un.after),
            parse(existing),
            "{target:?}: uninstall leaves exactly the user's configuration"
        );
        assert_eq!(managed_count(&parse(&un.after)), 0);
        let again = plan_uninstall(target, &un.after).unwrap();
        assert!(!again.changed, "uninstall is idempotent");
    }
}

#[test]
fn codex_install_uses_a_safely_quoted_command_string_and_asks_for_trust() {
    let plan = plan_install(Target::CodexHooks, None, &spec()).unwrap();
    let v = parse(&plan.after);
    let cmd = v["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert_eq!(
        parse_windows_cmdline(cmd),
        [
            "C:\\Program Files\\Kaiwen Memory\\kaiwen memory.exe",
            "hook",
            "--client",
            "codex",
            MANAGED
        ]
    );
    assert_eq!(
        v["hooks"]["SessionStart"][0]["matcher"],
        "startup|resume|clear|compact"
    );
    assert!(
        plan.requires_user_action
            .iter()
            .any(|n| n.contains("trust")),
        "Codex skips untrusted hooks until the user reviews them"
    );
    // duplicate registration would make Codex run the hook twice: never add a second managed handler
    let twice = plan_install(Target::CodexHooks, Some(&plan.after), &spec()).unwrap();
    assert_eq!(managed_count(&parse(&twice.after)), managed_count(&v));
    // an unsafe executable path is refused rather than escaped
    let mut bad = spec();
    bad.exe = "C:\\Tools\\a&b\\kaiwen.exe".into();
    assert!(matches!(
        plan_install(Target::CodexHooks, None, &bad),
        Err(InstallError::Unsafe(_))
    ));
    assert!(
        matches!(
            plan_install(Target::ClaudeSettings, None, &bad),
            Err(InstallError::Unsafe(_))
        ),
        "fail closed for every client"
    );
}

#[test]
fn antigravity_install_adds_one_namespaced_group_and_never_overwrites_a_user_group() {
    let existing = r#"{"my-linter-hook":{"PostToolUse":[{"matcher":"run_command","hooks":[{"type":"command","command":"./scripts/lint.sh","timeout":10}]}]}}"#;
    let plan = plan_install(Target::AntigravityHooks, Some(existing), &spec()).unwrap();
    let v = parse(&plan.after);
    assert_eq!(v["my-linter-hook"], parse(existing)["my-linter-hook"]);
    assert!(
        v["kaiwen-memory"]["SessionStart"][0]["command"]
            .as_str()
            .unwrap()
            .contains(MANAGED),
        "simple handler list shape for SessionStart"
    );
    assert!(
        v["kaiwen-memory"]["PostToolUse"][0]["hooks"].is_array(),
        "matcher group shape for tool events"
    );
    assert!(
        v["kaiwen-memory"].get("SessionEnd").is_none(),
        "no SessionEnd hook exists for this client"
    );
    // a user group with our reserved name is a conflict
    let clash = r#"{"kaiwen-memory":{"Stop":[{"type":"command","command":"mine.sh"}]}}"#;
    assert!(matches!(
        plan_install(Target::AntigravityHooks, Some(clash), &spec()),
        Err(InstallError::Conflict(_))
    ));
}

#[test]
fn mcp_servers_are_preserved_and_conflicts_are_reported() {
    let existing = r#"{"mcpServers":{"github":{"command":"gh-mcp","args":["--read-only"]}}}"#;
    for target in [Target::ClaudeMcp, Target::AntigravityMcp] {
        let plan = plan_install(target, Some(existing), &spec()).unwrap();
        let v = parse(&plan.after);
        assert_eq!(
            v["mcpServers"]["github"],
            parse(existing)["mcpServers"]["github"]
        );
        assert!(
            v["mcpServers"]["kaiwen-memory"]["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a == MANAGED)
        );
        assert!(
            !plan_install(target, Some(&plan.after), &spec())
                .unwrap()
                .changed
        );
        assert_eq!(
            parse(&plan_uninstall(target, &plan.after).unwrap().after),
            parse(existing)
        );
        let clash = r#"{"mcpServers":{"kaiwen-memory":{"command":"someone-elses-server"}}}"#;
        assert!(matches!(
            plan_install(target, Some(clash), &spec()),
            Err(InstallError::Conflict(_))
        ));
    }
    // a vault with no MCP section gets one, and uninstall removes the section it created
    let plan = plan_install(Target::ClaudeMcp, None, &spec()).unwrap();
    assert_eq!(
        parse(
            &plan_uninstall(Target::ClaudeMcp, &plan.after)
                .unwrap()
                .after
        ),
        json!({})
    );
}

#[test]
fn codex_toml_is_patched_append_only_and_restored_exactly() {
    let existing = "# my codex config\nmodel = \"synthetic\"\n\n[mcp_servers.github]\ncommand = \"gh-mcp\"\nargs = [\"--read-only\"]\n";
    let plan = plan_install(Target::CodexMcpToml, Some(existing), &spec()).unwrap();
    assert!(
        plan.after.starts_with(existing),
        "existing text preserved byte for byte"
    );
    assert!(
        plan.after.contains("[mcp_servers.kaiwen-memory]")
            && plan.after.contains(
                "command = \"C:\\\\Program Files\\\\Kaiwen Memory\\\\kaiwen memory.exe\""
            )
    );
    assert!(plan.after.contains(MANAGED));
    let second = plan_install(Target::CodexMcpToml, Some(&plan.after), &spec()).unwrap();
    assert!(!second.changed);
    let un = plan_uninstall(Target::CodexMcpToml, &plan.after).unwrap();
    assert_eq!(
        un.after, existing,
        "uninstall restores the original text exactly"
    );
    assert!(
        !plan_uninstall(Target::CodexMcpToml, existing)
            .unwrap()
            .changed
    );
    // an unmanaged table with our name is a conflict
    let clash = "[mcp_servers.kaiwen-memory]\ncommand = \"other\"\n";
    assert!(matches!(
        plan_install(Target::CodexMcpToml, Some(clash), &spec()),
        Err(InstallError::Conflict(_))
    ));
    // structural problems we cannot patch around are refused
    for (bad, want_malformed) in [
        ("key = \"unterminated\n", true),
        ("[mcp_servers.x\ncommand = \"a\"\n", true),
        ("a = \"\"\"\nmulti\n\"\"\"\n", false),
    ] {
        let r = plan_install(Target::CodexMcpToml, Some(bad), &spec());
        if want_malformed {
            assert!(matches!(r, Err(InstallError::Malformed(_))), "{bad:?}");
        } else {
            assert!(
                matches!(r, Err(InstallError::UnsupportedShape(_))),
                "{bad:?}"
            );
        }
    }
    let unbalanced = format!(
        "{}\n[mcp_servers.kaiwen-memory]\n",
        kaiwen_integration_spike::installer::TOML_BEGIN
    );
    assert!(matches!(
        plan_install(Target::CodexMcpToml, Some(&unbalanced), &spec()),
        Err(InstallError::Malformed(_))
    ));
}

#[test]
fn malformed_or_unexpected_configuration_is_refused_without_a_plan() {
    for bad in [
        "{\"hooks\": {",
        "{\"hooks\": {},}",
        "// comment\n{}",
        "not json",
        "{\"a\":1} trailing",
    ] {
        assert!(
            matches!(
                plan_install(Target::ClaudeSettings, Some(bad), &spec()),
                Err(InstallError::Malformed(_))
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        plan_install(Target::ClaudeSettings, Some("[]"), &spec()),
        Err(InstallError::UnsupportedShape(_))
    ));
    assert!(matches!(
        plan_install(Target::ClaudeSettings, Some("{\"hooks\": []}"), &spec()),
        Err(InstallError::UnsupportedShape(_))
    ));
    assert!(matches!(
        plan_install(
            Target::CodexHooks,
            Some("{\"hooks\": {\"Stop\": {}}}"),
            &spec()
        ),
        Err(InstallError::UnsupportedShape(_))
    ));
    assert!(matches!(
        plan_install(Target::ClaudeMcp, Some("{\"mcpServers\": []}"), &spec()),
        Err(InstallError::UnsupportedShape(_))
    ));
    // a UTF-8 byte order mark (common on Windows) is tolerated
    assert!(
        plan_install(Target::ClaudeSettings, Some("\u{feff}{}"), &spec())
            .unwrap()
            .changed
    );
}

#[test]
fn apply_writes_a_verified_backup_and_rollback_restores_it() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, CLAUDE_EXISTING).unwrap();
    let plan = plan_install(Target::ClaudeSettings, Some(CLAUDE_EXISTING), &spec()).unwrap();
    // a dry run touches nothing
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CLAUDE_EXISTING);
    let applied = apply(&plan, &path).unwrap();
    let backup = applied.backup.clone().unwrap();
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        CLAUDE_EXISTING,
        "backup is an exact copy"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), plan.after);
    rollback(&applied, &plan).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CLAUDE_EXISTING);
    // a file changed after the dry run is never overwritten
    std::fs::write(&path, "{\"edited\": true}").unwrap();
    assert_eq!(
        apply(&plan, &path).unwrap_err(),
        ApplyError::ChangedSincePlanned
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\"edited\": true}"
    );
    // an unchanged plan writes nothing
    let noop = plan_install(Target::ClaudeSettings, Some(&plan.after), &spec()).unwrap();
    assert!(!apply(&noop, &path).unwrap().written);
}

#[test]
fn rollback_of_a_created_file_deletes_it_only_if_untouched() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("hooks.json");
    let plan = plan_install(Target::CodexHooks, None, &spec()).unwrap();
    let applied = apply(&plan, &path).unwrap();
    assert!(applied.backup.is_none() && path.exists());
    rollback(&applied, &plan).unwrap();
    assert!(!path.exists(), "a file we created is removed on rollback");
    let applied = apply(&plan, &path).unwrap();
    std::fs::write(&path, "{\"user\": \"edited after install\"}").unwrap();
    assert_eq!(
        rollback(&applied, &plan).unwrap_err(),
        ApplyError::ChangedSincePlanned
    );
    assert!(path.exists(), "user edits are never deleted");
}

#[test]
fn version_policy_never_reports_support_without_runtime_verification() {
    assert_eq!(
        assess_version(Client::ClaudeCode, None).level,
        Level::Unsupported
    );
    assert_eq!(
        assess_version(Client::ClaudeCode, Some("garbage")).level,
        Level::Unsupported
    );
    assert_eq!(
        assess_version(Client::ClaudeCode, Some("1.0.5")).level,
        Level::Unsupported
    );
    assert_eq!(
        assess_version(Client::ClaudeCode, Some("2.1.81")).level,
        Level::Degraded
    );
    assert_eq!(
        assess_version(Client::Codex, Some("26.1120.6357.0")).level,
        Level::Degraded
    );
    assert_eq!(
        assess_version(Client::Antigravity, Some("2.6.0")).level,
        Level::Degraded
    );
    for c in Client::ALL {
        for v in ["0.1", "2.1.81", "26.1.1", "99.0.0", "v3.0.0"] {
            assert_ne!(assess_version(c, Some(v)).level, Level::Supported);
        }
    }
}

// ------------------------------------------------------------------ skills

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn canonical() -> PathBuf {
    repo_root().join("skills")
}

#[test]
fn the_four_canonical_skills_follow_the_agent_skills_specification() {
    let dirs = list_skill_dirs(&canonical());
    let names: Vec<String> = dirs
        .iter()
        .map(|d| d.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        names,
        [
            "kaiwen-memory",
            "kaiwen-memory-doctor",
            "kaiwen-memory-import",
            "kaiwen-memory-setup"
        ]
    );
    for d in dirs {
        let s = validate_skill_dir(&d).unwrap_or_else(|e| panic!("{}: {e:?}", d.display()));
        assert!(s.description.len() > 40 && s.description.contains("Use when"));
        let text = std::fs::read_to_string(d.join("SKILL.md")).unwrap();
        // M4: the tools exist, so the M0-C draft notice is replaced by a milestone status
        assert!(text.contains("status: m4") && !text.contains("Draft ("));
        assert!(
            !text.to_lowercase().contains("license:"),
            "no licence is applied without maintainer approval"
        );
    }
}

#[test]
fn invalid_skills_are_rejected() {
    let t = TempDir::new().unwrap();
    let mk = |dir: &str, content: &str| {
        let d = t.path().join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("SKILL.md"), content).unwrap();
        d
    };
    let ok = "---\nname: good-name\ndescription: Does a thing. Use when asked.\n---\nbody\n";
    assert!(validate_skill_dir(&mk("good-name", ok)).is_ok());
    for (dir, content) in [
        ("wrong-dir", ok),
        ("Upper", "---\nname: Upper\ndescription: x\n---\n"),
        (
            "dbl--hyphen",
            "---\nname: dbl--hyphen\ndescription: x\n---\n",
        ),
        ("-lead", "---\nname: -lead\ndescription: x\n---\n"),
        ("no-desc", "---\nname: no-desc\ndescription:\n---\n"),
        ("no-frontmatter", "just text"),
        (
            "toolong",
            &format!(
                "---\nname: toolong\ndescription: {}\n---\n",
                "d".repeat(1025)
            ),
        ),
    ] {
        assert!(validate_skill_dir(&mk(dir, content)).is_err(), "{dir}");
    }
    assert!(parse_frontmatter("---\nname: a\n").is_err());
}

#[test]
fn one_canonical_source_generates_every_client_layout_without_drift() {
    let out = TempDir::new().unwrap();
    for layout in [
        Layout::ClaudeProject,
        Layout::ClaudePlugin,
        Layout::AgentsWorkspace,
        Layout::AntigravityGlobal,
    ] {
        let names = generate(&canonical(), layout, out.path()).unwrap();
        assert_eq!(names.len(), 4);
        for n in &names {
            let gen_file = layout.skills_dir(out.path()).join(n).join("SKILL.md");
            let canon = std::fs::read_to_string(canonical().join(n).join("SKILL.md"))
                .unwrap()
                .replace("\r\n", "\n");
            assert_eq!(
                std::fs::read_to_string(gen_file)
                    .unwrap()
                    .replace("\r\n", "\n"),
                canon,
                "{layout:?}/{n}"
            );
        }
        assert!(
            check_drift(&canonical(), layout, out.path()).is_empty(),
            "{layout:?}"
        );
    }
    assert!(
        out.path()
            .join("kaiwen-memory-plugin")
            .join(".claude-plugin")
            .join("plugin.json")
            .is_file()
    );
    // the layouts live where each client documents skill discovery
    assert!(
        out.path()
            .join(".claude")
            .join("skills")
            .join("kaiwen-memory")
            .join("SKILL.md")
            .is_file()
    );
    assert!(
        out.path()
            .join(".agents")
            .join("skills")
            .join("kaiwen-memory")
            .join("SKILL.md")
            .is_file(),
        "shared by Codex and Antigravity"
    );
    assert!(
        out.path()
            .join(".gemini")
            .join("config")
            .join("skills")
            .join("kaiwen-memory")
            .join("SKILL.md")
            .is_file()
    );
}

#[test]
fn drift_between_canonical_and_generated_copies_is_detected() {
    let out = TempDir::new().unwrap();
    generate(&canonical(), Layout::AgentsWorkspace, out.path()).unwrap();
    let base = Layout::AgentsWorkspace.skills_dir(out.path());
    assert_eq!(
        check_drift(&canonical(), Layout::ClaudeProject, out.path()),
        [Drift::NotGenerated]
    );
    // hand-edited generated file
    std::fs::write(base.join("kaiwen-memory").join("SKILL.md"), "tampered").unwrap();
    assert!(
        check_drift(&canonical(), Layout::AgentsWorkspace, out.path())
            .contains(&Drift::Modified("kaiwen-memory/SKILL.md".into()))
    );
    generate(&canonical(), Layout::AgentsWorkspace, out.path()).unwrap();
    // deleted and extra files
    std::fs::remove_file(base.join("kaiwen-memory-doctor").join("SKILL.md")).unwrap();
    std::fs::create_dir_all(base.join("kaiwen-memory-setup").join("scripts")).unwrap();
    std::fs::write(
        base.join("kaiwen-memory-setup")
            .join("scripts")
            .join("x.sh"),
        "echo",
    )
    .unwrap();
    let d = check_drift(&canonical(), Layout::AgentsWorkspace, out.path());
    assert!(d.contains(&Drift::Missing("kaiwen-memory-doctor/SKILL.md".into())));
    assert!(d.contains(&Drift::Extra("kaiwen-memory-setup/scripts/x.sh".into())));
    // canonical changed after generation
    generate(&canonical(), Layout::AgentsWorkspace, out.path()).unwrap();
    let copy = TempDir::new().unwrap();
    for d in list_skill_dirs(&canonical()) {
        let dest = copy.path().join(d.file_name().unwrap());
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::copy(d.join("SKILL.md"), dest.join("SKILL.md")).unwrap();
    }
    assert_eq!(source_digest(copy.path()), source_digest(&canonical()));
    assert!(check_drift(copy.path(), Layout::AgentsWorkspace, out.path()).is_empty());
    std::fs::write(
        copy.path().join("kaiwen-memory").join("SKILL.md"),
        "---\nname: kaiwen-memory\ndescription: changed. Use when.\n---\n",
    )
    .unwrap();
    assert!(
        check_drift(copy.path(), Layout::AgentsWorkspace, out.path())
            .contains(&Drift::CanonicalChanged)
    );
}

#[test]
fn generation_refuses_an_invalid_canonical_skill() {
    let src = TempDir::new().unwrap();
    std::fs::create_dir_all(src.path().join("bad")).unwrap();
    std::fs::write(
        src.path().join("bad").join("SKILL.md"),
        "---\nname: other\ndescription: d\n---\n",
    )
    .unwrap();
    let out = TempDir::new().unwrap();
    assert!(generate(src.path(), Layout::ClaudeProject, out.path()).is_err());
}

#[test]
fn skills_exist_only_in_the_canonical_directory_of_the_repository() {
    fn walk(dir: &Path, hits: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !matches!(name.as_str(), "target" | ".git" | "node_modules") {
                    walk(&p, hits);
                }
            } else if name == "SKILL.md" {
                hits.push(p);
            }
        }
    }
    let root = std::fs::canonicalize(repo_root()).unwrap();
    let mut hits = Vec::new();
    walk(&root, &mut hits);
    assert_eq!(hits.len(), 4, "{hits:?}");
    for h in hits {
        assert!(
            h.starts_with(root.join("skills")),
            "{} is a second copy of a skill that can drift",
            h.display()
        );
    }
}
