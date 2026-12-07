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
pub fn acquire_daemon_lock(paths: &VaultPaths) -> Result<File, StoreError> {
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
/// manifest. Never overwrites. Safe while the daemon runs.
pub fn backup_database(src: &Path, dest: &Path, busy: Duration) -> Result<BackupInfo, StoreError> {
    use rusqlite::backup::{Backup, StepResult};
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
    let (sha, bytes) = (
        file_sha256(dest)?,
        std::fs::metadata(dest).map_or(0, |m| m.len()),
    );
    let manifest = BackupManifest {
        format: "kaiwen-backup/1".into(),
        vault_id,
        schema_version: schema,
        created_at_us: now_us(),
        sha256: sha.clone(),
        bytes,
        search_normalization: norm,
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

/// Restore a backup into a NEW (empty or missing) directory. An existing vault is never
/// overwritten. Credentials are not part of a backup: every token is invalidated and a fresh
/// owner token is issued.
pub fn restore_vault(
    backup: &Path,
    target: &Path,
    opts: &InitOptions,
) -> Result<Restored, StoreError> {
    restore_with_ledger(backup, target, opts, None)
}

/// Like `restore_vault`, applying every redaction of `ledger` that the backup predates, before the
/// restored vault can be opened. A backup alone cannot know what was redacted after it was made.
pub fn restore_with_ledger(
    backup: &Path,
    target: &Path,
    opts: &InitOptions,
    ledger: Option<&Path>,
) -> Result<Restored, StoreError> {
    check_location(target, opts.allow_synced_dir, opts.allow_in_repository)?;
    let paths = VaultPaths::new(target);
    if paths.db().exists()
        || paths.config().exists()
        || paths.lock().exists()
        || paths.runtime().exists()
    {
        return Err(StoreError::AlreadyExists("the target already contains a vault: restore only into a new directory (an existing vault is never overwritten)".into()));
    }
    if target.exists()
        && std::fs::read_dir(target)
            .map_err(|e| StoreError::Internal(e.to_string()))?
            .next()
            .is_some()
    {
        return Err(StoreError::AlreadyExists(
            "the target directory is not empty".into(),
        ));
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
    }
    // read and checked before anything is created
    let ledger = ledger
        .map(|p| read_ledger(p, &manifest.vault_id))
        .transpose()?;
    if let Some(l) = &ledger {
        let c = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(db_err)?;
        require_recorded(&c, l, "than the backup")?;
    }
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
    {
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
        // before the redactions are replayed, which rebuild it themselves
        reindex(&tx, search)?;
        for e in ledger.iter().flat_map(|l| &l.entries) {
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
        }
        // derived data of another database lineage must never match this one: new epochs, and the
        // generations move on (segments are not part of a backup; a copied one is refused)
        tx.execute(
            "UPDATE vector_generations SET epoch = lower(hex(randomblob(16))), generation = generation + 1",
            [],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }
    crate::segment::wipe_derived_dir(&paths.dir)?;
    if ledger.is_some() {
        write_purge_ledger(&conn, &paths)?;
    }
    let vault_id = meta_get(&conn, "vault_id")?.unwrap_or_default();
    let schema = migrate::current_version(&conn)?;
    drop(conn);
    opts.config.save_new(&paths.config())?;
    write_secret_file(&paths.owner_token(), &token)?;
    Ok(Restored {
        vault_id,
        schema_version: schema,
        owner_token: token,
        token_path: paths.owner_token(),
        paths,
    })
}

fn redaction_ids(c: &Connection) -> Result<Vec<String>, StoreError> {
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
    c.prepare("SELECT id FROM redactions")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(db_err)
}

/// A ledger that lacks a redaction already recorded in `c` is out of date.
fn require_recorded(c: &Connection, ledger: &Ledger, than: &str) -> Result<(), StoreError> {
    let known: std::collections::HashSet<&str> =
        ledger.entries.iter().map(|e| e.id.as_str()).collect();
    if redaction_ids(c)?
        .iter()
        .any(|id| !known.contains(id.as_str()))
    {
        return Err(StoreError::Invalid(format!(
            "this purge ledger is older {than}: use the newest copy"
        )));
    }
    Ok(())
}

/// Which ledger a restore of `backup` must apply. `current` is the vault the owner is working
/// with, `explicit` a file they named. `Ok(None)` only when the backup's own vault records no
/// redaction; anything that cannot be established is an error, never silently unprotected.
pub fn ledger_for_restore(
    backup: &Path,
    current: &Path,
    explicit: Option<&Path>,
) -> Result<Option<PathBuf>, StoreError> {
    let manifest: BackupManifest = std::fs::read_to_string(manifest_path(backup))
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        .map_err(|e| StoreError::Invalid(format!("backup manifest unreadable: {e}")))?;
    let paths = VaultPaths::new(current);
    let same = if paths.db().is_file() {
        let c = open_reader(&paths.db(), Duration::from_secs(5))?;
        (meta_get(&c, "vault_id")?.as_deref() == Some(manifest.vault_id.as_str())).then_some(c)
    } else {
        None
    };
    if let Some(file) = explicit {
        let ledger = read_ledger(file, &manifest.vault_id)?;
        if let Some(c) = &same {
            require_recorded(c, &ledger, "than the current vault")?;
        }
        return Ok(Some(file.to_path_buf()));
    }
    let Some(c) = same else {
        return Err(StoreError::Invalid(
            "the vault that made this backup is not available to check: give --purge-ledger <file>, or --no-purge-ledger to restore without protection".into(),
        ));
    };
    // brought up to date from the database before it is used
    if !redaction_ids(&c)?.is_empty() {
        write_purge_ledger(&c, &paths)?;
    }
    Ok(Some(purge_ledger_path(current)).filter(|f| f.exists()))
}

/// Drop and rebuild the derived index, so that no earlier term stays in its segments.
pub(crate) fn reindex(c: &Connection, cfg: SearchConfig) -> Result<u64, StoreError> {
    c.execute_batch("DROP TABLE IF EXISTS memory_fts")
        .map_err(db_err)?;
    create_fts(c, cfg.normalization)?;
    index_all(c, cfg)
}

const LEDGER_FORMAT: &str = "kaiwen-purge-ledger/1";

#[derive(serde::Serialize, serde::Deserialize)]
struct Ledger {
    format: String,
    vault_id: String,
    entries: Vec<LedgerEntry>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct LedgerEntry {
    id: String,
    workspace_id: String,
    by: String,
    at_us: i64,
    spec: memory_core::inbox::RedactionSpec,
}

/// The file kept beside the vault: identifiers only.
pub fn purge_ledger_path(dir: &Path) -> PathBuf {
    dir.join("purge-ledger.json")
}

fn read_ledger(path: &Path, vault_id: &str) -> Result<Ledger, StoreError> {
    let bad = |m: String| {
        StoreError::Invalid(format!(
            "purge ledger {}: {m}. Do not delete it: it may be the only record of a redaction",
            path.display()
        ))
    };
    let ledger: Ledger =
        serde_json::from_slice(&std::fs::read(path).map_err(|e| bad(e.to_string()))?)
            .map_err(|e| bad(e.to_string()))?;
    if ledger.format != LEDGER_FORMAT || ledger.vault_id != vault_id {
        return Err(bad("it belongs to another vault or format".into()));
    }
    Ok(ledger)
}

/// Rewritten whole from the database, so it can be repeated after any interruption. Entries only
/// the existing file knows (a vault restored without it) are kept.
pub(crate) fn write_purge_ledger(c: &Connection, paths: &VaultPaths) -> Result<(), StoreError> {
    let io =
        |e: std::io::Error| StoreError::Internal(format!("cannot write the purge ledger: {e}"));
    // one writer at a time, across threads and processes, held from before the database is read:
    // otherwise an older snapshot could replace a newer one
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.dir.join("purge-ledger.lock"))
        .map_err(io)?;
    lock.lock().map_err(io)?;
    // left by an interrupted writer: identifiers only
    for entry in std::fs::read_dir(&paths.dir).map_err(io)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("purge-ledger") && name.ends_with(".tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let vault_id = meta_get(c, "vault_id")?.unwrap_or_default();
    let mut entries: Vec<LedgerEntry> = c
        .prepare("SELECT id, workspace_id, redacted_by, at_us, spec_json FROM redactions ORDER BY at_us, id")
        .map_err(db_err)?
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, String>(4)?))
        })
        .map_err(db_err)?
        .map(|row| {
            let (id, workspace_id, by, at_us, spec) = row.map_err(db_err)?;
            let spec = serde_json::from_str(&spec)
                .map_err(|e| StoreError::Internal(format!("corrupt ledger entry: {e}")))?;
            Ok(LedgerEntry { id, workspace_id, by, at_us, spec })
        })
        .collect::<Result<_, StoreError>>()?;
    let path = purge_ledger_path(&paths.dir);
    if path.exists() {
        let old = read_ledger(&path, &vault_id)?;
        let known: std::collections::HashSet<String> =
            entries.iter().map(|e| e.id.clone()).collect();
        entries.extend(old.entries.into_iter().filter(|e| !known.contains(&e.id)));
    } else if entries.is_empty() {
        return Ok(());
    }
    let text = serde_json::to_string(&Ledger {
        format: LEDGER_FORMAT.into(),
        vault_id,
        entries,
    })
    .map_err(|e| StoreError::Internal(e.to_string()))?;
    let tmp = paths.dir.join(format!("purge-ledger.{}.tmp", new_id("w")));
    std::fs::File::create(&tmp)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(text.as_bytes())?;
            f.sync_all()
        })
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(io)
}

/// What follows a committed redaction, repeated at every start in case it was interrupted.
pub(crate) fn finish_redactions(c: &Connection, paths: &VaultPaths) -> Result<(), StoreError> {
    let any: bool = c
        .query_row("SELECT EXISTS(SELECT 1 FROM redactions)", [], |r| r.get(0))
        .map_err(db_err)?;
    if any {
        // the ledger first: it must not depend on whether the log can be emptied now
        write_purge_ledger(c, paths)?;
        let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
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
const COUNTED_TABLES: [&str; 21] = [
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
    if let Err(e) = backup_database(&paths.db(), &dest, Duration::from_secs(5)) {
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
