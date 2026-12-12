//! M5-G integration: the local embedder as the lazily loaded model of the indexing scheduler
//! (`memory_core::index_scheduler`). WP-02: construction reads the package manifest and structure
//! only (no digest, no weight) and refuses a package that does not declare the EXPECTED space; the
//! scheduler's model-fit decision happens before any weight is loaded; the first embed verifies
//! the whole package and loads it, and refuses it unless its identity is exactly the expected one;
//! `release` frees the weights under the engine's model lock, so it waits for an inference in
//! progress and never pulls weights from under it. Nothing here downloads or selects a model.

use crate::InferenceError;
use crate::backend::{BackendFactory, DeviceKind, DevicePolicy};
use crate::engine::LocalEmbedder;
use memory_core::index::{Embedder, SpaceSpec};
use memory_core::index_scheduler::{EmbedderSource, LoadPlan};
use std::path::Path;
use std::sync::Arc;

pub struct LocalEmbedderSource {
    engine: Arc<LocalEmbedder>,
    plan: LoadPlan,
}

impl LocalEmbedderSource {
    /// A lazy source of the model of `expected` (a space stored in the vault). No weight is
    /// loaded here. `measured_runtime_ram_mb` is what the OWNER (or a benchmark) measured for this
    /// package on this machine; `None` stays unknown, and the scheduler then keeps the dense
    /// channel in lexical fallback (`MODEL_RAM_NOT_MEASURED`) rather than guess.
    pub fn lazy(
        root: &Path,
        factories: Vec<Box<dyn BackendFactory>>,
        policy: DevicePolicy,
        expected: &SpaceSpec,
        measured_runtime_ram_mb: Option<u64>,
    ) -> Result<Self, InferenceError> {
        // a CPU backend of this space exists only if this build has a usable CPU factory (the
        // device policy always falls back to the CPU unless it is strict)
        let cpu_backend = factories
            .iter()
            .any(|f| f.device() == DeviceKind::Cpu && f.probe().is_ok());
        let engine = LocalEmbedder::open_lazy(root, factories, policy, expected)?;
        Ok(Self {
            engine: Arc::new(engine),
            plan: LoadPlan {
                package_mb: package_size_mb(root),
                runtime_ram_mb: measured_runtime_ram_mb,
                cpu_backend,
            },
        })
    }

    pub fn engine(&self) -> &Arc<LocalEmbedder> {
        &self.engine
    }
}

/// The size of the package directory in whole MB (rounded up); `None` if it cannot be read.
fn package_size_mb(root: &Path) -> Option<u64> {
    fn bytes(dir: &Path) -> Option<u64> {
        let mut total: u64 = 0;
        for entry in std::fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            let meta = entry.metadata().ok()?;
            if meta.is_file() {
                total = total.checked_add(meta.len())?;
            } else if meta.is_dir() {
                total = total.checked_add(bytes(&entry.path())?)?;
            }
        }
        Some(total)
    }
    Some(bytes(root)?.div_ceil(1024 * 1024))
}

impl EmbedderSource for LocalEmbedderSource {
    fn space(&self) -> SpaceSpec {
        Embedder::space(&*self.engine).clone()
    }
    fn plan(&self) -> LoadPlan {
        self.plan
    }
    fn load(&self) -> Result<Arc<dyn Embedder>, &'static str> {
        // verified and loaded HERE, after the fit check and only when work is due: a package that
        // cannot be loaded is a load failure of the scheduler, never a failure of each job
        self.engine.preload().map_err(|e| e.code)?;
        Ok(self.engine.clone())
    }
    fn release(&self) {
        self.engine.unload();
    }
    fn resident(&self) -> Option<bool> {
        Some(self.engine.is_resident())
    }
}
