//! `LocalEmbedder`: a verified model package behind the `Embedder` port of the index worker.
//!
//! Lifecycle: the package is verified and loaded once at construction (which also proves that the
//! space is consistent with the model), may be unloaded to free memory, and is verified and
//! reloaded on the next use. Failures map to stable codes; no error carries input text.
//!
//! Verification and loading are one step: the digests are computed over the very buffers the
//! backend is built from (`package::load_verified`), so a file replaced between "verify" and
//! "load" cannot be used. A reload must reproduce the identical embedding space, including the
//! tokenizer implementation and the effective token limit, or it is refused.

use crate::InferenceError;
use crate::backend::{Backend, BackendFactory, DeviceKind, DevicePolicy, select};
use crate::manifest::Role;
use crate::package::{LoadedPackage, load_verified};
use crate::pooling::{Sequence, normalize, pool};
use crate::tokenizer::Tokenizer;
use memory_core::index::{CHUNKING_VERSION, EmbedError, Embedder, SpaceSpec};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Sequences per backend call: bounds memory, independent of the worker's job batch.
const MICRO_BATCH: usize = 8;
/// Characters per backend call (about 2 full index chunks): the model lock is never held for a
/// long batch, so an interactive query waits for one short group at most.
const GROUP_CHARS: usize = 2400;
/// Longest a background group yields to waiting queries before it continues anyway.
const YIELD_LIMIT: Duration = Duration::from_secs(2);

/// Version of the inference semantics that shape vectors and are not visible in any file:
/// right padding with an attention mask, truncation that keeps the closing special token,
/// special tokens from the tokenizer's own template, `f32` compute, mean/CLS/last-token pooling
/// over the mask, L2 normalisation. Part of the space identity; bump on any behaviour change.
pub const INFERENCE_SEMANTICS: &str =
    "infer-v1:right-pad+mask;truncate-keep-closing-token;template-special-tokens;f32-compute";

/// Stable error codes reported to the index worker (stored on jobs, never input text).
pub mod code {
    pub const INTEGRITY: &str = "model_integrity";
    pub const UNAVAILABLE: &str = "model_unavailable";
    pub const FAILED: &str = "inference_failed";
    pub const PANIC: &str = "inference_panic";
    pub const BAD_OUTPUT: &str = "inference_bad_output";
    /// A query could not get the model within its deadline (retryable).
    pub const BUSY: &str = "inference_busy";
}

/// What a text is for. Asymmetric models (E5) embed searches and stored text differently; both
/// kinds of vector live in the same space and are meant to be compared with each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Text that is stored in the index (memories). This is what the index worker embeds.
    Document,
    /// Text that searches the index.
    Query,
}

struct Loaded {
    backend: Box<dyn Backend>,
    tokenizer: Tokenizer,
    /// Padding token: declared by the model configuration, else named by the vocabulary.
    pad: u32,
    /// Effective maximum sequence length: the smaller of the manifest value and the model's.
    max_tokens: usize,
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
    document_template: String,
    query_template: String,
    state: Mutex<Option<Loaded>>,
    /// Mirrors `state.is_some()` without taking the model lock (status readers never wait for a
    /// running batch).
    resident: std::sync::atomic::AtomicBool,
    resident_bytes: u64,
    device: Mutex<Option<DeviceKind>>,
    loads: AtomicU64,
    unloads: AtomicU64,
    embedded: AtomicU64,
    truncated: AtomicU64,
    /// search queries waiting for the model; background groups let them go first
    queries_waiting: AtomicUsize,
}

fn err(code: &'static str, retryable: bool) -> EmbedError {
    EmbedError { code, retryable }
}

/// Compatibility between what the manifest promises and what the loaded model is.
fn check_compatible(pkg: &LoadedPackage, backend: &dyn Backend) -> Result<(), InferenceError> {
    let s = &pkg.manifest.space;
    if backend.hidden_size() != s.dimension as usize {
        return Err(InferenceError::Manifest(format!(
            "manifest says dimension {} but the model produces {}",
            s.dimension,
            backend.hidden_size()
        )));
    }
    if (s.max_tokens as usize) > backend.max_positions() {
        return Err(InferenceError::Manifest(format!(
            "max_tokens {} exceeds what this runtime supports for the model ({})",
            s.max_tokens,
            backend.max_positions()
        )));
    }
    Ok(())
}

/// The padding id to use, after checking that tokenizer and model configuration agree on the
/// special tokens. Nothing is assumed: without a known padding token the package is refused.
fn resolve_pad(
    tokenizer: &Tokenizer,
    backend: &dyn Backend,
    max_tokens: usize,
) -> Result<u32, InferenceError> {
    let bad = |m: &str| InferenceError::Manifest(m.to_string());
    let Some(special) = backend.special_tokens() else {
        return tokenizer
            .pad_id()
            .ok_or_else(|| bad("the tokenizer names no padding token"));
    };
    if !tokenizer.has_id(special.pad) {
        return Err(bad(
            "the tokenizer has no token with the model's padding id",
        ));
    }
    let probe = tokenizer.encode("a", max_tokens)?.ids;
    if probe.first() != Some(&special.first) || probe.last() != Some(&special.last) {
        return Err(bad(
            "the tokenizer's opening and closing tokens differ from the model configuration",
        ));
    }
    if probe.iter().any(|i| *i as usize >= special.vocab_size) {
        return Err(bad(
            "the tokenizer produces ids outside the model vocabulary",
        ));
    }
    Ok(special.pad)
}

/// Both templates as one printable, unambiguous string (they are one fact: the space is only
/// consistent if documents and queries were embedded with this exact pair).
fn template_fingerprint(document: &str, query: &str) -> String {
    format!(
        "{{\"document\":{},\"query\":{}}}",
        serde_json::to_string(document).expect("string"),
        serde_json::to_string(query).expect("string")
    )
}

/// The embedding space of a loaded package. `model_sha256` covers everything that shapes a
/// vector: weight, config and tokenizer digests, the tokenizer implementation, the effective
/// token limit, the runtime kind and the inference semantics. The templates, pooling,
/// normalisation, precision and dimension are separate fields of the space.
fn space_spec(pkg: &LoadedPackage, loaded: &Loaded) -> SpaceSpec {
    let m = &pkg.manifest;
    let identity = format!(
        "weights={}\nconfig={}\ntokenizer={}\ntokenizer_impl={}\nmax_tokens={}\nruntime={}\nsemantics={}\n",
        m.file(Role::Weights).sha256,
        m.file(Role::Config).sha256,
        m.file(Role::Tokenizer).sha256,
        loaded.tokenizer.implementation(),
        loaded.max_tokens,
        m.runtime.kind,
        INFERENCE_SEMANTICS,
    );
    SpaceSpec {
        model: m.name.clone(),
        model_sha256: memory_core::ids::sha256_hex(identity.as_bytes()),
        precision: m.space.precision.clone(),
        dimension: m.space.dimension,
        pooling: m.space.pooling.clone(),
        prompt_template: template_fingerprint(&m.space.document_template, &m.space.query_template),
        chunking_version: CHUNKING_VERSION.into(),
        normalization: m.space.normalization.clone(),
    }
}

fn instantiate(
    factories: &[Box<dyn BackendFactory>],
    policy: &DevicePolicy,
    pkg: &LoadedPackage,
) -> Result<Loaded, InferenceError> {
    let refs: Vec<&dyn BackendFactory> = factories.iter().map(|f| f.as_ref()).collect();
    let selection = select(pkg, &refs, policy)?;
    check_compatible(pkg, selection.backend.as_ref())?;
    let tokenizer = Tokenizer::load(pkg.tokenizer_name(), &pkg.tokenizer)?;
    let max_tokens =
        (pkg.manifest.space.max_tokens as usize).min(selection.backend.max_positions());
    let pad = resolve_pad(&tokenizer, selection.backend.as_ref(), max_tokens)?;
    Ok(Loaded {
        tokenizer,
        pad,
        max_tokens,
        last_used: Instant::now(),
        backend: selection.backend,
    })
}

impl LocalEmbedder {
    /// Verify `root`, load the model once and derive the embedding space from it.
    pub fn open(
        root: &std::path::Path,
        factories: Vec<Box<dyn BackendFactory>>,
        policy: DevicePolicy,
    ) -> Result<Self, InferenceError> {
        let pkg = load_verified(root)?;
        let loaded = instantiate(&factories, &policy, &pkg)?;
        let spec = space_spec(&pkg, &loaded);
        spec.validate()
            .map_err(|e| InferenceError::Manifest(format!("{e:?}")))?;
        let device = loaded.backend.device();
        let e = Self {
            package_root: root.to_path_buf(),
            factories,
            policy,
            spec,
            document_template: pkg.manifest.space.document_template.clone(),
            query_template: pkg.manifest.space.query_template.clone(),
            state: Mutex::new(Some(loaded)),
            resident: std::sync::atomic::AtomicBool::new(true),
            resident_bytes: pkg.manifest.file(Role::Weights).size,
            device: Mutex::new(Some(device)),
            loads: AtomicU64::new(1),
            unloads: AtomicU64::new(0),
            embedded: AtomicU64::new(0),
            truncated: AtomicU64::new(0),
            queries_waiting: AtomicUsize::new(0),
        };
        Ok(e)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Loaded>> {
        // a panic inside the lock only ever happened around a backend call; the state it left is
        // dropped by the caller, so continuing with the guard is safe
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Search queries waiting for the model right now (observable admission state).
    pub fn queries_waiting(&self) -> usize {
        self.queries_waiting.load(Ordering::Acquire)
    }

    /// Verify and load the model now if it is not loaded (the indexing scheduler's `load`, after
    /// its fit check). A failure is a MODEL failure: no job is touched.
    pub fn preload(&self) -> Result<(), EmbedError> {
        let mut guard = self.lock();
        self.ensure_loaded(&mut guard).map(|_| ())
    }

    /// Whether weights are in memory, read without the model lock.
    pub fn is_resident(&self) -> bool {
        self.resident.load(Ordering::Acquire)
    }

    /// A LAZY engine for a space that already exists (WP-02): only the manifest and the package
    /// structure are read (no digest, no weight); the declared parameters must be those of
    /// `expected`, or the package is refused before anything is loaded. The first embed verifies
    /// the whole package and loads it, and refuses it unless the loaded identity is exactly
    /// `expected` (`integrity_failed`): another model or space is never used in its place.
    pub fn open_lazy(
        root: &std::path::Path,
        factories: Vec<Box<dyn BackendFactory>>,
        policy: DevicePolicy,
        expected: &SpaceSpec,
    ) -> Result<Self, InferenceError> {
        let m = crate::package::inspect(root)?;
        let declared = (
            m.name.as_str(),
            m.space.precision.as_str(),
            m.space.dimension,
            m.space.pooling.as_str(),
            template_fingerprint(&m.space.document_template, &m.space.query_template),
            m.space.normalization.as_str(),
        );
        let wanted = (
            expected.model.as_str(),
            expected.precision.as_str(),
            expected.dimension,
            expected.pooling.as_str(),
            expected.prompt_template.clone(),
            expected.normalization.as_str(),
        );
        if declared != wanted || expected.chunking_version != CHUNKING_VERSION {
            return Err(InferenceError::Manifest(
                "the package does not declare the expected embedding space".into(),
            ));
        }
        Ok(Self {
            package_root: root.to_path_buf(),
            factories,
            policy,
            spec: expected.clone(),
            document_template: m.space.document_template.clone(),
            query_template: m.space.query_template.clone(),
            state: Mutex::new(None),
            resident: std::sync::atomic::AtomicBool::new(false),
            resident_bytes: m.file(Role::Weights).size,
            device: Mutex::new(None),
            loads: AtomicU64::new(0),
            unloads: AtomicU64::new(0),
            embedded: AtomicU64::new(0),
            truncated: AtomicU64::new(0),
            queries_waiting: AtomicUsize::new(0),
        })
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

    /// Effective maximum sequence length of the loaded model (tokens, special tokens included).
    pub fn effective_max_tokens(&self) -> Option<usize> {
        self.lock().as_ref().map(|l| l.max_tokens)
    }

    /// Release the model. The next `embed` verifies the package again and reloads it.
    pub fn unload(&self) {
        let mut guard = self.lock();
        if guard.take().is_some() {
            self.resident.store(false, Ordering::Release);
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
            self.resident.store(false, Ordering::Release);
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

    /// Token ids the model would see for `text` (after the template of `purpose`), for tests and
    /// diagnostics. Loads the model if needed.
    pub fn token_ids(&self, purpose: Purpose, text: &str) -> Result<Vec<u32>, EmbedError> {
        let mut guard = self.lock();
        let loaded = self.ensure_loaded(&mut guard)?;
        let prompt = self.template(purpose).replacen("{text}", text, 1);
        loaded
            .tokenizer
            .encode(&prompt, loaded.max_tokens)
            .map(|e| e.ids)
            .map_err(|_| err(code::FAILED, false))
    }

    fn template(&self, purpose: Purpose) -> &str {
        match purpose {
            Purpose::Document => &self.document_template,
            Purpose::Query => &self.query_template,
        }
    }

    fn ensure_loaded<'a>(
        &'a self,
        guard: &'a mut Option<Loaded>,
    ) -> Result<&'a mut Loaded, EmbedError> {
        if guard.is_none() {
            // verify and read in one step; the identity of what was read must be the identity
            // this space was created for, or the package changed and the vectors would not be
            // comparable
            let pkg = load_verified(&self.package_root).map_err(|_| err(code::INTEGRITY, false))?;
            let loaded = instantiate(&self.factories, &self.policy, &pkg)
                .map_err(|_| err(code::UNAVAILABLE, false))?;
            if space_spec(&pkg, &loaded) != self.spec
                || pkg.manifest.space.document_template != self.document_template
                || pkg.manifest.space.query_template != self.query_template
            {
                return Err(err(code::INTEGRITY, false));
            }
            *self.device.lock().unwrap_or_else(|p| p.into_inner()) = Some(loaded.backend.device());
            self.loads.fetch_add(1, Ordering::Relaxed);
            *guard = Some(loaded);
            self.resident.store(true, Ordering::Release);
        }
        Ok(guard.as_mut().expect("loaded above"))
    }

    /// Embed with an explicit purpose. `Embedder::embed` is `Purpose::Document`.
    ///
    /// The model lock is held for ONE group of sequences at a time and released between groups,
    /// and a waiting search query is served before the next group starts: a long background batch
    /// delays an interactive query by at most one group (ADR-0044).
    pub fn embed_with(
        &self,
        purpose: Purpose,
        texts: &[String],
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        let mut out = Vec::with_capacity(texts.len());
        let mut first = true;
        for group in groups(texts) {
            if !first {
                self.yield_to_queries();
            }
            first = false;
            let mut guard = self.lock();
            out.extend(self.run_group(&mut guard, purpose, group)?);
        }
        self.embedded.fetch_add(out.len() as u64, Ordering::Relaxed);
        Ok(out)
    }

    /// Let queries that are waiting for the model go first, for a bounded time (a stream of
    /// queries cannot starve indexing forever).
    fn yield_to_queries(&self) {
        let until = Instant::now() + YIELD_LIMIT;
        while self.queries_waiting.load(Ordering::Acquire) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// One micro-batch under the model lock: tokenize, run, pool, normalise.
    fn run_group(
        &self,
        guard: &mut Option<Loaded>,
        purpose: Purpose,
        group: &[String],
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        let loaded = self.ensure_loaded(guard)?;
        let max_tokens = loaded.max_tokens;
        let template = self.template(purpose);
        let mut encoded = Vec::with_capacity(group.len());
        for t in group {
            let prompt = template.replacen("{text}", t, 1);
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
        let pad = loaded.pad;
        let run = catch_unwind(AssertUnwindSafe(|| loaded.backend.forward(&ids, pad)));
        let hidden = match run {
            Ok(Ok(h)) => h,
            Ok(Err(_)) => return Err(err(code::FAILED, true)),
            Err(_) => {
                // a panicking backend is not trusted again: drop it, the next use reloads
                *guard = None;
                self.resident.store(false, Ordering::Release);
                self.unloads.fetch_add(1, Ordering::Relaxed);
                return Err(err(code::PANIC, false));
            }
        };
        if hidden.len() != encoded.len() {
            return Err(err(code::BAD_OUTPUT, false));
        }
        let dim = self.spec.dimension as usize;
        let mut out = Vec::with_capacity(encoded.len());
        for (h, e) in hidden.iter().zip(&encoded) {
            let seq = Sequence {
                hidden: h,
                dim,
                mask: &e.mask,
            };
            let mut v = pool(&self.spec.pooling, &seq).map_err(|_| err(code::BAD_OUTPUT, false))?;
            normalize(&self.spec.normalization, &mut v)
                .map_err(|_| err(code::BAD_OUTPUT, false))?;
            if v.len() != dim {
                return Err(err(code::BAD_OUTPUT, false));
            }
            out.push(v);
        }
        if let Some(l) = guard.as_mut() {
            l.last_used = Instant::now();
        }
        Ok(out)
    }

    pub fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        self.embed_query_within(text, Duration::from_secs(30))
    }

    /// Embed a search query with the query template.
    ///
    /// **`deadline` bounds only the wait for the model lock** (the time a background group or
    /// another query holds it). If the lock is not obtained within it the call fails with the
    /// retryable `inference_busy`. Once the lock is held, loading an unloaded model and the
    /// synchronous forward pass run to completion: they are **not** interrupted and **not**
    /// counted against `deadline`, so end-to-end latency is at most
    /// `deadline + (load) + (one forward pass)`. There is no hard cancellation. End-to-end
    /// deadline enforcement is a mandatory requirement before any adapter exposes this path
    /// (ADR-0044).
    pub fn embed_query_within(
        &self,
        text: &str,
        deadline: Duration,
    ) -> Result<Vec<f32>, EmbedError> {
        let until = Instant::now() + deadline;
        // admission: at most MAX_WAITING_QUERIES queries wait for the model at once; one more is
        // refused at once (retryable), so a burst cannot pile up waiting threads
        let Some(_waiting) = Waiting::admit(&self.queries_waiting, MAX_WAITING_QUERIES) else {
            return Err(err(code::BUSY, true));
        };
        let mut guard = loop {
            match self.state.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if Instant::now() >= until {
                        return Err(err(code::BUSY, true));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        };
        let mut v = self.run_group(&mut guard, Purpose::Query, &[text.to_string()])?;
        self.embedded.fetch_add(1, Ordering::Relaxed);
        v.pop().ok_or_else(|| err(code::BAD_OUTPUT, false))
    }
}

/// Counts a query that is waiting for the model for as long as it lives.
struct Waiting<'a>(&'a AtomicUsize);

impl<'a> Waiting<'a> {
    /// Count one more waiting query, unless `max` are already waiting.
    fn admit(n: &'a AtomicUsize, max: usize) -> Option<Self> {
        n.try_update(Ordering::AcqRel, Ordering::Acquire, |w| {
            (w < max).then_some(w + 1)
        })
        .ok()
        .map(|_| Self(n))
    }
}

/// How many search queries may wait for the model at the same time. A bound on concurrent
/// waiting work (threads parked on the model), not a relevance or quality threshold.
pub const MAX_WAITING_QUERIES: usize = 8;

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Consecutive texts per backend call: at most [`MICRO_BATCH`] and at most [`GROUP_CHARS`]
/// characters (a text longer than that is a group of its own). Deterministic and independent
/// of the tokenizer, so the longest time the model lock is held is bounded.
fn groups(texts: &[String]) -> Vec<&[String]> {
    let mut out = Vec::new();
    let (mut start, mut chars) = (0, 0usize);
    for (i, t) in texts.iter().enumerate() {
        let n = t.chars().count();
        if i > start && (i - start >= MICRO_BATCH || chars + n > GROUP_CHARS) {
            out.push(&texts[start..i]);
            start = i;
            chars = 0;
        }
        chars += n;
    }
    if start < texts.len() {
        out.push(&texts[start..]);
    }
    out
}

impl memory_core::dense::QueryEmbedder for LocalEmbedder {
    fn space(&self) -> &SpaceSpec {
        &self.spec
    }

    fn embed_query(&self, text: &str, deadline: Duration) -> Result<Vec<f32>, EmbedError> {
        self.embed_query_within(text, deadline)
    }
}

impl Embedder for LocalEmbedder {
    fn space(&self) -> &SpaceSpec {
        &self.spec
    }

    /// The index worker stores documents.
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.embed_with(Purpose::Document, texts)
    }
}
