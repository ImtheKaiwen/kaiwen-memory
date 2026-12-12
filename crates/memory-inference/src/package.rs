//! Verification and offline installation of model packages.
//!
//! A package is a directory holding `kaiwen-model.json` and exactly the files it lists. Install
//! copies a verified local directory into the store under a name derived from the manifest
//! digest, through a temporary directory and one rename, and verifies the copy again. Loading
//! verifies once more, so a file changed on disk after install is refused at use.

use crate::InferenceError;
use crate::manifest::{MANIFEST_FILE, ModelManifest};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The bytes of a package that was verified **as they were read**: the digests were computed over
/// exactly the buffers handed to the backend, so a file replaced after verification cannot be
/// loaded (there is no second read). The notice and any other listed file are hashed too.
pub struct LoadedPackage {
    pub manifest: ModelManifest,
    pub weights: Vec<u8>,
    pub config: Vec<u8>,
    pub tokenizer: Vec<u8>,
}

impl LoadedPackage {
    /// File name of the tokenizer as pinned in the manifest (its extension picks the format).
    pub fn tokenizer_name(&self) -> &str {
        &self.manifest.file(crate::manifest::Role::Tokenizer).path
    }
}

/// A package that passed verification. Holding one is the only way to ask for its file paths.
#[derive(Clone, Debug)]
pub struct VerifiedPackage {
    pub root: PathBuf,
    pub manifest: ModelManifest,
}

impl VerifiedPackage {
    pub fn path(&self, role: crate::manifest::Role) -> PathBuf {
        self.root.join(&self.manifest.file(role).path)
    }
}

fn sha256_file(path: &Path) -> Result<(String, u64), InferenceError> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let r = f.read(&mut buf)?;
        if r == 0 {
            break;
        }
        h.update(&buf[..r]);
        n += r as u64;
    }
    let digest = h.finalize();
    Ok((hex(&digest), n))
}

/// Every entry below `root`, recursively, as `/`-separated relative paths.
fn list_files(root: &Path) -> Result<Vec<String>, InferenceError> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), InferenceError> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            let path = entry.path();
            let rel = path
                .strip_prefix(base)
                .map_err(|_| InferenceError::Integrity("path escapes the package".into()))?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if ft.is_symlink() {
                return Err(InferenceError::Integrity(format!(
                    "{rel:?} is a symbolic link; packages contain regular files only"
                )));
            }
            if ft.is_dir() {
                walk(base, &path, out)?;
            } else {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Read one listed file completely and check size and digest over the bytes read. The read is
/// bounded by the pinned size, so a file that grows meanwhile is refused, not buffered.
fn read_pinned(root: &Path, f: &crate::manifest::FileEntry) -> Result<Vec<u8>, InferenceError> {
    let mut file = fs::File::open(root.join(&f.path))?;
    let mut buf = Vec::with_capacity(f.size as usize);
    file.by_ref().take(f.size + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 != f.size || hex(&Sha256::digest(&buf)) != f.sha256 {
        return Err(InferenceError::Integrity(format!(
            "{:?} does not match its pinned size and SHA-256",
            f.path
        )));
    }
    Ok(buf)
}

/// Verify and read a package in one pass for loading. The exact file set, sizes and digests are
/// checked like `verify_dir`; the weights, config and tokenizer are returned as the verified
/// buffers (no later re-read), other files are hashed by streaming.
pub fn load_verified(root: &Path) -> Result<LoadedPackage, InferenceError> {
    use crate::manifest::Role;
    let structure = check_structure(root)?;
    let manifest = structure.manifest;
    let (mut weights, mut config, mut tokenizer) = (None, None, None);
    for f in &manifest.files {
        match f.role {
            Role::Weights => weights = Some(read_pinned(root, f)?),
            Role::Config => config = Some(read_pinned(root, f)?),
            Role::Tokenizer => tokenizer = Some(read_pinned(root, f)?),
            Role::Notice | Role::Reference => {
                let (digest, n) = sha256_file(&root.join(&f.path))?;
                if n != f.size || digest != f.sha256 {
                    return Err(InferenceError::Integrity(format!(
                        "{:?} does not match its pinned SHA-256",
                        f.path
                    )));
                }
            }
        }
    }
    // the manifest must still be the one that was parsed (it pins everything else)
    let again = ModelManifest::parse(&fs::read(root.join(MANIFEST_FILE))?)?;
    if again != manifest {
        return Err(InferenceError::Integrity(
            "the manifest changed while the package was being read".into(),
        ));
    }
    match (weights, config, tokenizer) {
        (Some(weights), Some(config), Some(tokenizer)) => Ok(LoadedPackage {
            manifest,
            weights,
            config,
            tokenizer,
        }),
        _ => Err(InferenceError::Integrity(
            "a required role is missing".into(),
        )),
    }
}

struct Structure {
    manifest: ModelManifest,
}

/// Everything about a package except the digests: a real directory, the manifest, exactly the
/// listed regular files (no symbolic links, nothing else) with the pinned sizes.
fn check_structure(root: &Path) -> Result<Structure, InferenceError> {
    let meta = fs::symlink_metadata(root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(InferenceError::Integrity(
            "the package must be a real directory".into(),
        ));
    }
    let manifest_path = root.join(MANIFEST_FILE);
    let manifest_meta = fs::symlink_metadata(&manifest_path).map_err(|_| {
        InferenceError::Integrity(format!("{MANIFEST_FILE} is missing from the package"))
    })?;
    if !manifest_meta.is_file() {
        return Err(InferenceError::Integrity(
            "the manifest is not a regular file".into(),
        ));
    }
    let manifest = ModelManifest::parse(&fs::read(&manifest_path)?)?;
    let present = list_files(root)?;
    for rel in &present {
        if rel != MANIFEST_FILE && !manifest.files.iter().any(|f| &f.path == rel) {
            return Err(InferenceError::Integrity(format!(
                "unlisted file {rel:?}: a package contains exactly what its manifest lists"
            )));
        }
    }
    for f in &manifest.files {
        let path = root.join(&f.path);
        let m = fs::symlink_metadata(&path).map_err(|_| {
            InferenceError::Integrity(format!("listed file {:?} is missing", f.path))
        })?;
        if !m.is_file() {
            return Err(InferenceError::Integrity(format!(
                "{:?} is not a regular file",
                f.path
            )));
        }
        if m.len() != f.size {
            return Err(InferenceError::Integrity(format!(
                "{:?} has size {} instead of {}",
                f.path,
                m.len(),
                f.size
            )));
        }
    }
    Ok(Structure { manifest })
}

/// The manifest of a package after the cheap structural checks only (real directory, exactly the
/// listed files, pinned sizes). No digest is computed and no weight is read: integrity is
/// verified in full when the model is actually loaded.
pub fn inspect(root: &Path) -> Result<ModelManifest, InferenceError> {
    Ok(check_structure(root)?.manifest)
}

/// Verify a package directory against its own manifest: every listed file is a regular file with
/// the pinned size and SHA-256, and nothing else is present.
pub fn verify_dir(root: &Path) -> Result<VerifiedPackage, InferenceError> {
    let manifest = check_structure(root)?.manifest;
    for f in &manifest.files {
        let (digest, n) = sha256_file(&root.join(&f.path))?;
        if n != f.size || digest != f.sha256 {
            return Err(InferenceError::Integrity(format!(
                "{:?} does not match its pinned SHA-256",
                f.path
            )));
        }
    }
    Ok(VerifiedPackage {
        root: root.to_path_buf(),
        manifest,
    })
}

/// What an installer shows before it copies anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallPreview {
    pub name: String,
    pub licence: String,
    pub upstream_source: String,
    pub upstream_revision: String,
    pub total_bytes: u64,
    pub package_digest: String,
}

pub fn preview(m: &ModelManifest) -> InstallPreview {
    InstallPreview {
        name: m.name.clone(),
        licence: m.licence.spdx.clone(),
        upstream_source: m.upstream.source.clone(),
        upstream_revision: m.upstream.revision.clone(),
        total_bytes: m.total_bytes(),
        package_digest: m.digest(),
    }
}

/// Where installed packages live. The caller chooses the directory; this type never reads the
/// environment, the network or any other location.
#[derive(Clone, Debug)]
pub struct PackageStore {
    root: PathBuf,
}

impl PackageStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn dir_for(&self, m: &ModelManifest) -> PathBuf {
        // name plus the first 16 hex digits of the package digest: two revisions never collide
        self.root.join(format!("{}-{}", m.name, &m.digest()[..16]))
    }

    /// Verify `source`, then copy it in. `approved` is the explicit consent that the preview was
    /// shown to the user; without it nothing is copied. Installing the same package twice is a
    /// no-op that returns the existing verified package.
    pub fn install(
        &self,
        source: &Path,
        approved: bool,
    ) -> Result<VerifiedPackage, InferenceError> {
        let verified = verify_dir(source)?;
        if !approved {
            return Err(InferenceError::Manifest(
                "installation needs explicit approval after the preview".into(),
            ));
        }
        let dest = self.dir_for(&verified.manifest);
        if dest.exists() {
            return verify_dir(&dest);
        }
        fs::create_dir_all(&self.root)?;
        let tmp = self.root.join(format!(
            ".install-{}-tmp",
            &verified.manifest.digest()[..16]
        ));
        if tmp.exists() {
            fs::remove_dir_all(&tmp)?;
        }
        fs::create_dir_all(&tmp)?;
        let result = (|| {
            fs::copy(source.join(MANIFEST_FILE), tmp.join(MANIFEST_FILE))?;
            for f in &verified.manifest.files {
                let to = tmp.join(&f.path);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(source.join(&f.path), &to)?;
            }
            // the copy, not the source, is what gets trusted
            verify_dir(&tmp)?;
            fs::rename(&tmp, &dest)?;
            Ok::<(), InferenceError>(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        verify_dir(&dest)
    }

    /// Verify and return an installed package by its directory name.
    pub fn open(&self, installed_name: &str) -> Result<VerifiedPackage, InferenceError> {
        if !crate::manifest::is_safe_relative_path(installed_name) || installed_name.contains('/') {
            return Err(InferenceError::Manifest("invalid package name".into()));
        }
        verify_dir(&self.root.join(installed_name))
    }

    /// Names of installed packages (unverified listing; use `open` to verify).
    pub fn list(&self) -> Result<Vec<String>, InferenceError> {
        let mut names = Vec::new();
        if !self.root.exists() {
            return Ok(names);
        }
        for e in fs::read_dir(&self.root)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type()?.is_dir() && !name.starts_with('.') {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// Remove an installed package. Only directories directly under the store root are removed.
    pub fn remove(&self, installed_name: &str) -> Result<(), InferenceError> {
        if !crate::manifest::is_safe_relative_path(installed_name) || installed_name.contains('/') {
            return Err(InferenceError::Manifest("invalid package name".into()));
        }
        let dir = self.root.join(installed_name);
        let meta = fs::symlink_metadata(&dir)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(InferenceError::Integrity(
                "refusing to remove anything but a real package directory".into(),
            ));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
