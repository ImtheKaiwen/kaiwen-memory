//! The purge ledger, format `/2` (ADR-0052 part C-1): an append-only hash chain of the redactions
//! a vault has made, kept beside the database in `purge-ledger.jsonl`.
//!
//! * This code never modifies or removes a record: every update replaces the file atomically with
//!   a file whose prefix is the previous bytes. **Tampering is detected** (an edited, reordered,
//!   inserted or half-written record fails verification), but **removing whole records from the
//!   END of the file, or deleting the file, is not detectable by the file alone**: the database is
//!   re-appended, so only obligations that exist only in the ledger (imported `/1` entries,
//!   explicit-ledger extras, other-lineage obligations) can be lost that way. ADR-0053 anchors the
//!   head outside the vault directory (`crate::anchor`): a ledger that lacks an anchored position
//!   (truncated, deleted, replaced, rolled back) refuses the start.
//! * Record `N` carries `prev` (the hash of record `N-1`, or the genesis hash of the vault) and its
//!   own `hash` over a canonical encoding; verification recomputes the whole chain.
//! * Hashes and sequence numbers are compared for equality and chain membership only, never as a
//!   measure of "newer": a receipt proves historical coverage, not current freshness.
//! * Identifiers only: no content, names or content digests.
//!
//! The legacy `/1` file (`purge-ledger.json`) is read as an unverifiable list of obligations and
//! imported; it is never written and never deleted.

use crate::migrate::db_err;
use crate::vault::{VaultPaths, meta_get};
use memory_core::StoreError;
use memory_core::ids::{new_id, sha256_hex};
use memory_core::inbox::RedactionSpec;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FORMAT_V2: &str = "kaiwen-purge-ledger/2";
pub const FORMAT_V1: &str = "kaiwen-purge-ledger/1";

/// `/2`, the file this version maintains.
pub fn ledger_path(dir: &Path) -> PathBuf {
    dir.join("purge-ledger.jsonl")
}

/// `/1`, read for compatibility only.
pub fn legacy_path(dir: &Path) -> PathBuf {
    dir.join("purge-ledger.json")
}

/// One redaction, as the ledger keeps it: identifiers only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redaction {
    pub id: String,
    pub workspace_id: String,
    pub by: String,
    pub at_us: i64,
    pub spec: RedactionSpec,
}

impl Redaction {
    /// The same obligation: identity, workspace, time and plan. `by` is attribution only: a
    /// restore re-attributes a redaction to the restoring owner when the original principal is
    /// not in the backup, and that must not make the database and the ledger "disagree".
    pub fn same_as(&self, other: &Redaction) -> bool {
        self.id == other.id
            && self.workspace_id == other.workspace_id
            && self.at_us == other.at_us
            && self.spec == other.spec
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finalized {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub source: String,
    pub source_sha256: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoredFrom {
    pub backup_sha256: String,
    pub source_seq: u64,
    pub source_head: String,
    pub at_us: i64,
}

/// ADR-0053: the identity of the lineage this ledger continues and the anchor established for it.
/// Recorded once per lineage (a restore writes it for the new child lineage).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Established {
    pub lineage_id: String,
    pub instance_id: String,
    pub parent_lineage_id: Option<String>,
    pub source_seq: Option<u64>,
    pub source_head: Option<String>,
    pub origin: String,
    pub anchor_id: String,
    /// `default` (the per-user anchor directory) or an absolute path.
    pub location: String,
    pub at_us: i64,
}

/// An owner re-established a lost, invalid or degraded anchor with the named evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reestablished {
    pub lineage_id: String,
    pub anchor_id: String,
    pub location: String,
    /// `existing_anchor`, `receipt` or `anchor_copy`.
    pub evidence: String,
    pub evidence_seq: u64,
    pub at_us: i64,
}

/// An anchor could not be advanced: the state stays degraded until an owner re-establishes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorDegraded {
    pub lineage_id: String,
    pub anchor_id: String,
    pub reason: String,
    pub at_us: i64,
}

/// An owner-configured additional anchor location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorLocation {
    pub lineage_id: String,
    pub anchor_id: String,
    pub location: String,
    pub at_us: i64,
}

/// This lineage took over from `from_lineage_id` (explicit owner adoption); `imported` obligations
/// of that lineage were recorded and applied here first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adopted {
    pub lineage_id: String,
    pub from_lineage_id: String,
    pub from_seq: u64,
    pub from_head: String,
    pub imported: u64,
    pub at_us: i64,
}

/// The vault-level authority reference was set to this lineage (`init`, `select` or `adopt`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selected {
    pub lineage_id: String,
    pub basis: String,
    pub at_us: i64,
}

/// The kinds of record. Kinds are only ever added: an older record keeps its exact canonical
/// encoding, so every issued hash and receipt stays valid. An older binary refuses a ledger with a
/// kind it does not know (fail closed; it also refuses the newer schema).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Applied(Redaction),
    Prepared(Redaction),
    Finalized(Finalized),
    Imported(Imported),
    Restored(RestoredFrom),
    Established(Established),
    Reestablished(Reestablished),
    AnchorDegraded(AnchorDegraded),
    AnchorLocation(AnchorLocation),
    Adopted(Adopted),
    Selected(Selected),
}

impl Body {
    fn kind(&self) -> &'static str {
        match self {
            Body::Applied(_) => "applied",
            Body::Prepared(_) => "prepared",
            Body::Finalized(_) => "finalized",
            Body::Imported(_) => "imported",
            Body::Restored(_) => "restored",
            Body::Established(_) => "established",
            Body::Reestablished(_) => "reestablished",
            Body::AnchorDegraded(_) => "anchor_degraded",
            Body::AnchorLocation(_) => "anchor_location",
            Body::Adopted(_) => "adopted",
            Body::Selected(_) => "selected",
        }
    }

    /// The canonical encoding: the typed struct, compact, fields in declaration order.
    fn canonical(&self) -> String {
        let r = match self {
            Body::Applied(x) | Body::Prepared(x) => serde_json::to_string(x),
            Body::Finalized(x) => serde_json::to_string(x),
            Body::Imported(x) => serde_json::to_string(x),
            Body::Restored(x) => serde_json::to_string(x),
            Body::Established(x) => serde_json::to_string(x),
            Body::Reestablished(x) => serde_json::to_string(x),
            Body::AnchorDegraded(x) => serde_json::to_string(x),
            Body::AnchorLocation(x) => serde_json::to_string(x),
            Body::Adopted(x) => serde_json::to_string(x),
            Body::Selected(x) => serde_json::to_string(x),
        };
        r.expect("plain data always serialises")
    }

    fn parse(kind: &str, v: serde_json::Value) -> Result<Body, String> {
        let bad = |e: serde_json::Error| format!("malformed {kind} record: {e}");
        Ok(match kind {
            "applied" => Body::Applied(serde_json::from_value(v).map_err(bad)?),
            "prepared" => Body::Prepared(serde_json::from_value(v).map_err(bad)?),
            "finalized" => Body::Finalized(serde_json::from_value(v).map_err(bad)?),
            "imported" => Body::Imported(serde_json::from_value(v).map_err(bad)?),
            "restored" => Body::Restored(serde_json::from_value(v).map_err(bad)?),
            "established" => Body::Established(serde_json::from_value(v).map_err(bad)?),
            "reestablished" => Body::Reestablished(serde_json::from_value(v).map_err(bad)?),
            "anchor_degraded" => Body::AnchorDegraded(serde_json::from_value(v).map_err(bad)?),
            "anchor_location" => Body::AnchorLocation(serde_json::from_value(v).map_err(bad)?),
            "adopted" => Body::Adopted(serde_json::from_value(v).map_err(bad)?),
            "selected" => Body::Selected(serde_json::from_value(v).map_err(bad)?),
            other => return Err(format!("unknown record kind {other:?}")),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub seq: u64,
    pub prev: String,
    pub body: Body,
    pub hash: String,
}

fn hash_of(prev: &str, seq: u64, body: &Body) -> String {
    sha256_hex(
        format!(
            "kaiwen-ledger-record/2\n{prev}\n{seq}\n{}\n{}",
            body.kind(),
            body.canonical()
        )
        .as_bytes(),
    )
}

fn genesis(vault_id: &str) -> String {
    sha256_hex(format!("kaiwen-ledger-genesis/2\n{vault_id}").as_bytes())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    pub vault_id: String,
    pub records: Vec<Record>,
}

/// What a holder of a ledger can tell someone else: a historical lower bound.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub vault_id: String,
    pub seq: u64,
    pub head: String,
    /// The lineage whose ledger issued it (absent in receipts issued before ADR-0053). Only a
    /// receipt naming a lineage can serve as owner evidence for that lineage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_id: Option<String>,
}

impl Ledger {
    pub fn new(vault_id: &str) -> Ledger {
        Ledger {
            vault_id: vault_id.into(),
            records: Vec::new(),
        }
    }

    pub fn seq(&self) -> u64 {
        self.records.len() as u64
    }

    /// The hash of the last record, or the genesis hash.
    pub fn head(&self) -> String {
        self.records
            .last()
            .map_or_else(|| genesis(&self.vault_id), |r| r.hash.clone())
    }

    pub fn receipt(&self) -> Receipt {
        Receipt {
            vault_id: self.vault_id.clone(),
            seq: self.seq(),
            head: self.head(),
            lineage_id: None,
        }
    }

    pub fn append(&mut self, body: Body) {
        let (seq, prev) = (self.seq() + 1, self.head());
        let hash = hash_of(&prev, seq, &body);
        self.records.push(Record {
            seq,
            prev,
            body,
            hash,
        });
    }

    /// Every redaction ever recorded (prepared or applied), by id. Never shrinks.
    pub fn obligations(&self) -> Result<BTreeMap<String, Redaction>, StoreError> {
        let mut out: BTreeMap<String, Redaction> = BTreeMap::new();
        for r in &self.records {
            if let Body::Applied(x) | Body::Prepared(x) = &r.body {
                match out.get(&x.id) {
                    Some(old) if old != x => {
                        return Err(StoreError::Invalid(format!(
                            "purge ledger: conflicting records for redaction {}",
                            x.id
                        )));
                    }
                    Some(_) => {}
                    None => {
                        out.insert(x.id.clone(), x.clone());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Redactions recorded as `prepared` that no later `finalized` or `applied` record settled:
    /// authorized by the owner, point of no return passed, completion not yet recorded.
    pub fn unfinalized(&self) -> BTreeMap<String, Redaction> {
        let mut out = BTreeMap::new();
        for r in &self.records {
            match &r.body {
                Body::Prepared(x) => {
                    out.insert(x.id.clone(), x.clone());
                }
                Body::Finalized(f) => {
                    out.remove(&f.id);
                }
                Body::Applied(x) => {
                    out.remove(&x.id);
                }
                _ => {}
            }
        }
        out
    }

    /// Ids a `finalized` or `applied` record settles.
    pub fn settled(&self) -> std::collections::BTreeSet<String> {
        self.records
            .iter()
            .filter_map(|r| match &r.body {
                Body::Finalized(f) => Some(f.id.clone()),
                Body::Applied(x) => Some(x.id.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn contains_receipt(&self, r: &Receipt) -> bool {
        r.vault_id == self.vault_id
            && if r.seq == 0 {
                r.head == genesis(&self.vault_id)
            } else {
                self.records
                    .get(r.seq as usize - 1)
                    .is_some_and(|x| x.hash == r.head)
            }
    }

    fn header_line(vault_id: &str) -> String {
        // written by hand in a fixed order: a map type's key order depends on which crates of the
        // build enable serde_json's `preserve_order`, and a file must verify in every binary
        format!(
            "{{\"format\":{},\"vault_id\":{}}}",
            jstr(FORMAT_V2),
            jstr(vault_id)
        )
    }

    /// The one canonical text of a record. Verification requires a file line to equal it exactly,
    /// so unknown or repeated keys, other spellings and whitespace do not verify.
    fn record_line(r: &Record) -> String {
        format!(
            "{{\"seq\":{},\"prev\":{},\"kind\":{},\"body\":{},\"hash\":{}}}",
            r.seq,
            jstr(&r.prev),
            jstr(r.body.kind()),
            r.body.canonical(),
            jstr(&r.hash)
        )
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Self::header_line(&self.vault_id);
        out.push('\n');
        for r in &self.records {
            out.push_str(&Self::record_line(r));
            out.push('\n');
        }
        out.into_bytes()
    }

    /// Verify and parse. Every defect is a message, never a partial result.
    pub fn parse(bytes: &[u8], expected_vault: Option<&str>) -> Result<Ledger, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
        if !text.ends_with('\n') {
            return Err("truncated: the last line is incomplete".into());
        }
        let mut lines = text.lines();
        let header: serde_json::Value = serde_json::from_str(lines.next().unwrap_or(""))
            .map_err(|e| format!("malformed header: {e}"))?;
        if header["format"] != FORMAT_V2 {
            return Err(format!("not a {FORMAT_V2} ledger"));
        }
        let vault_id = header["vault_id"]
            .as_str()
            .ok_or("the header names no vault")?
            .to_string();
        if expected_vault.is_some_and(|v| v != vault_id) {
            return Err("it belongs to another vault".into());
        }
        let mut ledger = Ledger::new(&vault_id);
        if text.lines().next() != Some(Self::header_line(&vault_id).as_str()) {
            return Err("malformed header: not the canonical form".into());
        }
        for (i, line) in lines.enumerate() {
            let n = i as u64 + 1;
            let v: serde_json::Value =
                serde_json::from_str(line).map_err(|e| format!("record {n}: malformed: {e}"))?;
            let obj = v.as_object().ok_or(format!("record {n}: not an object"))?;
            if obj.len() != 5 {
                return Err(format!("record {n}: unexpected fields"));
            }
            let seq = v["seq"]
                .as_u64()
                .ok_or(format!("record {n}: no sequence"))?;
            let prev = v["prev"].as_str().ok_or(format!("record {n}: no prev"))?;
            let kind = v["kind"].as_str().ok_or(format!("record {n}: no kind"))?;
            let hash = v["hash"].as_str().ok_or(format!("record {n}: no hash"))?;
            if seq != n {
                return Err(format!("record {n}: sequence {seq} is not consecutive"));
            }
            if prev != ledger.head() {
                return Err(format!("record {n}: the chain is broken"));
            }
            let body =
                Body::parse(kind, v["body"].clone()).map_err(|e| format!("record {n}: {e}"))?;
            if hash != hash_of(prev, seq, &body) {
                return Err(format!(
                    "record {n}: the hash does not match its content (tampered or reordered)"
                ));
            }
            let record = Record {
                seq,
                prev: prev.into(),
                body,
                hash: hash.into(),
            };
            if line != Self::record_line(&record) {
                return Err(format!(
                    "record {n}: not the canonical form (unknown or repeated fields, or other spelling)"
                ));
            }
            ledger.records.push(record);
        }
        Ok(ledger)
    }
}

fn jstr(s: &str) -> String {
    serde_json::to_string(s).expect("a string serializes")
}

fn bad(path: &Path, m: &str) -> StoreError {
    StoreError::Invalid(format!(
        "purge ledger {}: {m}. Do not delete it: it may be the only record of a redaction",
        path.display()
    ))
}

/// A `/2` file, verified; `None` if there is none.
pub fn read_file(path: &Path, vault_id: &str) -> Result<Option<Ledger>, StoreError> {
    match std::fs::read(path) {
        Ok(b) => Ledger::parse(&b, Some(vault_id))
            .map(Some)
            .map_err(|m| bad(path, &m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(bad(path, &e.to_string())),
    }
}

/// A ledger file of either format as an explicit argument: obligations only, plus the verified
/// chain when it has one.
pub struct Explicit {
    pub obligations: BTreeMap<String, Redaction>,
    pub chain: Option<Ledger>,
}

pub fn read_explicit(path: &Path, vault_id: &str) -> Result<Explicit, StoreError> {
    let bytes = std::fs::read(path).map_err(|e| bad(path, &e.to_string()))?;
    if bytes.starts_with(b"{\"format\":\"kaiwen-purge-ledger/2\"") {
        let l = Ledger::parse(&bytes, Some(vault_id)).map_err(|m| bad(path, &m))?;
        return Ok(Explicit {
            obligations: l.obligations()?,
            chain: Some(l),
        });
    }
    Ok(Explicit {
        obligations: legacy_obligations(&bytes, vault_id).map_err(|m| bad(path, &m))?,
        chain: None,
    })
}

#[derive(Deserialize)]
struct LegacyFile {
    format: String,
    vault_id: String,
    entries: Vec<Redaction>,
}

fn legacy_obligations(bytes: &[u8], vault_id: &str) -> Result<BTreeMap<String, Redaction>, String> {
    let f: LegacyFile = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if f.format != FORMAT_V1 || f.vault_id != vault_id {
        return Err("it belongs to another vault or format".into());
    }
    Ok(f.entries.into_iter().map(|e| (e.id.clone(), e)).collect())
}

// ------------------------------------------------------------------------------- durability

/// What is known about the persistence of a written ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Durability {
    /// Contents flushed, file replaced, directory flushed.
    FileAndDirectorySynced,
    /// Contents flushed and file replaced; the platform gives no directory flush (Windows).
    /// Power-loss safety is NOT claimed.
    FileSynced,
    /// The file was replaced but the directory flush failed: possibly durable, unknown.
    DirectorySyncFailed,
}

impl Durability {
    pub fn as_str(self) -> &'static str {
        match self {
            Durability::FileAndDirectorySynced => "file_and_directory_synced",
            Durability::FileSynced => "file_synced",
            Durability::DirectorySyncFailed => "directory_sync_failed",
        }
    }
}

/// Test seam: a fault at a named point of one directory's ledger replacement, consumed when hit.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerFault {
    BeforeTemp,
    AfterTemp,
    AfterRename,
}

static FAULTS: Mutex<Vec<(PathBuf, LedgerFault)>> = Mutex::new(Vec::new());

/// The same directory under any spelling (a symbolic link such as macOS's /var, a directory that
/// does not exist yet): the parent is resolved when the directory itself cannot be.
pub(crate) fn fault_key(dir: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(dir) {
        return c;
    }
    match (
        dir.parent().filter(|p| !p.as_os_str().is_empty()),
        dir.file_name(),
    ) {
        (Some(p), Some(n)) => std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .join(n),
        _ => dir.to_path_buf(),
    }
}

#[doc(hidden)]
pub fn inject_ledger_fault(dir: &Path, fault: Option<LedgerFault>) {
    let key = fault_key(dir);
    let mut f = FAULTS.lock().unwrap_or_else(|e| e.into_inner());
    f.retain(|(d, _)| *d != key);
    if let Some(x) = fault {
        f.push((key, x));
    }
}

fn hit(dir: &Path, at: LedgerFault) -> bool {
    let key = fault_key(dir);
    let mut f = FAULTS.lock().unwrap_or_else(|e| e.into_inner());
    match f.iter().position(|(d, x)| *d == key && *x == at) {
        Some(i) => {
            f.remove(i);
            true
        }
        None => false,
    }
}

fn io(e: std::io::Error) -> StoreError {
    StoreError::Internal(format!("cannot write the purge ledger: {e}"))
}

/// Replace the ledger file atomically: temporary file, flush, rename, directory flush where the
/// platform allows. The previous file is intact until the rename.
pub(crate) fn write_ledger(dir: &Path, ledger: &Ledger) -> Result<Durability, StoreError> {
    if hit(dir, LedgerFault::BeforeTemp) {
        return Err(StoreError::Internal(
            "injected fault before the temporary file".into(),
        ));
    }
    let tmp = dir.join(format!("purge-ledger.{}.tmp", new_id("w")));
    {
        use std::io::Write;
        let mut f = File::create(&tmp).map_err(io)?;
        f.write_all(&ledger.to_bytes()).map_err(io)?;
        f.sync_all().map_err(io)?;
    }
    if hit(dir, LedgerFault::AfterTemp) {
        return Err(StoreError::Internal(
            "injected fault before the rename".into(),
        ));
    }
    std::fs::rename(&tmp, ledger_path(dir)).map_err(io)?;
    // from here the new file is in place: an error is never "nothing durable"
    if hit(dir, LedgerFault::AfterRename) {
        return Ok(Durability::DirectorySyncFailed);
    }
    #[cfg(unix)]
    {
        Ok(match File::open(dir).and_then(|d| d.sync_all()) {
            Ok(()) => Durability::FileAndDirectorySynced,
            Err(_) => Durability::DirectorySyncFailed,
        })
    }
    #[cfg(not(unix))]
    {
        Ok(Durability::FileSynced)
    }
}

// ------------------------------------------------------------------------------- the lock

/// `purge-ledger.lock`: one writer at a time across threads and processes, held from before the
/// database is read, so an older snapshot cannot replace a newer one. Lock order: daemon
/// ownership, then the database write lock, then this (a redaction takes it inside its writer
/// transaction, bounded). No holder of this lock ever waits for the database write lock.
pub fn lock(dir: &Path) -> Result<File, StoreError> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("purge-ledger.lock"))
        .map_err(io)?;
    f.lock().map_err(io)?;
    Ok(f)
}

fn remove_stale_temporaries(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("purge-ledger") && name.ends_with(".tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

// ------------------------------------------------------------------------------- the database

pub fn redaction_rows(c: &Connection) -> Result<Vec<Redaction>, StoreError> {
    let present: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'redactions')",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if !present {
        return Ok(Vec::new());
    }
    c.prepare(
        "SELECT id, workspace_id, redacted_by, at_us, spec_json FROM redactions ORDER BY at_us, id",
    )
    .map_err(db_err)?
    .query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get::<_, String>(4)?,
        ))
    })
    .map_err(db_err)?
    .map(|row| {
        let (id, workspace_id, by, at_us, spec) = row.map_err(db_err)?;
        let spec = serde_json::from_str(&spec)
            .map_err(|e| StoreError::Internal(format!("corrupt redaction record: {e}")))?;
        Ok(Redaction {
            id,
            workspace_id,
            by,
            at_us,
            spec,
        })
    })
    .collect()
}

/// What a refresh found and did.
pub struct Refreshed {
    pub ledger: Ledger,
    /// `Some` when the file was replaced.
    pub written: Option<Durability>,
    /// Redaction records of the database (the live reference).
    pub live: Vec<Redaction>,
}

/// Bring the ledger of `paths` up to the database: import what only the legacy file knows, append
/// what only the database knows. Append-only and idempotent; records only the ledger knows stay.
/// `c` is read in whatever snapshot the caller holds; `_lock` proves the ledger lock is held.
pub fn refresh_locked(
    c: &Connection,
    paths: &VaultPaths,
    _lock: &File,
) -> Result<Refreshed, StoreError> {
    let dir = &paths.dir;
    remove_stale_temporaries(dir);
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let live = redaction_rows(c)?;
    let path = ledger_path(dir);
    let existing = read_file(&path, &vault_id)?;
    let existed = existing.is_some();
    if !existed {
        crate::anchor::refuse_missing_ledger(c)?;
    }
    let mut ledger = existing.unwrap_or_else(|| Ledger::new(&vault_id));
    let before = ledger.seq();
    let mut known = ledger.obligations()?;
    // the legacy file: unverifiable, but every obligation in it is kept
    let legacy = legacy_path(dir);
    if legacy.is_file() {
        let bytes = std::fs::read(&legacy).map_err(|e| bad(&legacy, &e.to_string()))?;
        let entries = legacy_obligations(&bytes, &vault_id).map_err(|m| bad(&legacy, &m))?;
        if let Some(c) = entries
            .values()
            .find(|e| known.get(&e.id).is_some_and(|k| !k.same_as(e)))
        {
            return Err(bad(
                &legacy,
                &format!("it disagrees with the ledger about redaction {}", c.id),
            ));
        }
        let mut fresh: Vec<&Redaction> = entries
            .values()
            .filter(|e| !known.contains_key(&e.id))
            .collect();
        fresh.sort_by(|a, b| (a.at_us, &a.id).cmp(&(b.at_us, &b.id)));
        if !fresh.is_empty() {
            ledger.append(Body::Imported(Imported {
                source: "ledger/1".into(),
                source_sha256: sha256_hex(&bytes),
                count: fresh.len() as u64,
            }));
            for e in fresh {
                ledger.append(Body::Applied(e.clone()));
                known.insert(e.id.clone(), e.clone());
            }
        }
    }
    let mut unfinalized = ledger.unfinalized();
    for r in &live {
        match known.get(&r.id) {
            Some(k) if !k.same_as(r) => {
                return Err(StoreError::Invalid(format!(
                    "the purge ledger and the vault disagree about redaction {}: nothing was changed",
                    r.id
                )));
            }
            Some(_) => {
                // the row exists and the ledger only holds the obligation: record its completion
                // as a NEW record (a prepared record is never modified)
                if unfinalized.remove(&r.id).is_some() {
                    ledger.append(Body::Finalized(Finalized { id: r.id.clone() }));
                }
            }
            None => {
                ledger.append(Body::Applied(r.clone()));
                known.insert(r.id.clone(), r.clone());
            }
        }
    }
    let written = if ledger.seq() != before || (!existed && ledger.seq() > 0) {
        let d = write_ledger(dir, &ledger)?;
        // ADR-0053: the anchor follows the head (it never moves back and is never recreated here)
        crate::anchor::advance(c, dir, &mut ledger);
        Some(d)
    } else {
        None
    };
    Ok(Refreshed {
        ledger,
        written,
        live,
    })
}

/// How long a redaction waits for the ledger lock (a restore or another writer holds it for the
/// duration of one read and one file replacement). Nothing durable exists before this wait ends.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

fn lock_bounded(dir: &Path) -> Result<File, StoreError> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("purge-ledger.lock"))
        .map_err(io)?;
    let deadline = std::time::Instant::now() + LOCK_WAIT;
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) => {
                if std::time::Instant::now() >= deadline {
                    return Err(StoreError::Timeout);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(io(e)),
        }
    }
}

fn dir_of(c: &Connection) -> Result<PathBuf, StoreError> {
    c.path()
        .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
        .ok_or_else(|| StoreError::Internal("the database has no file location".into()))
}

/// The point of no return of a redaction (ADR-0052 C-2): the owner's confirmed plan is recorded in
/// the ledger, durably, BEFORE the database commit. Held under the ledger lock (taken after the
/// database write lock; no ledger-lock holder waits for the write lock, which is why this order
/// cannot deadlock). An error means NOTHING is durable and the request may be repeated; `Ok`
/// means the obligation exists (its durability class is returned) and the redaction must be
/// completed, by this call chain, by a repeat of the same confirmation, or at start-up.
pub fn prepare(c: &Connection, red: &Redaction) -> Result<Durability, StoreError> {
    let dir = dir_of(c)?;
    let _lock = lock_bounded(&dir)?;
    // Only append. `c` is the writer's transaction: its rows are NOT committed yet, so the ledger
    // must not be brought up to them here (an earlier redaction of the same group would be
    // finalized before it is durable). Rows are recorded by the refresh after the commit.
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let mut ledger = match read_file(&ledger_path(&dir), &vault_id)? {
        Some(l) => l,
        None => {
            crate::anchor::refuse_missing_ledger(c)?;
            Ledger::new(&vault_id)
        }
    };
    if ledger.obligations()?.contains_key(&red.id) {
        return Ok(Durability::FileAndDirectorySynced);
    }
    ledger.append(Body::Prepared(red.clone()));
    let durability = write_ledger(&dir, &ledger)?;
    // ADR-0053 step 3: the anchor is advanced to include the obligation BEFORE the commit. The
    // obligation is owed from the line above whether or not this succeeds; a failure leaves a
    // durable degraded state and never withholds the redaction.
    crate::anchor::advance(c, &dir, &mut ledger);
    Ok(durability)
}

/// The prepared-but-unsettled obligation with this id, if the ledger holds one.
pub fn prepared_of(c: &Connection, id: &str) -> Result<Option<Redaction>, StoreError> {
    let dir = dir_of(c)?;
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    Ok(read_file(&ledger_path(&dir), &vault_id)?.and_then(|l| l.unfinalized().remove(id)))
}

/// The workspaces for which the ledger holds an authorized redaction that this database has no row
/// of: what is owed. Only reads; an unreadable or unverifiable ledger is an error, never "none".
pub(crate) fn owed_workspaces(
    c: &Connection,
) -> Result<std::collections::BTreeSet<String>, StoreError> {
    let dir = dir_of(c)?;
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let Some(ledger) = read_file(&ledger_path(&dir), &vault_id)? else {
        return Ok(Default::default());
    };
    let open = ledger.unfinalized();
    if open.is_empty() {
        return Ok(Default::default());
    }
    let rows: std::collections::BTreeSet<String> =
        redaction_rows(c)?.into_iter().map(|r| r.id).collect();
    Ok(open
        .into_values()
        .filter(|r| !rows.contains(&r.id))
        .map(|r| r.workspace_id)
        .collect())
}

/// `write_purge_ledger` of the writer and of start-up: lock, refresh, release.
pub fn refresh(c: &Connection, paths: &VaultPaths) -> Result<Refreshed, StoreError> {
    let lock = lock(&paths.dir)?;
    refresh_locked(c, paths, &lock)
}

// ------------------------------------------------------------------------------- reporting

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LedgerStatus {
    pub vault_id: String,
    pub format: &'static str,
    pub seq: u64,
    pub head: String,
    /// Redactions the ledger records.
    pub recorded: u64,
    /// Redactions in the database the ledger has not recorded yet (`ledger upgrade` appends them).
    pub behind: u64,
    /// Obligations only the legacy `/1` file knows (`ledger upgrade` imports them).
    pub legacy_unimported: u64,
    pub receipt: Receipt,
}

pub fn status(c: &Connection, paths: &VaultPaths) -> Result<LedgerStatus, StoreError> {
    let lock = lock(&paths.dir)?;
    let _ = &lock;
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let ledger =
        read_file(&ledger_path(&paths.dir), &vault_id)?.unwrap_or_else(|| Ledger::new(&vault_id));
    let known = ledger.obligations()?;
    let live = redaction_rows(c)?;
    let behind = live.iter().filter(|r| !known.contains_key(&r.id)).count() as u64;
    let legacy = legacy_path(&paths.dir);
    let legacy_unimported = if legacy.is_file() {
        let bytes = std::fs::read(&legacy).map_err(|e| bad(&legacy, &e.to_string()))?;
        legacy_obligations(&bytes, &vault_id)
            .map_err(|m| bad(&legacy, &m))?
            .keys()
            .filter(|id| !known.contains_key(*id))
            .count() as u64
    } else {
        0
    };
    Ok(LedgerStatus {
        vault_id,
        format: FORMAT_V2,
        seq: ledger.seq(),
        head: ledger.head(),
        recorded: known.len() as u64,
        behind,
        legacy_unimported,
        receipt: Receipt {
            // a receipt names its lineage (and can serve as owner evidence for it) only while the
            // anchor is consistent AND the authority reference is present: one made from a lost,
            // invalid, degraded or rolled-back state, or after the authority became unresolved,
            // is not evidence of anything (no circular evidence; ADR-0053)
            lineage_id: match crate::anchor::assess(c, &ledger)? {
                a if a.state == crate::anchor::AnchorState::Consistent
                    && matches!(
                        a.authority,
                        crate::anchor::AuthorityState::Authoritative
                            | crate::anchor::AuthorityState::NotAuthoritative(_)
                    ) =>
                {
                    a.identity.map(|i| i.lineage_id)
                }
                _ => None,
            },
            ..ledger.receipt()
        },
    })
}

/// The answer to "does this ledger cover this receipt": chain integrity and historical coverage,
/// never current freshness.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReceiptCheck {
    pub chain_intact: bool,
    pub covers_receipt: bool,
    pub ledger_seq: u64,
    pub receipt_seq: u64,
    pub current_freshness: &'static str,
}

pub fn verify_receipt(ledger_file: &Path, receipt: &Receipt) -> Result<ReceiptCheck, StoreError> {
    let bytes = std::fs::read(ledger_file).map_err(|e| bad(ledger_file, &e.to_string()))?;
    let ledger = Ledger::parse(&bytes, None).map_err(|m| bad(ledger_file, &m))?;
    Ok(ReceiptCheck {
        chain_intact: true,
        covers_receipt: ledger.contains_receipt(receipt),
        ledger_seq: ledger.seq(),
        receipt_seq: receipt.seq,
        current_freshness: "not_established",
    })
}
