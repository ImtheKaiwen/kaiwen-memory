//! Inference backends. A backend turns token ids into per-token hidden states; tokenization,
//! pooling and normalisation stay outside, so every backend is held to the same space.
//!
//! CPU comes first. Accelerators plug in through [`BackendFactory`]: a factory reports whether
//! its device is usable here and, if it is, loads a backend for a verified package. This crate
//! ships no accelerator; the interface exists so one can be added without touching callers.

use crate::InferenceError;
use crate::package::LoadedPackage;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Cpu,
    Cuda,
    Metal,
    Other,
}

pub trait Backend: Send + Sync {
    fn name(&self) -> &str;
    fn device(&self) -> DeviceKind;
    fn hidden_size(&self) -> usize;
    /// Longest sequence (tokens) this model can take.
    fn max_positions(&self) -> usize;
    /// Special tokens the model's configuration declares; the tokenizer must agree with them.
    /// `None` leaves them to the tokenizer.
    fn special_tokens(&self) -> Option<SpecialTokens> {
        None
    }
    /// One entry per sequence: `tokens * hidden_size` floats, row-major.
    fn forward(&self, ids: &[Vec<u32>], pad_id: u32) -> Result<Vec<Vec<f32>>, InferenceError>;
}

/// Token ids a model configuration declares, and the size of its vocabulary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialTokens {
    pub pad: u32,
    pub first: u32,
    pub last: u32,
    pub vocab_size: usize,
}

/// Loads backends of one device kind.
pub trait BackendFactory: Send + Sync {
    fn device(&self) -> DeviceKind;
    /// `Ok` when the device can be used on this machine now; `Err` carries the reason.
    fn probe(&self) -> Result<(), String>;
    fn load(&self, pkg: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError>;
}

#[derive(Clone, Debug)]
pub struct DevicePolicy {
    /// Devices to try, in order. CPU is appended when absent unless `strict` is set.
    pub preferred: Vec<DeviceKind>,
    /// Fail instead of falling back to CPU.
    pub strict: bool,
}

impl Default for DevicePolicy {
    fn default() -> Self {
        Self {
            preferred: vec![DeviceKind::Cpu],
            strict: false,
        }
    }
}

pub struct Selection {
    pub backend: Box<dyn Backend>,
    /// Why a preferred device was skipped, one line each (never input text).
    pub skipped: Vec<String>,
}

/// Pick the first usable device of the policy. A device whose probe or load fails is skipped and
/// recorded; with `strict` the first failure is returned instead of falling back.
pub fn select(
    pkg: &LoadedPackage,
    factories: &[&dyn BackendFactory],
    policy: &DevicePolicy,
) -> Result<Selection, InferenceError> {
    let mut order = policy.preferred.clone();
    if !policy.strict && !order.contains(&DeviceKind::Cpu) {
        order.push(DeviceKind::Cpu);
    }
    let mut skipped = Vec::new();
    for kind in order {
        let Some(f) = factories.iter().find(|f| f.device() == kind) else {
            let msg = format!("{kind:?}: no backend for this device in this build");
            if policy.strict {
                return Err(InferenceError::Unsupported(msg));
            }
            skipped.push(msg);
            continue;
        };
        if let Err(why) = f.probe() {
            let msg = format!("{kind:?}: unavailable ({why})");
            if policy.strict {
                return Err(InferenceError::Unsupported(msg));
            }
            skipped.push(msg);
            continue;
        }
        match f.load(pkg) {
            Ok(backend) => return Ok(Selection { backend, skipped }),
            Err(e) if policy.strict => return Err(e),
            Err(e) => skipped.push(format!("{kind:?}: load failed ({e})")),
        }
    }
    Err(InferenceError::Unsupported(format!(
        "no usable backend ({})",
        skipped.join("; ")
    )))
}

// ------------------------------------------------------------------------ reference backend

/// A deterministic backend with no linguistic meaning: each token id is hashed into a vector.
/// Packages of kind `reference-hash` use it; `config.json` gives `{"hidden_size": N}`. It exists
/// so that the whole pipeline (package, tokenizer, pooling, space, index worker) is testable
/// without a model.
pub struct ReferenceBackend {
    hidden: usize,
    max_positions: usize,
}

#[derive(serde::Deserialize)]
struct ReferenceConfig {
    hidden_size: usize,
}

impl ReferenceBackend {
    pub fn new(hidden: usize, max_positions: usize) -> Self {
        Self {
            hidden,
            max_positions,
        }
    }

    fn token_vector(&self, id: u32, position: usize) -> Vec<f32> {
        // splitmix-style mixing: stable on every platform
        let mut out = Vec::with_capacity(self.hidden);
        for d in 0..self.hidden {
            let mut x = (id as u64) << 32 | (d as u64);
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^= x >> 31;
            let base = (x % 2001) as f32 / 1000.0 - 1.0;
            // a small position term so that order matters for "cls" and "last-token" pooling
            out.push(base + position as f32 * 0.001);
        }
        out
    }
}

impl Backend for ReferenceBackend {
    fn name(&self) -> &str {
        "reference-hash"
    }
    fn device(&self) -> DeviceKind {
        DeviceKind::Cpu
    }
    fn hidden_size(&self) -> usize {
        self.hidden
    }
    fn max_positions(&self) -> usize {
        self.max_positions
    }
    fn forward(&self, ids: &[Vec<u32>], _pad: u32) -> Result<Vec<Vec<f32>>, InferenceError> {
        Ok(ids
            .iter()
            .map(|seq| {
                seq.iter()
                    .enumerate()
                    .flat_map(|(p, id)| self.token_vector(*id, p))
                    .collect()
            })
            .collect())
    }
}

pub struct ReferenceFactory;

impl BackendFactory for ReferenceFactory {
    fn device(&self) -> DeviceKind {
        DeviceKind::Cpu
    }
    fn probe(&self) -> Result<(), String> {
        Ok(())
    }
    fn load(&self, pkg: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError> {
        if pkg.manifest.runtime.kind != "reference-hash" {
            return Err(InferenceError::Unsupported(
                "the reference backend only runs reference-hash packages".into(),
            ));
        }
        let cfg: ReferenceConfig = serde_json::from_slice(&pkg.config)
            .map_err(|e| InferenceError::Runtime(format!("config.json: {e}")))?;
        if cfg.hidden_size == 0 || cfg.hidden_size > 4096 {
            return Err(InferenceError::Runtime("hidden_size out of range".into()));
        }
        Ok(Box::new(ReferenceBackend::new(
            cfg.hidden_size,
            pkg.manifest.space.max_tokens as usize,
        )))
    }
}

// ------------------------------------------------------------------------ Candle (CPU)

#[cfg(feature = "candle")]
pub use candle_cpu::CandleCpuFactory;

#[cfg(feature = "candle")]
mod candle_cpu {
    use super::*;
    use crate::modernbert;
    use candle_core::{DType, Device, Tensor};
    use candle_nn::VarBuilder;
    use candle_transformers::models::bert::{BertModel, Config};

    pub struct CandleBert {
        model: BertModel,
        device: Device,
        hidden: usize,
        max_positions: usize,
    }

    fn rt<E: std::fmt::Display>(what: &'static str) -> impl FnOnce(E) -> InferenceError {
        move |e| InferenceError::Runtime(format!("{what}: {e}"))
    }

    impl Backend for CandleBert {
        fn name(&self) -> &str {
            "candle-bert"
        }
        fn device(&self) -> DeviceKind {
            DeviceKind::Cpu
        }
        fn hidden_size(&self) -> usize {
            self.hidden
        }
        fn max_positions(&self) -> usize {
            self.max_positions
        }
        fn forward(&self, ids: &[Vec<u32>], pad_id: u32) -> Result<Vec<Vec<f32>>, InferenceError> {
            let width = ids.iter().map(Vec::len).max().unwrap_or(0);
            if ids.is_empty() || width == 0 {
                return Ok(Vec::new());
            }
            if width > self.max_positions {
                return Err(InferenceError::Runtime(
                    "sequence longer than the model accepts".into(),
                ));
            }
            let mut flat = Vec::with_capacity(ids.len() * width);
            let mut mask = Vec::with_capacity(ids.len() * width);
            for seq in ids {
                flat.extend_from_slice(seq);
                mask.extend(std::iter::repeat_n(1u32, seq.len()));
                for _ in seq.len()..width {
                    flat.push(pad_id);
                    mask.push(0);
                }
            }
            let shape = (ids.len(), width);
            let input = Tensor::from_vec(flat, shape, &self.device).map_err(rt("input"))?;
            let mask = Tensor::from_vec(mask, shape, &self.device).map_err(rt("mask"))?;
            let types = input.zeros_like().map_err(rt("types"))?;
            let out = self
                .model
                .forward(&input, &types, Some(&mask))
                .map_err(rt("forward"))?;
            let rows = out.to_vec3::<f32>().map_err(rt("output"))?;
            Ok(rows
                .into_iter()
                .zip(ids)
                .map(|(r, seq)| r.into_iter().take(seq.len()).flatten().collect())
                .collect())
        }
    }

    struct CandleModernBert(modernbert::ModernBert);

    impl Backend for CandleModernBert {
        fn name(&self) -> &str {
            "candle-modernbert"
        }
        fn device(&self) -> DeviceKind {
            DeviceKind::Cpu
        }
        fn hidden_size(&self) -> usize {
            self.0.config().hidden_size
        }
        fn max_positions(&self) -> usize {
            // what this runtime supports, not what the checkpoint advertises
            self.0.max_input_tokens()
        }
        fn special_tokens(&self) -> Option<SpecialTokens> {
            let c = self.0.config();
            Some(SpecialTokens {
                pad: c.pad_token_id,
                first: c.cls_token_id,
                last: c.sep_token_id,
                vocab_size: c.vocab_size,
            })
        }
        fn forward(&self, ids: &[Vec<u32>], pad_id: u32) -> Result<Vec<Vec<f32>>, InferenceError> {
            if pad_id != self.0.config().pad_token_id {
                return Err(InferenceError::Runtime(
                    "padding id differs from the model configuration".into(),
                ));
            }
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            self.0.forward(ids)
        }
    }

    pub struct CandleCpuFactory;

    impl BackendFactory for CandleCpuFactory {
        fn device(&self) -> DeviceKind {
            DeviceKind::Cpu
        }
        fn probe(&self) -> Result<(), String> {
            Ok(())
        }
        fn load(&self, pkg: &LoadedPackage) -> Result<Box<dyn Backend>, InferenceError> {
            match pkg.manifest.runtime.kind.as_str() {
                "candle-bert" => {}
                "candle-modernbert" => {
                    let config = modernbert::Config::parse(&pkg.config)?;
                    let model = modernbert::ModernBert::load(config, &pkg.weights)?;
                    return Ok(Box::new(CandleModernBert(model)));
                }
                _ => {
                    return Err(InferenceError::Unsupported(
                        "the candle backend only runs candle-bert and candle-modernbert packages"
                            .into(),
                    ));
                }
            }
            let device = Device::Cpu;
            let config: Config = serde_json::from_slice(&pkg.config)
                .map_err(|e| InferenceError::Runtime(format!("config.json: {e}")))?;
            let tensors = candle_core::safetensors::load_buffer(&pkg.weights, &device)
                .map_err(rt("weights"))?;
            let vb = VarBuilder::from_tensors(tensors, DType::F32, &device);
            // Hugging Face checkpoints come with and without the `bert.` prefix
            let model = BertModel::load(vb.clone(), &config)
                .or_else(|_| BertModel::load(vb.pp("bert"), &config))
                .map_err(rt("model"))?;
            Ok(Box::new(CandleBert {
                model,
                device,
                hidden: config.hidden_size,
                max_positions: config.max_position_embeddings,
            }))
        }
    }
}
