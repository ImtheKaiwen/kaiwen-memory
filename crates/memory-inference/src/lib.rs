//! M5-C (ADR-0035, ADR-0043): local inference runtime and model packages.
//!
//! Everything here is offline and CPU-first. A *model package* is a directory with a manifest
//! that pins every file by size and SHA-256; it is installed from a local directory, verified at
//! install and again at every load, and refused when it could execute code on load. The
//! [`engine::LocalEmbedder`] turns a verified package into an [`memory_core::index::Embedder`]
//! for the existing asynchronous index worker.
//!
//! No weights are bundled or downloaded by this crate. Tests use small synthetic packages.

pub mod backend;
pub mod engine;
pub mod manifest;
#[cfg(feature = "candle")]
pub mod modernbert;
pub mod package;
pub mod pooling;
pub mod source;
pub mod tokenizer;

use std::fmt;

/// Failures of this crate. Messages never contain model input text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InferenceError {
    /// The manifest is malformed or asks for something that is refused.
    Manifest(String),
    /// A file differs from what the manifest pins (size, digest, presence) or is unsafe.
    Integrity(String),
    /// The package is fine but this build cannot run it.
    Unsupported(String),
    /// Loading or running the model failed.
    Runtime(String),
    Io(String),
}

impl fmt::Display for InferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, msg) = match self {
            Self::Manifest(m) => ("manifest", m),
            Self::Integrity(m) => ("integrity", m),
            Self::Unsupported(m) => ("unsupported", m),
            Self::Runtime(m) => ("runtime", m),
            Self::Io(m) => ("io", m),
        };
        write!(f, "{kind}: {msg}")
    }
}

impl std::error::Error for InferenceError {}

impl From<std::io::Error> for InferenceError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.kind().to_string())
    }
}
