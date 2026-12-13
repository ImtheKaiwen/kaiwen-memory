//! Restore lineage identity and ledger-head anchoring (ADR-0053).
//!
//! * **Identity.** `vault_id` stays the original vault's. Each directory incarnation has an
//!   `instance_id`; each line of history a `lineage_id`. `init` creates a lineage, every restore a
//!   new CHILD lineage (`parent_lineage_id` and the verified `source_seq`/`source_head` of the
//!   reference), and the first start of a vault made before schema 20 records a `legacy` one. The
//!   database (`vault_lineage`, meta `lineage_id`/`instance_id`) and the ledger (`established`)
//!   hold it; they must agree.
//! * **Anchor.** A small file `<root>/<vault_id>/<lineage_id>.anchor.json` outside the vault
//!   directory holding `(vault_id, lineage_id, instance_id, anchor_id, ledger_seq, ledger_head)`.
//!   Invariant: the anchor head is a member of the ledger chain. The anchor only moves forward
//!   along the chain, is never recreated silently, and a ledger that lacks it was truncated,
//!   replaced, deleted or rolled back.
//! * **Authority.** `<root>/<vault_id>/authority.json` names the ONE lineage that is the vault in
//!   use. It is written by `init`, by an explicit owner `lineage select` (a vault that has none),
//!   and by an explicit owner adoption. Ancestry, a valid chain, a shared `vault_id`, a receipt,
//!   file times, names or lengths never select it.
//!
//! Threat boundary: a process of the SAME operating-system user can rewrite every one of these
//! files (and the vault). What is detected is a rollback, truncation or replacement of the vault
//! directory or the ledger while the anchor stays current. A simultaneous rollback of the vault,
//! the ledger and every anchor location (a whole-disk or whole-profile snapshot) is NOT detectable
//! locally; only an anchor location or owner receipt kept outside the rolled-back state can show
//! it. Distinct paths are not distinct devices.

use crate::ledger::{self, Body, Durability, Ledger, Receipt};
use crate::migrate::db_err;
use crate::vault::meta_get;
use memory_core::StoreError;
use memory_core::ids::new_id;
use memory_core::time::now_us;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const ANCHOR_FORMAT: &str = "kaiwen-ledger-anchor/1";
pub const AUTHORITY_FORMAT: &str = "kaiwen-lineage-authority/1";
/// The per-user anchor directory, resolved when used (it is never stored as a path).
pub const DEFAULT_LOCATION: &str = "default";
/// Overrides the per-user anchor directory (an absolute path). The development test suite sets it
/// (`.cargo/config.toml`) so that tests never write into a real profile.
pub const ROOT_ENV: &str = "KAIWEN_ANCHOR_DIR";

fn blocked(code: &'static str, message: impl Into<String>) -> StoreError {
    let message = message.into();
    StoreError::Blocked {
        code,
        message: format!("{code}: {message}"),
        items: Vec::new(),
    }
}

fn io(what: &str, e: std::io::Error) -> StoreError {
    StoreError::Internal(format!("{what}: {e}"))
}

// ------------------------------------------------------------------------------- locations

/// The per-user anchor directory: `%LOCALAPPDATA%\Kaiwen\Anchors` (Windows),
/// `~/Library/Application Support/Kaiwen/Anchors` (macOS), `$XDG_STATE_HOME/kaiwen/anchors` or
/// `~/.local/state/kaiwen/anchors` (other Unix); `KAIWEN_ANCHOR_DIR` overrides it.
pub fn default_root() -> Result<PathBuf, StoreError> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(p) = env(ROOT_ENV) {
        if !p.is_absolute() {
            return Err(StoreError::Invalid(format!(
                "{ROOT_ENV} must be an absolute path"
            )));
        }
        return Ok(p);
    }
    let missing = || StoreError::Invalid(format!("no per-user state directory: set {ROOT_ENV}"));
    if cfg!(windows) {
        env("LOCALAPPDATA")
            .map(|p| p.join("Kaiwen").join("Anchors"))
            .ok_or_else(missing)
    } else if cfg!(target_os = "macos") {
        env("HOME")
            .map(|p| {
                p.join("Library")
                    .join("Application Support")
                    .join("Kaiwen")
                    .join("Anchors")
            })
            .ok_or_else(missing)
    } else {
        env("XDG_STATE_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".local").join("state")))
            .map(|p| p.join("kaiwen").join("anchors"))
            .ok_or_else(missing)
    }
}

pub(crate) fn resolve(location: &str) -> Result<PathBuf, StoreError> {
    if location == DEFAULT_LOCATION {
        default_root()
    } else {
        Ok(PathBuf::from(location))
    }
}

fn vault_dir(root: &Path, vault_id: &str) -> PathBuf {
    root.join(vault_id)
}

pub fn anchor_path(root: &Path, vault_id: &str, lineage_id: &str) -> PathBuf {
    vault_dir(root, vault_id).join(format!("{lineage_id}.anchor.json"))
}

pub fn authority_path(root: &Path, vault_id: &str) -> PathBuf {
    vault_dir(root, vault_id).join("authority.json")
}

/// The path with every existing prefix resolved (symbolic links, junctions, `..`), so that two
/// spellings of one place compare equal. A component that does not exist yet is appended as is.
fn resolved(p: &Path) -> PathBuf {
    // `..` and `.` are folded first: a component that does not exist (`x/..`) cannot be resolved
    // by the platform, and leaving it in place would let `vault/x/../a` look outside `vault`
    let abs = lexical(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    let mut rest = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if let Ok(c) = std::fs::canonicalize(cur) {
            let mut out = c;
            for r in rest.iter().rev() {
                out.push(r);
            }
            return out;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent;
            }
            _ => return abs,
        }
    }
}

fn lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// An anchor kept inside the vault directory is copied and restored together
/// with it and adds no independence: refused, under any spelling of the path. The reverse (the
/// vault inside the anchor directory) is refused too: copying one copies the other.
pub fn check_safe_location(anchor_root: &Path, vault: &Path) -> Result<(), StoreError> {
    if !anchor_root.is_absolute() {
        return Err(blocked(
            "ANCHOR_LOCATION_UNSAFE",
            "an anchor location must be an absolute path",
        ));
    }
    let (mut a, mut v) = (resolved(anchor_root), resolved(vault));
    if cfg!(windows) {
        // Windows paths compare without regard to case
        a = PathBuf::from(a.to_string_lossy().to_lowercase());
        v = PathBuf::from(v.to_string_lossy().to_lowercase());
    }
    if a.starts_with(&v) || v.starts_with(&a) {
        return Err(blocked(
            "ANCHOR_LOCATION_UNSAFE",
            format!(
                "the anchor location {} is inside the vault directory {} (or contains it): a copy or restore of the vault would carry the anchor along. Choose a place outside the vault",
                anchor_root.display(),
                vault.display()
            ),
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------------------- test seams

/// Test seam: a fault at a named point of one vault directory's anchoring, consumed when hit.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorFault {
    /// Writing an anchor file fails (every location of this vault, once).
    WriteFails,
    /// Establishment: the anchor file is written, the ledger marker is not.
    AfterAnchorBeforeMarker,
    /// Establishment: the ledger marker is written, the database is not.
    AfterMarkerBeforeDatabase,
    /// Adoption: the candidate's ledger holds the prepared obligations, nothing is applied.
    AdoptAfterPrepared,
    /// Adoption: everything is applied and recorded, the authority is not switched yet.
    AdoptBeforeAuthority,
    /// The degraded marker cannot be written to the ledger either.
    DegradedLedgerFails,
}

static FAULTS: Mutex<Vec<(PathBuf, AnchorFault)>> = Mutex::new(Vec::new());

#[doc(hidden)]
pub fn inject_anchor_fault(vault: &Path, fault: Option<AnchorFault>) {
    let key = ledger::fault_key(vault);
    let mut f = FAULTS.lock().unwrap_or_else(|e| e.into_inner());
    match fault {
        // several faults may be armed for one directory; `None` clears them all
        Some(x) => f.push((key, x)),
        None => f.retain(|(d, _)| *d != key),
    }
}

pub(crate) fn hit(vault: &Path, at: AnchorFault) -> bool {
    let key = ledger::fault_key(vault);
    let mut f = FAULTS.lock().unwrap_or_else(|e| e.into_inner());
    match f.iter().position(|(d, x)| *d == key && *x == at) {
        Some(i) => {
            f.remove(i);
            true
        }
        None => false,
    }
}

fn injected(what: &str) -> StoreError {
    StoreError::Internal(format!("injected fault: {what}"))
}

// ------------------------------------------------------------------------------- identity

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Identity {
    pub vault_id: String,
    pub instance_id: String,
    pub lineage_id: String,
    pub parent_lineage_id: Option<String>,
    pub source_seq: Option<u64>,
    pub source_head: Option<String>,
    /// `init`, `restore` or `legacy` (a vault made before schema 20).
    pub origin: String,
}

fn has_table(c: &Connection, name: &str) -> Result<bool, StoreError> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |r| r.get(0),
    )
    .map_err(db_err)
}

/// The identity this database records, `None` before it has one (schema below 20, or a vault
/// not yet started with this version).
pub fn identity(c: &Connection) -> Result<Option<Identity>, StoreError> {
    if !has_table(c, "vault_lineage")? {
        return Ok(None);
    }
    let Some(lineage) = meta_get(c, "lineage_id")? else {
        return Ok(None);
    };
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    c.query_row(
        "SELECT instance_id, parent_lineage_id, source_seq, source_head, origin FROM vault_lineage WHERE lineage_id = ?1",
        [&lineage],
        |r| {
            Ok(Identity {
                vault_id: vault_id.clone(),
                lineage_id: lineage.clone(),
                instance_id: r.get(0)?,
                parent_lineage_id: r.get(1)?,
                source_seq: r.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                source_head: r.get(3)?,
                origin: r.get(4)?,
            })
        },
    )
    .optional()
    .map_err(db_err)?
    .map(Some)
    .ok_or_else(|| {
        StoreError::Internal(format!(
            "the vault names lineage {lineage} but has no record of it"
        ))
    })
}

/// Record a new lineage for this database and make it current (`init`, `restore`, `legacy`).
pub(crate) fn create_identity(
    c: &Connection,
    origin: &str,
    parent: Option<(&str, u64, &str)>,
) -> Result<Identity, StoreError> {
    let (lineage, instance) = (new_id("lin"), new_id("ins"));
    c.execute(
        "INSERT INTO vault_lineage(lineage_id, instance_id, parent_lineage_id, source_seq, source_head, origin, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            lineage,
            instance,
            parent.map(|p| p.0),
            parent.map(|p| p.1 as i64),
            parent.map(|p| p.2),
            origin,
            now_us()
        ],
    )
    .map_err(db_err)?;
    c.execute(
        "INSERT INTO meta(key, value) VALUES ('lineage_id', ?1), ('instance_id', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![lineage, instance],
    )
    .map_err(db_err)?;
    Ok(identity(c)?.expect("just recorded"))
}

// ------------------------------------------------------------------------------- files

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorRecord {
    pub format: String,
    pub vault_id: String,
    pub lineage_id: String,
    pub instance_id: String,
    pub anchor_id: String,
    pub ledger_seq: u64,
    pub ledger_head: String,
    pub written_at_us: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authority {
    pub format: String,
    pub vault_id: String,
    pub lineage_id: String,
    pub instance_id: String,
    /// `init`, `select` or `adopt`.
    pub basis: String,
    pub previous_lineage_id: Option<String>,
    pub selected_at_us: i64,
}

/// Replace `dir/name` atomically: temporary file, flush, rename, directory flush where the
/// platform allows. A directory this creates is restricted to the current user.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<Durability, StoreError> {
    if !dir.is_dir() {
        std::fs::create_dir_all(dir).map_err(|e| io("cannot create the anchor directory", e))?;
        crate::acl::protect(dir, true)?;
    }
    let tmp = dir.join(format!("{name}.{}.tmp", new_id("w")));
    let w = (|| {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, dir.join(name))
    })();
    if let Err(e) = w {
        let _ = std::fs::remove_file(&tmp);
        return Err(io("cannot write the anchor", e));
    }
    #[cfg(unix)]
    {
        Ok(match std::fs::File::open(dir).and_then(|d| d.sync_all()) {
            Ok(()) => Durability::FileAndDirectorySynced,
            Err(_) => Durability::DirectorySyncFailed,
        })
    }
    #[cfg(not(unix))]
    {
        Ok(Durability::FileSynced)
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|e| format!("{} is not a valid record: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} cannot be read: {e}", path.display())),
    }
}

pub fn read_authority(root: &Path, vault_id: &str) -> Result<Option<Authority>, String> {
    let a: Option<Authority> = read_json(&authority_path(root, vault_id))?;
    match a {
        Some(a) if a.format != AUTHORITY_FORMAT || a.vault_id != vault_id => {
            Err("the authority reference belongs to another vault or format".into())
        }
        a => Ok(a),
    }
}

pub(crate) fn write_authority(root: &Path, a: &Authority) -> Result<(), StoreError> {
    let bytes = serde_json::to_vec_pretty(a).map_err(|e| StoreError::Internal(e.to_string()))?;
    write_atomic(&vault_dir(root, &a.vault_id), "authority.json", &bytes).map(|_| ())
}

/// `anchor.lock` in the vault's anchor directory: one advancement at a time, across processes.
/// Lock order: daemon ownership, database write lock, `purge-ledger.lock`, then this. No holder of
/// this lock waits for anything else; the wait is bounded.
fn lock(root: &Path, vault_id: &str) -> Result<std::fs::File, StoreError> {
    let dir = vault_dir(root, vault_id);
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir).map_err(|e| io("cannot create the anchor directory", e))?;
        crate::acl::protect(&dir, true)?;
    }
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("anchor.lock"))
        .map_err(|e| io("cannot open the anchor lock", e))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(std::fs::TryLockError::WouldBlock) => return Err(StoreError::Timeout),
            Err(std::fs::TryLockError::Error(e)) => return Err(io("anchor lock", e)),
        }
    }
}

fn record_for(id: &Identity, anchor_id: &str, ledger: &Ledger) -> AnchorRecord {
    AnchorRecord {
        format: ANCHOR_FORMAT.into(),
        vault_id: id.vault_id.clone(),
        lineage_id: id.lineage_id.clone(),
        instance_id: id.instance_id.clone(),
        anchor_id: anchor_id.into(),
        ledger_seq: ledger.seq(),
        ledger_head: ledger.head(),
        written_at_us: now_us(),
    }
}

fn write_anchor(vault: &Path, root: &Path, rec: &AnchorRecord) -> Result<Durability, StoreError> {
    if hit(vault, AnchorFault::WriteFails) {
        return Err(injected("anchor write"));
    }
    let bytes = serde_json::to_vec_pretty(rec).map_err(|e| StoreError::Internal(e.to_string()))?;
    write_atomic(
        &vault_dir(root, &rec.vault_id),
        &format!("{}.anchor.json", rec.lineage_id),
        &bytes,
    )
}

/// What one anchor location says about a ledger.
enum Reading {
    Missing,
    Invalid(String),
    OffChain(AnchorRecord),
    OnChain(AnchorRecord),
}

fn read_anchor(root: &Path, id: &Identity, anchor_id: &str, ledger: &Ledger) -> Reading {
    let path = anchor_path(root, &id.vault_id, &id.lineage_id);
    match read_json::<AnchorRecord>(&path) {
        Ok(None) => Reading::Missing,
        Err(e) => Reading::Invalid(e),
        Ok(Some(a)) => {
            if a.format != ANCHOR_FORMAT
                || a.vault_id != id.vault_id
                || a.lineage_id != id.lineage_id
            {
                Reading::Invalid(format!("{} names another vault or lineage", path.display()))
            } else if a.anchor_id != anchor_id {
                Reading::Invalid(format!(
                    "{} belongs to another establishment of this lineage (an older copy of the anchor)",
                    path.display()
                ))
            } else if ledger.contains_receipt(&Receipt {
                vault_id: a.vault_id.clone(),
                seq: a.ledger_seq,
                head: a.ledger_head.clone(),
                lineage_id: None,
            }) {
                Reading::OnChain(a)
            } else {
                Reading::OffChain(a)
            }
        }
    }
}

// ------------------------------------------------------------------------------- assessment

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum AnchorState {
    /// No anchor has ever been established for this lineage.
    Unestablished,
    /// Every anchor is a member of the ledger chain (equal to the head or a prefix of it).
    Consistent,
    /// Consistent now, but an anchor write failed since the last establishment: protected restore
    /// and protected backup stay refused until an owner re-establishes it.
    Degraded(String),
    /// An anchor was established and is missing now. Never re-created from the ledger silently.
    Lost(String),
    /// An anchor exists but is not a valid record of this establishment.
    Invalid(String),
    /// The ledger does not contain an anchored position: it was truncated, replaced, deleted or
    /// rolled back (or another copy of this lineage advanced the anchor).
    RolledBack(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "authority", content = "detail")]
pub enum AuthorityState {
    /// The vault-level reference names this lineage.
    Authoritative,
    /// It names another lineage (this one is older, a restored copy not adopted, or superseded).
    NotAuthoritative(String),
    /// There is no reference and this lineage was never selected (`lineage select`).
    Unresolved,
    /// This lineage was selected, or other lineages are known, and the reference is missing or
    /// unreadable: re-selection needs owner evidence.
    Lost(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Assessment {
    pub identity: Option<Identity>,
    pub anchor_id: Option<String>,
    pub locations: Vec<String>,
    pub state: AnchorState,
    pub authority: AuthorityState,
    pub ledger_seq: u64,
    pub ledger_head: String,
    pub anchor_seq: Option<u64>,
    pub anchor_head: Option<String>,
}

impl Assessment {
    /// The refusal of a protected operation (restore reference, backup export, adoption), or `None`.
    pub fn refusal(&self, need_authority: bool) -> Option<StoreError> {
        let e = match &self.state {
            AnchorState::Consistent => None,
            AnchorState::Unestablished => Some(blocked(
                "ANCHOR_UNESTABLISHED",
                "this vault has no established ledger anchor yet: start it once with this version",
            )),
            AnchorState::Degraded(d) => Some(blocked(
                "ANCHOR_DEGRADED",
                format!(
                    "the ledger anchor could not be kept current ({d}); an owner must re-establish it (`lineage reestablish`)"
                ),
            )),
            AnchorState::Lost(d) => Some(blocked(
                "ANCHOR_LOST",
                format!(
                    "{d}; re-establishing it is an explicit owner command with independent evidence (`lineage reestablish`)"
                ),
            )),
            AnchorState::Invalid(d) => Some(blocked("ANCHOR_INVALID", d.clone())),
            AnchorState::RolledBack(d) => Some(blocked("LEDGER_ROLLED_BACK", d.clone())),
        };
        if e.is_some() || !need_authority {
            return e;
        }
        match &self.authority {
            AuthorityState::Authoritative => None,
            AuthorityState::NotAuthoritative(other) => Some(blocked(
                "LINEAGE_NOT_AUTHORITATIVE",
                format!(
                    "this vault's lineage is not the one in use (the authority names {other}): an older or restored copy cannot stand in for it; adopting a lineage is an explicit owner command"
                ),
            )),
            AuthorityState::Unresolved => Some(blocked(
                "AUTHORITY_UNRESOLVED",
                "no lineage of this vault has been selected as the one in use: the owner runs `lineage select` on the vault in use",
            )),
            AuthorityState::Lost(d) => Some(blocked(
                "AUTHORITY_UNRESOLVED",
                format!(
                    "the vault-level authority reference is missing or unreadable ({d}); re-selecting needs owner evidence"
                ),
            )),
        }
    }
}

/// The anchor events the database mirrors for `lineage`: (kind, anchor_id).
fn db_events(c: &Connection, lineage: &str) -> Result<Vec<(String, String)>, StoreError> {
    if !has_table(c, "anchor_events")? {
        return Ok(Vec::new());
    }
    c.prepare("SELECT kind, anchor_id FROM anchor_events WHERE lineage_id = ?1 ORDER BY n")
        .map_err(db_err)?
        .query_map([lineage], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
}

/// The current establishment of `lineage` in this ledger: (anchor_id, locations, record).
fn establishment<'a>(
    ledger: &'a Ledger,
    lineage: &str,
) -> Option<(String, Vec<String>, Option<&'a ledger::Established>)> {
    let mut cur: Option<(String, Vec<String>, Option<&ledger::Established>)> = None;
    let mut est_record = None;
    for r in &ledger.records {
        match &r.body {
            Body::Established(e) if e.lineage_id == lineage => {
                est_record = Some(e);
                cur = Some((e.anchor_id.clone(), vec![e.location.clone()], Some(e)));
            }
            Body::Reestablished(e) if e.lineage_id == lineage => {
                let mut locs = vec![e.location.clone()];
                if let Some((_, old, _)) = &cur {
                    locs.extend(old.iter().skip(1).cloned());
                }
                cur = Some((e.anchor_id.clone(), locs, est_record));
            }
            Body::AnchorLocation(l) if l.lineage_id == lineage => {
                if let Some((a, locs, _)) = &mut cur
                    && *a == l.anchor_id
                    && !locs.contains(&l.location)
                {
                    locs.push(l.location.clone());
                }
            }
            _ => {}
        }
    }
    cur
}

/// The extra locations are re-anchored with the new id when an owner re-establishes; an extra
/// location added under an earlier anchor id stays a location.
fn degraded_since(ledger: &Ledger, lineage: &str, anchor_id: &str) -> Option<String> {
    ledger.records.iter().rev().find_map(|r| match &r.body {
        Body::AnchorDegraded(d) if d.lineage_id == lineage && d.anchor_id == anchor_id => {
            Some(d.reason.clone())
        }
        _ => None,
    })
}

fn ever_selected(ledger: &Ledger, lineage: &str) -> bool {
    ledger.records.iter().any(|r| match &r.body {
        Body::Selected(s) => s.lineage_id == lineage,
        Body::Adopted(a) => a.lineage_id == lineage,
        _ => false,
    })
}

/// Other lineages of this vault that have an anchor in this root.
pub(crate) fn other_lineages(root: &Path, vault_id: &str, lineage: &str) -> Vec<String> {
    std::fs::read_dir(vault_dir(root, vault_id))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_string_lossy()
                .strip_suffix(".anchor.json")
                .map(str::to_string)
        })
        .filter(|l| l != lineage)
        .collect()
}

/// Read-only: what the database, the ledger, the anchor locations and the authority reference say
/// together. `ledger` must have been read under the ledger lock by the caller.
pub fn assess(c: &Connection, ledger: &Ledger) -> Result<Assessment, StoreError> {
    let mut a = Assessment {
        identity: identity(c)?,
        anchor_id: None,
        locations: Vec::new(),
        state: AnchorState::Unestablished,
        authority: AuthorityState::Unresolved,
        ledger_seq: ledger.seq(),
        ledger_head: ledger.head(),
        anchor_seq: None,
        anchor_head: None,
    };
    let Some(id) = a.identity.clone() else {
        return Ok(a);
    };
    let db = db_events(c, &id.lineage_id)?;
    let in_ledger = |kind: &str, anchor: &str| {
        ledger.records.iter().any(|r| match (&r.body, kind) {
            (Body::Established(e), "established") => e.anchor_id == anchor,
            (Body::Reestablished(e), "reestablished") => e.anchor_id == anchor,
            (Body::Adopted(x), "adopted") => x.lineage_id == id.lineage_id,
            (Body::Selected(x), "selected") => x.lineage_id == id.lineage_id,
            (Body::AnchorLocation(l), "location") => l.anchor_id == anchor,
            _ => false,
        })
    };
    // the database is written after the ledger: what it records, the ledger must still hold
    if let Some((k, _)) = db
        .iter()
        .find(|(k, anchor)| k != "degraded" && !in_ledger(k, anchor))
    {
        a.state = AnchorState::RolledBack(format!(
            "the ledger lacks the anchor {k} record the database holds: the ledger was truncated, replaced, deleted or rolled back"
        ));
        return Ok(a);
    }
    let Some((anchor_id, mut locations, est)) = establishment(ledger, &id.lineage_id) else {
        return Ok(a);
    };
    if let Some(e) = est
        && (e.instance_id != id.instance_id
            || e.parent_lineage_id != id.parent_lineage_id
            || e.source_seq != id.source_seq
            || e.source_head != id.source_head)
    {
        a.state = AnchorState::Invalid(
            "the database and the ledger disagree about this lineage's identity".into(),
        );
        return Ok(a);
    }
    if has_table(c, "anchor_events")? {
        let extra: Vec<String> = c
            .prepare("SELECT DISTINCT location FROM anchor_events WHERE lineage_id = ?1 AND kind = 'location' AND anchor_id = ?2 AND location IS NOT NULL")
            .map_err(db_err)?
            .query_map(params![id.lineage_id, anchor_id], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for l in extra {
            if !locations.contains(&l) {
                locations.push(l);
            }
        }
    }
    a.anchor_id = Some(anchor_id.clone());
    a.locations = locations.clone();
    let mut worst: Option<AnchorState> = None;
    let rank = |s: &AnchorState| match s {
        AnchorState::RolledBack(_) => 4,
        AnchorState::Invalid(_) => 3,
        AnchorState::Lost(_) => 2,
        _ => 1,
    };
    for (i, loc) in locations.iter().enumerate() {
        let found = match resolve(loc) {
            Err(e) => AnchorState::Lost(format!("anchor location {loc} cannot be resolved: {e}")),
            Ok(root) => match read_anchor(&root, &id, &anchor_id, ledger) {
                Reading::Missing => AnchorState::Lost(format!(
                    "the anchor at {} is missing",
                    anchor_path(&root, &id.vault_id, &id.lineage_id).display()
                )),
                Reading::Invalid(d) => AnchorState::Invalid(d),
                Reading::OffChain(r) => AnchorState::RolledBack(format!(
                    "the ledger (record {}) does not contain the anchored position {} of {}: it was truncated, replaced, deleted or rolled back, or another copy of this lineage advanced the anchor",
                    ledger.seq(),
                    r.ledger_seq,
                    loc
                )),
                Reading::OnChain(r) => {
                    if i == 0 {
                        a.anchor_seq = Some(r.ledger_seq);
                        a.anchor_head = Some(r.ledger_head);
                    }
                    AnchorState::Consistent
                }
            },
        };
        if found != AnchorState::Consistent && worst.as_ref().is_none_or(|w| rank(&found) > rank(w))
        {
            worst = Some(found);
        }
    }
    a.state = match worst {
        Some(w) => w,
        None => {
            let db_degraded = db
                .iter()
                .any(|(k, anchor)| k == "degraded" && *anchor == anchor_id);
            match degraded_since(ledger, &id.lineage_id, &anchor_id) {
                Some(reason) => AnchorState::Degraded(reason),
                None if db_degraded => AnchorState::Degraded(
                    "an anchor write failed (recorded in the database)".into(),
                ),
                None => AnchorState::Consistent,
            }
        }
    };
    // the authority reference lives beside the primary anchor
    a.authority = match resolve(&locations[0]) {
        Err(e) => AuthorityState::Lost(e.to_string()),
        Ok(root) => match read_authority(&root, &id.vault_id) {
            Err(e) => AuthorityState::Lost(e),
            Ok(Some(auth)) if auth.lineage_id == id.lineage_id => AuthorityState::Authoritative,
            Ok(Some(auth)) => AuthorityState::NotAuthoritative(auth.lineage_id),
            Ok(None)
                if ever_selected(ledger, &id.lineage_id)
                    || db.iter().any(|(k, _)| k == "selected" || k == "adopted") =>
            {
                AuthorityState::Lost("the reference this lineage was selected in is missing".into())
            }
            Ok(None) if !other_lineages(&root, &id.vault_id, &id.lineage_id).is_empty() => {
                AuthorityState::Lost(
                    "other lineages of this vault are anchored here and no reference names one"
                        .into(),
                )
            }
            Ok(None) => AuthorityState::Unresolved,
        },
    };
    Ok(a)
}

/// A ledger that is missing while this lineage's anchor was established (the database records it)
/// is never re-created from the database as if it were new: that would re-declare a ledger that
/// lost its records. Called before any ledger is written from scratch.
pub(crate) fn refuse_missing_ledger(c: &Connection) -> Result<(), StoreError> {
    let Some(id) = identity(c)? else {
        return Ok(());
    };
    if db_events(c, &id.lineage_id)?
        .iter()
        .any(|(k, _)| k == "established" || k == "reestablished")
    {
        return Err(blocked(
            "LEDGER_ROLLED_BACK",
            "the purge ledger is missing although this vault's anchor was established: it is never re-created as if empty. Put the ledger file back",
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------------------- advancing

/// What became of an attempt to move the anchor to the ledger head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Advance {
    NotEstablished,
    Advanced,
    Failed { reason: String, recorded: bool },
}

fn advance_one(
    vault: &Path,
    root: &Path,
    id: &Identity,
    anchor_id: &str,
    ledger: &Ledger,
) -> Result<(), String> {
    let _l = lock(root, &id.vault_id).map_err(|e| e.to_string())?;
    match read_anchor(root, id, anchor_id, ledger) {
        Reading::Missing => Err("the anchor is missing; it is not re-created silently".into()),
        Reading::Invalid(d) => Err(d),
        Reading::OffChain(r) => Err(format!(
            "the anchor (record {}) is not on this ledger's chain: another copy advanced it or this ledger was rolled back",
            r.ledger_seq
        )),
        Reading::OnChain(r) if r.ledger_seq == ledger.seq() => Ok(()),
        Reading::OnChain(_) => write_anchor(vault, root, &record_for(id, anchor_id, ledger))
            .map(|_| ())
            .map_err(|e| e.to_string()),
    }
}

/// Move every anchor location of the current lineage forward to `ledger`'s head, which the
/// caller has just written (under the ledger lock). Never moves an anchor back or sideways and
/// never creates one. A failure does not fail the caller: it appends a durable `anchor_degraded`
/// record (ledger, then the database as well), and says whether that record could be persisted.
pub(crate) fn advance(c: &Connection, vault: &Path, ledger: &mut Ledger) -> Advance {
    let Ok(Some(id)) = identity(c) else {
        return Advance::NotEstablished;
    };
    let Some((anchor_id, mut locations, _)) = establishment(ledger, &id.lineage_id) else {
        return Advance::NotEstablished;
    };
    if let Ok(mut s) = c.prepare("SELECT DISTINCT location FROM anchor_events WHERE lineage_id = ?1 AND kind = 'location' AND anchor_id = ?2 AND location IS NOT NULL")
        && let Ok(rows) = s.query_map(params![id.lineage_id, anchor_id], |r| r.get::<_, String>(0))
    {
        for l in rows.flatten() {
            if !locations.contains(&l) {
                locations.push(l);
            }
        }
    }
    let mut failure = None;
    for loc in &locations {
        let r = resolve(loc)
            .map_err(|e| e.to_string())
            .and_then(|root| advance_one(vault, &root, &id, &anchor_id, ledger));
        if let Err(e) = r {
            failure = Some(format!("{loc}: {e}"));
        }
    }
    let Some(reason) = failure else {
        return Advance::Advanced;
    };
    // the degraded state must survive a restart, and a later successful write must not clear it
    ledger.append(Body::AnchorDegraded(ledger::AnchorDegraded {
        lineage_id: id.lineage_id.clone(),
        anchor_id: anchor_id.clone(),
        reason: reason.clone(),
        at_us: now_us(),
    }));
    let in_ledger = !hit(vault, AnchorFault::DegradedLedgerFails)
        && ledger::write_ledger(vault, ledger).is_ok();
    let in_db = c
        .execute(
            "INSERT OR IGNORE INTO anchor_events(lineage_id, kind, anchor_id, location, ledger_seq, ledger_head, at_us) VALUES (?1,'degraded',?2,NULL,?3,?4,?5)",
            params![id.lineage_id, anchor_id, ledger.seq() as i64, ledger.head(), now_us()],
        )
        .is_ok();
    Advance::Failed {
        reason,
        recorded: in_ledger || in_db,
    }
}

// ------------------------------------------------------------------------------- establishment

/// Insert the database mirror of the current lineage's ledger anchor records (idempotent).
fn mirror(c: &Connection, ledger: &Ledger, lineage: &str) -> Result<(), StoreError> {
    for r in &ledger.records {
        let (kind, anchor, location) = match &r.body {
            Body::Established(e) if e.lineage_id == lineage => {
                ("established", e.anchor_id.clone(), None)
            }
            Body::Reestablished(e) if e.lineage_id == lineage => {
                ("reestablished", e.anchor_id.clone(), None)
            }
            Body::AnchorDegraded(d) if d.lineage_id == lineage => {
                ("degraded", d.anchor_id.clone(), None)
            }
            Body::AnchorLocation(l) if l.lineage_id == lineage => {
                ("location", l.anchor_id.clone(), Some(l.location.clone()))
            }
            Body::Adopted(x) if x.lineage_id == lineage => ("adopted", String::new(), None),
            Body::Selected(x) if x.lineage_id == lineage => ("selected", String::new(), None),
            _ => continue,
        };
        c.execute(
            "INSERT OR IGNORE INTO anchor_events(lineage_id, kind, anchor_id, location, ledger_seq, ledger_head, at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![lineage, kind, anchor, location, r.seq as i64, r.hash, now_us()],
        )
        .map_err(db_err)?;
    }
    Ok(())
}

/// The one-time establishment of this lineage's anchor at the default location, in an order that
/// never makes an interruption look like a loss: (1) the anchor file at the current head (an
/// interrupted earlier attempt's file is reused if it is on the chain), (2) with `select`, the
/// authority reference, (3) the ledger marker, (4) the anchor advanced over it, (5) the database
/// mirror. The caller holds the ledger lock and passes the ledger it read.
pub(crate) fn establish(
    c: &Connection,
    vault: &Path,
    ledger: &mut Ledger,
    id: &Identity,
    select: Option<&str>,
) -> Result<(), StoreError> {
    let root = default_root()?;
    check_safe_location(&root, vault)?;
    let path = anchor_path(&root, &id.vault_id, &id.lineage_id);
    let anchor_id = match read_json::<AnchorRecord>(&path) {
        Ok(None) => {
            let anchor_id = new_id("anc");
            write_anchor(vault, &root, &record_for(id, &anchor_id, ledger))?;
            anchor_id
        }
        Ok(Some(r))
            if r.format == ANCHOR_FORMAT
                && r.vault_id == id.vault_id
                && r.lineage_id == id.lineage_id
                && r.instance_id == id.instance_id
                && ledger.contains_receipt(&Receipt {
                    vault_id: r.vault_id.clone(),
                    seq: r.ledger_seq,
                    head: r.ledger_head.clone(),
                    lineage_id: None,
                }) =>
        {
            r.anchor_id
        }
        Ok(Some(_)) => {
            return Err(blocked(
                "LEDGER_ROLLED_BACK",
                format!(
                    "an anchor for this lineage already exists at {} and this ledger does not contain its position: the vault directory or its ledger was rolled back",
                    path.display()
                ),
            ));
        }
        Err(e) => return Err(blocked("ANCHOR_INVALID", e)),
    };
    if hit(vault, AnchorFault::AfterAnchorBeforeMarker) {
        return Err(injected("after the anchor, before the ledger marker"));
    }
    if let Some(basis) = select {
        match read_authority(&root, &id.vault_id) {
            Ok(None) => write_authority(
                &root,
                &Authority {
                    format: AUTHORITY_FORMAT.into(),
                    vault_id: id.vault_id.clone(),
                    lineage_id: id.lineage_id.clone(),
                    instance_id: id.instance_id.clone(),
                    basis: basis.into(),
                    previous_lineage_id: None,
                    selected_at_us: now_us(),
                },
            )?,
            Ok(Some(a)) if a.lineage_id == id.lineage_id => {}
            Ok(Some(_)) | Err(_) => {
                return Err(blocked(
                    "AUTHORITY_CONFLICT",
                    "another lineage of this vault is already the one in use",
                ));
            }
        }
    }
    let at_us = now_us();
    ledger.append(Body::Established(ledger::Established {
        lineage_id: id.lineage_id.clone(),
        instance_id: id.instance_id.clone(),
        parent_lineage_id: id.parent_lineage_id.clone(),
        source_seq: id.source_seq,
        source_head: id.source_head.clone(),
        origin: id.origin.clone(),
        anchor_id: anchor_id.clone(),
        location: DEFAULT_LOCATION.into(),
        at_us,
    }));
    if let Some(basis) = select {
        ledger.append(Body::Selected(ledger::Selected {
            lineage_id: id.lineage_id.clone(),
            basis: basis.into(),
            at_us,
        }));
    }
    ledger::write_ledger(vault, ledger)?;
    if hit(vault, AnchorFault::AfterMarkerBeforeDatabase) {
        return Err(injected("after the ledger marker, before the database"));
    }
    // a prefix is consistent: failing to advance over the marker is not a degradation
    let _ = advance_one(vault, &root, id, &anchor_id, ledger);
    mirror(c, ledger, &id.lineage_id)
}

/// Start-up, under the daemon ownership lock, after the redaction obligations are reconciled: give
/// a vault made before schema 20 its `legacy` identity, establish its anchor once (a baseline: it
/// proves nothing about rollbacks before it, and it does not select authority), mirror the ledger's
/// anchor records into the database and move the anchor forward. A ledger that lacks an anchored
/// position refuses the start (`LEDGER_ROLLED_BACK`, `ANCHOR_INVALID`); a lost or degraded anchor
/// does not (privacy actions stay available) but refuses every protected operation.
pub(crate) fn reconcile_start(c: &Connection, vault: &Path) -> Result<Assessment, StoreError> {
    if identity(c)?.is_none() {
        let tx = c.unchecked_transaction().map_err(db_err)?;
        create_identity(&tx, "legacy", None)?;
        tx.commit().map_err(db_err)?;
    }
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let _lock = ledger::lock(vault)?;
    let mut ledger = ledger::read_file(&ledger::ledger_path(vault), &vault_id)?
        .unwrap_or_else(|| Ledger::new(&vault_id));
    let first = assess(c, &ledger)?;
    let id = first.identity.clone().expect("recorded above");
    match &first.state {
        AnchorState::Unestablished => {
            establish(c, vault, &mut ledger, &id, None)?;
        }
        AnchorState::RolledBack(_) | AnchorState::Invalid(_) => {
            return Err(first.refusal(false).expect("refused"));
        }
        AnchorState::Lost(_) => {}
        AnchorState::Consistent | AnchorState::Degraded(_) => {
            mirror(c, &ledger, &id.lineage_id)?;
            if first.anchor_seq != Some(ledger.seq()) {
                advance(c, vault, &mut ledger);
            }
        }
    }
    // A lost authority reference is never re-created here: `establish` writes it BEFORE the
    // ledger marker, so a missing one after a recorded selection is a loss, and re-selecting it
    // is an explicit owner command with evidence (`lineage select --receipt`).
    let a = assess(c, &ledger)?;
    Ok(a)
}

/// `init`: the new vault's lineage, its anchor, and the authority reference naming it.
pub(crate) fn establish_new(c: &Connection, vault: &Path) -> Result<Identity, StoreError> {
    let id = {
        let tx = c.unchecked_transaction().map_err(db_err)?;
        let id = create_identity(&tx, "init", None)?;
        tx.commit().map_err(db_err)?;
        id
    };
    let _lock = ledger::lock(vault)?;
    let mut ledger = ledger::read_file(&ledger::ledger_path(vault), &id.vault_id)?
        .unwrap_or_else(|| Ledger::new(&id.vault_id));
    establish(c, vault, &mut ledger, &id, Some("init"))?;
    Ok(id)
}

/// Read-only status of a vault directory (the `lineage status` command): safe while it runs.
pub fn status(vault: &Path) -> Result<Assessment, StoreError> {
    let paths = crate::vault::VaultPaths::new(vault);
    crate::vault::refuse_interrupted_restore(&paths)?;
    let c = crate::vault::open_reader(&paths.db(), std::time::Duration::from_secs(5))?;
    let vault_id = meta_get(&c, "vault_id")?.unwrap_or_default();
    let _lock = ledger::lock(vault)?;
    let ledger = ledger::read_file(&ledger::ledger_path(vault), &vault_id)?
        .unwrap_or_else(|| Ledger::new(&vault_id));
    assess(&c, &ledger)
}

/// Write a fresh anchor file for a lineage at every location (restore, re-establishment, extra
/// location). Used only by explicit, recorded transitions.
pub(crate) fn write_fresh(
    vault: &Path,
    location: &str,
    id: &Identity,
    anchor_id: &str,
    ledger: &Ledger,
) -> Result<Durability, StoreError> {
    let root = resolve(location)?;
    check_safe_location(&root, vault)?;
    let _l = lock(&root, &id.vault_id)?;
    write_anchor(vault, &root, &record_for(id, anchor_id, ledger))
}
