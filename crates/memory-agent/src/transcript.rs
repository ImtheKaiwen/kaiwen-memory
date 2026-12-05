//! Version-aware reading of the client transcript of ONE hook session, to capture what hooks do not
//! deliver: assistant text between tool calls and interrupted turns (ADR-0029).
//!
//! Off unless the owner authorized it for a directory. Neither vendor documents these formats: the
//! shapes are inferred. Assistant text and ids were checked against the synthetic M4 live-test
//! transcripts of Claude Code 2.1.81 and Codex 0.171.0-alpha.13.2; interrupted turns, and Codex
//! 0.167, only against synthetic fixtures. An unknown version or shape captures
//! nothing. Only the file a hook names is opened, inside the configured transcript root, and it
//! must belong to that session and directory. Reasoning, tool output and user messages are never
//! taken (hooks already deliver the latter two).

use crate::{ClientKind, Profile, Root, resolve_root};
use memory_core::capture::{Cursor, Parsed, Record, check_path, read_chunk_with};
use memory_core::event::EventType;
use memory_core::redact::redact;
use memory_core::time::instant_ns;
use serde_json::{Value, json};
use std::path::Path;

/// `major.minor.` prefixes whose assumed shape the parser accepts.
pub const CLAUDE_VERSIONS: &[&str] = &["2.1."];
pub const CODEX_VERSIONS: &[&str] = &["0.167.", "0.171."];
const MAX_TEXT: usize = 16 * 1024;
const INTERRUPTED: &str = "[Request interrupted by user";

fn supported(list: &[&str], v: &str) -> bool {
    list.iter().any(|p| v.starts_with(p))
}

fn bounded(s: &str) -> String {
    let mut s = redact(s).0;
    if s.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

fn texts(content: &Value, kind: &str) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter(|b| b["type"] == kind)
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn record(ts: &Value, payload: Value) -> Option<Parsed> {
    Some((
        EventType::AssistantMessageCaptured,
        ts.as_str().map(str::to_string),
        payload,
    ))
}

fn claude_line(v: &Value) -> Option<Parsed> {
    if v["isSidechain"] == json!(true) || v["isMeta"] == json!(true) {
        return None;
    }
    if !supported(CLAUDE_VERSIONS, v["version"].as_str()?) {
        return None;
    }
    let content = &v["message"]["content"];
    let (text, interrupted) = match v["type"].as_str()? {
        "assistant" => (texts(content, "text"), false),
        "user" if texts(content, "text").starts_with(INTERRUPTED) => (String::new(), true),
        _ => return None,
    };
    if text.trim().is_empty() && !interrupted {
        return None;
    }
    record(
        &v["timestamp"],
        json!({"text": bounded(&text), "interrupted": interrupted,
            "sid": v["sessionId"], "cwd": v["cwd"]}),
    )
}

fn codex_line(v: &Value) -> Option<Parsed> {
    let p = &v["payload"];
    match (v["type"].as_str()?, p["type"].as_str()) {
        // identity of the file: never delivered as an event
        ("session_meta", _) => Some((
            EventType::SessionStarted,
            None,
            json!({"sid": p["id"], "cwd": p["cwd"], "version": p["cli_version"]}),
        )),
        ("response_item", Some("message")) if p["role"] == "assistant" => {
            let text = texts(&p["content"], "output_text");
            (!text.trim().is_empty()).then_some(())?;
            record(
                &v["timestamp"],
                json!({"text": bounded(&text), "interrupted": false}),
            )
        }
        ("event_msg", Some("turn_aborted")) => {
            record(&v["timestamp"], json!({"text": "", "interrupted": true}))
        }
        _ => None,
    }
}

/// What one pass found. `cursor` and `verified` are to be saved only once the records are stored
/// or spooled.
pub struct Batch {
    pub records: Vec<Record>,
    pub cursor: Cursor,
    pub verified: bool,
}

pub struct Source<'a> {
    pub client: ClientKind,
    pub profile: &'a Profile,
    pub root: &'a Root,
    pub native_session: &'a str,
}

impl Source<'_> {
    fn same_directory(&self, cwd: &Value) -> bool {
        cwd.as_str()
            .and_then(|c| resolve_root(self.profile, Path::new(c)))
            .is_some_and(|r| r.dir == self.root.dir)
    }

    /// `Ok(None)` when transcript capture is not authorized for this directory.
    pub fn read(
        &self,
        path: &Path,
        prior: Option<&Cursor>,
        verified: bool,
    ) -> Result<Option<Batch>, String> {
        let (Some(since), Some(allowed)) =
            (&self.root.transcripts_since, &self.profile.transcript_root)
        else {
            return Ok(None);
        };
        if path.extension().is_none_or(|e| e != "jsonl") {
            return Err("the transcript is not a .jsonl file".into());
        }
        let path = check_path(path, std::slice::from_ref(allowed))
            .map_err(|e| format!("transcript refused: {e:?}"))?;
        let client = self.client;
        let parse = |line: &[u8]| {
            let v: Option<Value> = serde_json::from_slice(line).ok();
            Ok(v.and_then(|v| match client {
                ClientKind::ClaudeCode => claude_line(&v),
                ClientKind::Codex => codex_line(&v),
            }))
        };
        let chunk = read_chunk_with(&path, prior, &parse)
            .map_err(|e| format!("transcript unreadable: {e:?}"))?;
        // a replaced or truncated file is a different file: identify it again
        let mut verified = verified && chunk.reset.is_none();
        let mut records = Vec::new();
        for mut r in chunk.records {
            let mine =
                |v: &Value| v["sid"] == self.native_session && self.same_directory(&v["cwd"]);
            match client {
                ClientKind::Codex if r.event_type == EventType::SessionStarted => {
                    let version = r.payload["version"].as_str().unwrap_or_default();
                    verified = supported(CODEX_VERSIONS, version) && mine(&r.payload);
                    continue;
                }
                ClientKind::Codex if !verified => continue,
                ClientKind::ClaudeCode if !mine(&r.payload) => continue,
                _ => {}
            }
            // nothing from before the owner's authorization; a time that cannot be read, on
            // either side, counts as before
            let recent = r
                .event_ts
                .as_deref()
                .and_then(instant_ns)
                .zip(instant_ns(since))
                .is_some_and(|(t, s)| t >= s);
            if !recent {
                continue;
            }
            if let Some(o) = r.payload.as_object_mut() {
                o.remove("sid");
                o.remove("cwd");
            }
            records.push(r);
        }
        Ok(Some(Batch {
            records,
            cursor: chunk.next,
            verified,
        }))
    }
}

pub fn cursor_to_json(c: &Cursor) -> Value {
    json!({"offset": c.offset, "head": c.head_sha256, "tail": c.tail_sha256,
        "born": c.file_born, "generation": c.generation, "skipping": c.skipping})
}

pub fn cursor_from_json(v: &Value) -> Option<Cursor> {
    Some(Cursor {
        offset: v["offset"].as_u64()?,
        head_sha256: v["head"].as_str()?.into(),
        tail_sha256: v["tail"].as_str()?.into(),
        file_born: v["born"].as_str()?.into(),
        generation: v["generation"].as_u64()?,
        skipping: v["skipping"].as_bool()?,
    })
}
