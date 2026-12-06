//! Pooling and normalisation of token embeddings into one vector. Pure functions.

use crate::InferenceError;

/// Token embeddings of one sequence: `tokens * dim` floats, row-major, plus the attention mask.
pub struct Sequence<'a> {
    pub hidden: &'a [f32],
    pub dim: usize,
    pub mask: &'a [u32],
}

pub fn pool(kind: &str, s: &Sequence<'_>) -> Result<Vec<f32>, InferenceError> {
    let tokens = s.mask.len();
    if s.dim == 0 || tokens == 0 || s.hidden.len() != tokens * s.dim {
        return Err(InferenceError::Runtime(
            "hidden states do not match the mask".into(),
        ));
    }
    let attended = s.mask.iter().filter(|m| **m != 0).count();
    if attended == 0 {
        return Err(InferenceError::Runtime("empty sequence".into()));
    }
    let row = |i: usize| &s.hidden[i * s.dim..(i + 1) * s.dim];
    match kind {
        "cls" => Ok(row(0).to_vec()),
        "last-token" => {
            let last = s.mask.iter().rposition(|m| *m != 0).expect("attended > 0");
            Ok(row(last).to_vec())
        }
        "mean" => {
            let mut out = vec![0f32; s.dim];
            for i in (0..tokens).filter(|i| s.mask[*i] != 0) {
                for (o, v) in out.iter_mut().zip(row(i)) {
                    *o += *v;
                }
            }
            let n = attended as f32;
            out.iter_mut().for_each(|o| *o /= n);
            Ok(out)
        }
        other => Err(InferenceError::Unsupported(format!(
            "pooling {other:?} is not supported"
        ))),
    }
}

/// L2 normalisation in place. A zero or non-finite vector is an error, never a silent zero.
pub fn normalize(kind: &str, v: &mut [f32]) -> Result<(), InferenceError> {
    if v.iter().any(|x| !x.is_finite()) {
        return Err(InferenceError::Runtime(
            "the model produced a non-finite value".into(),
        ));
    }
    match kind {
        "none" => Ok(()),
        "l2" => {
            let norm = v
                .iter()
                .map(|x| (*x as f64) * (*x as f64))
                .sum::<f64>()
                .sqrt();
            if norm < 1e-12 {
                return Err(InferenceError::Runtime(
                    "the model produced a zero vector".into(),
                ));
            }
            v.iter_mut().for_each(|x| *x = (*x as f64 / norm) as f32);
            Ok(())
        }
        other => Err(InferenceError::Unsupported(format!(
            "normalization {other:?} is not supported"
        ))),
    }
}
