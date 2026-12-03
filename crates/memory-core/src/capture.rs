//! Incremental transcript capture (ADR-0014): reading side only. This module never scans
//! directories and never writes. It reads ONE file named by the caller, inside an explicitly
//! authorized root, and returns the complete records after a cursor together with the next cursor.
//! The storage layer commits records and cursor in one transaction.
//!
//! The record format is the neutral SYNTHETIC schema validated in M0-C
//! (`{"kind":"user|assistant|tool_result|compaction_start|compaction_end|session_end", ...}`).
//! Client-specific transcript parsers and live discovery are M4 work.

use crate::event::EventType;
use crate::ids::sha256_hex;
use crate::redact::redact;
use crate::time::is_rfc3339_utc;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

pub const MAX_LINE_BYTES: usize = 60 * 1024;
pub const CHUNK_BYTES: usize = 256 * 1024;
const MAX_RECORDS_PER_CHUNK: usize = 200;
const FP_BYTES: u64 = 256;
const DENIED_NAMES: [&str; 7] = [
    ".env",
    "id_rsa",
    "id_ed25519",
    "credentials",
    "credentials.json",
    "secrets.json",
    ".netrc",
];
const DENIED_EXTS: [&str; 6] = ["pem", "key", "pfx", "p12", "kdbx", "token"];
const DENIED_DIRS: [&str; 4] = [".ssh", ".aws", ".gnupg", "credentials"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    /// The path is not allowed (traversal, link, denied name, outside the authorized roots).
    Denied(&'static str),
    Missing,
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub offset: u64,
    pub head_sha256: String,
    pub tail_sha256: String,
    pub file_born: String,
    pub generation: u64,
    /// Inside an oversize line: discard until the next newline.
    pub skipping: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub offset: u64,
    pub line_sha256: String,
    pub event_type: EventType,
    pub event_ts: Option<String>,
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejection {
    pub offset: u64,
    pub line_sha256: String,
    pub reason: &'static str,
    /// Redacted, at most 80 characters.
    pub excerpt: String,
}

#[derive(Clone, Debug)]
pub struct Chunk {
    pub records: Vec<Record>,
    pub rejections: Vec<Rejection>,
    pub next: Cursor,
    /// `truncated` or `replaced`: reading restarted from the beginning.
    pub reset: Option<&'static str>,
    /// Another call would make progress.
    pub more: bool,
    pub unread_bytes: u64,
}

fn io(e: std::io::Error) -> CaptureError {
    if e.kind() == std::io::ErrorKind::NotFound {
        CaptureError::Missing
    } else {
        // the OS error kind only: messages may contain paths
        CaptureError::Io(format!("{:?}", e.kind()))
    }
}

/// Conservative path policy. Returns the canonical path of a regular file inside one of `roots`.
pub fn check_path(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, CaptureError> {
    if !path.is_absolute() {
        return Err(CaptureError::Denied("path must be absolute"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(CaptureError::Denied("path traversal"));
    }
    let roots: Vec<PathBuf> = roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .collect();
    // the authorization decision comes first, so nothing is revealed about other files
    let parent = path
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .ok_or(CaptureError::Denied("outside the authorized directories"))?;
    if !roots.iter().any(|r| parent.starts_with(r)) {
        return Err(CaptureError::Denied("outside the authorized directories"));
    }
    // no symlink or junction anywhere between the authorized root and the file
    let mut cur = Some(path);
    while let Some(p) = cur {
        if std::fs::canonicalize(p).is_ok_and(|c| roots.contains(&c)) {
            break;
        }
        let m = std::fs::symlink_metadata(p).map_err(io)?;
        if m.file_type().is_symlink() {
            return Err(CaptureError::Denied("symbolic link or junction"));
        }
        cur = p.parent();
    }
    let resolved = std::fs::canonicalize(path).map_err(io)?;
    if !roots.iter().any(|r| resolved.starts_with(r)) {
        return Err(CaptureError::Denied("outside the authorized directories"));
    }
    let lower = |s: &std::ffi::OsStr| s.to_string_lossy().to_ascii_lowercase();
    let name = resolved.file_name().map(lower).unwrap_or_default();
    let ext = resolved.extension().map(lower).unwrap_or_default();
    let denied_dir = resolved
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .any(|c| DENIED_DIRS.contains(&lower(c.as_os_str()).as_str()));
    if DENIED_NAMES.contains(&name.as_str()) || DENIED_EXTS.contains(&ext.as_str()) || denied_dir {
        return Err(CaptureError::Denied("sensitive file name or directory"));
    }
    if !std::fs::metadata(&resolved).map_err(io)?.is_file() {
        return Err(CaptureError::Denied("not a regular file"));
    }
    Ok(resolved)
}

/// Opaque identity of a source: the path itself is never stored.
pub fn source_key(canonical: &Path) -> String {
    sha256_hex(canonical.to_string_lossy().as_bytes())[..32].to_string()
}

fn window(f: &mut File, from: u64, len: u64) -> Result<Vec<u8>, CaptureError> {
    f.seek(SeekFrom::Start(from)).map_err(io)?;
    let mut b = Vec::with_capacity(len as usize);
    f.by_ref().take(len).read_to_end(&mut b).map_err(io)?;
    Ok(b)
}

fn fingerprints(f: &mut File, offset: u64) -> Result<(String, String), CaptureError> {
    let n = offset.min(FP_BYTES);
    Ok((
        sha256_hex(&window(f, 0, n)?),
        sha256_hex(&window(f, offset - n, n)?),
    ))
}

/// Read at most one bounded chunk of complete records after `prior`.
pub fn read_chunk(path: &Path, prior: Option<&Cursor>) -> Result<Chunk, CaptureError> {
    read_chunk_with(path, prior, &|line| parse(line).map(Some))
}

/// What one line maps to: `None` skips it, an error rejects it.
pub type LineParser<'a> = dyn Fn(&[u8]) -> Result<Option<Parsed>, (&'static str, String)> + 'a;

/// The same incremental, bounded reader with another line format.
pub fn read_chunk_with(
    path: &Path,
    prior: Option<&Cursor>,
    parse_line: &LineParser<'_>,
) -> Result<Chunk, CaptureError> {
    let mut f = File::open(path).map_err(io)?;
    let meta = f.metadata().map_err(io)?;
    let len = meta.len();
    let born = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_default();
    let mut reset = None;
    let (mut offset, mut skipping, mut generation) = (0u64, false, 0u64);
    if let Some(c) = prior {
        (offset, skipping, generation) = (c.offset, c.skipping, c.generation);
        if c.offset > len {
            reset = Some("truncated");
        } else {
            let (head, tail) = fingerprints(&mut f, c.offset)?;
            if c.file_born != born || head != c.head_sha256 || tail != c.tail_sha256 {
                reset = Some("replaced");
            }
        }
        if reset.is_some() {
            (offset, skipping, generation) = (0, false, generation + 1);
        }
    }
    let buf = window(&mut f, offset, CHUNK_BYTES as u64)?;
    let (mut records, mut rejections) = (Vec::new(), Vec::new());
    let mut pos = 0usize;
    if skipping {
        match buf.iter().position(|b| *b == b'\n') {
            Some(i) => {
                pos = i + 1;
                skipping = false;
            }
            None => pos = buf.len(),
        }
    }
    while !skipping && pos < buf.len() && records.len() + rejections.len() < MAX_RECORDS_PER_CHUNK {
        let start = offset + pos as u64;
        let Some(rel) = buf[pos..].iter().position(|b| *b == b'\n') else {
            // partial trailing record: wait, unless it can never fit
            if buf.len() - pos > MAX_LINE_BYTES {
                rejections.push(Rejection {
                    offset: start,
                    line_sha256: sha256_hex(&buf[pos..]),
                    reason: "oversize_line",
                    excerpt: String::new(),
                });
                pos = buf.len();
                skipping = true;
            }
            break;
        };
        let raw = &buf[pos..pos + rel];
        pos += rel + 1;
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        let sha = sha256_hex(line);
        let reject = |reason: &'static str, excerpt: String| Rejection {
            offset: start,
            line_sha256: sha.clone(),
            reason,
            excerpt,
        };
        if line.len() > MAX_LINE_BYTES {
            rejections.push(reject("oversize_line", String::new()));
            continue;
        }
        match parse_line(line) {
            Ok(None) => {}
            Ok(Some((event_type, event_ts, payload))) => records.push(Record {
                offset: start,
                line_sha256: sha,
                event_type,
                event_ts,
                payload,
            }),
            Err((reason, excerpt)) => rejections.push(reject(reason, excerpt)),
        }
    }
    let new_offset = offset + pos as u64;
    let (head_sha256, tail_sha256) = fingerprints(&mut f, new_offset)?;
    let capped = records.len() + rejections.len() >= MAX_RECORDS_PER_CHUNK;
    Ok(Chunk {
        records,
        rejections,
        more: new_offset < len && pos > 0 && (capped || buf.len() == CHUNK_BYTES),
        unread_bytes: len.saturating_sub(new_offset),
        next: Cursor {
            offset: new_offset,
            head_sha256,
            tail_sha256,
            file_born: born,
            generation,
            skipping,
        },
        reset,
    })
}

pub type Parsed = (EventType, Option<String>, Value);

/// Only fixed fields are mapped: a transcript can never supply identity, authority, memory
/// candidates or a session.
fn parse(line: &[u8]) -> Result<Parsed, (&'static str, String)> {
    let text = std::str::from_utf8(line).map_err(|_| ("invalid_utf8", String::new()))?;
    let excerpt = || redact(&text.chars().take(80).collect::<String>()).0;
    let v: Value = serde_json::from_str(text).map_err(|_| ("malformed_json", excerpt()))?;
    if !v.is_object() {
        return Err(("not_an_object", excerpt()));
    }
    let body = redact(v["text"].as_str().unwrap_or_default()).0;
    let (et, payload) = match v["kind"].as_str().unwrap_or_default() {
        "user" => (EventType::UserMessageCaptured, json!({"text": body})),
        "assistant" => (EventType::AssistantMessageCaptured, json!({"text": body})),
        "tool_result" => (
            EventType::ToolResultCaptured,
            // raw tool output is not retained by default
            json!({
                "tool": v["tool"].as_str().map(|t| t.chars().take(80).collect::<String>()),
                "ok": v["ok"].as_bool(),
                "output_bytes": body.len(),
            }),
        ),
        "compaction_start" => (EventType::ContextCompactionStarted, json!({})),
        "compaction_end" => (EventType::ContextCompactionCompleted, json!({})),
        "session_end" => (EventType::SessionEnded, json!({})),
        _ => return Err(("unknown_kind", excerpt())),
    };
    let ts = v["ts"]
        .as_str()
        .filter(|t| is_rfc3339_utc(t))
        .map(str::to_string);
    Ok((et, ts, payload))
}
