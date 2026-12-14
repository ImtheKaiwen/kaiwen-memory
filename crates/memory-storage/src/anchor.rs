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

/// The physical destination of `p`: the path the filesystem reaches, resolved component by
/// component from the root. Each existing component is resolved by the platform (symbolic links,
/// junctions), so a following `..` leaves the PHYSICAL directory, never the lexical one
/// (`/outside/link/../a` with `link -> /vault/child` is `/vault/a`). A component that does not
/// exist yet is kept as is (a later `..` removes it, as directory creation would), and the rest
/// stays physical. An existing component that cannot be resolved (a dangling link) and a network
/// or device path (UNC, `\\.\`, `\\?\UNC\`) are refused: their identity with a local path cannot
/// be established here. Callers WRITE through the returned path, never through the spelling they
/// were given, so what was checked is what is used.
pub(crate) fn physical(p: &Path) -> Result<PathBuf, String> {
    use std::path::{Component, Prefix};
    let abs = std::path::absolute(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::Prefix(x) => {
                if !matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
                    return Err(format!(
                        "{} is a network or device path: only local paths are supported for an anchor location and the vault it protects",
                        p.display()
                    ));
                }
                out.push(c.as_os_str());
            }
            Component::RootDir => {
                out.push(c.as_os_str());
                if let Ok(r) = std::fs::canonicalize(&out) {
                    out = plain(&r);
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                // `out` holds no link (every existing component was resolved): this is its
                // physical parent
                out.pop();
            }
            Component::Normal(n) => {
                let next = out.join(n);
                match std::fs::symlink_metadata(&next) {
                    Ok(_) => match std::fs::canonicalize(&next) {
                        Ok(r) => out = plain(&r),
                        Err(e) => {
                            return Err(format!(
                                "{} exists but cannot be resolved ({e}): a dangling link or an unsupported alias",
                                next.display()
                            ));
                        }
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => out = next,
                    Err(e) => return Err(format!("{} cannot be inspected: {e}", next.display())),
                }
            }
        }
    }
    let first = out.components().next();
    if let Some(Component::Prefix(x)) = first
        && !matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    {
        return Err(format!(
            "{} resolves to a network or device path ({}): not supported",
            p.display(),
            out.display()
        ));
    }
    Ok(out)
}

/// `\\?\C:\x` → `C:\x` (what Windows' resolution returns, in the form other tools accept).
fn plain(p: &Path) -> PathBuf {
    use std::path::{Component, Prefix};
    let mut it = p.components();
    match it.next() {
        Some(Component::Prefix(x)) => match x.kind() {
            Prefix::VerbatimDisk(d) => {
                let mut out = PathBuf::from(format!("{}:", d as char));
                for c in it {
                    out.push(c.as_os_str());
                }
                if out.as_os_str().len() == 2 {
                    out.push(std::path::MAIN_SEPARATOR_STR);
                }
                out
            }
            _ => p.to_path_buf(),
        },
        _ => p.to_path_buf(),
    }
}

/// Paths compared without regard to case on every platform: Windows and the default macOS
/// filesystems ignore it, and on a case-sensitive one two paths that differ only in case are
/// treated as the same place (a refusal, never a false claim of independence).
fn same_or_within(a: &Path, b: &Path) -> bool {
    let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    low(a).starts_with(low(b))
}

/// An anchor kept inside the vault directory (or a backup directory) is copied and restored
/// together with it and adds no independence: refused, under any spelling of the path (links,
/// junctions, `..`, case). The reverse (the protected directory inside the anchor directory) is
/// refused too. Returns the PHYSICAL anchor root, the one every write must use.
pub fn check_safe_location(anchor_root: &Path, protected: &Path) -> Result<PathBuf, StoreError> {
    let unsafe_ = |m: String| blocked("ANCHOR_LOCATION_UNSAFE", m);
    if !anchor_root.is_absolute() {
        return Err(unsafe_(
            "an anchor location must be an absolute path".into(),
        ));
    }
    let a = physical(anchor_root).map_err(unsafe_)?;
    let v = physical(protected).map_err(unsafe_)?;
    if same_or_within(&a, &v) || same_or_within(&v, &a) {
        return Err(unsafe_(format!(
            "the anchor location {} (resolved: {}) is inside the protected directory {} (or contains it): a copy or restore of it would carry the anchor along. Choose a place outside it",
            anchor_root.display(),
            a.display(),
            protected.display()
        )));
    }
    Ok(a)
}

/// An EXISTING anchor directory of this vault must be private to the current user (Unix: no group
/// or other permission bits; Windows: no inherited entries and no principal besides the user,
/// SYSTEM and Administrators). A directory this code creates is restricted when it is created.
/// Checked at establishment and at every owner transition, not at every advancement.
pub(crate) fn check_private(root: &Path, vault_id: &str) -> Result<(), StoreError> {
    let dir = vault_dir(root, vault_id);
    if !dir.is_dir() {
        return Ok(());
    }
    let s = crate::acl::check(&dir);
    if s.restricted || cfg!(not(any(unix, windows))) {
        return Ok(());
    }
    Err(blocked(
        "ANCHOR_LOCATION_UNSAFE",
        format!(
            "the anchor directory {} is not private to this user ({}): an anchor others can write is no independent evidence",
            dir.display(),
            s.detail
        ),
    ))
}

/// A protected backup written inside an anchor directory would be carried along with it (and a
/// restore of that directory would bring the anchor back): refused. A backup directory that merely
/// CONTAINS an anchor root (a home directory) is allowed: the backup is one file. `dir` empty
/// means the current directory.
pub(crate) fn check_backup_dir(location: &str, dir: &Path) -> Result<(), StoreError> {
    let unsafe_ = |m: String| blocked("ANCHOR_LOCATION_UNSAFE", m);
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let a = physical(&resolve(location)?).map_err(unsafe_)?;
    let d = physical(dir).map_err(unsafe_)?;
    if same_or_within(&d, &a) {
        return Err(unsafe_(format!(
            "the backup destination {} is inside the anchor directory {}: choose a place outside it",
            dir.display(),
            a.display()
        )));
    }
    Ok(())
}

/// The physical root of an anchor location of the vault at `vault`, checked for independence at
/// the moment it is used.
pub(crate) fn root_for(location: &str, vault: &Path) -> Result<PathBuf, StoreError> {
    check_safe_location(&resolve(location)?, vault)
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
    /// Adoption: the authority is switched, its audit record is not written yet.
    AdoptAfterAuthority,
    /// The degraded marker cannot be written to the ledger either.
    DegradedLedgerFails,
    /// The degraded marker cannot be written to the database either.
    DegradedDatabaseFails,
    /// Anchor directory creation stops after the temporary directory exists (not restricted).
    DirAfterCreate,
    /// Restricting the temporary anchor directory has no effect (verification must refuse it).
    DirRestrictIneffective,
    /// Anchor directory creation stops after restriction and marker, before publication.
    DirBeforePublish,
    /// Another account places an entry in the new anchor directory before it is restricted.
    DirPlantedEntry,
}

type Hook = Box<dyn FnOnce() + Send>;
static HOOKS: Mutex<Vec<(PathBuf, Hook)>> = Mutex::new(Vec::new());

/// Test seam: run `f` once, in the owner transition of `vault`, after it verified everything and
/// before it takes the authority lock to switch (deterministic interleaving of competing
/// transitions).
#[doc(hidden)]
pub fn inject_before_authority(vault: &Path, f: Hook) {
    HOOKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((ledger::fault_key(vault), f));
}

pub(crate) fn before_authority(vault: &Path) {
    let key = ledger::fault_key(vault);
    let f = {
        let mut h = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        h.iter().position(|(d, _)| *d == key).map(|i| h.remove(i).1)
    };
    if let Some(f) = f {
        f();
    }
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

/// Marker written into a vault's anchor directory BEFORE it is published: a published directory is
/// never empty, so a later publication can never replace it (a rename onto an existing EMPTY
/// directory replaces it on Unix; onto a non-empty one it fails everywhere).
pub const DIR_MARKER: &str = ".kaiwen-anchor-dir";

type DirHook = Box<dyn FnOnce() + Send>;
static DIR_HOOKS: Mutex<Vec<(String, DirHook)>> = Mutex::new(Vec::new());

/// Test seam: run `f` once, when this vault's anchor directory is about to be published (the
/// private temporary directory is complete), to interleave a competing creator deterministically.
#[doc(hidden)]
pub fn inject_before_dir_publish(vault_id: &str, f: DirHook) {
    DIR_HOOKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((vault_id.to_string(), f));
}

/// The vault's anchor directory `<root>/<vault_id>`, created so that it never exists at its name
/// before it is private. An existing directory is returned as it is (never repaired, replaced or
/// removed; its privacy is checked where it is relied on, [`check_private`]). Otherwise: a uniquely
/// named sibling is created, restricted to the current user, VERIFIED, given the marker, and then
/// renamed into place. When another creator published first, the rename fails, this operation's
/// own temporary directory is removed and the winner's directory is verified instead. An
/// interruption leaves at most an unpublished temporary sibling (`.<vault_id>.<id>.tmp`), never a
/// partly initialized canonical directory. Fault seams use `Path::new(vault_id)` as their key.
#[doc(hidden)]
pub fn ensure_anchor_dir(root: &Path, vault_id: &str) -> Result<PathBuf, StoreError> {
    let dir = vault_dir(root, vault_id);
    if dir.is_dir() {
        return Ok(dir);
    }
    let occupied = |d: &Path| std::fs::symlink_metadata(d).is_ok() && !d.is_dir();
    if occupied(&dir) {
        return Err(blocked(
            "ANCHOR_LOCATION_UNSAFE",
            format!(
                "{} exists and is not a directory: it is not replaced",
                dir.display()
            ),
        ));
    }
    std::fs::create_dir_all(root).map_err(|e| io("cannot create the anchor root", e))?;
    let tmp = root.join(format!(".{vault_id}.{}.tmp", new_id("d")));
    {
        // Unix: created with mode 0700 in one step (restricted creation); Windows: restricted below
        #[cfg(unix)]
        let b = {
            use std::os::unix::fs::DirBuilderExt;
            let mut b = std::fs::DirBuilder::new();
            b.mode(0o700);
            b
        };
        #[cfg(not(unix))]
        let b = std::fs::DirBuilder::new();
        b.create(&tmp)
            .map_err(|e| io("cannot create the anchor directory", e))?;
    }
    let key = Path::new(vault_id);
    let clean = |e: StoreError| {
        let _ = std::fs::remove_dir_all(&tmp);
        e
    };
    // an interruption here (crash) leaves only the temporary sibling: no cleanup is simulated
    if hit(key, AnchorFault::DirAfterCreate) {
        return Err(injected("anchor directory created, not restricted"));
    }
    if hit(key, AnchorFault::DirPlantedEntry) {
        let _ = std::fs::write(tmp.join("planted.anchor.json"), b"{}");
    }
    if hit(key, AnchorFault::DirRestrictIneffective) {
        // the restriction did not take: the directory stays (or becomes) readable by others
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        }
    } else {
        crate::acl::protect(&tmp, true).map_err(clean)?;
    }
    let s = crate::acl::check(&tmp);
    if !s.restricted && cfg!(any(unix, windows)) {
        return Err(clean(blocked(
            "ANCHOR_LOCATION_UNSAFE",
            format!(
                "the new anchor directory could not be made private to this user ({}): it is not published",
                s.detail
            ),
        )));
    }
    // nothing may have been placed in it before it was restricted (another account, a custom root)
    if std::fs::read_dir(&tmp).map_or(true, |mut r| r.next().is_some()) {
        return Err(clean(blocked(
            "ANCHOR_LOCATION_UNSAFE",
            "the new anchor directory was not empty when it became private: it is not published",
        )));
    }
    // Unix: a rename onto an existing EMPTY directory replaces it; a published directory is never
    // empty, so no later publication can replace it (flushed before publication). Windows never
    // replaces an existing directory by a rename, and a file kept open there by a scanner would
    // block the rename: no marker.
    #[cfg(unix)]
    {
        let w = std::fs::File::create(tmp.join(DIR_MARKER)).and_then(|mut f| {
            use std::io::Write;
            f.write_all(ANCHOR_FORMAT.as_bytes())?;
            f.sync_all()
        });
        w.and_then(|()| std::fs::File::open(&tmp)?.sync_all())
            .map_err(|e| clean(io("cannot write the anchor directory marker", e)))?;
    }
    if hit(key, AnchorFault::DirBeforePublish) {
        return Err(injected("anchor directory restricted, not published"));
    }
    let hook = {
        let mut h = DIR_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        h.iter()
            .position(|(v, _)| v == vault_id)
            .map(|i| h.remove(i).1)
    };
    if let Some(f) = hook {
        f();
    }
    if occupied(&dir) {
        return Err(clean(blocked(
            "ANCHOR_LOCATION_UNSAFE",
            format!(
                "{} exists and is not a directory: it is not replaced",
                dir.display()
            ),
        )));
    }
    // Windows refuses to rename a directory while another program (a scanner, an indexer) holds a
    // handle inside it: a few bounded attempts, only while nothing exists at the canonical name
    let mut r = std::fs::rename(&tmp, &dir);
    for _ in 0..10 {
        match &r {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && !dir.exists() => {
                std::thread::sleep(std::time::Duration::from_millis(20));
                r = std::fs::rename(&tmp, &dir);
            }
            _ => break,
        }
    }
    match r {
        Ok(()) => {
            #[cfg(unix)]
            if let Ok(d) = std::fs::File::open(root) {
                let _ = d.sync_all();
            }
            Ok(dir)
        }
        Err(_) if dir.is_dir() => {
            // another creator won: its directory stays exactly as it is, and must be private
            let _ = std::fs::remove_dir_all(&tmp);
            check_private(root, vault_id)?;
            Ok(dir)
        }
        Err(e) => Err(clean(io("cannot publish the anchor directory", e))),
    }
}

/// Replace `dir/name` atomically: temporary file, flush, rename, directory flush where the
/// platform allows. `dir` must exist ([`ensure_anchor_dir`]).
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<Durability, StoreError> {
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

fn write_authority(root: &Path, a: &Authority) -> Result<Durability, StoreError> {
    let bytes = serde_json::to_vec_pretty(a).map_err(|e| StoreError::Internal(e.to_string()))?;
    write_atomic(
        &ensure_anchor_dir(root, &a.vault_id)?,
        "authority.json",
        &bytes,
    )
}

/// The ONE way the vault-level authority reference changes: a compare-and-swap under the vault's
/// `anchor.lock` (shared by every directory of the vault, unlike a daemon lock). The reference
/// must still name `expected` (lineage and instance; `None`: no reference), and `verify` (run
/// under the same lock, so no anchor can advance meanwhile) must pass; otherwise nothing is
/// written. Returns the durability class actually reached by the replacement.
pub(crate) fn transition_authority(
    root: &Path,
    expected: Option<(&str, &str)>,
    new: &Authority,
    verify: impl FnOnce() -> Result<(), StoreError>,
) -> Result<Durability, StoreError> {
    let _l = lock(root, &new.vault_id)?;
    let cur = read_authority(root, &new.vault_id).map_err(|e| {
        blocked(
            "AUTHORITY_INVALID",
            format!("the authority reference is unreadable ({e}); it is not overwritten"),
        )
    })?;
    let same = match (&cur, expected) {
        (None, None) => true,
        (Some(a), Some((l, i))) => a.lineage_id == l && a.instance_id == i,
        _ => false,
    };
    if !same {
        return Err(blocked(
            "AUTHORITY_CONFLICT",
            format!(
                "the authority reference changed while this transition was being verified (it now names {}): nothing was switched",
                cur.map_or_else(|| "no lineage".to_string(), |a| a.lineage_id)
            ),
        ));
    }
    verify()?;
    write_authority(root, new)
}

/// Whether the anchor of `id` (establishment `anchor_id`) at `root` is a member of `ledger`'s
/// chain. For use inside [`transition_authority`]'s `verify` (it takes no lock).
pub(crate) fn anchor_on_chain(
    root: &Path,
    id: &Identity,
    anchor_id: &str,
    ledger: &Ledger,
) -> bool {
    matches!(
        read_anchor(root, id, anchor_id, ledger),
        Reading::OnChain(_)
    )
}

/// `anchor.lock` in the vault's anchor directory: one advancement or authority transition at a
/// time, across processes AND across every directory of the vault (it lives beside the authority
/// reference, not in a vault directory). Lock order: daemon ownership, database write lock,
/// `purge-ledger.lock`, then this. No holder of this lock waits for anything else; the wait is
/// bounded.
fn lock(root: &Path, vault_id: &str) -> Result<std::fs::File, StoreError> {
    let dir = ensure_anchor_dir(root, vault_id)?;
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
        &ensure_anchor_dir(root, &rec.vault_id)?,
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

/// The vault directory of a connection (the directory of its database file).
fn vault_of(c: &Connection) -> Option<PathBuf> {
    c.path()
        .filter(|p| !p.is_empty())
        .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
}

/// The physical root of `location` for the vault `c` belongs to, checked for independence.
fn root_of(c: &Connection, location: &str) -> Result<PathBuf, StoreError> {
    match vault_of(c) {
        Some(v) => root_for(location, &v),
        None => resolve(location),
    }
}

/// Degradations that neither the ledger nor the database could record: (vault, lineage, anchor id,
/// reason). Kept for the life of this process only; the next anchor advancement retries the
/// durable record. Never cleared by a later successful write, only by a new establishment.
static UNRECORDED: Mutex<Vec<(PathBuf, String, String, String)>> = Mutex::new(Vec::new());

fn unrecorded(c: &Connection, lineage: &str, anchor_id: &str) -> Option<String> {
    let key = ledger::fault_key(&vault_of(c)?);
    UNRECORDED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(v, l, a, _)| *v == key && l == lineage && a == anchor_id)
        .map(|x| x.3.clone())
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
        let found = match root_of(c, loc) {
            Err(e) => AnchorState::Lost(format!("anchor location {loc} cannot be used: {e}")),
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
                None => match unrecorded(c, &id.lineage_id, &anchor_id) {
                    Some(reason) => AnchorState::Degraded(format!(
                        "{reason}; neither the ledger nor the database could record this, so only this process knows it: after a restart it is not detected"
                    )),
                    None => AnchorState::Consistent,
                },
            }
        }
    };
    // the authority reference lives beside the primary anchor; it must name this lineage AND this
    // instance (another directory incarnation of the lineage is not the one that was selected)
    a.authority = match root_of(c, &locations[0]) {
        Err(e) => AuthorityState::Lost(e.to_string()),
        Ok(root) => match read_authority(&root, &id.vault_id) {
            Err(e) => AuthorityState::Lost(e),
            Ok(Some(auth))
                if auth.lineage_id == id.lineage_id && auth.instance_id == id.instance_id =>
            {
                AuthorityState::Authoritative
            }
            Ok(Some(auth)) if auth.lineage_id == id.lineage_id => AuthorityState::Lost(format!(
                "the authority reference names this lineage with another instance ({}): it was not written for this directory",
                auth.instance_id
            )),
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
        Reading::OnChain(_) => match write_anchor(vault, root, &record_for(id, anchor_id, ledger)) {
            Err(e) => Err(e.to_string()),
            // the file was replaced, but whether the replacement persists is unknown: never
            // reported as a kept anchor
            Ok(Durability::DirectorySyncFailed) => Err(
                "the anchor was replaced but its directory could not be flushed: its persistence is unknown".into(),
            ),
            Ok(_) => Ok(()),
        },
    }
}

/// Move every anchor location of the current lineage forward to `ledger`'s head, which the
/// caller has just written (under the ledger lock). Never moves an anchor back or sideways and
/// never creates one; every location is re-resolved and re-checked for independence here. A
/// failure does not fail the caller (an owed privacy action is never withheld): it appends a
/// durable `anchor_degraded` record (ledger, then the database as well) and says whether that
/// record could be persisted. When NEITHER could, the degradation is kept in this process (so
/// nothing here reports the anchor as kept) and the next advancement retries the record.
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
    let key = ledger::fault_key(vault);
    let pending = UNRECORDED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(v, l, a, _)| *v == key && *l == id.lineage_id && *a == anchor_id)
        .map(|x| x.3.clone());
    let mut failure = pending.map(|r| format!("{r} (recorded late)"));
    for loc in &locations {
        let r = root_for(loc, vault)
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
    // a row inserted in a transaction that is still open (the redaction's writer, before its
    // commit) is not durable yet: it only counts once committed, so the process keeps the
    // degradation until a later advancement confirms a durable record
    let autocommit = c.is_autocommit();
    let in_db = !hit(vault, AnchorFault::DegradedDatabaseFails)
        && c
            .execute(
                "INSERT OR IGNORE INTO anchor_events(lineage_id, kind, anchor_id, location, ledger_seq, ledger_head, at_us) VALUES (?1,'degraded',?2,NULL,?3,?4,?5)",
                params![id.lineage_id, anchor_id, ledger.seq() as i64, ledger.head(), now_us()],
            )
            .is_ok();
    let recorded = in_ledger || (in_db && autocommit);
    // surfaced to the owner in every process kind (CLI, daemon log), not only in assessments
    eprintln!(
        "warning: the ledger anchor of vault {} could not be advanced ({reason}); the degradation {}. Protected backup and restore are refused until `lineage reestablish`.",
        vault.display(),
        if recorded {
            "is recorded"
        } else {
            "could NOT be recorded durably: only this process knows it"
        }
    );
    {
        let mut u = UNRECORDED.lock().unwrap_or_else(|e| e.into_inner());
        u.retain(|(v, l, a, _)| !(*v == key && *l == id.lineage_id && *a == anchor_id));
        if !recorded {
            u.push((
                key,
                id.lineage_id.clone(),
                anchor_id.clone(),
                reason.clone(),
            ));
        }
    }
    Advance::Failed { reason, recorded }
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
    let root = check_safe_location(&default_root()?, vault)?;
    check_private(&root, &id.vault_id)?;
    let path = anchor_path(&root, &id.vault_id, &id.lineage_id);
    let anchor_id = match read_json::<AnchorRecord>(&path) {
        Ok(None) => {
            let anchor_id = new_id("anc");
            kept(write_anchor(
                vault,
                &root,
                &record_for(id, &anchor_id, ledger),
            )?)?;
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
            Ok(None) => {
                transition_authority(
                    &root,
                    None,
                    &Authority {
                        format: AUTHORITY_FORMAT.into(),
                        vault_id: id.vault_id.clone(),
                        lineage_id: id.lineage_id.clone(),
                        instance_id: id.instance_id.clone(),
                        basis: basis.into(),
                        previous_lineage_id: None,
                        selected_at_us: now_us(),
                    },
                    || Ok(()),
                )?;
            }
            Ok(Some(a)) if a.lineage_id == id.lineage_id && a.instance_id == id.instance_id => {}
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
    let root = root_for(location, vault)?;
    check_private(&root, &id.vault_id)?;
    let _l = lock(&root, &id.vault_id)?;
    kept(write_anchor(
        vault,
        &root,
        &record_for(id, anchor_id, ledger),
    )?)
}

/// A fresh anchor whose directory could not be flushed is not reported as kept.
fn kept(d: Durability) -> Result<Durability, StoreError> {
    match d {
        Durability::DirectorySyncFailed => Err(blocked(
            "ANCHOR_DEGRADED",
            "the anchor was written but its directory could not be flushed: its persistence is unknown, so it is not relied on",
        )),
        d => Ok(d),
    }
}
