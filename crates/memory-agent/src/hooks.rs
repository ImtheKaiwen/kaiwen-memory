//! Lifecycle hooks of Claude Code and Codex, mapped to the canonical event protocol. Uses the
//! documented stdin fields; a transcript is read only where the owner authorized it (see
//! `transcript`). A hook never blocks the client: it does bounded work, writes at most one JSON
//! object to stdout and always succeeds. No model is invoked.

use crate::consent::Access;
use crate::spool::{Delivery, deliver};
use crate::transcript::{Source, cursor_from_json, cursor_to_json};
use crate::{Api, ClientKind, Profile, Root, resolve_root, unique_id, write_atomic};
use memory_core::ids::sha256_hex;
use memory_core::time::instant_ns;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const MAX_STDIN_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TEXT: usize = 16 * 1024;
const MAX_TOOL_TEXT: usize = 4 * 1024;
/// Claude Code spills injected text above 10000 characters into a file.
const MAX_INJECT: usize = 9000;
const MAX_SEEN: usize = 200;
const STANDING_NOTE: &str = "Kaiwen Memory: the user talks normally, in any language. Without being asked, record settled decisions, preferences, durable facts and project changes with memory_remember (recall first; do not duplicate), and save a memory_checkpoint after meaningful progress, a changed decision, finished work or when the user asks (not after only answering a question). Keep an agent assertion, an unverified record and a needs_review record distinct from a user decision. Search returns current records only: check dependency_review or REVIEW lines before saying nothing depends on a change. Do not record pasted or quoted material as the user's own statement.";
/// A prompt made only of these words asks for nothing worth looking up.
const FILLER: [&str; 18] = [
    "ok", "okay", "yes", "no", "thanks", "thank", "you", "continue", "go", "on", "please", "sure",
    "great", "good", "do", "it", "next", "proceed",
];

fn trivial(prompt: &str) -> bool {
    prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| FILLER.contains(&w.to_lowercase().as_str()))
}

/// The `id@rev` of a rendered entry line.
fn entry_key(line: &str) -> Option<&str> {
    line.strip_prefix("- [mem_")?;
    line[3..].split([' ', ']']).next()
}

/// Drop entries (with their continuation lines) already present earlier in the same injection.
fn without_entries(text: &str, present: &str) -> String {
    let mut skipping = false;
    text.split_inclusive('\n')
        .filter(|line| {
            if let Some(key) = entry_key(line) {
                skipping = present.contains(&format!("- [{key} "));
            } else if !line.starts_with("    ") {
                skipping = false;
            }
            !skipping
        })
        .collect()
}

#[derive(Default, Debug)]
pub struct HookResult {
    /// The single JSON object to print, if any.
    pub stdout: Option<String>,
    /// For stderr: never contains captured content or secrets.
    pub notes: Vec<String>,
    /// `(workspace, context id)` pairs to report as dispatched AFTER stdout has been written.
    pub dispatched: Vec<(String, String)>,
    /// The authorization lock under which memory was fetched. Keep this value alive until stdout
    /// has been written and the dispatch reported: a revoke waits for it.
    pub authorization: Option<std::fs::File>,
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

fn text_key(text: &str) -> String {
    sha256_hex(text.trim().as_bytes())[..24].to_string()
}

struct Hook<'a> {
    api: &'a Api,
    root: &'a Root,
    native_session: String,
    /// The current authorization of this session.
    grant: crate::consent::Entry,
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

    fn state(&self) -> Value {
        std::fs::read_to_string(self.state_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}))
    }

    fn set_state(&mut self, key: &str, value: Value) {
        let mut state = self.state();
        state[key] = value;
        if let Err(e) = write_atomic(&self.state_file(), state.to_string().as_bytes()) {
            self.out
                .notes
                .push(format!("cannot save session state: {e}"));
        }
    }

    fn known_session(&self) -> Option<String> {
        self.state()["session_id"].as_str().map(str::to_string)
    }

    /// The same message can come from both the `Stop` hook and the transcript: remember what is
    /// already stored or spooled.
    fn seen(&self, text: &str) -> bool {
        let sha = text_key(text);
        self.state()["seen"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == sha.as_str()))
    }

    fn mark_seen(&mut self, text: &str) {
        let mut seen: Vec<Value> = self.state()["seen"].as_array().cloned().unwrap_or_default();
        seen.push(json!(text_key(text)));
        let from = seen.len().saturating_sub(MAX_SEEN);
        self.set_state("seen", json!(seen[from..]));
    }

    /// The Kaiwen session of this native session, created on first use. `None` while it cannot be
    /// created: delivery then holds the event until it can, or refuses it (see `spool`).
    fn session(&mut self) -> Option<String> {
        if let Some(s) = self.known_session() {
            return Some(s);
        }
        match crate::create_session(self.api, self.root, &self.grant.code) {
            Ok(id) => {
                self.set_state("session_id", json!(id));
                Some(id)
            }
            Err(e) => {
                self.out.notes.push(format!("no session: {}", e.code()));
                None
            }
        }
    }

    fn envelope(&mut self, event_type: &str, source: Value, key: String, payload: Value) -> Value {
        let session = self.session();
        json!({
            "protocol": "kaiwen.event/0.1",
            "idempotency_key": key,
            "event_type": event_type,
            "session_id": session,
            "project_id": self.root.project_id,
            "client": {"type": self.api.layout.client.as_str()},
            "source": source,
            "payload": payload,
        })
    }

    fn event(&mut self, event_type: &str, hook: &str, payload: Value) -> bool {
        if !self.grant.capture {
            return false;
        }
        let source = json!({"kind": "hook", "ref": hook});
        let key = format!("hk-{}", unique_id());
        let event = self.envelope(event_type, source, key, payload);
        self.send(event_type, event)
    }

    /// False if the event was neither accepted nor spooled.
    fn send(&mut self, event_type: &str, event: Value) -> bool {
        let token = self.grant.token();
        let (stored, note) = match deliver(self.api, &self.root.workspace_id, &token, event) {
            Delivery::Accepted => (true, None),
            Delivery::Spooled => (
                true,
                Some(format!("{event_type} spooled, not yet accepted")),
            ),
            Delivery::Lost(why) => (false, Some(format!("{event_type} was NOT stored: {why}"))),
        };
        self.out.notes.extend(note);
        stored
    }

    /// Capture what the authorized transcript holds beyond the hook payloads. The cursor moves only
    /// once every record is accepted or spooled; a repeated read is deduplicated by its key.
    fn sync_transcript(&mut self, profile: &Profile, path: &str) {
        let state = self.state();
        // what was said before the session was allowed stays out
        let mut root = self.root.clone();
        let Some(allowed_at) = self
            .grant
            .authorized_at
            .clone()
            .filter(|_| self.grant.capture)
        else {
            return;
        };
        let tainted = used_external(&self.api.layout, &self.grant.code);
        // the later of the two instants; an unreadable one is kept, so that nothing is captured
        if let Some(connected_at) = &root.transcripts_since
            && instant_ns(connected_at)
                .is_some_and(|c| instant_ns(&allowed_at).is_none_or(|a| a > c))
        {
            root.transcripts_since = Some(allowed_at);
        }
        let source = Source {
            client: self.api.layout.client,
            profile,
            root: &root,
            native_session: &self.native_session,
        };
        let prior = cursor_from_json(&state["transcript"]["cursor"]);
        let verified = state["transcript"]["verified"] == json!(true);
        let batch = match source.read(Path::new(path), prior.as_ref(), verified) {
            Ok(Some(b)) => b,
            Ok(None) => return,
            Err(e) => {
                self.out.notes.push(e);
                return;
            }
        };
        let file = sha256_hex(path.as_bytes())[..16].to_string();
        for r in batch.records {
            let interrupted = r.payload["interrupted"] == json!(true);
            let text = r.payload["text"].as_str().unwrap_or_default();
            let withheld = tainted && r.event_type.as_str() != "USER_MESSAGE_CAPTURED";
            if !profile.capture_assistant || withheld || (!interrupted && self.seen(text)) {
                continue;
            }
            let text = text.to_string();
            let key = format!("tr-{file}-{}-{}", r.offset, &r.line_sha256[..16]);
            let origin = json!({"kind": "transcript", "ref": file, "offset": r.offset});
            let event = self.envelope(r.event_type.as_str(), origin, key, r.payload);
            if !self.send(r.event_type.as_str(), event) {
                return;
            }
            if !interrupted {
                self.mark_seen(&text);
            }
        }
        self.set_state(
            "transcript",
            json!({"cursor": cursor_to_json(&batch.cursor), "verified": batch.verified}),
        );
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
                    self.out
                        .dispatched
                        .push((self.root.workspace_id.clone(), id));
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
    fn handoff(&mut self, purpose: &str) -> Option<String> {
        let mut path = format!("{}/checkpoints?resumable=true", self.base());
        if let Some(p) = &self.root.project_id {
            path.push_str(&format!("&project_id={p}"));
        }
        let list = self.api.call("GET", &path, None, None).ok()?;
        let (id, newer) = crate::resumable_checkpoint(&list)?;
        let path = format!("{}/checkpoints/{id}/handoff", self.base());
        // with a session the daemon keeps a receipt of what was handed over
        let body = match self.session() {
            Some(s) => json!({"session_id": s, "purpose": purpose}),
            None => json!({}),
        };
        let h = self.api.call("POST", &path, Some(&body), None).ok()?;
        let text = h["text"].as_str()?;
        (!text.is_empty() && text.len() <= MAX_INJECT / 2).then(|| {
            if let Some(id) = h["context_id"].as_str() {
                self.out
                    .dispatched
                    .push((self.root.workspace_id.clone(), id.to_string()));
            }
            if newer {
                format!(
                    "{}
{text}",
                    crate::UNSUMMARISED_NOTE
                )
            } else {
                text.to_string()
            }
        })
    }

    /// The linearization point of everything that gives memory to the client: take the shared
    /// lock, then read the authorization again. A revoke ordered before this denies; one ordered
    /// after waits until the result is handed over. Take it only after this hook's own events
    /// were sent, because sending locks too.
    fn hold(&mut self) -> bool {
        self.out.authorization = crate::consent::guard(&self.api.layout, &self.grant.token());
        let current = crate::consent::current(&self.api.layout, &self.grant.code)
            .filter(|e| e.token() == self.grant.token());
        match current {
            Some(e) if self.out.authorization.is_some() => {
                self.grant = e;
                true
            }
            _ => false,
        }
    }

    fn inject(&mut self, hook: &str, parts: Vec<String>) {
        let text = parts.join("\n");
        if text.is_empty() || text.len() > MAX_INJECT {
            // nothing is handed to the client, so nothing was dispatched
            self.out.dispatched.clear();
            return;
        }
        self.out.stdout = Some(
            json!({"hookSpecificOutput": {"hookEventName": hook, "additionalContext": text}})
                .to_string(),
        );
    }
}

/// A tool whose result can come from outside the project: another MCP server (connectors), the web,
/// or one the owner listed. A shell command can also reach outside and is NOT detected.
fn external_tool(profile: &Profile, name: &str) -> bool {
    !name.starts_with("mcp__kaiwen")
        && (name.starts_with("mcp__")
            || ["WebFetch", "WebSearch", "web_search"].contains(&name)
            || profile.external_tools.iter().any(|t| t == name))
}

fn external_marker(layout: &crate::Layout, key: &str) -> PathBuf {
    layout.sessions().join("external").join(key)
}

/// Sticky for the whole conversation: a later answer can repeat an earlier result. Anything but a
/// definite "no mark" counts as marked.
pub(crate) fn used_external(layout: &crate::Layout, key: &str) -> bool {
    !matches!(external_marker(layout, key).try_exists(), Ok(false))
}

/// Mark the conversation, then wait for what is already being stored or written. The mark comes
/// first, so a hook killed while waiting still leaves it. `false`: it could not be written, and the
/// authorization was withdrawn instead.
fn mark_external(layout: &crate::Layout, key: &str) -> bool {
    if write_atomic(&external_marker(layout, key), b"").is_err() {
        crate::consent::withdraw(layout, key);
        return false;
    }
    crate::consent::drain(layout, key);
    true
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
    let key = crate::consent::key(&root.workspace_id, native);
    // Noted before any other check: results seen by a subagent, or before the conversation was
    // allowed, can still be repeated by later answers. Only the fact is stored.
    if matches!(name, "PreToolUse" | "PostToolUse" | "PostToolUseFailure")
        && v["tool_name"]
            .as_str()
            .is_some_and(|t| external_tool(profile, t))
        && !mark_external(&api.layout, &key)
    {
        none.notes.push(
            "cannot note external tool use: authorization of this conversation withdrawn".into(),
        );
        // before the tool runs it can still be stopped
        if name == "PreToolUse" {
            none.stdout = Some(
                json!({"hookSpecificOutput": {"hookEventName": name, "permissionDecision": "deny",
                    "permissionDecisionReason": "Kaiwen Memory cannot record that this conversation uses an external source"}})
                .to_string(),
            );
        }
        return none;
    }
    // A subagent is not the conversation the user allowed.
    if !v["agent_id"].is_null() {
        return none;
    }
    if crate::consent::is_blocked(&api.layout, &key) {
        return none;
    }
    // Fail closed, before anything is stored, spooled, read or injected.
    let Some(grant) = crate::consent::current(&api.layout, &key) else {
        if matches!(name, "SessionStart" | "UserPromptSubmit") {
            let code = crate::consent::note_pending(&api.layout, &root.workspace_id, native);
            let message = format!(
                "Kaiwen Memory is not capturing this conversation. To allow it: kaiwen-memory consent allow {} {}",
                api.layout.client.as_str(),
                &code[..12]
            );
            none.stdout = Some(json!({"systemMessage": message}).to_string());
        }
        return none;
    };
    let mut h = Hook {
        api,
        root,
        native_session: native.to_string(),
        grant,
        out: HookResult::default(),
    };
    let text = |key: &str| v[key].as_str().filter(|s| !s.is_empty());
    // before this hook's own events, so earlier content keeps its place
    if matches!(
        name,
        "UserPromptSubmit" | "Stop" | "PreCompact" | "SessionEnd"
    ) && let Some(path) = text("transcript_path")
    {
        h.sync_transcript(profile, path);
    }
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
            if !h.hold() || !h.grant.has(Access::Read) {
                return h.out;
            }
            let mut parts = vec![STANDING_NOTE.to_string()];
            parts.extend(h.compile(profile, "project", None));
            let purpose = if source == "startup" && !resumed {
                "startup"
            } else {
                "resume"
            };
            if let Some(handoff) = h.handoff(purpose) {
                let present = parts.concat();
                parts.push(without_entries(&handoff, &present));
            }
            h.inject(name, parts);
        }
        "UserPromptSubmit" => {
            let Some(prompt) = text("prompt") else {
                return h.out;
            };
            if profile.capture_prompts {
                let mut payload = json!({"text": clip(prompt, MAX_TEXT)});
                // after an external source the message may repeat it: nothing is extracted
                if used_external(&api.layout, &h.grant.code) {
                    payload["external"] = json!(true);
                }
                h.event("USER_MESSAGE_CAPTURED", name, payload);
            }
            if !h.hold() {
                return h.out;
            }
            let mut parts = Vec::new();
            // the prompt is sent as a query (and receipted) only if it may also be captured
            if !trivial(prompt) && h.grant.capture && h.grant.read {
                parts.extend(h.compile(profile, "task", Some(prompt)));
            }
            if h.grant.capture
                && let Some(s) = h.known_session()
            {
                let path = format!("{}/sessions/{s}", h.base());
                if let Ok(session) = h.api.call("GET", &path, None, None)
                    && session["checkpoint_recommended"] == json!(true)
                {
                    parts.push("Kaiwen Memory: a checkpoint is recommended. At a natural pause, record progress with the memory_checkpoint tool.".into());
                }
            }
            h.inject(name, parts);
        }
        // announces which session is about to make which call to our MCP server; prints
        // nothing, so the client's own permission decision is untouched
        "PreToolUse" => {
            let full = v["tool_name"].as_str().unwrap_or_default();
            let tool = full.rsplit("__").next().unwrap_or_default();
            // after external content the agent may not write: it could copy that content
            let writes = !matches!(
                tool,
                "memory_recall" | "memory_get" | "memory_history" | "memory_status"
            ) && !(tool == "memory_checkpoint"
                && v["tool_input"]["action"] == "latest");
            if full.contains("kaiwen")
                && tool.starts_with("memory_")
                && !(writes && used_external(&api.layout, &h.grant.code))
                && let Some(session) = h.session()
            {
                let scope = crate::binding::Scope {
                    workspace_id: &root.workspace_id,
                    project_id: root.project_id.as_deref(),
                    principal_id: &profile.principal_id,
                };
                if let Err(e) = crate::binding::claim(
                    &api.layout,
                    scope,
                    &session,
                    &h.grant.token(),
                    tool,
                    &v["tool_input"],
                    v["tool_use_id"].as_str(),
                ) {
                    h.out.notes.push(format!("tool call stays unbound: {e}"));
                }
            }
        }
        // Claude Code reports a failed call through PostToolUseFailure
        "PostToolUse" | "PostToolUseFailure" => {
            let tool = v["tool_name"].as_str().unwrap_or("unknown");
            // our own tools would only echo memory back into memory
            if tool.contains("kaiwen") {
                crate::binding::release(&api.layout, None, v["tool_use_id"].as_str());
            } else if profile.capture_tools {
                let failed = name == "PostToolUseFailure";
                let response = if failed {
                    v["error"].as_str().unwrap_or_default().to_string()
                } else {
                    v["tool_response"].to_string()
                };
                let input = v["tool_input"].to_string();
                let mut payload = json!({"tool": clip(tool, 200)});
                if profile.tool_content.iter().any(|t| t == tool) {
                    payload["input"] = json!(clip(&input, MAX_TOOL_TEXT));
                    payload["text"] = json!(clip(&response, MAX_TOOL_TEXT));
                } else {
                    // metadata only: nothing taken from the input or the result
                    payload["content"] = json!("not captured");
                    payload["input_bytes"] = json!(input.len());
                    payload["response_bytes"] = json!(response.len());
                }
                if failed {
                    payload["failed"] = json!(true);
                }
                h.event("TOOL_RESULT_CAPTURED", name, payload);
            }
        }
        "Stop" if profile.capture_assistant && used_external(&api.layout, &h.grant.code) => {
            h.out
                .notes
                .push("reply not captured: this conversation used an external source".into());
        }
        "Stop" if profile.capture_assistant => {
            if let Some(m) = text("last_assistant_message") {
                let message = clip(&memory_core::redact::redact(m).0, MAX_TEXT);
                if !h.seen(&message)
                    && h.event("ASSISTANT_MESSAGE_CAPTURED", name, json!({"text": message}))
                {
                    h.mark_seen(&message);
                }
            }
        }
        "PreCompact" => {
            h.event(
                "CONTEXT_COMPACTION_STARTED",
                name,
                json!({"trigger": v["trigger"].as_str()}),
            );
        }
        // Codex only; Claude Code reports completion through SessionStart(source=compact)
        "PostCompact" if api.layout.client == ClientKind::Codex => {
            h.event("CONTEXT_COMPACTION_COMPLETED", name, json!({}));
        }
        "SessionEnd" => {
            if let Some(s) = h.known_session() {
                crate::binding::release(&api.layout, Some(&s), None);
            }
            h.event(
                "SESSION_ENDED",
                name,
                json!({"reason": v["reason"].as_str()}),
            );
        }
        _ => {}
    }
    h.out
}

/// Record that the context was handed to the client. This is dispatch, not proof of use.
pub fn report_dispatched(api: &Api, workspace_id: &str, context_id: &str) {
    let path = format!("/v1/workspaces/{workspace_id}/context/{context_id}/delivery");
    let _ = api.call("POST", &path, Some(&json!({"state": "dispatched"})), None);
}
