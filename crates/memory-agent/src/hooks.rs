//! Lifecycle hooks of Claude Code and Codex, mapped to the canonical event protocol. Uses only
//! documented stdin fields; transcript files are never opened (neither client documents a stable
//! transcript format). A hook never blocks the client: it does bounded work, writes at most one
//! JSON object to stdout and always succeeds. No model is invoked.

use crate::spool::{Delivery, deliver};
use crate::{Api, ClientKind, Profile, Root, resolve_root, unique_id, write_atomic};
use memory_core::ids::sha256_hex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const MAX_STDIN_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TEXT: usize = 16 * 1024;
const MAX_TOOL_TEXT: usize = 4 * 1024;
/// Claude Code spills injected text above 10000 characters into a file.
const MAX_INJECT: usize = 9000;

#[derive(Default, Debug)]
pub struct HookResult {
    /// The single JSON object to print, if any.
    pub stdout: Option<String>,
    /// For stderr: never contains captured content or secrets.
    pub notes: Vec<String>,
    /// `(workspace, context id)` to report as dispatched AFTER stdout has been written.
    pub dispatched: Option<(String, String)>,
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{} [truncated]", &s[..end])
}

struct Hook<'a> {
    api: &'a Api,
    root: &'a Root,
    native_session: String,
    out: HookResult,
}

impl Hook<'_> {
    fn base(&self) -> String {
        format!("/v1/workspaces/{}", self.root.workspace_id)
    }

    fn state_file(&self) -> PathBuf {
        let key = format!("{}\n{}", self.root.workspace_id, self.native_session);
        self.api
            .layout
            .sessions()
            .join(format!("{}.json", &sha256_hex(key.as_bytes())[..32]))
    }

    fn known_session(&self) -> Option<String> {
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(self.state_file()).ok()?).ok()?;
        v["session_id"].as_str().map(str::to_string)
    }

    /// The Kaiwen session of this native session, created on first use. `None` while the daemon is
    /// unavailable: events are then recorded without a session.
    fn session(&mut self) -> Option<String> {
        if let Some(s) = self.known_session() {
            return Some(s);
        }
        let body = json!({
            "client_type": self.api.layout.client.as_str(),
            "project_id": self.root.project_id,
        });
        let path = format!("{}/sessions", self.base());
        match self.api.call("POST", &path, Some(&body), None) {
            Ok(v) => {
                let id = v["id"].as_str()?.to_string();
                let state = json!({"session_id": id}).to_string();
                if let Err(e) = write_atomic(&self.state_file(), state.as_bytes()) {
                    self.out
                        .notes
                        .push(format!("cannot save session state: {e}"));
                }
                Some(id)
            }
            Err(e) => {
                self.out.notes.push(format!("no session: {}", e.code()));
                None
            }
        }
    }

    fn event(&mut self, event_type: &str, hook: &str, payload: Value) {
        let session = self.session();
        let event = json!({
            "protocol": "kaiwen.event/0.1",
            "idempotency_key": format!("hk-{}", unique_id()),
            "event_type": event_type,
            "session_id": session,
            "project_id": self.root.project_id,
            "client": {"type": self.api.layout.client.as_str()},
            "source": {"kind": "hook", "ref": hook},
            "payload": payload,
        });
        match deliver(self.api, &self.root.workspace_id, event) {
            Delivery::Accepted => {}
            Delivery::Spooled => self
                .out
                .notes
                .push(format!("{event_type} spooled, not yet accepted")),
            Delivery::Lost(why) => self
                .out
                .notes
                .push(format!("{event_type} was NOT stored: {why}")),
        }
    }

    fn compile(&mut self, profile: &Profile, kind: &str, query: Option<&str>) -> Option<String> {
        let session = self.session()?;
        let body = json!({
            "session_id": session,
            "project_id": self.root.project_id,
            "profile": kind,
            "query": query.map(|q| q.chars().take(500).collect::<String>()),
            "budget_tokens": profile.context_budget_tokens,
        });
        let path = format!("{}/context", self.base());
        match self.api.call("POST", &path, Some(&body), None) {
            Ok(v) => {
                let incomplete = v["receipt"]["complete"] == json!(false);
                let mut text = v["text"].as_str().unwrap_or_default().to_string();
                if text.len() > MAX_INJECT {
                    self.out.notes.push("context too large to inject".into());
                    return None;
                }
                if !text.is_empty() {
                    let id = v["context_id"].as_str()?.to_string();
                    self.out.dispatched = Some((self.root.workspace_id.clone(), id));
                }
                if incomplete {
                    text.push_str("Kaiwen Memory: this context is incomplete; some relevant records were left out.\n");
                }
                (!text.is_empty()).then_some(text)
            }
            Err(e) => {
                self.out.notes.push(format!("no context: {}", e.code()));
                None
            }
        }
    }

    /// The latest checkpoint of the project, rendered by the daemon for this recipient.
    fn handoff(&mut self) -> Option<String> {
        let mut path = format!("{}/checkpoints?limit=1", self.base());
        if let Some(p) = &self.root.project_id {
            path.push_str(&format!("&project_id={p}"));
        }
        let list = self.api.call("GET", &path, None, None).ok()?;
        let id = list["items"][0]["id"].as_str()?;
        let path = format!("{}/checkpoints/{id}/handoff", self.base());
        let h = self.api.call("POST", &path, Some(&json!({})), None).ok()?;
        let text = h["text"].as_str()?;
        (!text.is_empty() && text.len() <= MAX_INJECT / 2).then(|| text.to_string())
    }

    fn inject(&mut self, hook: &str, parts: Vec<String>) {
        let text = parts.join("\n");
        if text.is_empty() || text.len() > MAX_INJECT {
            return;
        }
        self.out.stdout = Some(
            json!({"hookSpecificOutput": {"hookEventName": hook, "additionalContext": text}})
                .to_string(),
        );
    }
}

/// Handle one hook invocation. `input` is the client's stdin JSON.
pub fn run(api: &Api, profile: &Profile, input: &[u8]) -> HookResult {
    let mut none = HookResult::default();
    let Ok(v) = serde_json::from_slice::<Value>(input) else {
        none.notes.push("hook input is not JSON".into());
        return none;
    };
    let (Some(name), Some(cwd), Some(native)) = (
        v["hook_event_name"].as_str(),
        v["cwd"].as_str(),
        v["session_id"].as_str(),
    ) else {
        none.notes.push("hook input lacks required fields".into());
        return none;
    };
    // outside connected directories nothing is captured or injected
    let Some(root) = resolve_root(profile, Path::new(cwd)) else {
        return none;
    };
    let mut h = Hook {
        api,
        root,
        native_session: native.to_string(),
        out: HookResult::default(),
    };
    let text = |key: &str| v[key].as_str().filter(|s| !s.is_empty());
    match name {
        "SessionStart" => {
            let source = v["source"].as_str().unwrap_or("startup");
            let resumed = h.known_session().is_some();
            let event = match source {
                "compact" => "CONTEXT_COMPACTION_COMPLETED",
                "startup" if !resumed => "SESSION_STARTED",
                _ => "SESSION_RESUMED",
            };
            h.event(event, name, json!({"source": source}));
            let mut parts = Vec::new();
            parts.extend(h.compile(profile, "project", None));
            parts.extend(h.handoff());
            h.inject(name, parts);
        }
        "UserPromptSubmit" => {
            let Some(prompt) = text("prompt") else {
                return h.out;
            };
            if profile.capture_prompts {
                h.event(
                    "USER_MESSAGE_CAPTURED",
                    name,
                    json!({"text": clip(prompt, MAX_TEXT)}),
                );
            }
            let mut parts = Vec::new();
            parts.extend(h.compile(profile, "task", Some(prompt)));
            if let Some(s) = h.known_session() {
                let path = format!("{}/sessions/{s}", h.base());
                if let Ok(session) = h.api.call("GET", &path, None, None)
                    && session["checkpoint_recommended"] == json!(true)
                {
                    parts.push("Kaiwen Memory: a checkpoint is recommended. At a natural pause, record progress with the memory_checkpoint tool.".into());
                }
            }
            h.inject(name, parts);
        }
        "PostToolUse" if profile.capture_tools => {
            let tool = v["tool_name"].as_str().unwrap_or("unknown");
            // our own tools would only echo memory back into memory
            if !tool.contains("kaiwen") {
                let payload = json!({
                    "tool": clip(tool, 200),
                    "input": clip(&v["tool_input"].to_string(), MAX_TOOL_TEXT),
                    "text": clip(&v["tool_response"].to_string(), MAX_TOOL_TEXT),
                });
                h.event("TOOL_RESULT_CAPTURED", name, payload);
            }
        }
        // Claude Code reports a failed tool call here instead of through PostToolUse
        "PostToolUseFailure" if profile.capture_tools => {
            let tool = v["tool_name"].as_str().unwrap_or("unknown");
            if !tool.contains("kaiwen") {
                let payload = json!({
                    "tool": clip(tool, 200),
                    "input": clip(&v["tool_input"].to_string(), MAX_TOOL_TEXT),
                    "text": clip(v["error"].as_str().unwrap_or_default(), MAX_TOOL_TEXT),
                    "failed": true,
                });
                h.event("TOOL_RESULT_CAPTURED", name, payload);
            }
        }
        "Stop" if profile.capture_assistant => {
            if let Some(m) = text("last_assistant_message") {
                h.event(
                    "ASSISTANT_MESSAGE_CAPTURED",
                    name,
                    json!({"text": clip(m, MAX_TEXT)}),
                );
            }
        }
        "PreCompact" => h.event(
            "CONTEXT_COMPACTION_STARTED",
            name,
            json!({"trigger": v["trigger"].as_str()}),
        ),
        // Codex only; Claude Code reports completion through SessionStart(source=compact)
        "PostCompact" if api.layout.client == ClientKind::Codex => {
            h.event("CONTEXT_COMPACTION_COMPLETED", name, json!({}))
        }
        "SessionEnd" => h.event(
            "SESSION_ENDED",
            name,
            json!({"reason": v["reason"].as_str()}),
        ),
        _ => {}
    }
    h.out
}

/// Record that the context was handed to the client. This is dispatch, not proof of use.
pub fn report_dispatched(api: &Api, workspace_id: &str, context_id: &str) {
    let path = format!("/v1/workspaces/{workspace_id}/context/{context_id}/delivery");
    let _ = api.call("POST", &path, Some(&json!({"state": "dispatched"})), None);
}
