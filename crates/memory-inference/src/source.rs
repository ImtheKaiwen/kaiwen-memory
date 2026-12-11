//! M5-G integration: the local embedder as the lazily loaded model of the indexing scheduler
//! (`memory_core::index_scheduler`). The space is read once at construction (the model is loaded
//! for that and released again at once); every later load is the engine's own lazy reload, and
//! `release` frees the weights. Nothing here downloads or selects a model: it serves exactly the
//! package it was opened on, so the embedding space can never change through resource pressure.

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
    /// `measured_runtime_ram_mb` is what the OWNER (or a benchmark) measured for this package on
    /// this machine; `None` stays unknown, and the scheduler then keeps the dense channel in
    /// lexical fallback (`MODEL_RAM_NOT_MEASURED`) rather than guess.
    pub fn open(
        root: &Path,
        factories: Vec<Box<dyn BackendFactory>>,
        policy: DevicePolicy,
        measured_runtime_ram_mb: Option<u64>,
    ) -> Result<Self, InferenceError> {
        let engine = LocalEmbedder::open(root, factories, policy)?;
        // a CPU backend of THIS space exists only if the backend that was selected runs on the CPU
        let cpu_backend = engine.device() == Some(DeviceKind::Cpu);
        let package_mb = package_size_mb(root);
        engine.unload();
        Ok(Self {
            engine: Arc::new(engine),
            plan: LoadPlan {
                package_mb,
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
    let mut total: u64 = 0;
    for entry in std::fs::read_dir(root).ok()? {
        let meta = entry.ok()?.metadata().ok()?;
        if meta.is_file() {
            total = total.checked_add(meta.len())?;
        }
    }
    Some(total.div_ceil(1024 * 1024))
}

impl EmbedderSource for LocalEmbedderSource {
    fn space(&self) -> SpaceSpec {
        Embedder::space(&*self.engine).clone()
    }
    fn plan(&self) -> LoadPlan {
        self.plan
    }
    fn load(&self) -> Result<Arc<dyn Embedder>, &'static str> {
        // the engine reloads its weights on the first embed after a release
        Ok(self.engine.clone())
    }
    fn release(&self) {
        self.engine.unload();
    }
}
