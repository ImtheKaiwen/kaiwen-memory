//! Model package manifest. Pure data and validation: nothing here touches the filesystem.

use crate::InferenceError;
use serde::{Deserialize, Serialize};

pub const MANIFEST_FILE: &str = "kaiwen-model.json";
pub const SCHEMA_VERSION: u32 = 2;
/// Upper bounds that keep a hostile manifest from asking for absurd resources.
pub const MAX_FILES: usize = 64;
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Weights,
    Config,
    Tokenizer,
    /// Licence and notice text: required, the package is refused without one.
    Notice,
    /// Pinned provenance files that are not loaded (pooling or tokenizer configuration of the
    /// upstream repository, for example). Hashed and listed like every other file.
    Reference,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Relative path inside the package: no `..`, no root, no backslash, no drive.
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub role: Role,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upstream {
    /// Where the files came from (informational; nothing is fetched from it).
    pub source: String,
    /// Immutable upstream revision (a commit hash), not a branch name.
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Licence {
    /// SPDX identifier, e.g. `Apache-2.0`.
    pub spdx: String,
}

/// Which runtime runs the package and in which container format.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeSpec {
    /// `candle-bert`, `candle-modernbert`, or `reference-hash`: a deterministic non-semantic backend for tests.
    pub kind: String,
    /// `safetensors`: a tensor container that cannot execute code on load.
    pub format: String,
}

/// The parameters that make vectors comparable; they become the embedding space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceParams {
    pub dimension: u32,
    /// `precision` of the weights as shipped: `f32`, `f16`, ...
    pub precision: String,
    /// `mean`, `cls` or `last-token`.
    pub pooling: String,
    /// Template for text that is stored and retrieved (documents, memories). Must contain
    /// `{text}` exactly once.
    pub document_template: String,
    /// Template for text that searches the index. Must contain `{text}` exactly once. For
    /// symmetric models it equals the document template. Both belong to the embedding space.
    pub query_template: String,
    /// `l2` or `none`.
    pub normalization: String,
    /// Longest sequence the model accepts, including special tokens.
    pub max_tokens: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelManifest {
    pub schema_version: u32,
    /// Short stable name, `[a-z0-9._-]`.
    pub name: String,
    pub upstream: Upstream,
    pub licence: Licence,
    pub runtime: RuntimeSpec,
    pub space: SpaceParams,
    pub files: Vec<FileEntry>,
}

/// Formats that run code when loaded (pickle and its relatives) or that this build does not read.
const REFUSED_EXTENSIONS: &[&str] = &[
    "pt", "pth", "pkl", "pickle", "ckpt", "bin", "npy", "npz", "joblib", "dill", "exe", "dll",
    "so", "dylib", "py", "sh", "bat", "ps1",
];

pub fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A relative path that stays inside the package on every platform.
pub fn is_safe_relative_path(p: &str) -> bool {
    if p.is_empty() || p.len() > 200 || p.contains('\\') || p.contains(':') || p.starts_with('/') {
        return false;
    }
    if p.chars().any(char::is_control) {
        return false;
    }
    p.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}

impl ModelManifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, InferenceError> {
        if bytes.len() > 1024 * 1024 {
            return Err(InferenceError::Manifest(
                "manifest larger than 1 MiB".into(),
            ));
        }
        let m: ModelManifest = serde_json::from_slice(bytes)
            .map_err(|e| InferenceError::Manifest(format!("not a valid manifest: {e}")))?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), InferenceError> {
        let bad = |m: &str| Err(InferenceError::Manifest(m.to_string()));
        if self.schema_version != SCHEMA_VERSION {
            return bad("unsupported manifest schema_version");
        }
        let name_ok = !self.name.is_empty()
            && self.name.len() <= 64
            && self
                .name
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'));
        if !name_ok {
            return bad("name must be 1 to 64 characters of [a-z0-9._-]");
        }
        if self.upstream.source.is_empty() || self.upstream.source.len() > 300 {
            return bad("upstream.source is required");
        }
        let rev = &self.upstream.revision;
        if rev.len() < 7 || rev.len() > 64 || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
            return bad("upstream.revision must be a commit hash, not a branch or tag name");
        }
        if self.licence.spdx.is_empty() || self.licence.spdx.len() > 100 {
            return bad("licence.spdx is required");
        }
        if self.runtime.format != "safetensors" {
            return Err(InferenceError::Manifest(format!(
                "format {:?} is refused: only safetensors, which cannot execute code on load",
                self.runtime.format
            )));
        }
        if !matches!(
            self.runtime.kind.as_str(),
            "candle-bert" | "candle-modernbert" | "reference-hash"
        ) {
            return Err(InferenceError::Unsupported(format!(
                "runtime {:?} is not available in this build",
                self.runtime.kind
            )));
        }
        let s = &self.space;
        if s.dimension == 0 || s.dimension > memory_core::index::MAX_DIMENSION {
            return bad("space.dimension out of range");
        }
        if !matches!(s.pooling.as_str(), "mean" | "cls" | "last-token") {
            return bad("space.pooling must be mean, cls or last-token");
        }
        if !matches!(s.normalization.as_str(), "l2" | "none") {
            return bad("space.normalization must be l2 or none");
        }
        for (name, t) in [
            ("document_template", &s.document_template),
            ("query_template", &s.query_template),
        ] {
            if t.matches("{text}").count() != 1 || t.len() > 100 || t.chars().any(char::is_control)
            {
                return Err(InferenceError::Manifest(format!(
                    "space.{name} must contain {{text}} exactly once (at most 100 printable characters)"
                )));
            }
        }
        if s.precision.is_empty() || s.precision.len() > 32 {
            return bad("space.precision is required");
        }
        if s.max_tokens < 8 || s.max_tokens > 65_536 {
            return bad("space.max_tokens must be 8 to 65536");
        }
        if self.files.is_empty() || self.files.len() > MAX_FILES {
            return bad("files must list 1 to 64 entries");
        }
        let mut seen = std::collections::HashSet::new();
        for f in &self.files {
            if !is_safe_relative_path(&f.path) {
                return Err(InferenceError::Manifest(format!(
                    "unsafe file path {:?}",
                    f.path
                )));
            }
            if f.path == MANIFEST_FILE {
                return bad("the manifest cannot list itself");
            }
            // case-insensitive uniqueness: two paths that collide on Windows or macOS are refused
            if !seen.insert(f.path.to_ascii_lowercase()) {
                return bad("duplicate file path");
            }
            if let Some(ext) = f.path.rsplit('.').next().filter(|e| *e != f.path)
                && REFUSED_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
            {
                return Err(InferenceError::Manifest(format!(
                    "file {:?} has a format that is refused (it can execute code or is unsupported)",
                    f.path
                )));
            }
            if !is_hex_sha256(&f.sha256) {
                return bad("every file needs a lower-case hex sha256");
            }
            if f.size == 0 || f.size > MAX_FILE_BYTES {
                return bad("file size out of range");
            }
        }
        for role in [Role::Weights, Role::Config, Role::Tokenizer, Role::Notice] {
            let n = self.files.iter().filter(|f| f.role == role).count();
            let wanted_one = !matches!(role, Role::Notice);
            if n == 0 || (wanted_one && n != 1) {
                return Err(InferenceError::Manifest(format!(
                    "the package needs {} file(s) of role {role:?}",
                    if wanted_one {
                        "exactly one"
                    } else {
                        "at least one"
                    }
                )));
            }
        }
        Ok(())
    }

    pub fn file(&self, role: Role) -> &FileEntry {
        // validate() guarantees presence; a manifest that was not validated is a bug
        self.files
            .iter()
            .find(|f| f.role == role)
            .expect("validated manifest has every role")
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Identity of the whole package: the digest of the canonical manifest bytes.
    pub fn digest(&self) -> String {
        let canonical = serde_json::to_vec(self).expect("manifest serialises");
        memory_core::ids::sha256_hex(&canonical)
    }
}
