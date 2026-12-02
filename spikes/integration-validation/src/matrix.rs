//! Client capability matrix: the SINGLE source for the report table and the adapter manifests.
//!
//! Classification (documentation support is NOT runtime validation):
//! * `VerifiedRuntime`: observed working on this machine under an isolated, no-quota setup.
//! * `VerifiedDocumentation`: stated by current official documentation, not observed.
//! * `FixtureOnly`: exercised only against synthetic fixtures built from the documented schema.
//! * `Unsupported`: the documentation shows no such native capability.
//! * `Unknown`: not documented in the pages read, or not checkable here.
//!
//! In M0-C only executable/app PRESENCE is `VerifiedRuntime`: the one hook smoke test attempted
//! (Claude Code `--init-only` with an isolated config directory) did not fire the hook and its
//! cause was not determined, so hook capabilities stay `VerifiedDocumentation`.

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    VerifiedRuntime,
    VerifiedDocumentation,
    FixtureOnly,
    Unsupported,
    Unknown,
}

impl Support {
    pub fn label(self) -> &'static str {
        match self {
            Support::VerifiedRuntime => "VERIFIED_RUNTIME",
            Support::VerifiedDocumentation => "VERIFIED_DOCUMENTATION",
            Support::FixtureOnly => "FIXTURE_ONLY",
            Support::Unsupported => "UNSUPPORTED",
            Support::Unknown => "UNKNOWN",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Support::VerifiedRuntime => "RUNTIME",
            Support::VerifiedDocumentation => "DOC",
            Support::FixtureOnly => "FIXTURE",
            Support::Unsupported => "UNSUPP",
            Support::Unknown => "UNKNOWN",
        }
    }
}

pub const SURFACES: [&str; 7] = [
    "Claude Code CLI",
    "Claude desktop (Code tab)",
    "Codex CLI",
    "Codex desktop app",
    "Antigravity App",
    "Antigravity CLI (agy)",
    "Antigravity IDE",
];

pub struct Cell(pub Support, pub &'static str);

use Support::{Unknown as U, Unsupported as X, VerifiedDocumentation as D, VerifiedRuntime as R};

const fn c(s: Support, n: &'static str) -> Cell {
    Cell(s, n)
}

pub struct Row {
    pub capability: &'static str,
    pub cells: [Cell; 7],
}

pub fn rows() -> Vec<Row> {
    let u = || c(U, "");
    vec![
        Row {
            capability: "Executable or app present locally (informational)",
            cells: [
                c(R, "claude 2.1.81 on PATH"),
                c(R, "hosts this session (version not inspected)"),
                c(U, "no `codex` on PATH"),
                c(R, "Appx OpenAI.Codex 26.1120.6357.0 (presence only)"),
                c(
                    U,
                    "an `Antigravity.exe` exists (version file 44.9.1); identity as the App not verified",
                ),
                c(U, "no `agy` on PATH"),
                c(R, "Antigravity IDE 2.6.0 (VS Code 1.107.0), presence only"),
            ],
        },
        Row {
            capability: "Session startup",
            cells: [
                c(D, "SessionStart"),
                u(),
                c(D, "SessionStart"),
                u(),
                c(D, "SessionStart (new conversation)"),
                c(D, "SessionStart"),
                c(D, "SessionStart"),
            ],
        },
        Row {
            capability: "Session resume",
            cells: [
                c(D, "SessionStart source=resume"),
                u(),
                c(D, "SessionStart source=resume"),
                u(),
                u(),
                u(),
                u(),
            ],
        },
        Row {
            capability: "User prompt submission",
            cells: [
                c(D, "UserPromptSubmit (prompt)"),
                u(),
                c(D, "UserPromptSubmit (prompt)"),
                u(),
                c(
                    X,
                    "no dedicated event; PreInvocation.lastUserInput is derived",
                ),
                c(X, "same"),
                c(X, "same"),
            ],
        },
        Row {
            capability: "Assistant response completion",
            cells: [
                c(D, "Stop (last_assistant_message)"),
                u(),
                c(D, "Stop (last_assistant_message)"),
                u(),
                c(X, "Stop signals loop end only, no text"),
                c(X, "same"),
                c(X, "same"),
            ],
        },
        Row {
            capability: "Tool execution results",
            cells: [
                c(D, "PostToolUse / PostToolUseFailure"),
                u(),
                c(D, "PostToolUse (tool_response)"),
                u(),
                c(D, "PostToolUse (call + error, no output body)"),
                c(D, "same"),
                c(D, "same"),
            ],
        },
        Row {
            capability: "Pre-compaction",
            cells: [
                c(D, "PreCompact"),
                u(),
                c(D, "PreCompact"),
                u(),
                c(X, "no compaction hook"),
                c(X, "no compaction hook"),
                c(X, "no compaction hook"),
            ],
        },
        Row {
            capability: "Post-compaction",
            cells: [
                c(D, "PostCompact; SessionStart source=compact"),
                u(),
                c(D, "PostCompact; SessionStart source=compact"),
                u(),
                c(X, "no compaction hook"),
                c(X, "no compaction hook"),
                c(X, "no compaction hook"),
            ],
        },
        Row {
            capability: "Session shutdown",
            cells: [
                c(D, "SessionEnd (about 1.5 s budget)"),
                u(),
                c(D, "SessionEnd (1 s default, max 3 s)"),
                u(),
                c(X, "no SessionEnd; Stop is per execution"),
                c(X, "same"),
                c(X, "same"),
            ],
        },
        Row {
            capability: "Transcript access",
            cells: [
                c(D, "transcript_path (written asynchronously, may lag)"),
                u(),
                c(
                    D,
                    "transcript_path (nullable; format not a stable interface)",
                ),
                u(),
                c(D, "transcriptPath (transcript.jsonl)"),
                c(D, "same"),
                c(D, "same"),
            ],
        },
        Row {
            capability: "Context injection",
            cells: [
                c(D, "additionalContext (10,000 character cap)"),
                u(),
                c(
                    D,
                    "additionalContext / stdout (additionalContextLimit configurable)",
                ),
                u(),
                c(
                    D,
                    "injectSteps (SessionStart, PreInvocation, PostInvocation)",
                ),
                c(D, "same"),
                c(D, "same"),
            ],
        },
        Row {
            capability: "Automatic skill discovery",
            cells: [
                c(D, ".claude/skills, ~/.claude/skills"),
                u(),
                c(
                    D,
                    ".agents/skills (cwd up to repo root) and user/admin/system scopes",
                ),
                u(),
                c(D, ".agents/skills, ~/.gemini/config/skills"),
                c(D, "same + plugin skills"),
                c(D, ".agents/skills, ~/.gemini/config/skills"),
            ],
        },
        Row {
            capability: "MCP registration",
            cells: [
                c(D, ".mcp.json, `claude mcp add`"),
                u(),
                c(D, "config.toml [mcp_servers], `codex mcp add`"),
                c(D, "docs: desktop app, CLI and IDE share config.toml"),
                u(),
                c(
                    D,
                    "~/.gemini/config/mcp_config.json, .agents/mcp_config.json",
                ),
                u(),
            ],
        },
        Row {
            capability: "Background hook execution",
            cells: [
                c(D, "async: true"),
                u(),
                c(D, "async: true"),
                u(),
                u(),
                u(),
                u(),
            ],
        },
        Row {
            capability: "Hook timeouts",
            cells: [
                c(
                    D,
                    "600 s default; 30 s for UserPromptSubmit; SessionEnd 1.5 s",
                ),
                u(),
                c(D, "600 s default; SessionEnd/Interrupt 1 s (max 3 s)"),
                u(),
                c(D, "30 s default"),
                c(D, "30 s default"),
                c(D, "30 s default"),
            ],
        },
        Row {
            capability: "Configuration locations",
            cells: [
                c(
                    D,
                    "~/.claude/settings.json, .claude/settings(.local).json, plugin hooks/hooks.json",
                ),
                u(),
                c(
                    D,
                    "$CODEX_HOME|~/.codex/hooks.json and config.toml, .codex/ (trusted projects), %ProgramData%\\OpenAI\\Codex",
                ),
                c(D, "shared ~/.codex/config.toml"),
                c(D, ".agents/hooks.json, ~/.gemini/config/hooks.json"),
                c(D, "same"),
                c(D, "same"),
            ],
        },
        Row {
            capability: "Plugin packaging",
            cells: [
                c(
                    D,
                    ".claude-plugin/plugin.json + hooks/hooks.json, skills/, .mcp.json",
                ),
                u(),
                c(D, "plugins can bundle hooks (manifest not inspected)"),
                u(),
                c(D, "plugin.json (schema not inspected)"),
                c(D, "`agy plugin install`"),
                u(),
            ],
        },
        Row {
            capability: "Windows compatibility",
            cells: [
                c(
                    D,
                    "docs show powershell.exe hook commands; CLI runs here, hooks not runtime-verified",
                ),
                u(),
                c(D, "command_windows override, %ProgramData% system path"),
                c(D, "Windows desktop app documented"),
                u(),
                u(),
                u(),
            ],
        },
    ]
}

pub fn render_markdown() -> String {
    let mut t = String::from("| Capability |");
    for s in SURFACES {
        t.push_str(&format!(" {s} |"));
    }
    t.push_str("\n|---|");
    t.push_str(&"---|".repeat(SURFACES.len()));
    t.push('\n');
    for r in rows() {
        t.push_str(&format!("| {} |", r.capability));
        for cell in &r.cells {
            if cell.1.is_empty() {
                t.push_str(&format!(" {} |", cell.0.short()));
            } else {
                t.push_str(&format!(" {}: {} |", cell.0.short(), cell.1));
            }
        }
        t.push('\n');
    }
    t
}

/// Adapter manifest for one surface. Capability flags default to `usable: false` until verified at
/// runtime (INTEGRATION-SPEC.md), so in M0-C every flag is false.
pub fn manifest(surface_index: usize) -> Value {
    let caps: Vec<Value> = rows()
        .iter()
        .skip(1) // row 0 is informational presence
        .map(|r| {
            let cell = &r.cells[surface_index];
            json!({"capability": r.capability, "status": cell.0.label(), "note": cell.1, "usable": cell.0 == Support::VerifiedRuntime})
        })
        .collect();
    json!({"manifest_version": "kaiwen.adapter-manifest/0.1", "surface": SURFACES[surface_index], "docs_accessed": "2026-12-02 (UTC)", "capabilities": caps})
}

/// Official sources read (access date in UTC).
pub const SOURCES: [(&str, &str); 14] = [
    ("Claude Code hooks", "https://code.claude.com/docs/en/hooks"),
    (
        "Claude Code skills",
        "https://code.claude.com/docs/en/skills",
    ),
    (
        "Claude Code plugins",
        "https://code.claude.com/docs/en/plugins",
    ),
    ("Claude Code MCP", "https://code.claude.com/docs/en/mcp"),
    (
        "Claude Code settings",
        "https://code.claude.com/docs/en/settings",
    ),
    (
        "Codex hooks",
        "https://developers.openai.com/codex/hooks (redirects to learn.chatgpt.com/docs/hooks)",
    ),
    (
        "Codex skills",
        "https://developers.openai.com/codex/skills (redirects to learn.chatgpt.com/docs/build-skills)",
    ),
    (
        "Codex MCP",
        "https://developers.openai.com/codex/mcp (redirects to learn.chatgpt.com/docs/extend/mcp)",
    ),
    (
        "Codex configuration",
        "https://developers.openai.com/codex/config-basic (redirects to learn.chatgpt.com/docs/config-file/config-basic)",
    ),
    ("Antigravity hooks", "https://antigravity.google/docs/hooks"),
    (
        "Antigravity skills",
        "https://antigravity.google/docs/skills",
    ),
    (
        "Antigravity MCP and plugins",
        "https://antigravity.google/docs/mcp ; https://antigravity.google/docs/plugins ; https://antigravity.google/docs/customization-discovery",
    ),
    (
        "Agent Skills specification",
        "https://agentskills.io/specification",
    ),
    (
        "Model Context Protocol specification (latest: 2026-07-28)",
        "https://modelcontextprotocol.io/specification/latest",
    ),
];
