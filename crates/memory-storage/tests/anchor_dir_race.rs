//! The creation of a vault's anchor directory (`<anchor root>/<vault_id>`): it is never visible at
//! its name before it is private, concurrent creators converge on one verified directory, an
//! existing directory (valid or not) is never replaced, repaired or removed, and an interruption
//! never leaves a partly initialized canonical directory. Synthetic vault identifiers only; the
//! anchor root is the test root (`KAIWEN_ANCHOR_DIR`, `.cargo/config.toml`).
//!
//! Regression for CI run 49362791924 (Windows, `m5f_dacc5_legacy`): a directory created with
//! inherited permissions and restricted only afterwards was seen in between by a concurrent opener
//! of the same vault and refused (`ANCHOR_LOCATION_UNSAFE`). Interleavings are produced by test
//! seams (a hook before publication, named fault points), not by timing.

use memory_core::StoreError;
use memory_storage::acl;
use memory_storage::anchor::{
    AnchorFault, DIR_MARKER, default_root, ensure_anchor_dir, inject_anchor_fault,
    inject_before_dir_publish,
};
use memory_storage::{InitOptions, init_vault};
use std::path::{Path, PathBuf};

fn fresh_id() -> String {
    memory_core::ids::new_id("vault_race")
}

fn root() -> PathBuf {
    let r = default_root().unwrap();
    std::fs::create_dir_all(&r).unwrap();
    r
}

/// Unpublished temporary siblings of this vault's directory.
fn temporaries(root: &Path, vault_id: &str) -> Vec<PathBuf> {
    std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!(".{vault_id}."))
        })
        .map(|e| e.path())
        .collect()
}

fn code(e: &StoreError) -> &'static str {
    match e {
        StoreError::Blocked { code, .. } => code,
        _ => "",
    }
}

/// Make an existing directory readable and writable by others (Unix: mode bits; Windows: an
/// explicit entry for Everyone, S-1-1-0).
fn open_to_everyone(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    }
    #[cfg(windows)]
    {
        let sys = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let out = std::process::Command::new(Path::new(&sys).join("System32").join("icacls.exe"))
            .arg(dir)
            .args(["/grant", "*S-1-1-0:(OI)(CI)F"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

fn cleanup(root: &Path, vault_id: &str) {
    let _ = std::fs::remove_dir_all(root.join(vault_id));
    for t in temporaries(root, vault_id) {
        let _ = std::fs::remove_dir_all(t);
    }
}

#[test]
fn a_first_creation_publishes_a_private_directory_with_its_marker() {
    let (root, id) = (root(), fresh_id());
    let dir = ensure_anchor_dir(&root, &id).unwrap();
    assert_eq!(dir, root.join(&id));
    assert!(acl::check(&dir).restricted, "{}", acl::check(&dir).detail);
    assert_eq!(
        dir.join(DIR_MARKER).is_file(),
        cfg!(unix),
        "Unix: published non-empty"
    );
    assert!(temporaries(&root, &id).is_empty());
    cleanup(&root, &id);
}

#[test]
fn restriction_is_verified_before_publication() {
    let (root, id) = (root(), fresh_id());
    inject_anchor_fault(Path::new(&id), Some(AnchorFault::DirRestrictIneffective));
    let e = ensure_anchor_dir(&root, &id).unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOCATION_UNSAFE", "{e}");
    assert!(!root.join(&id).exists(), "never published");
    assert!(
        temporaries(&root, &id).is_empty(),
        "its own temporary removed"
    );
    // the next attempt (restriction effective) publishes a private directory
    let dir = ensure_anchor_dir(&root, &id).unwrap();
    assert!(acl::check(&dir).restricted);
    cleanup(&root, &id);
}

#[test]
fn an_interruption_never_leaves_a_partial_canonical_directory() {
    for fault in [AnchorFault::DirAfterCreate, AnchorFault::DirBeforePublish] {
        let (root, id) = (root(), fresh_id());
        inject_anchor_fault(Path::new(&id), Some(fault));
        assert!(ensure_anchor_dir(&root, &id).is_err());
        assert!(
            !root.join(&id).exists(),
            "{fault:?}: nothing at the canonical name"
        );
        let left = temporaries(&root, &id);
        assert_eq!(left.len(), 1, "{fault:?}: what a stopped process leaves");
        // a later creation is unaffected by the leftover and never adopts it
        let dir = ensure_anchor_dir(&root, &id).unwrap();
        assert!(acl::check(&dir).restricted);
        assert_eq!(dir.join(DIR_MARKER).is_file(), cfg!(unix));
        assert!(
            left[0].exists(),
            "another operation's temporary is not touched"
        );
        cleanup(&root, &id);
    }
}

#[test]
fn a_competing_creator_that_publishes_first_is_verified_and_kept() {
    let (root, id) = (root(), fresh_id());
    let (r2, id2) = (root.clone(), id.clone());
    inject_before_dir_publish(
        &id,
        Box::new(move || {
            // the competitor completes a whole creation and writes a record into it
            let d = ensure_anchor_dir(&r2, &id2).unwrap();
            std::fs::write(d.join("authority.json"), b"competitor").unwrap();
        }),
    );
    let dir = ensure_anchor_dir(&root, &id).unwrap();
    assert_eq!(
        std::fs::read(dir.join("authority.json")).unwrap(),
        b"competitor",
        "the winner's records are never replaced"
    );
    assert!(acl::check(&dir).restricted);
    assert!(
        temporaries(&root, &id).is_empty(),
        "the loser removed its own"
    );
    cleanup(&root, &id);
}

#[test]
fn a_competing_directory_that_is_not_private_is_refused_and_left_as_it_is() {
    let (root, id) = (root(), fresh_id());
    let (r2, id2) = (root.clone(), id.clone());
    inject_before_dir_publish(
        &id,
        Box::new(move || {
            // e.g. created by an older version or another program, then opened up
            let d = r2.join(&id2);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("x.anchor.json"), b"record").unwrap();
            open_to_everyone(&d);
        }),
    );
    let e = ensure_anchor_dir(&root, &id).unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOCATION_UNSAFE", "{e}");
    let dir = root.join(&id);
    assert_eq!(std::fs::read(dir.join("x.anchor.json")).unwrap(), b"record");
    assert!(!acl::check(&dir).restricted, "not silently repaired");
    assert!(temporaries(&root, &id).is_empty());
    cleanup(&root, &id);
}

#[test]
fn an_existing_directory_is_returned_as_it_is() {
    // valid: its records are preserved
    let (root, id) = (root(), fresh_id());
    let dir = ensure_anchor_dir(&root, &id).unwrap();
    std::fs::write(dir.join("authority.json"), b"a").unwrap();
    std::fs::write(dir.join("lin_x.anchor.json"), b"b").unwrap();
    assert_eq!(ensure_anchor_dir(&root, &id).unwrap(), dir);
    assert_eq!(std::fs::read(dir.join("authority.json")).unwrap(), b"a");
    assert_eq!(std::fs::read(dir.join("lin_x.anchor.json")).unwrap(), b"b");
    cleanup(&root, &id);
    // unsafe: not repaired here (it is refused where its privacy is relied on: `check_private`)
    let id = fresh_id();
    let dir = root.join(&id);
    std::fs::create_dir_all(&dir).unwrap();
    open_to_everyone(&dir);
    assert_eq!(ensure_anchor_dir(&root, &id).unwrap(), dir);
    assert!(!acl::check(&dir).restricted, "not silently repaired");
    cleanup(&root, &id);
}

#[test]
fn concurrent_first_creators_converge_on_one_private_directory() {
    let (root, id) = (root(), fresh_id());
    let n = 8;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
    let handles: Vec<_> = (0..n)
        .map(|_| {
            let (root, id, b) = (root.clone(), id.clone(), barrier.clone());
            std::thread::spawn(move || {
                b.wait();
                ensure_anchor_dir(&root, &id)
            })
        })
        .collect();
    for h in handles {
        assert_eq!(h.join().unwrap().unwrap(), root.join(&id));
    }
    assert!(acl::check(&root.join(&id)).restricted);
    assert!(temporaries(&root, &id).is_empty());
    cleanup(&root, &id);
}

#[test]
fn a_new_vault_publishes_its_anchor_directory_with_the_marker_and_records() {
    let t = tempfile::TempDir::new().unwrap();
    let dir = t.path().join("vault");
    init_vault(&dir, &InitOptions::default()).unwrap();
    let c = rusqlite::Connection::open(dir.join("vault.db")).unwrap();
    let id: String = c
        .query_row("SELECT value FROM meta WHERE key = 'vault_id'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let a = root().join(&id);
    assert_eq!(a.join(DIR_MARKER).is_file(), cfg!(unix));
    assert!(a.join("authority.json").is_file());
    assert!(acl::check(&a).restricted);
}

/// The invariant itself: at the moment of publication nothing exists at the canonical name, and
/// the directory about to be published is already private and non-empty.
#[test]
fn nothing_is_visible_at_the_canonical_name_before_it_is_private() {
    let (root, id) = (root(), fresh_id());
    let (r2, id2) = (root.clone(), id.clone());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
    let s2 = seen.clone();
    inject_before_dir_publish(
        &id,
        Box::new(move || {
            let tmp = temporaries(&r2, &id2);
            *s2.lock().unwrap() = Some((
                r2.join(&id2).exists(),
                tmp.len(),
                tmp.first().map(|t| {
                    acl::check(t).restricted && t.join(DIR_MARKER).is_file() == cfg!(unix)
                }),
            ));
        }),
    );
    ensure_anchor_dir(&root, &id).unwrap();
    assert_eq!(*seen.lock().unwrap(), Some((false, 1, Some(true))));
    cleanup(&root, &id);
}

/// A file (not a directory) at the canonical name is never replaced by a publication.
#[test]
fn a_file_at_the_canonical_name_is_refused_and_kept() {
    let (root, id) = (root(), fresh_id());
    std::fs::write(root.join(&id), b"not a directory").unwrap();
    let e = ensure_anchor_dir(&root, &id).unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOCATION_UNSAFE", "{e}");
    assert_eq!(std::fs::read(root.join(&id)).unwrap(), b"not a directory");
    assert!(temporaries(&root, &id).is_empty());
    let _ = std::fs::remove_file(root.join(&id));
}

/// Something placed in the new directory before it became private is never published.
#[test]
fn a_directory_that_is_not_empty_when_restricted_is_not_published() {
    let (root, id) = (root(), fresh_id());
    inject_anchor_fault(Path::new(&id), Some(AnchorFault::DirPlantedEntry));
    let e = ensure_anchor_dir(&root, &id).unwrap_err();
    assert_eq!(code(&e), "ANCHOR_LOCATION_UNSAFE", "{e}");
    assert!(!root.join(&id).exists());
    assert!(temporaries(&root, &id).is_empty());
}
