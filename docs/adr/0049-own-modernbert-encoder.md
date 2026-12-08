# ADR-0049: A bounded ModernBERT encoder of our own

> **Status:** Accepted with conditions (maintainer, 2026-12-08) · **Date:** 2026-12-08

## Context

Granite Embedding 97M R2 is a ModernBERT checkpoint with SiLU. The ModernBERT module of `candle-transformers` 0.11.1 fixes the MLP to GELU and loads an attention norm optionally, so it would return plausible but wrong vectors, and could skip a misnamed norm silently.

## Decision

Keep a small encoder in `memory-inference`, adapted from the Candle module with its notice, on the existing `candle` feature: activation from the configuration (`silu` or `gelu`, others refused), every tensor required with its exact shape and none left over, unsupported configurations refused, BF16 or F32 weights computed in F32. Special-token ids come from the configuration and are checked against the tokenizer; no padding id is ever guessed.

## Conditions of acceptance (maintainer, 2026-12-08)

- **512 tokens is the maximum input of this backend** (`MAX_INPUT_TOKENS`). Attention is dense and quadratic, and only inputs up to this length were validated. The checkpoint advertises 32 768 positions; that is not what the runtime supports. A manifest asking for more is refused, and `forward` and `trace` refuse longer inputs before any attention tensor is allocated. Long context needs its own design and validation.
- No production model or retrieval default changes; both validated models are retained.

## Alternatives

- Use the Candle module unchanged: wrong results.
- Patch the registry source or vendor the crate: not reproducible, or a large maintenance surface.
- Wait for an upstream option: no date.
- ONNX Runtime: deferred by the maintainer.

## Trade-offs

About 350 lines to maintain; upstream fixes are not inherited. Only the exact variant implemented is accepted; another ModernBERT checkpoint may need work and needs its own numerical validation.

## Verification

Synthetic strict-loading tests in CI (`m5e_modernbert.rs`); numerical comparison with `transformers` on the pinned model, including layer states and a GELU negative control (`m5e_granite.rs`, run manually; [report](../reports/M5-E5-GRANITE.md)).
