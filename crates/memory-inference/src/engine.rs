//! `LocalEmbedder`: a verified model package behind the `Embedder` port of the index worker.
//!
//! Lifecycle: the package is verified and loaded once at construction (which also proves that the
//! space is consistent with the model), may be unloaded to free memory, and is verified and
//! reloaded on the next use. Failures map to stable codes; no error carries input text.

use crate::InferenceError;
use crate::backend::{Backend, BackendFactory, DeviceKind, DevicePolicy, select};
use crate::manifest::Role;
use crate::package::{VerifiedPackage, verify_dir};
use crate::pooling::{Sequence, normalize, pool};
use crate::tokenizer::Tokenizer;
use memory_core::index::{CHUNKING_VERSION, EmbedError, Embedder, SpaceSpec};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Sequences per backend call: bounds memory, independent of the worker's job batch.
const MICRO_BATCH: usize = 8;

/// Stable error codes reported to the index worker (stored on jobs, never input text).
pub mod code {
    pub const INTEGRITY: &str = "model_integrity";
    pub const UNAVAILABLE: &str = "model_unavailable";
    pub const FAILED: &str = "inference_failed";
    pub const PANIC: &str = "inference_panic";
    pub const BAD_OUTPUT: &str = "inference_bad_output";
}

struct Loaded {
    backend: Box<dyn Backend>,
    tokenizer: Tokenizer,
    last_used: Instant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineStats {
    pub loads: u64,
    pub unloads: u64,
    pub embedded: u64,
    pub truncated: u64,
}

pub struct LocalEmbedder {
    package_root: std::path::PathBuf,
    factories: Vec<Box<dyn BackendFactory>>,
    policy: DevicePolicy,
    spec: SpaceSpec,
    state: Mutex<Option<Loaded>>,
    resident_bytes: u64,
    max_tokens: usize,
    device: Mutex<Option<DeviceKind>>,
    loads: AtomicU64,
    unloads: AtomicU64,
    embedded: AtomicU64,
    truncated: AtomicU64,
}

fn err(code: &'static str, retryable: bool) -> EmbedError {
    EmbedError { code, retryable }
}

/// Compatibility between what the manifest promises and what the loaded model is.
fn check_compatible(pkg: &VerifiedPackage, loaded: &Loaded) -> Result<(), InferenceError> {
    let s = &pkg.manifest.space;
    if loaded.backend.hidden_size() != s.dimension as usize {
        return Err(InferenceError::Manifest(format!(
            "manifest says dimension {} but the model produces {}",
            s.dimension,
            loaded.backend.hidden_size()
        )));
    }
    if (s.max_tokens as usize) > loaded.backend.max_positions() {
        return Err(InferenceError::Manifest(format!(
            "max_tokens {} exceeds what the model accepts ({})",
            s.max_tokens,
            loaded.backend.max_positions()
        )));
    }
    Ok(())
}

fn space_spec(pkg: &VerifiedPackage) -> SpaceSpec {
    let m = &pkg.manifest;
    // identity of the model bytes that shape vectors: weights, config and tokenizer
    let identity = format!(
        "{}:{}:{}",
        m.file(Role::Weights).sha256,
        m.file(Role::Config).sha256,
        m.file(Role::Tokenizer).sha256
    );
    SpaceSpec {
        model: m.name.clone(),
        model_sha256: memory_core::ids::sha256_hex(identity.as_bytes()),
        precision: m.space.precision.clone(),
        dimension: m.space.dimension,
        pooling: m.space.pooling.clone(),
        prompt_template: m.space.prompt_template.clone(),
        chunking_version: CHUNKING_VERSION.into(),
        normalization: m.space.normalization.clone(),
    }
}

impl LocalEmbedder {
    /// Verify `root`, load the model once and derive the embedding space from it.
    pub fn open(
        root: &std::path::Path,
        factories: Vec<Box<dyn BackendFactory>>,
        policy: DevicePolicy,
    ) -> Result<Self, InferenceError> {
        let pkg = verify_dir(root)?;
        let spec = space_spec(&pkg);
        spec.validate()
            .map_err(|e| InferenceError::Manifest(format!("{e:?}")))?;
        let e = Self {
            package_root: root.to_path_buf(),
            factories,
            policy,
            spec,
            state: Mutex::new(None),
            resident_bytes: pkg.manifest.file(Role::Weights).size,
            max_tokens: pkg.manifest.space.max_tokens as usize,
            device: Mutex::new(None),
            loads: AtomicU64::new(0),
            unloads: AtomicU64::new(0),
            embedded: AtomicU64::new(0),
            truncated: AtomicU64::new(0),
        };
        let loaded = e.load(&pkg)?;
        *e.lock() = Some(loaded);
        Ok(e)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Loaded>> {
        // a panic inside the lock only ever happened around a backend call; the state it left is
        // dropped by the caller, so continuing with the guard is safe
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn load(&self, pkg: &VerifiedPackage) -> Result<Loaded, InferenceError> {
        let refs: Vec<&dyn BackendFactory> = self.factories.iter().map(|f| f.as_ref()).collect();
        let selection = select(pkg, &refs, &self.policy)?;
        let loaded = Loaded {
            tokenizer: Tokenizer::load(&pkg.path(Role::Tokenizer))?,
            last_used: Instant::now(),
            backend: selection.backend,
        };
        check_compatible(pkg, &loaded)?;
        *self.device.lock().unwrap_or_else(|p| p.into_inner()) = Some(loaded.backend.device());
        self.loads.fetch_add(1, Ordering::Relaxed);
        Ok(loaded)
    }

    pub fn is_loaded(&self) -> bool {
        self.lock().is_some()
    }

    /// Approximate memory held while loaded (the weight file; tensors are materialised from it).
    pub fn resident_bytes(&self) -> u64 {
        if self.is_loaded() {
            self.resident_bytes
        } else {
            0
        }
    }

    pub fn device(&self) -> Option<DeviceKind> {
        *self.device.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Release the model. The next `embed` verifies the package again and reloads it.
    pub fn unload(&self) {
        if self.lock().take().is_some() {
            self.unloads.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Unload when unused for `idle`. Meant to be called by a periodic maintenance tick.
    pub fn unload_if_idle(&self, idle: Duration) -> bool {
        let mut guard = self.lock();
        if guard
            .as_ref()
            .is_some_and(|l| l.last_used.elapsed() >= idle)
        {
            *guard = None;
            self.unloads.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        false
    }

    pub fn stats(&self) -> EngineStats {
        EngineStats {
            loads: self.loads.load(Ordering::Relaxed),
            unloads: self.unloads.load(Ordering::Relaxed),
            embedded: self.embedded.load(Ordering::Relaxed),
            truncated: self.truncated.load(Ordering::Relaxed),
        }
    }

    fn ensure_loaded<'a>(
        &'a self,
        guard: &'a mut Option<Loaded>,
    ) -> Result<&'a mut Loaded, EmbedError> {
        if guard.is_none() {
            let pkg = verify_dir(&self.package_root).map_err(|_| err(code::INTEGRITY, false))?;
            // the files must still be the ones this space was derived from
            if space_spec(&pkg) != self.spec {
                return Err(err(code::INTEGRITY, false));
            }
            *guard = Some(self.load(&pkg).map_err(|_| err(code::UNAVAILABLE, false))?);
        }
        Ok(guard.as_mut().expect("loaded above"))
    }
}

impl Embedder for LocalEmbedder {
    fn space(&self) -> &SpaceSpec {
        &self.spec
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let mut guard = self.lock();
        let loaded = self.ensure_loaded(&mut guard)?;
        let max_tokens = self.spec_max_tokens(loaded);
        let mut out = Vec::with_capacity(texts.len());
        for group in texts.chunks(MICRO_BATCH) {
            let mut encoded = Vec::with_capacity(group.len());
            for t in group {
                let prompt = self.spec.prompt_template.replacen("{text}", t, 1);
                let e = loaded
                    .tokenizer
                    .encode(&prompt, max_tokens)
                    .map_err(|_| err(code::FAILED, false))?;
                if e.truncated {
                    self.truncated.fetch_add(1, Ordering::Relaxed);
                }
                encoded.push(e);
            }
            let ids: Vec<Vec<u32>> = encoded.iter().map(|e| e.ids.clone()).collect();
            let pad = loaded.tokenizer.pad_id();
            let run = catch_unwind(AssertUnwindSafe(|| loaded.backend.forward(&ids, pad)));
            let hidden = match run {
                Ok(Ok(h)) => h,
                Ok(Err(_)) => return Err(err(code::FAILED, true)),
                Err(_) => {
                    // a panicking backend is not trusted again: drop it, the next use reloads
                    *guard = None;
                    self.unloads.fetch_add(1, Ordering::Relaxed);
                    return Err(err(code::PANIC, false));
                }
            };
            if hidden.len() != encoded.len() {
                return Err(err(code::BAD_OUTPUT, false));
            }
            let dim = self.spec.dimension as usize;
            for (h, e) in hidden.iter().zip(&encoded) {
                let seq = Sequence {
                    hidden: h,
                    dim,
                    mask: &e.mask,
                };
                let mut v =
                    pool(&self.spec.pooling, &seq).map_err(|_| err(code::BAD_OUTPUT, false))?;
                normalize(&self.spec.normalization, &mut v)
                    .map_err(|_| err(code::BAD_OUTPUT, false))?;
                if v.len() != dim {
                    return Err(err(code::BAD_OUTPUT, false));
                }
                out.push(v);
            }
        }
        loaded.last_used = Instant::now();
        self.embedded.fetch_add(out.len() as u64, Ordering::Relaxed);
        Ok(out)
    }
}

impl LocalEmbedder {
    fn spec_max_tokens(&self, loaded: &Loaded) -> usize {
        // the manifest value was checked against the model at load; keep the smaller of the two
        loaded.backend.max_positions().min(self.max_tokens)
    }
}
