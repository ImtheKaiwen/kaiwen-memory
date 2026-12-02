//! Protection of credential files and directories.
//!
//! What this is: on Windows the credentials directory and token files get an explicit ACL that
//! removes inherited entries and allows only the current user (plus SYSTEM and Administrators,
//! which can always take ownership anyway). On Unix: mode 0700 / 0600.
//!
//! What this is NOT: isolation from another process running as the SAME user. Such a process can
//! read the file regardless of its ACL. The ACL protects against other OS accounts and against
//! accidental exposure (a shared folder, a permissive parent directory).
//!
//! Implementation note: the Windows path shells out to the system `icacls.exe` by absolute path
//! (no PATH lookup) with arguments built from the process environment. That keeps this crate free
//! of `unsafe` and of a Windows API dependency; the cost is a process spawn on init/doctor.

use memory_core::StoreError;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclStatus {
    pub restricted: bool,
    pub detail: String,
}

#[cfg(unix)]
pub fn protect(path: &Path, is_dir: bool) -> Result<(), StoreError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if is_dir { 0o700 } else { 0o600 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| StoreError::Internal(format!("cannot restrict {}: {e}", path.display())))
}

#[cfg(unix)]
pub fn check(path: &Path) -> AclStatus {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(m) => {
            let mode = m.permissions().mode() & 0o777;
            AclStatus {
                restricted: mode & 0o077 == 0,
                detail: format!("mode {mode:o}"),
            }
        }
        Err(e) => AclStatus {
            restricted: false,
            detail: format!("cannot inspect: {e}"),
        },
    }
}

#[cfg(windows)]
fn icacls() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32").join("icacls.exe")
}

#[cfg(windows)]
fn current_user() -> Result<String, StoreError> {
    let user = std::env::var("USERNAME")
        .map_err(|_| StoreError::Internal("USERNAME is not set".into()))?;
    if user.is_empty()
        || user
            .chars()
            .any(|c| matches!(c, '"' | ':' | '(' | ')' | '/' | '\\' | '*' | '?'))
    {
        return Err(StoreError::Internal("unusable user name".into()));
    }
    // DOMAIN\user when a domain (or the computer name) is known, otherwise just the user
    Ok(match std::env::var("USERDOMAIN") {
        Ok(d)
            if !d.is_empty()
                && !d
                    .chars()
                    .any(|c| matches!(c, '"' | ':' | '(' | ')' | '/' | '\\')) =>
        {
            format!("{d}\\{user}")
        }
        _ => user,
    })
}

#[cfg(windows)]
pub fn protect(path: &Path, is_dir: bool) -> Result<(), StoreError> {
    let user = current_user()?;
    let grant = if is_dir {
        format!("{user}:(OI)(CI)F")
    } else {
        format!("{user}:F")
    };
    let out = std::process::Command::new(icacls())
        .arg(path)
        .args(["/inheritance:r", "/grant:r"])
        .arg(&grant)
        .output()
        .map_err(|e| StoreError::Internal(format!("cannot run icacls: {e}")))?;
    if !out.status.success() {
        return Err(StoreError::Internal(format!(
            "icacls could not restrict {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
        )));
    }
    Ok(())
}

/// Parse `icacls <path>` output into the list of principals with access.
#[cfg(windows)]
fn principals(output: &str, path: &Path) -> Vec<String> {
    let p = path.display().to_string();
    output
        .lines()
        .filter(|l| !l.starts_with("Successfully processed"))
        .filter_map(|l| {
            let l = l.strip_prefix(&p).unwrap_or(l).trim();
            let (name, rest) = l.rsplit_once(":(")?;
            let _ = rest;
            Some(name.trim().to_string())
        })
        .filter(|n| !n.is_empty())
        .collect()
}

#[cfg(windows)]
pub fn check(path: &Path) -> AclStatus {
    let out = match std::process::Command::new(icacls()).arg(path).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => {
            return AclStatus {
                restricted: false,
                detail: "icacls could not read the ACL".into(),
            };
        }
    };
    let inherited = out.contains("(I)");
    let who = principals(&out, path);
    let me = current_user().unwrap_or_default().to_lowercase();
    let allowed = |n: &str| {
        let n = n.to_lowercase();
        n == me
            || n.ends_with(&format!("\\{}", me.rsplit('\\').next().unwrap_or("")))
            || n == "nt authority\\system"
            || n == "builtin\\administrators"
    };
    let extra: Vec<&String> = who.iter().filter(|n| !allowed(n)).collect();
    AclStatus {
        restricted: !inherited && extra.is_empty() && !who.is_empty(),
        detail: if extra.is_empty() && !inherited {
            format!("access limited to: {}", who.join(", "))
        } else {
            format!(
                "too broad (inherited entries: {inherited}; other principals: {})",
                extra
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        },
    }
}

#[cfg(not(any(unix, windows)))]
pub fn protect(_path: &Path, _is_dir: bool) -> Result<(), StoreError> {
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub fn check(_path: &Path) -> AclStatus {
    AclStatus {
        restricted: false,
        detail: "not checked on this platform".into(),
    }
}
