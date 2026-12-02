//! Incremental transcript capture with DURABLE ACCEPTANCE.
//!
//! * Reads only complete records (newline-terminated); a partial trailing line is left for later.
//! * Accepted events, quarantined (rejected) records and the new byte offset are written in ONE
//!   SQLite transaction: the offset advances only after the records are durable.
//! * Event ids derive from (source, byte offset, line hash), so re-reads never duplicate.
//! * Truncation, rotation and replacement are detected (size < offset, head fingerprint changed).
//! * Denied paths, traversal, oversize lines, invalid UTF-8 and malformed JSON never crash the
//!   ingestor and are never silently dropped: rejections are stored durably.
//! * Everything is keyed by (workspace, principal): nothing leaks across workspaces.
//!
//! "Accepted" here means durable event intake. It does NOT mean that structured memory was
//! committed or that any semantic extraction took place.
//!
//! The transcript record format below is a neutral SYNTHETIC fixture schema. Real client
//! transcript formats are not stable interfaces (the Codex documentation says so) and were not
//! inspected: per-client parsers are production work and must be version-gated.

use crate::adapters::{Client, text_payload};
use crate::event::{Event, EventType, PROTOCOL, Privacy, SourceRef, derive_id, sha256_hex};
use crate::time::is_rfc3339_utc;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

pub const MAX_LINE_BYTES: usize = 1024 * 1024;
const FP_BYTES: usize = 256;

#[derive(Clone, Debug)]
pub struct PathPolicy {
    pub allowed_roots: Vec<PathBuf>,
    pub denied_names: Vec<String>,
    pub denied_exts: Vec<String>,
    pub denied_dirs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denied {
    Traversal,
    OutsideAllowedRoots,
    DeniedName(String),
}

impl PathPolicy {
    pub fn new(allowed_roots: Vec<PathBuf>) -> Self {
        Self {
            allowed_roots,
            denied_names: [
                ".env",
                "id_rsa",
                "id_ed25519",
                "credentials",
                "credentials.json",
                "secrets.json",
                ".netrc",
            ]
            .map(String::from)
            .to_vec(),
            denied_exts: ["pem", "key", "pfx", "p12", "kdbx"]
                .map(String::from)
                .to_vec(),
            denied_dirs: [".ssh", ".aws", ".gnupg"].map(String::from).to_vec(),
        }
    }

    /// Returns the normalised path if ingestion is allowed. Never follows `..`.
    pub fn check(&self, path: &Path) -> Result<PathBuf, Denied> {
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(Denied::Traversal);
        }
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| {
            // missing file: resolve the parent so a later-created file is still checked
            match (
                path.parent().and_then(|p| std::fs::canonicalize(p).ok()),
                path.file_name(),
            ) {
                (Some(p), Some(n)) => p.join(n),
                _ => path.to_path_buf(),
            }
        });
        let lower = |s: &std::ffi::OsStr| s.to_string_lossy().to_ascii_lowercase();
        let name = resolved.file_name().map(lower).unwrap_or_default();
        if self.denied_names.contains(&name) {
            return Err(Denied::DeniedName(name));
        }
        if let Some(ext) = resolved.extension().map(lower)
            && self.denied_exts.contains(&ext)
        {
            return Err(Denied::DeniedName(format!(".{ext}")));
        }
        if let Some(c) = resolved
            .components()
            .map(|c| lower(c.as_os_str()))
            .find(|c| self.denied_dirs.contains(c))
        {
            return Err(Denied::DeniedName(c));
        }
        let inside = self
            .allowed_roots
            .iter()
            .filter_map(|r| std::fs::canonicalize(r).ok())
            .any(|r| resolved.starts_with(r));
        if inside {
            Ok(resolved)
        } else {
            Err(Denied::OutsideAllowedRoots)
        }
    }
}

#[derive(Clone, Debug)]
pub struct SourceSpec {
    pub workspace: String,
    pub principal: String,
    pub project: String,
    pub client: Client,
    pub client_version: Option<String>,
    pub default_session: String,
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// Fail after writing events and offset but before COMMIT (transaction rolls back).
    BeforeCommit,
    /// Fail right after COMMIT, before the caller learns about it (process died after durability).
    AfterCommit,
}

#[derive(Debug, PartialEq, Eq)]
pub enum IngestError {
    Denied(Denied),
    Injected(&'static str),
    Io(String),
    Db(String),
}

impl From<rusqlite::Error> for IngestError {
    fn from(e: rusqlite::Error) -> Self {
        IngestError::Db(e.to_string())
    }
}
impl From<std::io::Error> for IngestError {
    fn from(e: std::io::Error) -> Self {
        IngestError::Io(e.to_string())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub missing: bool,
    pub accepted: u64,
    pub duplicates: u64,
    pub rejected: u64,
    pub offset: u64,
    pub partial_tail_bytes: u64,
    pub rotated_or_replaced: bool,
    pub truncated: bool,
}

pub struct Ingestor {
    conn: Connection,
    policy: PathPolicy,
    pub chunk_bytes: usize,
    pub fault: Fault,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sources (
    workspace TEXT NOT NULL, principal TEXT NOT NULL, source_key TEXT NOT NULL,
    path_display TEXT NOT NULL, head_fp TEXT NOT NULL DEFAULT '', fp_len INTEGER NOT NULL DEFAULT 0,
    byte_offset INTEGER NOT NULL DEFAULT 0, generation INTEGER NOT NULL DEFAULT 0,
    skip_to_newline INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'ok',
    PRIMARY KEY (workspace, principal, source_key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS events (
    workspace TEXT NOT NULL, principal TEXT NOT NULL, event_id TEXT NOT NULL,
    session_id TEXT NOT NULL, event_type TEXT NOT NULL, accepted_at TEXT NOT NULL, json TEXT NOT NULL,
    PRIMARY KEY (workspace, principal, event_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS rejections (
    workspace TEXT NOT NULL, principal TEXT NOT NULL, source_key TEXT NOT NULL,
    byte_start INTEGER NOT NULL, byte_end INTEGER NOT NULL, reason TEXT NOT NULL,
    line_sha256 TEXT NOT NULL, excerpt TEXT NOT NULL, accepted_at TEXT NOT NULL,
    PRIMARY KEY (workspace, principal, source_key, byte_start, line_sha256)
) WITHOUT ROWID;";

impl Ingestor {
    pub fn open(db: &Path, policy: PathPolicy, chunk_bytes: usize) -> Result<Self, IngestError> {
        let conn = Connection::open(db)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn,
            policy,
            chunk_bytes: chunk_bytes.max(16),
            fault: Fault::None,
        })
    }

    pub fn event_count(&self, workspace: &str, principal: &str) -> u64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE workspace=?1 AND principal=?2",
                params![workspace, principal],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0) as u64
    }
    pub fn rejection_count(&self, workspace: &str, principal: &str) -> u64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM rejections WHERE workspace=?1 AND principal=?2",
                params![workspace, principal],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0) as u64
    }
    pub fn rejection_reasons(&self, workspace: &str, principal: &str) -> Vec<String> {
        let mut st = self.conn.prepare("SELECT reason FROM rejections WHERE workspace=?1 AND principal=?2 ORDER BY byte_start").unwrap();
        st.query_map(params![workspace, principal], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }
    pub fn events(&self, workspace: &str, principal: &str) -> Vec<Event> {
        let mut st = self.conn.prepare("SELECT json FROM events WHERE workspace=?1 AND principal=?2 ORDER BY accepted_at, event_id").unwrap();
        st.query_map(params![workspace, principal], |r| r.get::<_, String>(0))
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|j| serde_json::from_str::<Value>(&j).ok())
            .filter_map(|v| Event::from_json(&v).ok())
            .collect()
    }
    pub fn offset(&self, workspace: &str, principal: &str, source_key: &str) -> Option<u64> {
        self.conn.query_row("SELECT byte_offset FROM sources WHERE workspace=?1 AND principal=?2 AND source_key=?3", params![workspace, principal, source_key], |r| r.get::<_, i64>(0)).ok().map(|o| o as u64)
    }
    pub fn source_key(path: &Path) -> String {
        sha256_hex(path.to_string_lossy().as_bytes())[..16].to_string()
    }

    /// Ingest everything currently available (chunk by chunk, one durable transaction each).
    pub fn ingest(&mut self, spec: &SourceSpec, now: &str) -> Result<Report, IngestError> {
        let path = self.policy.check(&spec.path).map_err(IngestError::Denied)?;
        let key = Self::source_key(&path);
        let (ws, pr) = (spec.workspace.as_str(), spec.principal.as_str());
        let mut report = Report::default();
        let Ok(meta) = std::fs::metadata(&path) else {
            self.conn.execute(
                "INSERT INTO sources(workspace, principal, source_key, path_display, status) VALUES (?1,?2,?3,?4,'missing')
                 ON CONFLICT(workspace, principal, source_key) DO UPDATE SET status='missing'",
                params![ws, pr, key, path.display().to_string()],
            )?;
            report.missing = true;
            report.offset = self.offset(ws, pr, &key).unwrap_or(0);
            return Ok(report);
        };
        let len = meta.len();
        self.conn.execute(
            "INSERT INTO sources(workspace, principal, source_key, path_display) VALUES (?1,?2,?3,?4)
             ON CONFLICT(workspace, principal, source_key) DO UPDATE SET status='ok'",
            params![ws, pr, key, path.display().to_string()],
        )?;
        let (mut offset, mut skip, head_fp, fp_len, mut generation): (u64, bool, String, u64, i64) = self.conn.query_row(
            "SELECT byte_offset, skip_to_newline, head_fp, fp_len, generation FROM sources WHERE workspace=?1 AND principal=?2 AND source_key=?3",
            params![ws, pr, key],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? != 0, r.get(2)?, r.get::<_, i64>(3)? as u64, r.get(4)?)),
        )?;

        let mut f = File::open(&path)?;
        // truncation / replacement detection
        if offset > len || (fp_len > 0 && len < fp_len) {
            report.truncated = true;
        } else if fp_len > 0 {
            let mut buf = vec![0u8; fp_len as usize];
            f.read_exact(&mut buf)?;
            if sha256_hex(&buf) != head_fp {
                report.rotated_or_replaced = true;
            }
        }
        if report.truncated || report.rotated_or_replaced {
            offset = 0;
            skip = false;
            generation += 1;
            // persist the reset immediately: nothing is lost, ids dedupe re-read records
            self.conn.execute("UPDATE sources SET byte_offset=0, skip_to_newline=0, head_fp='', fp_len=0, generation=?4 WHERE workspace=?1 AND principal=?2 AND source_key=?3", params![ws, pr, key, generation])?;
        }

        loop {
            // Read a bounded window; grow it (up to the line cap) only while a single record does
            // not yet fit, so memory stays bounded by MAX_LINE_BYTES.
            let mut want = self.chunk_bytes;
            let buf = loop {
                f.seek(SeekFrom::Start(offset))?;
                let mut b = Vec::with_capacity(want);
                f.by_ref().take(want as u64).read_to_end(&mut b)?;
                let eof = b.len() < want;
                if b.contains(&b'\n') || eof || want > MAX_LINE_BYTES {
                    break b;
                }
                want = (want * 2).min(MAX_LINE_BYTES + 1);
            };
            if buf.is_empty() {
                break;
            }
            let mut pos = 0usize; // consumed bytes within buf
            let mut events: Vec<(Event, String)> = Vec::new();
            let mut rejections: Vec<(u64, u64, &'static str, String, String)> = Vec::new();
            let mut new_skip = skip;
            if skip {
                match buf.iter().position(|b| *b == b'\n') {
                    Some(i) => {
                        pos = i + 1;
                        new_skip = false;
                    }
                    None => {
                        pos = buf.len(); // still inside the oversize line
                    }
                }
            }
            while !new_skip && pos < buf.len() {
                let Some(rel) = buf[pos..].iter().position(|b| *b == b'\n') else {
                    // partial trailing record
                    let partial = buf.len() - pos;
                    if partial > MAX_LINE_BYTES {
                        let start = offset + pos as u64;
                        rejections.push((
                            start,
                            start + partial as u64,
                            "oversize_line",
                            sha256_hex(&buf[pos..]),
                            String::new(),
                        ));
                        pos = buf.len();
                        new_skip = true;
                    }
                    break;
                };
                let line_start = offset + pos as u64;
                let raw = &buf[pos..pos + rel];
                let line_end = line_start + rel as u64 + 1;
                pos += rel + 1;
                let line = raw.strip_suffix(b"\r").unwrap_or(raw);
                if line.is_empty() {
                    continue;
                }
                if line.len() > MAX_LINE_BYTES {
                    rejections.push((
                        line_start,
                        line_end,
                        "oversize_line",
                        sha256_hex(line),
                        String::new(),
                    ));
                    continue;
                }
                let lsha = sha256_hex(line);
                match parse_record(spec, &key, line_start, &lsha, line, now) {
                    Ok(e) => events.push((e, lsha)),
                    Err((reason, excerpt)) => {
                        rejections.push((line_start, line_end, reason, lsha, excerpt))
                    }
                }
            }
            if pos == 0 && !new_skip && rejections.is_empty() && events.is_empty() {
                // only a partial record is available (shorter than the cap): wait for more data
                break;
            }
            let new_offset = offset + pos as u64;
            let fp_n = (new_offset.min(FP_BYTES as u64)) as usize;
            let new_fp = {
                let mut head = vec![0u8; fp_n];
                if fp_n > 0 {
                    let mut g = File::open(&path)?;
                    g.read_exact(&mut head)?;
                }
                sha256_hex(&head)
            };

            let tx = self.conn.transaction()?;
            let (mut acc, mut dup) = (0u64, 0u64);
            for (e, _) in &events {
                let n = tx.execute(
                    "INSERT OR IGNORE INTO events(workspace, principal, event_id, session_id, event_type, accepted_at, json) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                    params![e.workspace, e.principal_id, e.event_id, e.session_id, e.event_type.as_str(), now, e.to_json().to_string()],
                )?;
                if n == 1 { acc += 1 } else { dup += 1 }
            }
            let mut rej = 0u64;
            for (s, en, reason, sha, excerpt) in &rejections {
                let n = tx.execute(
                    "INSERT OR IGNORE INTO rejections(workspace, principal, source_key, byte_start, byte_end, reason, line_sha256, excerpt, accepted_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![ws, pr, key, *s as i64, *en as i64, reason, sha, excerpt, now],
                )?;
                rej += n as u64;
            }
            tx.execute(
                "UPDATE sources SET byte_offset=?4, head_fp=?5, fp_len=?6, skip_to_newline=?7 WHERE workspace=?1 AND principal=?2 AND source_key=?3",
                params![ws, pr, key, new_offset as i64, new_fp, fp_n as i64, new_skip as i64],
            )?;
            if self.fault == Fault::BeforeCommit {
                self.fault = Fault::None;
                return Err(IngestError::Injected("before commit")); // tx dropped => rolled back
            }
            tx.commit()?;
            if self.fault == Fault::AfterCommit {
                self.fault = Fault::None;
                return Err(IngestError::Injected("after commit"));
            }
            report.accepted += acc;
            report.duplicates += dup;
            report.rejected += rej;
            offset = new_offset;
            skip = new_skip;
        }
        report.offset = offset;
        report.partial_tail_bytes = len.saturating_sub(offset);
        Ok(report)
    }
}

/// Synthetic fixture record -> canonical event, or a rejection (reason, safe excerpt).
fn parse_record(
    spec: &SourceSpec,
    key: &str,
    start: u64,
    lsha: &str,
    line: &[u8],
    now: &str,
) -> Result<Event, (&'static str, String)> {
    let text = std::str::from_utf8(line).map_err(|_| ("invalid_utf8", String::new()))?;
    let excerpt = |t: &str| crate::redact::redact(&t.chars().take(80).collect::<String>()).0;
    let v: Value = serde_json::from_str(text).map_err(|_| ("malformed_json", excerpt(text)))?;
    if !v.is_object() {
        return Err(("not_an_object", excerpt(text)));
    }
    let kind = v["kind"].as_str().unwrap_or_default();
    let (et, payload) = match kind {
        "user" => (
            EventType::UserMessageCaptured,
            text_payload(v["text"].as_str().unwrap_or_default()),
        ),
        "assistant" => (
            EventType::AssistantMessageCaptured,
            text_payload(v["text"].as_str().unwrap_or_default()),
        ),
        "tool_result" => (
            EventType::ToolResultCaptured,
            json!({"tool": v["tool"], "ok": v["ok"].as_bool().unwrap_or(true), "output_bytes": v["text"].as_str().map_or(0, str::len)}),
        ),
        "compaction_start" => (EventType::ContextCompactionStarted, json!({})),
        "compaction_end" => (EventType::ContextCompactionCompleted, json!({})),
        "session_end" => (EventType::SessionEnded, json!({})),
        _ => return Err(("unknown_kind", excerpt(text))),
    };
    let session = v["session"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() < 200)
        .unwrap_or(&spec.default_session)
        .to_string();
    let mut payload = payload;
    if session != spec.default_session {
        payload["session_switch"] = json!(true);
    }
    payload["event_ts_origin"] = json!(if v["ts"].as_str().is_some_and(is_rfc3339_utc) {
        "source"
    } else {
        "ingestion"
    });
    let ts = v["ts"]
        .as_str()
        .filter(|t| is_rfc3339_utc(t))
        .unwrap_or(now)
        .to_string();
    let id = derive_id(
        "ev",
        &[
            "tx",
            &spec.workspace,
            &spec.principal,
            key,
            &start.to_string(),
            lsha,
        ],
    );
    let e = Event {
        protocol: PROTOCOL.into(),
        event_id: id.clone(),
        client_type: spec.client.name().into(),
        client_version: spec.client_version.clone(),
        principal_id: spec.principal.clone(),
        workspace: spec.workspace.clone(),
        project: spec.project.clone(),
        session_id: session,
        turn_id: None,
        event_type: et,
        event_ts: ts,
        ingested_ts: now.to_string(),
        source: SourceRef {
            kind: "transcript".into(),
            reference: key.to_string(),
            offset: Some(start),
        },
        privacy: Privacy::LocalOnly,
        idempotency_key: id,
        payload,
    };
    e.validate().map_err(|_| ("invalid_event", excerpt(text)))?;
    Ok(e)
}
