//! A bounded ModernBERT encoder for CPU (M5-E5).
//!
//! Adapted from `candle-transformers` 0.11.1, `src/models/modernbert.rs`
//! (Copyright the Candle authors, <https://github.com/huggingface/candle>, licensed under
//! MIT OR Apache-2.0; used here under Apache-2.0). Changes by the Kaiwen Memory project: the MLP
//! activation comes from the configuration instead of being fixed to GELU; every tensor is
//! required with its exact shape and none may be left over; unsupported configurations are
//! refused; rotary tables are built for the actual sequence length; masks use one additive
//! minimum; hidden states can be traced for validation. Behaviour is checked against
//! `transformers` (`tools/reference/granite_reference.py`).

use crate::InferenceError;
use candle_core::{D, DType, Device, Tensor};
use candle_nn::{LayerNorm, Linear, Module, ops};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// Longest input this runtime supports, special tokens included. Attention here is dense, so its
/// memory grows with the square of the length; only inputs up to this length were validated. It is
/// a property of this implementation, not of a checkpoint: `max_position_embeddings` is what the
/// checkpoint advertises (Granite: 32 768) and may be far larger.
pub const MAX_INPUT_TOKENS: usize = 512;

/// What the encoder reads from `config.json`. Nothing has a default: a missing value is an error.
#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub model_type: String,
    pub vocab_size: usize,
    pub hidden_size: usize,
    pub num_hidden_layers: usize,
    pub num_attention_heads: usize,
    pub intermediate_size: usize,
    pub max_position_embeddings: usize,
    pub layer_norm_eps: f64,
    pub hidden_activation: String,
    pub attention_bias: bool,
    pub mlp_bias: bool,
    pub norm_bias: bool,
    pub global_attn_every_n_layers: usize,
    pub global_rope_theta: f64,
    pub local_attention: usize,
    pub local_rope_theta: f64,
    pub pad_token_id: u32,
    pub cls_token_id: u32,
    pub sep_token_id: u32,
}

/// Keys of newer or different variants that would change the computation and are not implemented.
const REFUSED_KEYS: &[&str] = &["layer_types", "rope_parameters", "rope_scaling"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activation {
    Silu,
    Gelu,
}

fn refused(why: impl Into<String>) -> InferenceError {
    InferenceError::Unsupported(format!("ModernBERT: {}", why.into()))
}

fn rt<E: std::fmt::Display>(e: E) -> InferenceError {
    InferenceError::Runtime(format!("ModernBERT: {e}"))
}

impl Config {
    pub fn parse(bytes: &[u8]) -> Result<Self, InferenceError> {
        let raw: Value =
            serde_json::from_slice(bytes).map_err(|e| rt(format!("config.json: {e}")))?;
        if let Some(k) = REFUSED_KEYS
            .iter()
            .find(|k| raw.get(**k).is_some_and(|v| !v.is_null()))
        {
            return Err(refused(format!("configuration key {k:?} is not supported")));
        }
        let c: Config = serde_json::from_value(raw).map_err(|e| rt(format!("config.json: {e}")))?;
        c.activation()?;
        if c.model_type != "modernbert" {
            return Err(refused(format!("model_type {:?}", c.model_type)));
        }
        if c.attention_bias || c.mlp_bias || c.norm_bias {
            return Err(refused("bias terms are not supported"));
        }
        let sized = (1..=1_000_000).contains(&c.vocab_size)
            && (1..=4096).contains(&c.hidden_size)
            && (1..=64).contains(&c.num_hidden_layers)
            && (1..=64).contains(&c.num_attention_heads)
            && (1..=16_384).contains(&c.intermediate_size)
            && (1..=65_536).contains(&c.max_position_embeddings);
        if !sized
            || !c.hidden_size.is_multiple_of(c.num_attention_heads)
            || !(c.hidden_size / c.num_attention_heads).is_multiple_of(2)
        {
            return Err(refused("dimensions out of range"));
        }
        if c.global_attn_every_n_layers == 0
            || c.local_attention == 0
            || !c.local_attention.is_multiple_of(2)
        {
            return Err(refused("attention pattern out of range"));
        }
        let positive = |x: f64| x.is_finite() && x > 0.0;
        if !positive(c.layer_norm_eps)
            || !positive(c.global_rope_theta)
            || !positive(c.local_rope_theta)
        {
            return Err(refused("epsilon and rope theta must be positive"));
        }
        let ids = [c.pad_token_id, c.cls_token_id, c.sep_token_id];
        if ids.iter().any(|i| *i as usize >= c.vocab_size) {
            return Err(refused("a special token id is outside the vocabulary"));
        }
        Ok(c)
    }

    fn activation(&self) -> Result<Activation, InferenceError> {
        match self.hidden_activation.as_str() {
            "silu" => Ok(Activation::Silu),
            "gelu" => Ok(Activation::Gelu),
            other => Err(refused(format!("activation {other:?}"))),
        }
    }
}

struct Layer {
    /// Absent in layer 0 only.
    attn_norm: Option<LayerNorm>,
    qkv: Linear,
    out: Linear,
    mlp_norm: LayerNorm,
    wi: Linear,
    wo: Linear,
    local: bool,
}

pub struct ModernBert {
    config: Config,
    activation: Activation,
    embeddings: Tensor,
    embeddings_norm: LayerNorm,
    layers: Vec<Layer>,
    final_norm: LayerNorm,
}

/// Takes tensors out of the checkpoint: each one must exist, be BF16 or F32 and have the exact
/// shape. It is converted to F32, in which everything is computed.
struct Store(HashMap<String, Tensor>);

impl Store {
    fn take(&mut self, name: &str, shape: &[usize]) -> Result<Tensor, InferenceError> {
        let t = self
            .0
            .remove(name)
            .ok_or_else(|| rt(format!("missing tensor {name}")))?;
        if t.dims() != shape {
            return Err(rt(format!(
                "tensor {name} has shape {:?}, expected {shape:?}",
                t.dims()
            )));
        }
        if !matches!(t.dtype(), DType::BF16 | DType::F32) {
            return Err(rt(format!("tensor {name} has type {:?}", t.dtype())));
        }
        t.to_dtype(DType::F32).map_err(rt)
    }

    fn norm(&mut self, name: &str, c: &Config) -> Result<LayerNorm, InferenceError> {
        let w = self.take(&format!("{name}.weight"), &[c.hidden_size])?;
        Ok(LayerNorm::new_no_bias(w, c.layer_norm_eps))
    }

    fn linear(&mut self, name: &str, out: usize, inp: usize) -> Result<Linear, InferenceError> {
        let w = self.take(&format!("{name}.weight"), &[out, inp])?;
        Ok(Linear::new(w, None))
    }
}

impl ModernBert {
    /// `weights` are the bytes of a safetensors file with the tensor names of the Hugging Face
    /// `ModernBertModel` (no prefix).
    pub fn load(config: Config, weights: &[u8]) -> Result<Self, InferenceError> {
        let activation = config.activation()?;
        let c = &config;
        let (h, i) = (c.hidden_size, c.intermediate_size);
        let mut s =
            Store(candle_core::safetensors::load_buffer(weights, &Device::Cpu).map_err(rt)?);
        let embeddings = s.take("embeddings.tok_embeddings.weight", &[c.vocab_size, h])?;
        let embeddings_norm = s.norm("embeddings.norm", c)?;
        let mut layers = Vec::with_capacity(c.num_hidden_layers);
        for n in 0..c.num_hidden_layers {
            let p = format!("layers.{n}");
            layers.push(Layer {
                attn_norm: match n {
                    0 => None,
                    _ => Some(s.norm(&format!("{p}.attn_norm"), c)?),
                },
                qkv: s.linear(&format!("{p}.attn.Wqkv"), 3 * h, h)?,
                out: s.linear(&format!("{p}.attn.Wo"), h, h)?,
                mlp_norm: s.norm(&format!("{p}.mlp_norm"), c)?,
                wi: s.linear(&format!("{p}.mlp.Wi"), 2 * i, h)?,
                wo: s.linear(&format!("{p}.mlp.Wo"), h, i)?,
                local: n % c.global_attn_every_n_layers != 0,
            });
        }
        let final_norm = s.norm("final_norm", c)?;
        if !s.0.is_empty() {
            let mut left: Vec<_> = s.0.keys().cloned().collect();
            left.sort();
            return Err(rt(format!("unexpected tensors: {}", left.join(", "))));
        }
        Ok(Self {
            config,
            activation,
            embeddings,
            embeddings_norm,
            layers,
            final_norm,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The smaller of [`MAX_INPUT_TOKENS`] and the checkpoint's positional capacity.
    pub fn max_input_tokens(&self) -> usize {
        self.config.max_position_embeddings.min(MAX_INPUT_TOKENS)
    }

    /// Cosine and sine of the rotary position angles for `len` positions, `head_dim / 2` wide.
    fn rope_table(&self, theta: f64, len: usize) -> candle_core::Result<(Tensor, Tensor)> {
        let dim = self.config.hidden_size / self.config.num_attention_heads;
        let inv: Vec<f32> = (0..dim)
            .step_by(2)
            .map(|i| 1.0 / (theta as f32).powf(i as f32 / dim as f32))
            .collect();
        let angles: Vec<f32> = (0..len)
            .flat_map(|p| inv.iter().map(move |f| p as f32 * f))
            .collect();
        let angles = Tensor::from_vec(angles, (len, dim / 2), &Device::Cpu)?;
        Ok((angles.cos()?, angles.sin()?))
    }

    /// Additive attention mask `(batch, 1, len, len)`: zero where a query may see a key, the
    /// smallest `f32` where the key is padding or, with `window`, further away than that.
    fn mask(lengths: &[usize], len: usize, window: Option<usize>) -> candle_core::Result<Tensor> {
        let mut m = Vec::with_capacity(lengths.len() * len * len);
        for real in lengths {
            for i in 0..len {
                for j in 0..len {
                    let seen = j < *real && window.is_none_or(|w| i.abs_diff(j) <= w);
                    m.push(if seen { 0.0 } else { f32::MIN });
                }
            }
        }
        Tensor::from_vec(m, (lengths.len(), 1, len, len), &Device::Cpu)
    }

    fn run(
        &self,
        ids: &[Vec<u32>],
        mut trace: Option<&mut Vec<Tensor>>,
    ) -> candle_core::Result<Tensor> {
        let c = &self.config;
        let len = ids.iter().map(Vec::len).max().unwrap_or(0);
        let lengths: Vec<usize> = ids.iter().map(Vec::len).collect();
        let flat: Vec<u32> = ids
            .iter()
            .flat_map(|s| {
                s.iter()
                    .copied()
                    .chain(std::iter::repeat_n(c.pad_token_id, len - s.len()))
            })
            .collect();
        let (b, h, heads) = (ids.len(), c.hidden_size, c.num_attention_heads);
        let head = h / heads;
        let flat = Tensor::from_vec(flat, b * len, &Device::Cpu)?;
        let x = self
            .embeddings
            .index_select(&flat, 0)?
            .reshape((b, len, h))?;
        let mut x = self.embeddings_norm.forward(&x)?;
        if let Some(t) = trace.as_deref_mut() {
            t.push(x.clone());
        }
        let global = (
            self.rope_table(c.global_rope_theta, len)?,
            Self::mask(&lengths, len, None)?,
        );
        let local = (
            self.rope_table(c.local_rope_theta, len)?,
            Self::mask(&lengths, len, Some(c.local_attention / 2))?,
        );
        let scale = (head as f64).powf(-0.5);
        for layer in &self.layers {
            let ((cos, sin), mask) = if layer.local { &local } else { &global };
            let normed = match &layer.attn_norm {
                Some(n) => n.forward(&x)?,
                None => x.clone(),
            };
            let qkv = layer
                .qkv
                .forward(&normed)?
                .reshape((b, len, 3, heads, head))?
                .permute((2, 0, 3, 1, 4))?;
            let q = candle_nn::rotary_emb::rope(&qkv.get(0)?.contiguous()?, cos, sin)?;
            let k = candle_nn::rotary_emb::rope(&qkv.get(1)?.contiguous()?, cos, sin)?;
            let v = qkv.get(2)?.contiguous()?;
            let att = (q * scale)?.matmul(&k.transpose(D::Minus2, D::Minus1)?.contiguous()?)?;
            let att = ops::softmax(&att.broadcast_add(mask)?, D::Minus1)?;
            let att = att
                .matmul(&v)?
                .transpose(1, 2)?
                .contiguous()?
                .reshape((b, len, h))?;
            x = (x + layer.out.forward(&att)?)?;
            let parts = layer
                .wi
                .forward(&layer.mlp_norm.forward(&x)?)?
                .chunk(2, D::Minus1)?;
            let act = match self.activation {
                Activation::Silu => ops::silu(&parts[0])?,
                Activation::Gelu => parts[0].gelu_erf()?,
            };
            x = (x + layer.wo.forward(&(act * &parts[1])?)?)?;
            if let Some(t) = trace.as_deref_mut() {
                t.push(x.clone());
            }
        }
        self.final_norm.forward(&x)
    }

    fn check(&self, ids: &[Vec<u32>]) -> Result<(), InferenceError> {
        if ids.is_empty() || ids.iter().any(Vec::is_empty) {
            return Err(rt("empty input"));
        }
        if ids.iter().any(|s| s.len() > self.max_input_tokens()) {
            return Err(rt("sequence longer than this runtime supports"));
        }
        if ids
            .iter()
            .flatten()
            .any(|i| *i as usize >= self.config.vocab_size)
        {
            return Err(rt("token id outside the vocabulary"));
        }
        Ok(())
    }

    /// Rows of one batch element: its real tokens only.
    fn rows(t: &Tensor, ids: &[Vec<u32>]) -> candle_core::Result<Vec<Vec<f32>>> {
        ids.iter()
            .enumerate()
            .map(|(n, s)| {
                t.get(n)?
                    .narrow(0, 0, s.len())?
                    .flatten_all()?
                    .to_vec1::<f32>()
            })
            .collect()
    }

    /// Final hidden states: per sequence `tokens * hidden_size` floats.
    pub fn forward(&self, ids: &[Vec<u32>]) -> Result<Vec<Vec<f32>>, InferenceError> {
        self.check(ids)?;
        let out = self.run(ids, None).map_err(rt)?;
        Self::rows(&out, ids).map_err(rt)
    }

    /// For validation: the normalised embeddings, the output of every layer, then the final
    /// hidden states, each in the layout of [`Self::forward`].
    pub fn trace(&self, ids: &[Vec<u32>]) -> Result<Vec<Vec<Vec<f32>>>, InferenceError> {
        self.check(ids)?;
        let mut states = Vec::new();
        let last = self.run(ids, Some(&mut states)).map_err(rt)?;
        states.push(last);
        states
            .iter()
            .map(|t| Self::rows(t, ids).map_err(rt))
            .collect()
    }
}
