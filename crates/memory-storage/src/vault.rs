//! Vault administration: location rules, initialisation, backup, restore, diagnostics and index
//! rebuild. These operations use EXCLUSIVE access (no daemon running) except backup and diagnose,
//! which only read through separate read-only connections.

use crate::config::VaultConfig;
use crate::migrate::{self, db_err};
use memory_core::ids::{new_id, new_token, random_hex, sha256_hex, token_hash};
use memory_core::search::{Normalization, SearchConfig, normalize, scope_token};
use memory_core::time::now_us;
use memory_core::{BackupInfo, StoreError};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct VaultPaths {
    pub dir: PathBuf,
}

impl VaultPaths {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
    /// Derived vector segments (ADR-0045): sensitive, rebuildable, never backed up or exported.
    pub fn root_derived(&self) -> PathBuf {
        self.dir.join("derived").join("segments")
    }
    pub fn db(&self) -> PathBuf {
        self.dir.join("vault.db")
    }
    pub fn config(&self) -> PathBuf {
        self.dir.join("config.json")
    }
    pub fn lock(&self) -> PathBuf {
        self.dir.join("daemon.lock")
    }
    pub fn runtime(&self) -> PathBuf {
        self.dir.join("runtime.json")
    }
    pub fn credentials(&self) -> PathBuf {
        self.dir.join("credentials")
    }
    pub fn owner_token(&self) -> PathBuf {
        self.credentials().join("owner.token")
    }
    pub fn logs(&self) -> PathBuf {
        self.dir.join("logs")
    }
    pub fn backups(&self) -> PathBuf {
        self.dir.join("backups")
    }
}

/// OS default: `%LOCALAPPDATA%\Kaiwen\Memory` on Windows (the only platform exercised in M1).
pub fn default_data_dir() -> Result<PathBuf, StoreError> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        env("LOCALAPPDATA")
            .map(|p| p.join("Kaiwen").join("Memory"))
            .ok_or_else(|| StoreError::Invalid("LOCALAPPDATA is not set: pass --data-dir".into()))
    } else if cfg!(target_os = "macos") {
        env("HOME")
            .map(|p| {
                p.join("Library")
                    .join("Application Support")
                    .join("Kaiwen")
                    .join("Memory")
            })
            .ok_or_else(|| StoreError::Invalid("HOME is not set: pass --data-dir".into()))
    } else {
        env("XDG_DATA_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".local").join("share")))
            .map(|p| p.join("kaiwen").join("memory"))
            .ok_or_else(|| StoreError::Invalid("HOME is not set: pass --data-dir".into()))
    }
}

/// A vault must not live in a file-synchronisation folder (WAL side files, byte-range locks) and
/// must never live inside a source repository (private memory would be one `git add` away).
pub fn check_location(
    dir: &Path,
    allow_synced: bool,
    allow_in_repo: bool,
) -> Result<(), StoreError> {
    if !allow_synced {
        for c in dir.components() {
            let s = c.as_os_str().to_string_lossy().to_ascii_lowercase();
            if s.starts_with("onedrive")
                || s == "dropbox"
                || s.starts_with("google drive")
                || s == "googledrive"
                || s == "icloud drive"
                || s == "iclouddrive"
            {
                return Err(StoreError::Invalid(format!(
                    "refusing a vault inside the synchronised folder {:?}: WAL databases can be corrupted by file sync (pass --allow-synced-dir to override at your own risk)",
                    c.as_os_str()
                )));
            }
        }
    }
    if !allow_in_repo {
        let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if abs.ancestors().any(|a| a.join(".git").exists()) {
            return Err(StoreError::Invalid("refusing a vault inside a source repository: memory is private data (pass --allow-in-repository to override)".into()));
        }
    }
    Ok(())
}

pub fn apply_pragmas(conn: &Connection, busy: Duration, read_only: bool) -> Result<(), StoreError> {
    conn.busy_timeout(busy).map_err(db_err)?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(db_err)?;
    conn.pragma_update(None, "trusted_schema", "OFF")
        .map_err(db_err)?;
    if read_only {
        conn.pragma_update(None, "query_only", "ON")
            .map_err(db_err)?;
    } else {
        let mode: String = conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))
            .map_err(db_err)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Internal(format!(
                "journal_mode is {mode}, expected wal (unsupported filesystem?)"
            )));
        }
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(db_err)?;
        // deleted and overwritten content is zeroed in the database file
        conn.pragma_update(None, "secure_delete", "ON")
            .map_err(db_err)?;
    }
    Ok(())
}

pub fn open_reader(path: &Path, busy: Duration) -> Result<Connection, StoreError> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(db_err)?;
    apply_pragmas(&c, busy, true)?;
    Ok(c)
}

pub(crate) fn meta_get(c: &Connection, key: &str) -> Result<Option<String>, StoreError> {
    c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .map_err(db_err)
}

/// Create (or verify) the derived FTS index. The index is rebuildable; its tokenizer follows the
/// configured normalisation, which must match the one the vault was indexed with.
pub(crate) fn ensure_fts(c: &Connection, cfg: SearchConfig) -> Result<(), StoreError> {
    let exists: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'memory_fts')",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    match (exists, meta_get(c, "fts_normalization")?) {
        (true, Some(n)) if n == cfg.normalization.as_str() => create_terms(c),
        (true, got) => Err(StoreError::Invalid(format!(
            "the vault index was built with search normalization {:?} but the configuration says {:?}: run `kaiwen-memory reindex` (the daemon must be stopped)",
            got.unwrap_or_default(),
            cfg.normalization.as_str()
        ))),
        (false, _) => {
            create_fts(c, cfg.normalization)?;
            Ok(())
        }
    }
}

fn create_fts(c: &Connection, n: Normalization) -> Result<(), StoreError> {
    c.execute_batch(&format!(
        "CREATE VIRTUAL TABLE memory_fts USING fts5(scope, title, body, tokenize = '{}')",
        n.fts_tokenizer()
    ))
    .map_err(db_err)?;
    create_terms(c)?;
    c.execute("INSERT INTO meta(key, value) VALUES ('fts_normalization', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1", [n.as_str()]).map_err(db_err)?;
    Ok(())
}

/// The sharing label of a `current_state` row according to the ledger.
const LEDGER_PRIVACY: &str = "COALESCE((
    SELECT CASE p.value WHEN 'shareable' THEN 2 WHEN 'trusted_agents' THEN 1 ELSE 0 END
    FROM sharing_policy p
    WHERE p.workspace_id = current_state.workspace_id AND p.subject_kind = 'label'
      AND p.subject = current_state.memory_id
    ORDER BY p.rev DESC LIMIT 1), 0)";

/// Active records whose ranking metadata disagrees with the ledger or the index.
fn ranking_metadata_mismatches(c: &Connection) -> Result<i64, StoreError> {
    let sql = format!(
        "SELECT COUNT(*) FROM current_state
         WHERE privacy <> {LEDGER_PRIVACY}
            OR (status = 'active' AND fts_tokens IS NULL
                AND NOT EXISTS (SELECT 1 FROM memory_fts f WHERE f.rowid = current_state.rid
                                AND f.title = ?1 AND f.body = ?1))"
    );
    c.query_row(&sql, [crate::redact::MARKER], |r| r.get(0))
        .map_err(db_err)
}

/// Read-only view of the index's term positions, used by ranking (ADR-0041). Stores nothing.
fn create_terms(c: &Connection) -> Result<(), StoreError> {
    c.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS memory_terms USING fts5vocab('memory_fts', 'instance')",
    )
    .map_err(db_err)
}

#[derive(Debug)]
pub struct Initialized {
    pub vault_id: String,
    pub owner_token: String,
    pub token_path: PathBuf,
    pub paths: VaultPaths,
}

#[derive(Clone, Debug, Default)]
pub struct InitOptions {
    pub allow_synced_dir: bool,
    pub allow_in_repository: bool,
    pub config: VaultConfig,
}

fn write_secret_file(path: &Path, secret: &str) -> Result<(), StoreError> {
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o
        .open(path)
        .map_err(|e| StoreError::Internal(format!("cannot create {}: {e}", path.display())))?;
    let written = f
        .write_all(secret.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|e| StoreError::Internal(e.to_string()));
    drop(f);
    // fail closed: a credential file whose permissions cannot be restricted is removed again
    if let Err(e) = written.and_then(|()| crate::acl::protect(path, false)) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// Create a secret file exclusively (never overwrites) with restricted permissions.
pub fn write_new_secret(path: &Path, secret: &str) -> Result<(), StoreError> {
    write_secret_file(path, secret)
}

/// Replace an existing secret file atomically (write a sibling, restrict it, rename over).
pub fn replace_secret(path: &Path, secret: &str) -> Result<(), StoreError> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".new");
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    write_secret_file(&tmp, secret)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        StoreError::Internal(format!("cannot replace {}: {e}", path.display()))
    })
}

/// Create a new vault: directories, database, migrations, owner principal and credential file.
/// Refuses to touch an existing vault.
pub fn init_vault(dir: &Path, opts: &InitOptions) -> Result<Initialized, StoreError> {
    check_location(dir, opts.allow_synced_dir, opts.allow_in_repository)?;
    opts.config.validate()?;
    let paths = VaultPaths::new(dir);
    refuse_interrupted_restore(&paths)?;
    if paths.db().exists() || paths.config().exists() {
        return Err(StoreError::AlreadyExists(
            "a vault already exists in this directory".into(),
        ));
    }
    for d in [
        paths.dir.clone(),
        paths.credentials(),
        paths.logs(),
        paths.backups(),
    ] {
        std::fs::create_dir_all(&d)
            .map_err(|e| StoreError::Internal(format!("cannot create {}: {e}", d.display())))?;
    }
    // the credentials directory is restricted BEFORE any secret is written into it
    crate::acl::protect(&paths.credentials(), true)?;
    let mut conn = Connection::open(paths.db()).map_err(db_err)?;
    apply_pragmas(&conn, Duration::from_secs(5), false)?;
    migrate::apply(&mut conn)?;
    let vault_id = new_id("vault");
    let (token, owner_id) = (new_token(), new_id("pr"));
    let search = opts.config.search_config()?;
    {
        let tx = conn.transaction().map_err(db_err)?;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('vault_id', ?1), ('created_at_us', ?2)",
            params![vault_id, now_us().to_string()],
        )
        .map_err(db_err)?;
        create_fts(&tx, search.normalization)?;
        tx.execute("INSERT INTO principals(id, name, kind, is_admin, token_sha256, created_at_us) VALUES (?1,'owner','user',1,?2,?3)", params![owner_id, token_hash(&token), now_us()]).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }
    // ADR-0053: the vault's first lineage, its anchor outside the directory, and the authority
    // reference naming it (creating the vault is the owner's explicit selection)
    crate::anchor::establish_new(&conn, dir)?;
    drop(conn);
    opts.config.save_new(&paths.config())?;
    write_secret_file(&paths.owner_token(), &token)?;
    Ok(Initialized {
        vault_id,
        owner_token: token,
        token_path: paths.owner_token(),
        paths,
    })
}

/// The single-daemon ownership lock (OS-level advisory lock released automatically on exit).
pub fn refuse_interrupted_restore(paths: &VaultPaths) -> Result<(), StoreError> {
    if paths.dir.join(RESTORE_MARKER).exists() {
        return Err(StoreError::Invalid(format!(
            "{} holds a restore that was interrupted or is still running: it is not a vault. Remove the directory and restore again",
            paths.dir.display()
        )));
    }
    Ok(())
}

pub fn acquire_daemon_lock(paths: &VaultPaths) -> Result<File, StoreError> {
    refuse_interrupted_restore(paths)?;
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.lock())
        .map_err(|e| StoreError::Internal(format!("cannot open the lock file: {e}")))?;
    match f.try_lock() {
        Ok(()) => Ok(f),
        Err(std::fs::TryLockError::WouldBlock) => Err(StoreError::AlreadyExists(
            "another process (the daemon or an administrative command) already owns this vault"
                .into(),
        )),
        Err(std::fs::TryLockError::Error(e)) => {
            Err(StoreError::Internal(format!("lock failed: {e}")))
        }
    }
}

/// True when some process holds the ownership lock.
pub fn lock_is_held(paths: &VaultPaths) -> bool {
    match OpenOptions::new().read(true).write(true).open(paths.lock()) {
        Ok(f) => match f.try_lock() {
            Ok(()) => {
                let _ = f.unlock();
                false
            }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(_) => false,
        },
        Err(_) => false,
    }
}

// ------------------------------------------------------------------------------ backup / restore

#[derive(Debug, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format: String,
    pub vault_id: String,
    pub schema_version: u32,
    pub created_at_us: i64,
    pub sha256: String,
    pub bytes: u64,
    pub search_normalization: String,
    /// ADR-0053: the lineage the backup was taken from and its ledger position just before the
    /// copy (absent in backups made before schema 20; those restore by the earlier checks only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_head: Option<String>,
}

pub fn manifest_path(backup: &Path) -> PathBuf {
    let mut s = backup.as_os_str().to_os_string();
    s.push(".manifest.json");
    PathBuf::from(s)
}

pub fn file_sha256(path: &Path) -> Result<String, StoreError> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = File::open(path).map_err(|e| StoreError::Internal(e.to_string()))?;
    let (mut h, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(memory_core::ids::hex(&h.finalize()))
}

/// Consistent online backup (SQLite Online Backup API, one read snapshot) into a NEW file plus a
/// manifest. Never overwrites. Safe while the daemon runs. Refused while a confirmed redaction
/// of this vault is owed (recorded in the ledger, not applied to the database), or when the ledger
/// cannot be verified: a backup would be a new copy of what the owner had redacted.
pub fn backup_database(src: &Path, dest: &Path, busy: Duration) -> Result<BackupInfo, StoreError> {
    copy_database(src, dest, busy, true)
}

/// A restored vault keeps the obligations of workspaces it does not have (they are not applied
/// and cover nothing in this database): those refuse nothing.
fn refuse_owed(source: &Connection) -> Result<(), StoreError> {
    for ws in crate::ledger::owed_workspaces(source)? {
        let here: bool = source
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id = ?1)",
                [&ws],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if here {
            return Err(crate::barrier::withheld());
        }
    }
    Ok(())
}

/// `protect` false: only the pre-migration safety copy, which start-up needs BEFORE it can
/// complete what is owed. It stays inside the vault, and restoring it applies the ledger.
fn copy_database(
    src: &Path,
    dest: &Path,
    busy: Duration,
    protect: bool,
) -> Result<BackupInfo, StoreError> {
    use rusqlite::backup::{Backup, StepResult};
    if let Some(dir) = src.parent() {
        refuse_interrupted_restore(&VaultPaths::new(dir))?;
    }
    if dest.exists() || manifest_path(dest).exists() {
        return Err(StoreError::AlreadyExists(
            "the backup destination already exists: choose a new file name".into(),
        ));
    }
    if !dest
        .parent()
        .is_some_and(|p| p.as_os_str().is_empty() || p.is_dir())
    {
        return Err(StoreError::Invalid(
            "the backup destination directory does not exist".into(),
        ));
    }
    let source = open_reader(src, busy)?;
    if protect {
        refuse_owed(&source)?;
    }
    // ADR-0053: a protected backup is refused while the anchor is not trustworthy (degraded,
    // lost, invalid, or the ledger rolled back); its lineage and ledger position are recorded
    let lineage = match src.parent() {
        Some(dir) if crate::anchor::identity(&source)?.is_some() => {
            let vault_id = meta_get(&source, "vault_id")?.unwrap_or_default();
            let l = {
                let _lock = crate::ledger::lock(dir)?;
                crate::ledger::read_file(&crate::ledger::ledger_path(dir), &vault_id)?
                    .unwrap_or_else(|| crate::ledger::Ledger::new(&vault_id))
            };
            let a = crate::anchor::assess(&source, &l)?;
            if protect
                && !matches!(a.state, crate::anchor::AnchorState::Unestablished)
                && let Some(e) = a.refusal(false)
            {
                return Err(e);
            }
            // a backup kept beside (or around) an anchor would carry it along: refused
            if protect && let Some(to) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
                for loc in &a.locations {
                    crate::anchor::root_for(loc, to)?;
                }
            }
            a.identity.map(|i| (i.lineage_id, l.seq(), l.head()))
        }
        _ => None,
    };
    // taken BEFORE the copy: a redaction applied during it must count as later than the backup
    let created_at_us = now_us();
    let redactions = crate::ledger::redaction_rows(&source)?.len();
    let (schema, vault_id, norm) = (
        migrate::current_version(&source)?,
        meta_get(&source, "vault_id")?.unwrap_or_default(),
        meta_get(&source, "fts_normalization")?.unwrap_or_default(),
    );
    {
        let mut dst = Connection::open(dest).map_err(db_err)?;
        {
            let b = Backup::new(&source, &mut dst).map_err(db_err)?;
            loop {
                match b.step(-1).map_err(db_err)? {
                    StepResult::Done => break,
                    _ => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        }
        // a self-contained single file: no WAL side files
        dst.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get::<_, String>(0))
            .map_err(db_err)?;
    }
    // recorded while the copy ran: this copy (made here, at a path that did not exist) goes
    if protect {
        let settled = refuse_owed(&source).and_then(|()| {
            // applied as a whole while the copy ran: the copy may still hold the text
            if crate::ledger::redaction_rows(&source)?.len() == redactions {
                Ok(())
            } else {
                Err(crate::barrier::withheld())
            }
        });
        // the assessment made before the copy must still hold after it: an anchor that degraded,
        // was lost or rolled back meanwhile is not silently accepted
        let settled = settled.and_then(|()| match (&lineage, src.parent()) {
            (Some(_), Some(dir)) => {
                let vault_id = meta_get(&source, "vault_id")?.unwrap_or_default();
                let l = {
                    let _lock = crate::ledger::lock(dir)?;
                    crate::ledger::read_file(&crate::ledger::ledger_path(dir), &vault_id)?
                        .unwrap_or_else(|| crate::ledger::Ledger::new(&vault_id))
                };
                let a = crate::anchor::assess(&source, &l)?;
                match a.state {
                    crate::anchor::AnchorState::Unestablished => Ok(()),
                    _ => a.refusal(false).map_or(Ok(()), Err),
                }
            }
            _ => Ok(()),
        });
        if let Err(e) = settled {
            let _ = std::fs::remove_file(dest);
            return Err(e);
        }
    }
    let (sha, bytes) = (
        file_sha256(dest)?,
        std::fs::metadata(dest).map_or(0, |m| m.len()),
    );
    let manifest = BackupManifest {
        format: "kaiwen-backup/1".into(),
        vault_id,
        schema_version: schema,
        created_at_us,
        sha256: sha.clone(),
        bytes,
        search_normalization: norm,
        lineage_id: lineage.as_ref().map(|l| l.0.clone()),
        ledger_seq: lineage.as_ref().map(|l| l.1),
        ledger_head: lineage.map(|l| l.2),
    };
    std::fs::write(
        manifest_path(dest),
        serde_json::to_string_pretty(&manifest).map_err(|e| StoreError::Internal(e.to_string()))?
            + "\n",
    )
    .map_err(|e| StoreError::Internal(e.to_string()))?;
    Ok(BackupInfo {
        bytes,
        sha256: sha,
        schema_version: schema,
    })
}

#[derive(Debug)]
pub struct Restored {
    pub vault_id: String,
    pub schema_version: u32,
    pub owner_token: String,
    pub token_path: PathBuf,
    pub paths: VaultPaths,
}

/// Present in a restore target from its reservation until the very last step: a directory that
/// holds it is not a vault and is never opened.
pub const RESTORE_MARKER: &str = "restore.incomplete";

/// The protection a restore verified, and exactly up to where. A restored snapshot does not
/// include redactions made after `snapshot_at_us`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Protection {
    /// Always `verified_against_live_vault`: no other basis authorizes a protected restore.
    pub purge_safety: &'static str,
    /// Ledger position of the live vault at the snapshot: protection is verified through here.
    pub ledger_seq: u64,
    pub ledger_head: String,
    pub live_redaction_count: u64,
    /// Approximate: taken just after the snapshot was released. `ledger_seq`/`ledger_head` are the
    /// exact boundary; a redaction stamped before this time may still be missing from the restore.
    pub snapshot_at_us: i64,
    /// The vault given as the reference was itself made by a restore. A restored copy shares the
    /// original's `vault_id`, so an OLDER copy passed by mistake would satisfy every check here
    /// while missing redactions the real vault made: confirm that this is the vault in use.
    pub reference_is_restored_copy: bool,
    /// Obligations of the ledger the backup did not contain and the restore applied.
    pub applied_from_ledger: u64,
    /// Redactions only an explicitly named ledger knew.
    pub explicit_ledger_extras: u64,
    pub restored_ledger_seq: u64,
    pub restored_ledger_head: String,
    pub ledger_durability: &'static str,
    pub not_covered: &'static str,
    /// ADR-0053: the reference's lineage (the vault-level authority at the snapshot).
    pub reference_lineage_id: String,
    /// The backup's lineage when its manifest records one, and how it relates to the reference.
    pub backup_lineage_id: Option<String>,
    /// `ancestor` (the backup's ledger position is on the reference's chain) or `unrecorded`
    /// (a backup made before schema 20: only the redaction checks apply).
    pub backup_relation: &'static str,
    /// The NEW lineage of the restored directory: a child of the reference, NOT authoritative
    /// until an owner adopts it.
    pub lineage_id: String,
    pub instance_id: String,
    pub parent_lineage_id: String,
    pub authority: &'static str,
    /// Logical operation identities of the reference this backup lacks, kept as retired
    /// identities so they can never be written fresh in the restored vault.
    pub retired_operations: u64,
}

/// A protected restore: the backup, a NEW target, the live vault that is the authoritative
/// freshness reference, and optionally a ledger file to hold against it.
pub struct RestoreRequest<'a> {
    pub backup: &'a Path,
    pub target: &'a Path,
    /// The vault the owner is working with. Required: without it freshness cannot be established
    /// and the restore is refused.
    pub live_vault: &'a Path,
    pub ledger: Option<&'a Path>,
}

fn refuse(code: &'static str, message: &str) -> StoreError {
    StoreError::Blocked {
        code,
        message: format!("{code}: {message}"),
        items: Vec::new(),
    }
}

/// Reserve a restore target atomically. Creating the directory (or, for an existing empty one,
/// the marker) either succeeds for exactly one caller or fails: an emptiness check alone is not
/// synchronization. Dropped without `release`, it removes what the restore created.
struct Reservation {
    dir: PathBuf,
    created_dir: bool,
    armed: bool,
}

impl Reservation {
    fn new(target: &Path) -> Result<Reservation, StoreError> {
        let busy = || {
            StoreError::AlreadyExists(
                "the target directory is not empty or is being restored into by another restore"
                    .into(),
            )
        };
        let internal = |e: std::io::Error| StoreError::Internal(e.to_string());
        let created_dir = if target.exists() {
            if !target.is_dir()
                || std::fs::read_dir(target)
                    .map_err(internal)?
                    .next()
                    .is_some()
            {
                return Err(busy());
            }
            false
        } else {
            if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(internal)?;
            }
            match std::fs::create_dir(target) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(busy()),
                Err(e) => return Err(internal(e)),
            }
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target.join(RESTORE_MARKER))
        {
            Ok(mut f) => {
                let _ = f.write_all(
                    b"a restore is in progress or was interrupted: this is not a vault\n",
                );
            }
            Err(e) => {
                if created_dir {
                    let _ = std::fs::remove_dir(target);
                }
                return Err(if e.kind() == std::io::ErrorKind::AlreadyExists {
                    busy()
                } else {
                    internal(e)
                });
            }
        }
        // an existing empty directory was claimed in two steps: another writer (an `init`, a
        // tool) may have added files in between, and a failed restore must never delete those
        let others = std::fs::read_dir(target)
            .map_err(internal)?
            .flatten()
            .any(|e| e.file_name() != RESTORE_MARKER);
        if others {
            let _ = std::fs::remove_file(target.join(RESTORE_MARKER));
            if created_dir {
                let _ = std::fs::remove_dir(target);
            }
            return Err(busy());
        }
        Ok(Reservation {
            dir: target.to_path_buf(),
            created_dir,
            armed: true,
        })
    }

    /// The last step: the marker goes, the directory is a vault.
    fn release(mut self) -> Result<(), StoreError> {
        std::fs::remove_file(self.dir.join(RESTORE_MARKER))
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // Everything except the marker first; the marker goes only if all of it did, so a
        // directory that still holds a database (a sharing violation, a scanner, a permission) is
        // never left looking like a vault. A leftover marker is the safe state: it blocks opening
        // and the owner removes the directory.
        let mut clean = true;
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.file_name().is_some_and(|n| n == RESTORE_MARKER) {
                        continue;
                    }
                    let r = if p.is_dir() {
                        std::fs::remove_dir_all(&p)
                    } else {
                        std::fs::remove_file(&p)
                    };
                    clean &= r.is_ok();
                }
            }
            Err(_) => clean = false,
        }
        if clean {
            let _ = std::fs::remove_file(self.dir.join(RESTORE_MARKER));
            if self.created_dir {
                let _ = std::fs::remove_dir(&self.dir);
            }
        }
    }
}

/// Restore a backup into a NEW directory, protected against bringing redacted text back.
///
/// The live vault is the authoritative freshness reference and is required. Under the ledger lock
/// the live vault's redactions and its ledger are read in ONE snapshot, the ledger is brought up
/// to them, and every redaction the backup predates is applied before the restored vault can be
/// opened. A ledger that is stale, diverged, from another vault or damaged, or a live vault that
/// cannot be read, REFUSES the restore; there is no flag that turns that into a restore. Anything
/// a failed restore created is removed, and the target is not a vault until the last step.
/// Credentials are not part of a backup: every token is invalidated and a fresh owner token is
/// issued. Application-level; not forensic erasure.
pub fn restore_protected(
    req: &RestoreRequest<'_>,
    opts: &InitOptions,
) -> Result<(Restored, Protection), StoreError> {
    restore_core(req.backup, req.target, opts, req.live_vault, req.ledger)
}

/// A `vault_lineage` row: (lineage, instance, parent, source_seq, source_head, origin, created).
type LineageRow = (
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<String>,
    String,
    i64,
);

struct Snapshot {
    ledger: crate::ledger::Ledger,
    explicit_extras: Vec<crate::ledger::Redaction>,
    live_count: u64,
    at_us: i64,
    reference_is_restored_copy: bool,
    reference: crate::anchor::Identity,
    /// The reference's lineage records (copied into the child: verifiable ancestry).
    lineage_rows: Vec<LineageRow>,
    /// Every logical operation identity the reference knows: (workspace, principal, id).
    operations: Vec<(String, String, String)>,
    backup_relation: &'static str,
}

/// P2 and P3: one consistent boundary for the reference and the ledger, then the freshness rules.
fn snapshot(
    manifest: &BackupManifest,
    backup: &Path,
    live: &Path,
    explicit: Option<&Path>,
) -> Result<Snapshot, StoreError> {
    use crate::ledger;
    let lp = VaultPaths::new(live);
    refuse_interrupted_restore(&lp)?;
    if !lp.db().is_file() {
        return Err(refuse(
            "FRESHNESS_UNVERIFIED",
            "the live vault is not available, so it cannot be established that the ledger is current; a protected restore is refused (an unprotected recovery is a separate, reviewed workflow)",
        ));
    }
    let reader = open_reader(&lp.db(), Duration::from_secs(5))?;
    let live_id = meta_get(&reader, "vault_id")?.unwrap_or_default();
    if live_id != manifest.vault_id {
        return Err(refuse(
            "FRESHNESS_UNVERIFIED",
            "the vault given as the reference is not the vault that made this backup",
        ));
    }
    let lock = ledger::lock(&lp.dir)?;
    reader.execute_batch("BEGIN").map_err(db_err)?;
    let refreshed = ledger::refresh_locked(&reader, &lp, &lock).and_then(|r| {
        // ADR-0053, in the same boundary: the reference must be the authoritative lineage and
        // its ledger must contain every anchored position
        let a = crate::anchor::assess(&reader, &r.ledger)?;
        if let Some(e) = a.refusal(true) {
            return Err(e);
        }
        let reference = a.identity.expect("an established anchor has an identity");
        let lineage_rows = reader
            .prepare("SELECT lineage_id, instance_id, parent_lineage_id, source_seq, source_head, origin, created_at_us FROM vault_lineage")
            .map_err(db_err)?
            .query_map([], |x| {
                Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?, x.get(5)?, x.get(6)?))
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        let operations = reader
            .prepare("SELECT workspace_id, principal_id, operation_id FROM logical_operations UNION SELECT workspace_id, principal_id, operation_id FROM operation_tombstones")
            .map_err(db_err)?
            .query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok((r, reference, lineage_rows, operations))
    });
    let _ = reader.execute_batch("COMMIT");
    let (refreshed, reference, lineage_rows, operations) = refreshed?;
    drop(lock);
    // The backup's OWN database says which lineage it was taken from (the manifest's optional
    // fields are not covered by its checksum, so their absence proves nothing): a backup made at
    // schema 20 or later must name that lineage in its manifest with a ledger position, and the
    // lineage must be the reference's or one of its recorded ancestors.
    {
        let bc = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(db_err)?;
        if let Some(bl) = crate::anchor::identity(&bc)?.map(|i| i.lineage_id) {
            let named = manifest.lineage_id.as_deref() == Some(bl.as_str())
                && manifest.ledger_seq.is_some()
                && manifest.ledger_head.is_some();
            let ancestor = lineage_rows.iter().any(|r| r.0 == bl);
            if !named || !ancestor {
                return Err(refuse(
                    "LINEAGE_DIVERGED",
                    "the backup was taken from a lineage that is not the vault in use or one of its ancestors, or its manifest does not record that lineage's position: diverged lineages are never interchangeable",
                ));
            }
        }
    }
    // a backup that records its lineage position must descend from the reference's chain
    let backup_relation = match (&manifest.ledger_seq, &manifest.ledger_head) {
        (Some(seq), Some(head)) => {
            if !refreshed.ledger.contains_receipt(&ledger::Receipt {
                vault_id: manifest.vault_id.clone(),
                seq: *seq,
                head: head.clone(),
                lineage_id: None,
            }) {
                return Err(refuse(
                    "LINEAGE_DIVERGED",
                    "the backup was taken from a line of history that the vault in use does not continue (its ledger position is not on the reference's chain): diverged lineages are never interchangeable",
                ));
            }
            "ancestor"
        }
        _ => "unrecorded",
    };
    let at_us = now_us();
    let live_map: std::collections::BTreeMap<&str, &ledger::Redaction> =
        refreshed.live.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut extras = Vec::new();
    if let Some(file) = explicit {
        let e = ledger::read_explicit(file, &manifest.vault_id)?;
        let missing = refreshed
            .live
            .iter()
            .filter(|r| !e.obligations.get(&r.id).is_some_and(|x| x.same_as(r)))
            .count();
        let conflicting = refreshed
            .live
            .iter()
            .any(|r| e.obligations.get(&r.id).is_some_and(|x| !x.same_as(r)));
        extras = e
            .obligations
            .values()
            .filter(|x| !live_map.contains_key(x.id.as_str()))
            .cloned()
            .collect();
        if conflicting || (missing > 0 && !extras.is_empty()) {
            return Err(refuse(
                "LEDGER_DIVERGED",
                "this ledger and the live vault each know a redaction the other lacks, or disagree about one: they are different lineages",
            ));
        }
        if missing > 0 {
            return Err(refuse(
                "LEDGER_STALE",
                "this ledger lacks a redaction the live vault already made: use the newest copy",
            ));
        }
    }
    // the backup must not know a redaction the reference and ledger lack
    let bc =
        Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(db_err)?;
    let known = refreshed.ledger.obligations()?;
    for r in ledger::redaction_rows(&bc)? {
        if !known.get(&r.id).is_some_and(|k| k.same_as(&r)) && !extras.iter().any(|x| x.same_as(&r))
        {
            return Err(refuse(
                "LEDGER_STALE",
                "the backup records a redaction that the live vault and its ledger lack: they are older than the backup",
            ));
        }
    }
    let reference_is_restored_copy = refreshed
        .ledger
        .records
        .iter()
        .any(|r| matches!(r.body, crate::ledger::Body::Restored(_)));
    Ok(Snapshot {
        live_count: refreshed.live.len() as u64,
        reference_is_restored_copy,
        ledger: refreshed.ledger,
        explicit_extras: extras,
        at_us,
        reference,
        lineage_rows,
        operations,
        backup_relation,
    })
}

fn restore_core(
    backup: &Path,
    target: &Path,
    opts: &InitOptions,
    live: &Path,
    explicit: Option<&Path>,
) -> Result<(Restored, Protection), StoreError> {
    check_location(target, opts.allow_synced_dir, opts.allow_in_repository)?;
    let paths = VaultPaths::new(target);
    if paths.db().exists()
        || paths.config().exists()
        || paths.lock().exists()
        || paths.runtime().exists()
    {
        return Err(StoreError::AlreadyExists("the target already contains a vault: restore only into a new directory (an existing vault is never overwritten)".into()));
    }
    let manifest: BackupManifest = serde_json::from_str(
        &std::fs::read_to_string(manifest_path(backup))
            .map_err(|e| StoreError::Invalid(format!("backup manifest unreadable: {e}")))?,
    )
    .map_err(|e| StoreError::Invalid(format!("backup manifest invalid: {e}")))?;
    if manifest.format != "kaiwen-backup/1" {
        return Err(StoreError::Invalid(format!(
            "unsupported backup format {:?}",
            manifest.format
        )));
    }
    // P0: atomic reservation; from here a failure removes what this restore created
    let reservation = Reservation::new(target)?;
    let out = restore_reserved(backup, &paths, opts, live, explicit, &manifest);
    match out {
        Ok(v) => {
            reservation.release()?;
            Ok(v)
        }
        Err(e) => {
            drop(reservation);
            Err(e)
        }
    }
}

fn restore_reserved(
    backup: &Path,
    paths: &VaultPaths,
    opts: &InitOptions,
    live: &Path,
    explicit: Option<&Path>,
    manifest: &BackupManifest,
) -> Result<(Restored, Protection), StoreError> {
    use crate::ledger;
    if file_sha256(backup)? != manifest.sha256 {
        return Err(StoreError::Invalid(
            "the backup file does not match its manifest checksum: it is corrupt or modified"
                .into(),
        ));
    }
    {
        let c = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(db_err)?;
        let ok: String = c
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(db_err)?;
        let fk: i64 = c
            .prepare("PRAGMA foreign_key_check")
            .map_err(db_err)?
            .query_map([], |_| Ok(()))
            .map_err(db_err)?
            .count() as i64;
        if ok != "ok" || fk != 0 {
            return Err(StoreError::Invalid(format!(
                "the backup fails verification (integrity_check={ok}, foreign key violations={fk})"
            )));
        }
        if migrate::current_version(&c)? > migrate::latest() {
            return Err(StoreError::Invalid(
                "the backup was written by a newer version of the software".into(),
            ));
        }
        // the manifest is what the reference was checked against: it must name this database
        if meta_get(&c, "vault_id")?.as_deref() != Some(manifest.vault_id.as_str()) {
            return Err(StoreError::Invalid(
                "the backup's manifest names another vault than the database it describes".into(),
            ));
        }
    }
    // P2/P3, before anything of the vault is created
    let snap = snapshot(manifest, backup, live, explicit)?;
    for d in [
        paths.dir.clone(),
        paths.credentials(),
        paths.logs(),
        paths.backups(),
    ] {
        std::fs::create_dir_all(&d).map_err(|e| StoreError::Internal(e.to_string()))?;
    }
    crate::acl::protect(&paths.credentials(), true)?;
    std::fs::copy(backup, paths.db())
        .map_err(|e| StoreError::Internal(format!("copy failed: {e}")))?;
    let mut conn = Connection::open(paths.db()).map_err(db_err)?;
    apply_pragmas(&conn, Duration::from_secs(5), false)?;
    migrate::apply(&mut conn)?;
    let token = new_token();
    let search = opts.config.search_config()?;
    let mut applied = 0u64;
    let (child, retired) = {
        let tx = conn.transaction().map_err(db_err)?;
        // credentials are not restored: invalidate everything, then re-issue the owner token
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM principals")
            .map_err(db_err)?
            .query_map([], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for id in ids {
            tx.execute(
                "UPDATE principals SET token_sha256 = ?2 WHERE id = ?1",
                params![id, token_hash(&new_token())],
            )
            .map_err(db_err)?;
        }
        let owner: String = tx
            .query_row("SELECT id FROM principals WHERE is_admin = 1 ORDER BY (name = 'owner') DESC, created_at_us LIMIT 1", [], |r| r.get(0))
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| StoreError::Invalid("the backup contains no administrator principal".into()))?;
        tx.execute(
            "UPDATE principals SET token_sha256 = ?2 WHERE id = ?1",
            params![owner, token_hash(&token)],
        )
        .map_err(db_err)?;
        // nor is consent: a generation revoked since the backup was made would be current again
        crate::operations::revoke_all(&tx, memory_core::time::now_us())?;
        // before the redactions are replayed, which rebuild it themselves
        reindex(&tx, search)?;
        {
            let s = &snap;
            let obligations = s.ledger.obligations()?;
            let all = obligations
                .values()
                .chain(s.explicit_extras.iter())
                .cloned()
                .collect::<Vec<_>>();
            for e in all {
                let skip: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM redactions WHERE id = ?1)
                             OR NOT EXISTS(SELECT 1 FROM workspaces WHERE id = ?2)",
                        params![e.id, e.workspace_id],
                        |r| r.get(0),
                    )
                    .map_err(db_err)?;
                if skip {
                    continue;
                }
                let known: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM principals WHERE id = ?1)",
                        [&e.by],
                        |r| r.get(0),
                    )
                    .map_err(db_err)?;
                let by = if known { &e.by } else { &owner };
                crate::redact::replay(
                    &tx,
                    &e.workspace_id,
                    &e.id,
                    e.spec.clone(),
                    by,
                    e.at_us,
                    search,
                )?;
                applied += 1;
            }
        }
        // ADR-0053: the restored directory is a NEW instance of a NEW child lineage of the
        // reference, verified at the snapshot's ledger position; the reference's ancestry comes
        // along so the relation is checkable from this database alone
        for r in &snap.lineage_rows {
            tx.execute(
                "INSERT OR IGNORE INTO vault_lineage(lineage_id, instance_id, parent_lineage_id, source_seq, source_head, origin, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![r.0, r.1, r.2, r.3, r.4, r.5, r.6],
            )
            .map_err(db_err)?;
        }
        let child = crate::anchor::create_identity(
            &tx,
            "restore",
            Some((
                &snap.reference.lineage_id,
                snap.ledger.seq(),
                &snap.ledger.head(),
            )),
        )?;
        // operation identities the reference completed and this backup does not know are retired
        // here: never a fresh write (WP-05A)
        let mut retired = 0u64;
        for (ws, pr, op) in &snap.operations {
            retired += tx
                .execute(
                    "INSERT OR IGNORE INTO operation_tombstones(workspace_id, principal_id, operation_id, source_lineage_id, at_us)
                     SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS (SELECT 1 FROM logical_operations WHERE workspace_id = ?1 AND principal_id = ?2 AND operation_id = ?3)",
                    params![ws, pr, op, snap.reference.lineage_id, now_us()],
                )
                .map_err(db_err)? as u64;
        }
        // derived data of another database lineage must never match this one: new epochs, and the
        // generations move on (segments are not part of a backup; a copied one is refused)
        tx.execute(
            "UPDATE vector_generations SET epoch = lower(hex(randomblob(16))), generation = generation + 1",
            [],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        (child, retired)
    };
    crate::segment::wipe_derived_dir(&paths.dir)?;
    let protection = {
        let s = snap;
        // the restored vault's ledger: the verified chain, what only an explicit ledger knew,
        // and a record of where this vault came from
        let mut l = s.ledger.clone();
        if !s.explicit_extras.is_empty() {
            l.append(ledger::Body::Imported(ledger::Imported {
                source: "explicit ledger".into(),
                source_sha256: String::new(),
                count: s.explicit_extras.len() as u64,
            }));
            for x in &s.explicit_extras {
                l.append(ledger::Body::Applied(x.clone()));
            }
        }
        l.append(ledger::Body::Restored(ledger::RestoredFrom {
            backup_sha256: manifest.sha256.clone(),
            source_seq: s.ledger.seq(),
            source_head: s.ledger.head(),
            at_us: s.at_us,
        }));
        // the child lineage's identity and its anchor: the ledger first, then the anchor file;
        // until the marker is removed below, an interruption leaves no openable vault
        let anchor_id = memory_core::ids::new_id("anc");
        l.append(ledger::Body::Established(ledger::Established {
            lineage_id: child.lineage_id.clone(),
            instance_id: child.instance_id.clone(),
            parent_lineage_id: child.parent_lineage_id.clone(),
            source_seq: child.source_seq,
            source_head: child.source_head.clone(),
            origin: child.origin.clone(),
            anchor_id: anchor_id.clone(),
            location: crate::anchor::DEFAULT_LOCATION.into(),
            at_us: now_us(),
        }));
        let durability = ledger::write_ledger(&paths.dir, &l)?;
        crate::anchor::write_fresh(
            &paths.dir,
            crate::anchor::DEFAULT_LOCATION,
            &child,
            &anchor_id,
            &l,
        )?;
        {
            let c2 = Connection::open(paths.db()).map_err(db_err)?;
            c2.execute(
                "INSERT INTO anchor_events(lineage_id, kind, anchor_id, location, ledger_seq, ledger_head, at_us) VALUES (?1,'established',?2,NULL,?3,?4,?5)",
                params![child.lineage_id, anchor_id, l.seq() as i64, l.head(), now_us()],
            )
            .map_err(db_err)?;
        }
        Protection {
            purge_safety: "verified_against_live_vault",
            ledger_seq: s.ledger.seq(),
            ledger_head: s.ledger.head(),
            live_redaction_count: s.live_count,
            snapshot_at_us: s.at_us,
            reference_is_restored_copy: s.reference_is_restored_copy,
            applied_from_ledger: applied,
            explicit_ledger_extras: s.explicit_extras.len() as u64,
            restored_ledger_seq: l.seq(),
            restored_ledger_head: l.head(),
            ledger_durability: durability.as_str(),
            not_covered: "redactions made in the live vault after the verified ledger position (ledger_seq; snapshot_at_us is approximate) are not included in this restore",
            reference_lineage_id: s.reference.lineage_id.clone(),
            backup_lineage_id: manifest.lineage_id.clone(),
            backup_relation: s.backup_relation,
            lineage_id: child.lineage_id.clone(),
            instance_id: child.instance_id.clone(),
            parent_lineage_id: s.reference.lineage_id.clone(),
            authority: "unchanged: the restored lineage is not the one in use until an owner adopts it",
            retired_operations: retired,
        }
    };
    let vault_id = meta_get(&conn, "vault_id")?.unwrap_or_default();
    let schema = migrate::current_version(&conn)?;
    drop(conn);
    opts.config.save_new(&paths.config())?;
    write_secret_file(&paths.owner_token(), &token)?;
    Ok((
        Restored {
            vault_id,
            schema_version: schema,
            owner_token: token,
            token_path: paths.owner_token(),
            paths: paths.clone(),
        },
        protection,
    ))
}

/// Drop and rebuild the derived index, so that no earlier term stays in its segments.
pub(crate) fn reindex(c: &Connection, cfg: SearchConfig) -> Result<u64, StoreError> {
    c.execute_batch("DROP TABLE IF EXISTS memory_fts")
        .map_err(db_err)?;
    create_fts(c, cfg.normalization)?;
    index_all(c, cfg)
}

/// The `/2` ledger file kept beside the vault: identifiers only, append-only.
pub fn purge_ledger_path(dir: &Path) -> PathBuf {
    crate::ledger::ledger_path(dir)
}

/// The legacy `/1` file: read for compatibility, never written.
pub fn legacy_purge_ledger_path(dir: &Path) -> PathBuf {
    crate::ledger::legacy_path(dir)
}

/// `ledger status`: read-only; what the ledger records, what it lacks, and the receipt.
pub fn ledger_status(dir: &Path) -> Result<crate::ledger::LedgerStatus, StoreError> {
    let paths = VaultPaths::new(dir);
    refuse_interrupted_restore(&paths)?;
    let c = open_reader(&paths.db(), Duration::from_secs(5))?;
    crate::ledger::status(&c, &paths)
}

/// `ledger upgrade`: import what only a legacy `/1` file knows and append what only the database
/// knows. Append-only and idempotent; nothing already recorded is changed.
pub fn ledger_upgrade(
    dir: &Path,
) -> Result<(crate::ledger::LedgerStatus, Option<&'static str>), StoreError> {
    let paths = VaultPaths::new(dir);
    refuse_interrupted_restore(&paths)?;
    let c = open_reader(&paths.db(), Duration::from_secs(5))?;
    let r = crate::ledger::refresh(&c, &paths)?;
    Ok((
        crate::ledger::status(&c, &paths)?,
        r.written.map(crate::ledger::Durability::as_str),
    ))
}

/// Brought up to the database by appending, so it can be repeated after any interruption.
pub(crate) fn write_purge_ledger(c: &Connection, paths: &VaultPaths) -> Result<(), StoreError> {
    let r = crate::ledger::refresh(c, paths)?;
    // audit: the rows whose completion the ledger now records. Best effort and repeated at every
    // start; a connection that cannot write simply leaves it for the next one.
    let now = now_us();
    for id in r.ledger.settled() {
        let _ = c.execute(
            "UPDATE redactions SET ledger_marked_at_us = ?2 WHERE id = ?1 AND state = 'applied' AND ledger_marked_at_us IS NULL",
            params![id, now],
        );
    }
    Ok(())
}

/// What follows a committed redaction, repeated at every start in case it was interrupted.
pub(crate) fn finish_redactions(
    c: &mut Connection,
    paths: &VaultPaths,
    cfg: SearchConfig,
) -> Result<(), StoreError> {
    let rows: bool = c
        .query_row("SELECT EXISTS(SELECT 1 FROM redactions)", [], |r| r.get(0))
        .map_err(db_err)?;
    if rows
        || crate::ledger::ledger_path(&paths.dir).is_file()
        || crate::ledger::legacy_path(&paths.dir).is_file()
    {
        // 1. an obligation the owner authorized (a `prepared` record) whose rows never committed
        //    is completed first: it is more redaction the owner confirmed, never less
        reconcile_prepared(c, paths, cfg)?;
        // 2. the ledger next: it must not depend on whether the log can be emptied now
        write_purge_ledger(c, paths)?;
        // 3. rows made before migration 14 have no confirmed derived-data cleanup
        complete_derived(c, cfg)?;
    }
    if rows {
        let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
    Ok(())
}

/// Start-up: complete every `prepared` obligation that has no row. An obligation that cannot be
/// applied here refuses the start with a named error: a vault with an unfulfilled, authorized
/// redaction is never opened quietly. The one exception is a RESTORED vault, whose ledger carries
/// obligations of workspaces the backup did not contain: those are kept, not applied.
fn reconcile_prepared(
    c: &mut Connection,
    paths: &VaultPaths,
    cfg: SearchConfig,
) -> Result<(), StoreError> {
    use crate::ledger;
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let ledger = {
        let _lock = ledger::lock(&paths.dir)?;
        ledger::read_file(&ledger::ledger_path(&paths.dir), &vault_id)?
    };
    let Some(ledger) = ledger else {
        return Ok(());
    };
    let restored = ledger
        .records
        .iter()
        .any(|r| matches!(r.body, ledger::Body::Restored(_) | ledger::Body::Adopted(_)));
    // Every obligation without a row, not only the unsettled ones: a SETTLED one (its completion
    // recorded in the ledger) without a row means the database was rolled back or replaced while
    // the ledger stayed current. It is applied again (more redaction the owner confirmed, never
    // less), and consent is revoked: a rolled-back registry could hold a revoked generation.
    let settled = ledger.settled();
    let mut pending: Vec<_> = ledger.obligations()?.into_values().collect();
    pending.sort_by(|a, b| (a.at_us, &a.id).cmp(&(b.at_us, &b.id)));
    let mut rolled_back = false;
    for red in pending {
        let has_row: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM redactions WHERE id = ?1)",
                [&red.id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if has_row {
            continue; // the next refresh appends its `finalized` record
        }
        let ws_known: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id = ?1)",
                [&red.workspace_id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if !ws_known {
            if restored {
                continue;
            }
            return Err(StoreError::Blocked {
                code: "LEDGER_UNRECONCILED",
                message: format!(
                    "the purge ledger holds an authorized redaction ({}) for a workspace this vault does not have; the vault is not opened. Do not delete the ledger: restore the matching backup or contact the maintainer",
                    red.id
                ),
                items: vec![red.id.clone()],
            });
        }
        let owner: String = c
            .query_row(
                "SELECT id FROM principals WHERE is_admin = 1 ORDER BY (name = 'owner') DESC, created_at_us LIMIT 1",
                [],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let tx = c.transaction().map_err(db_err)?;
        crate::redact::complete_prepared(
            &tx,
            &red.workspace_id,
            &red,
            "",
            &owner,
            cfg,
            &crate::write::Faults::default(),
        )?;
        if settled.contains(&red.id) && !rolled_back {
            crate::operations::revoke_all(&tx, now_us())?;
            rolled_back = true;
        }
        tx.commit().map_err(db_err)?;
    }
    Ok(())
}

/// Rows made before migration 14: run the (idempotent) derived-data deletion for what they
/// redacted and record it. New rows record it in their own transaction.
fn complete_derived(c: &mut Connection, cfg: SearchConfig) -> Result<(), StoreError> {
    let old: Vec<(String, String, String)> = c
        .prepare(
            "SELECT id, workspace_id, spec_json FROM redactions WHERE state = 'applied' AND derived_cleaned_at_us IS NULL",
        )
        .map_err(db_err)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    if old.is_empty() {
        return Ok(());
    }
    let tx = c.transaction().map_err(db_err)?;
    let mut any_memories = false;
    for (_, ws, spec_json) in &old {
        let spec: memory_core::inbox::RedactionSpec = serde_json::from_str(spec_json)
            .map_err(|e| StoreError::Internal(format!("redaction spec: {e}")))?;
        if !spec.memories.is_empty() {
            crate::index::purge_memories(&tx, ws, &spec.memories)?;
            any_memories = true;
        }
    }
    if any_memories {
        reindex(&tx, cfg)?;
    }
    let now = now_us();
    for (id, _, _) in &old {
        tx.execute(
            "UPDATE redactions SET derived_cleaned_at_us = ?2 WHERE id = ?1",
            params![id, now],
        )
        .map_err(db_err)?;
    }
    tx.commit().map_err(db_err)?;
    Ok(())
}

/// Offline maintenance after redaction: empty the log, rebuild the index and the database file.
/// Not forensic erasure: the file system and the storage device may keep old blocks.
pub fn compact(paths: &VaultPaths, cfg: SearchConfig) -> Result<(), StoreError> {
    let _lock = acquire_daemon_lock(paths)?;
    let mut conn = Connection::open_with_flags(paths.db(), OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(db_err)?;
    apply_pragmas(&conn, Duration::from_secs(5), false)?;
    upgrade_schema(paths, &mut conn, migrate::MIGRATIONS)?;
    let tx = conn.transaction().map_err(db_err)?;
    reindex(&tx, cfg)?;
    tx.commit().map_err(db_err)?;
    conn.execute_batch("VACUUM").map_err(db_err)?;
    let busy: i64 = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(db_err)?;
    if busy != 0 {
        return Err(StoreError::Internal(
            "another connection kept the write-ahead log: close it and run again".into(),
        ));
    }
    write_purge_ledger(&conn, paths)
}

pub struct ManagedBackup {
    pub name: String,
    pub created_at_us: i64,
    /// Made before the latest redaction: it may still hold redacted text.
    pub predates_redaction: bool,
}

/// Backups in the vault's own `backups` directory. Copies elsewhere are not known.
pub fn managed_backups(paths: &VaultPaths) -> Result<Vec<ManagedBackup>, StoreError> {
    let c = open_reader(&paths.db(), Duration::from_secs(5))?;
    let latest: Option<i64> = c
        .query_row("SELECT MAX(at_us) FROM redactions", [], |r| r.get(0))
        .map_err(db_err)?;
    let mut out = Vec::new();
    for path in std::fs::read_dir(paths.backups())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
    {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(".manifest.json") {
            continue;
        }
        let created = std::fs::read(manifest_path(&path))
            .ok()
            .and_then(|b| serde_json::from_slice::<BackupManifest>(&b).ok())
            .map_or(0, |m| m.created_at_us);
        out.push(ManagedBackup {
            name: name.to_string(),
            created_at_us: created,
            // an unreadable manifest counts as old
            predates_redaction: latest.is_some_and(|at| created <= at),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Delete one managed backup and its manifest. Only a plain file name inside `backups`.
pub fn delete_managed_backup(paths: &VaultPaths, name: &str) -> Result<(), StoreError> {
    if !managed_backups(paths)?.iter().any(|b| b.name == name) {
        return Err(StoreError::NotFound);
    }
    let path = paths.backups().join(name);
    let io = |e: std::io::Error| StoreError::Internal(e.to_string());
    std::fs::remove_file(&path).map_err(io)?;
    match std::fs::remove_file(manifest_path(&path)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
        _ => Ok(()),
    }
}

fn index_all(c: &Connection, cfg: SearchConfig) -> Result<u64, StoreError> {
    let rows: Vec<(i64, String, String, String)> = c
        .prepare("SELECT rid, workspace_id, title, content FROM current_state WHERE status = 'active' ORDER BY rid")
        .map_err(db_err)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    for (rid, ws, title, content) in &rows {
        c.execute(
            "INSERT INTO memory_fts(rowid, scope, title, body) VALUES (?1,?2,?3,?4)",
            params![
                rid,
                scope_token(ws),
                normalize(title, cfg.normalization),
                normalize(content, cfg.normalization)
            ],
        )
        .map_err(db_err)?;
        crate::rank::record_length(c, *rid)?;
    }
    // repair labels from the ledger, which is authoritative
    c.execute(
        &format!("UPDATE current_state SET privacy = {LEDGER_PRIVACY}"),
        [],
    )
    .map_err(db_err)?;
    Ok(rows.len() as u64)
}

/// Rebuild the derived FTS index from the current-state projection (after changing the search
/// normalisation). Needs exclusive ownership: fails while a daemon runs.
pub fn rebuild_index(paths: &VaultPaths, cfg: SearchConfig) -> Result<u64, StoreError> {
    let _lock = acquire_daemon_lock(paths)?;
    let mut conn = Connection::open_with_flags(paths.db(), OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(db_err)?;
    apply_pragmas(&conn, Duration::from_secs(5), false)?;
    upgrade_schema(paths, &mut conn, migrate::MIGRATIONS)?;
    let tx = conn.transaction().map_err(db_err)?;
    tx.execute_batch("DROP TABLE IF EXISTS memory_fts")
        .map_err(db_err)?;
    create_fts(&tx, cfg.normalization)?;
    let n = index_all(&tx, cfg)?;
    tx.commit().map_err(db_err)?;
    Ok(n)
}

// ------------------------------------------------------------------------------ diagnostics

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
}

fn check(name: &str, status: CheckStatus, detail: impl Into<String>) -> Check {
    Check {
        name: name.into(),
        status,
        detail: detail.into(),
    }
}

/// Offline diagnosis through read-only access: safe while a daemon runs. Never prints secrets or memory content.
pub fn diagnose(dir: &Path) -> Vec<Check> {
    use CheckStatus::{Fail, Pass, Warn};
    let paths = VaultPaths::new(dir);
    let mut out = Vec::new();
    out.push(check(
        "data directory",
        if dir.is_dir() { Pass } else { Fail },
        dir.display().to_string(),
    ));
    match check_location(dir, false, false) {
        Ok(()) => out.push(check(
            "location",
            Pass,
            "not in a synchronised folder or a source repository (heuristic)",
        )),
        Err(e) => out.push(check("location", Warn, e.to_string())),
    }
    if !paths.db().exists() {
        out.push(check(
            "vault database",
            Fail,
            "vault.db not found: run `kaiwen-memory init`",
        ));
        return out;
    }
    let cfg = match VaultConfig::load(&paths.config()) {
        Ok(c) => {
            out.push(check(
                "configuration",
                Pass,
                format!(
                    "search normalization {:?}, prefix_len {}",
                    c.search.normalization, c.search.prefix_len
                ),
            ));
            Some(c)
        }
        Err(e) => {
            out.push(check("configuration", Fail, e.to_string()));
            None
        }
    };
    let conn = match open_reader(&paths.db(), Duration::from_secs(2)) {
        Ok(c) => c,
        Err(e) => {
            out.push(check("vault database", Fail, e.to_string()));
            return out;
        }
    };
    out.push(check(
        "vault database",
        Pass,
        format!(
            "{} bytes",
            std::fs::metadata(paths.db()).map_or(0, |m| m.len())
        ),
    ));
    match migrate::current_version(&conn) {
        Ok(v) if v == migrate::latest() => {
            out.push(check("schema version", Pass, format!("{v} (latest)")))
        }
        Ok(v) if v < migrate::latest() => out.push(check(
            "schema version",
            Warn,
            format!(
                "{v}; latest is {}: migrations apply when the daemon starts",
                migrate::latest()
            ),
        )),
        Ok(v) => out.push(check(
            "schema version",
            Fail,
            format!("{v} is newer than this build ({})", migrate::latest()),
        )),
        Err(e) => out.push(check("schema version", Fail, e.to_string())),
    }
    let integrity: Result<String, _> = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0));
    out.push(match integrity {
        Ok(s) if s == "ok" => check("integrity_check", Pass, "ok"),
        Ok(s) => check("integrity_check", Fail, s),
        Err(e) => check("integrity_check", Fail, e.to_string()),
    });
    let fk = conn
        .prepare("PRAGMA foreign_key_check")
        .and_then(|mut s| s.query_map([], |_| Ok(())).map(|r| r.count()));
    out.push(match fk {
        Ok(0) => check("foreign_key_check", Pass, "no violations"),
        Ok(n) => check("foreign_key_check", Fail, format!("{n} violations")),
        Err(e) => check("foreign_key_check", Fail, e.to_string()),
    });
    let mode: Result<String, _> = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0));
    out.push(match mode {
        Ok(m) if m.eq_ignore_ascii_case("wal") => check(
            "journal_mode",
            Pass,
            "wal (synchronous=FULL is enforced by the writer at open)",
        ),
        Ok(m) => check("journal_mode", Fail, format!("{m}, expected wal")),
        Err(e) => check("journal_mode", Fail, e.to_string()),
    });
    let counts: Result<(i64, i64), _> = conn.query_row("SELECT (SELECT COUNT(*) FROM current_state WHERE status = 'active'), (SELECT COUNT(*) FROM memory_fts)", [], |r| Ok((r.get(0)?, r.get(1)?)));
    out.push(match counts {
        Ok((a, f)) if a == f => check(
            "search index",
            Pass,
            format!("{f} indexed = {a} active memories"),
        ),
        Ok((a, f)) => check(
            "search index",
            Fail,
            format!("{f} indexed but {a} active memories: run `kaiwen-memory reindex`"),
        ),
        Err(e) => check("search index", Fail, e.to_string()),
    });
    if migrate::current_version(&conn).is_ok_and(|v| v >= 9) {
        out.push(match ranking_metadata_mismatches(&conn) {
            Ok(0) => check("ranking metadata", Pass, "labels and lengths agree"),
            Ok(n) => check(
                "ranking metadata",
                Fail,
                format!("{n} records disagree: run `kaiwen-memory reindex`"),
            ),
            Err(e) => check("ranking metadata", Fail, e.to_string()),
        });
    }
    if migrate::current_version(&conn).is_ok_and(|v| v >= 10) {
        out.push(match crate::index::health(&conn) {
            Ok((0, 0)) => check("embedding index", Pass, "no stale vectors, no dead jobs"),
            Ok((stale, dead)) => check(
                "embedding index",
                Warn,
                format!("{stale} stale vectors, {dead} dead jobs: derived data, `index reconcile` repairs it"),
            ),
            Err(e) => check("embedding index", Fail, e.to_string()),
        });
    }
    if let (Some(cfg), Ok(Some(norm))) = (&cfg, meta_get(&conn, "fts_normalization")) {
        out.push(if cfg.search.normalization == norm { check("search normalization", Pass, norm) } else { check("search normalization", Fail, format!("index built with {norm:?}, configuration says {:?}: run `kaiwen-memory reindex`", cfg.search.normalization)) });
    }
    out.push(if paths.owner_token().is_file() {
        check(
            "owner credential",
            Pass,
            "credentials/owner.token present (contents not shown)",
        )
    } else {
        check(
            "owner credential",
            Warn,
            "credentials/owner.token missing: the CLI cannot authenticate",
        )
    });
    if paths.credentials().is_dir() {
        let a = crate::acl::check(&paths.credentials());
        let t = if paths.owner_token().is_file() {
            Some(crate::acl::check(&paths.owner_token()))
        } else {
            None
        };
        let ok = a.restricted && t.as_ref().is_none_or(|t| t.restricted);
        out.push(check(
            "credential permissions",
            if ok { Pass } else { Warn },
            format!(
                "directory: {}; token file: {}. This limits access to other OS accounts only: a process running as your own user can always read the token",
                a.detail,
                t.map_or("absent".to_string(), |t| t.detail)
            ),
        ));
    }
    out.push(if lock_is_held(&paths) {
        check(
            "daemon ownership",
            Pass,
            "the vault is currently owned by a running process",
        )
    } else {
        check(
            "daemon ownership",
            Pass,
            "no process owns the vault (daemon stopped)",
        )
    });
    out
}

pub fn random_runtime_nonce() -> String {
    random_hex(8)
}

pub fn digest_of(s: &str) -> String {
    sha256_hex(s.as_bytes())
}

// ------------------------------------------------------------------------------ safe schema upgrade

/// Every table whose rows a backup must preserve. Tables that do not exist yet (older schema
/// versions) are skipped.
const COUNTED_TABLES: [&str; 23] = [
    "principals",
    "workspaces",
    "grants",
    "projects",
    "commits",
    "memories",
    "memory_revisions",
    "commit_changes",
    "current_state",
    "operations",
    "evidence",
    "relations",
    "validity_marks",
    "commit_events",
    "tags",
    "events",
    "capture_cursors",
    "sessions",
    "checkpoints",
    "sharing_policy",
    "context_receipts",
    "branches",
    "branch_grants",
];

fn table_counts(conn: &Connection) -> Result<Vec<(String, i64)>, StoreError> {
    let mut out = Vec::new();
    for t in COUNTED_TABLES {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                [t],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if exists {
            let n = conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .map_err(db_err)?;
            out.push((t.to_string(), n));
        }
    }
    Ok(out)
}

/// Check that a backup is complete and consistent with the vault it was taken from: manifest
/// checksum and size, SQLite `integrity_check`, schema version and the row count of every
/// important table.
pub fn verify_backup(
    backup: &Path,
    expected_version: u32,
    expected_counts: &[(String, i64)],
) -> Result<(), StoreError> {
    let manifest: BackupManifest = serde_json::from_str(
        &std::fs::read_to_string(manifest_path(backup))
            .map_err(|e| StoreError::Invalid(format!("backup manifest unreadable: {e}")))?,
    )
    .map_err(|e| StoreError::Invalid(format!("backup manifest invalid: {e}")))?;
    if file_sha256(backup)? != manifest.sha256 {
        return Err(StoreError::Invalid("backup checksum mismatch".into()));
    }
    let c =
        Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(db_err)?;
    let integrity: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(db_err)?;
    if integrity != "ok" {
        return Err(StoreError::Invalid(format!(
            "backup integrity_check: {integrity}"
        )));
    }
    let v = migrate::current_version(&c)?;
    if v != expected_version {
        return Err(StoreError::Invalid(format!(
            "backup has schema version {v}, expected {expected_version}"
        )));
    }
    let counts = table_counts(&c)?;
    if counts != expected_counts {
        return Err(StoreError::Invalid(
            "backup row counts differ from the vault".into(),
        ));
    }
    Ok(())
}

/// Bring a vault to the latest schema. For an EXISTING vault (schema version > 0) with pending
/// migrations this first takes a verified backup into `<dir>/backups/` and refuses to migrate if
/// the backup cannot be created or verified. All pending migrations then run in one transaction,
/// so a failure leaves the vault exactly as it was; the error names the backup.
pub fn upgrade_schema(
    paths: &VaultPaths,
    conn: &mut Connection,
    migs: &[migrate::Migration],
) -> Result<u32, StoreError> {
    let from = migrate::current_version(conn)?;
    let todo = migrate::pending(conn, migs)?;
    let Some(&to) = todo.last() else {
        return Ok(from);
    };
    if from == 0 {
        return migrate::apply_with(conn, migs);
    }
    let dest = paths.backups().join(format!(
        "pre-migration-v{from}-to-v{to}-{}.kwbackup",
        now_us()
    ));
    std::fs::create_dir_all(paths.backups()).map_err(|e| {
        StoreError::Invalid(format!(
            "refusing to migrate: cannot create the backup directory: {e}; the vault is unchanged"
        ))
    })?;
    let before = table_counts(conn)?;
    let cleanup = |d: &Path| {
        let _ = std::fs::remove_file(d);
        let _ = std::fs::remove_file(manifest_path(d));
    };
    if let Err(e) = copy_database(&paths.db(), &dest, Duration::from_secs(5), false) {
        cleanup(&dest);
        return Err(StoreError::Invalid(format!(
            "refusing to migrate: the pre-migration backup could not be created ({e}); the vault is unchanged"
        )));
    }
    if let Err(e) = verify_backup(&dest, from, &before) {
        cleanup(&dest);
        return Err(StoreError::Invalid(format!(
            "refusing to migrate: the pre-migration backup failed verification ({e}); the vault is unchanged"
        )));
    }
    migrate::apply_with(conn, migs).map_err(|e| {
        StoreError::Internal(format!(
            "{e}. The upgrade was rolled back: the vault is unchanged at schema version {from}. A verified backup is at {}; restore it with `kaiwen-memory restore <backup> --to <new dir>`",
            dest.display()
        ))
    })
}

/// Offline recovery: issue a NEW owner token (the old one stops working) and write it to the
/// owner token file. Needs exclusive ownership of the vault, i.e. no daemon may be running; this
/// is the way back in after the owner token was lost or rotated away.
pub fn reset_owner_token(paths: &VaultPaths) -> Result<PathBuf, StoreError> {
    let _lock = acquire_daemon_lock(paths)?;
    let conn = Connection::open_with_flags(paths.db(), OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(db_err)?;
    apply_pragmas(&conn, Duration::from_secs(5), false)?;
    let token = new_token();
    let n = conn
        .execute(
            "UPDATE principals SET token_sha256 = ?1, token_rotated_at_us = ?2, disabled_at_us = NULL WHERE name = 'owner' AND is_admin = 1",
            params![token_hash(&token), now_us()],
        )
        .map_err(db_err)?;
    if n != 1 {
        return Err(StoreError::NotFound);
    }
    let path = paths.owner_token();
    if path.exists() {
        replace_secret(&path, &token)?;
    } else {
        write_new_secret(&path, &token)?;
    }
    Ok(path)
}

#[cfg(test)]
mod reservation_tests {
    use super::*;

    /// A failed restore whose cleanup cannot remove everything must keep the marker: a directory
    /// that still holds a database must never look like a vault.
    #[test]
    fn cleanup_that_cannot_finish_keeps_the_marker() {
        let root = tempfile::TempDir::new().unwrap();
        let target = root.path().join("t");
        let r = Reservation::new(&target).unwrap();
        std::fs::write(target.join("vault.db"), b"x").unwrap();
        // an entry that cannot be removed
        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt;
            OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(target.join("vault.db"))
                .unwrap()
        };
        #[cfg(unix)]
        let guard = {
            use std::os::unix::fs::PermissionsExt;
            let sub = target.join("sub");
            std::fs::create_dir(&sub).unwrap();
            std::fs::write(sub.join("f"), b"x").unwrap();
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o500)).unwrap();
            sub
        };
        drop(r);
        assert!(
            target.join(RESTORE_MARKER).exists(),
            "an incomplete cleanup leaves the marker"
        );
        assert!(refuse_interrupted_restore(&VaultPaths::new(&target)).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&guard, std::fs::Permissions::from_mode(0o700));
        }
    }

    #[test]
    fn a_complete_cleanup_removes_everything_including_a_directory_it_created() {
        let root = tempfile::TempDir::new().unwrap();
        let target = root.path().join("t");
        let r = Reservation::new(&target).unwrap();
        std::fs::write(target.join("vault.db"), b"x").unwrap();
        std::fs::create_dir(target.join("credentials")).unwrap();
        drop(r);
        assert!(!target.exists());
    }
}
