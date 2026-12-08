# Granite Embedding 97M Multilingual R2: metadata and implementation preflight

> **Status:** preflight only, for approval. **No model weight or tokenizer was downloaded, no dependency added, no code changed.** Read on 2026-12-08: the public Hugging Face API and small configuration files at the pinned revision, the model card, `candle-transformers` / `candle-nn` 0.11.1 sources already in the local registry, and `transformers` v4.56.2 `modeling_modernbert.py`. · **Date:** 2026-12-08

## Maintainer approval (2026-12-08)

Reviewed head `ce67438`. Approved: the download of exactly the 11 files below (220 240 069 bytes) at the pinned revision, with every size and upstream hash checked and a SHA-256 pinned for every installed file; weights kept outside the repository; the bounded implementation in `memory-inference` on the existing Candle feature, with Candle's notices kept; offline numerical validation against the installed Transformers and PyTorch; then comparison with E5 Small FP32. Not approved: other artifacts, new dependencies, ONNX or native runtimes, schema or default changes, or merging the implementation PR. The text below records the preflight as reviewed.

## Identity and licence

- `ibm-granite/granite-embedding-97m-multilingual-r2`, revision `d0638e6c9b1f30388df3fd3187951b547c422883` (also the head of `main` when read), not gated.
- **Apache-2.0** (card metadata and a `LICENSE` file in the repository).
- **Tokenizer attribution** (model card): derived from the GPT-OSS tokenizer of OpenAI (`openai/gpt-oss-120b`, revision `b5c939de8f754692c1647ca79fbf85e8c1e70f8a`), pruned to 180 000 tokens, Apache-2.0. The package notice must carry this.

## Download manifest

Source URL pattern: `https://huggingface.co/ibm-granite/granite-embedding-97m-multilingual-r2/resolve/<revision>/<path>`. LFS files have an upstream SHA-256; the others only a git blob SHA-1, which is checked after download (their SHA-256 is then computed and pinned).

| Path | Bytes | Upstream hash | Use |
|---|---|---|---|
| `model.safetensors` | 194 889 568 | SHA-256 `f3ea88b230492811046145513710e76b4cc8c2ad49e8708da0e7247e548903be` | weights (BF16) |
| `tokenizer.json` | 25 301 672 | SHA-256 `4f2842d568e2724370aec203652a42ac783c7937f8347a1a2cc7506d71f1582f` | tokenizer |
| `config.json` | 1 216 | blob `774645fd28bb27f79c33a67f7051256ed2fa9a09` | config |
| `tokenizer_config.json` | 12 860 | blob `6a228fd8b96ac3833a7878c92653c9dc4f85ac5d` | reference |
| `special_tokens_map.json` | 871 | blob `d1a49f7ece7a2cf8ba21f77d97b2413e142ab73b` | reference |
| `1_Pooling/config.json` | 313 | blob `95356aec72a5451eb362f23b30543efa547221e2` | reference |
| `modules.json` | 349 | blob `952a9b81c0bfd99800fabf352f69c7ccd46c5e43` | reference |
| `config_sentence_transformers.json` | 283 | blob `3ab1bc63caa3ea50028214685fad2b278d49ca2b` | reference |
| `sentence_bert_config.json` | 60 | blob `4cf43a4f6f3e8493efb2bba6fbea420216221110` | reference |
| `LICENSE` | 11 358 | blob `d645695673349e3947e8e5ae42332d0ac3164cd7` | licence |
| `README.md` | 21 519 | blob `08630d438f93bdd14a87ed172830c8a6079613a3` | attribution |

**Total: 11 files, 220 240 069 bytes (about 220 MB).** Not downloaded: ONNX, OpenVINO, `model.sig` (an upstream signature; verifying it would need new tooling, so it is not claimed). Installed package about 220 MB; about 0.45 GB with the source copy. Free disk when read: 6 GB.

## Model facts (from the configuration)

ModernBertModel, 12 layers, hidden 384, 12 heads (32 each), MLP 1536 with gate, `hidden_activation: silu`, no biases, `norm` epsilon 1e-5, vocabulary 180 000, `dtype: bfloat16`, 32 768 positions. Global attention in layers 0, 3, 6, 9; local elsewhere with window 128 (distance at most 64). RoPE theta 150 000 (global layers) and 160 000 (local layers). CLS `<|startoftext|>` 179 934, pad `<|endoftext|>` 179 935, closing `<|return|>` 179 938. CLS pooling, then L2 normalisation; **query and document prompts are empty**.

## Candle 0.11.1 against the official implementation

| Point | Candle `models/modernbert.rs` | Reference | Finding |
|---|---|---|---|
| MLP activation | `gelu_erf` hard-coded; no activation field in its config | `ACT2FN[hidden_activation]`, here SiLU | **Wrong for this checkpoint.** It would load and return plausible but incorrect vectors |
| RoPE | halves convention (`candle_nn::rotary_emb::rope`), separate global and local theta | `rotate_half`, same | matches by reading |
| Layer pattern | local when `layer % 3 != 0` | same | matches |
| Local window | `abs(i - j) > 64` masked | `<= 64` kept | matches |
| Padding mask | additive `f32::MIN` columns, plus `-inf` outside the window | additive minimum, window filled with the minimum | equivalent for real tokens by reading; batched against single inputs must be tested |
| Layer 0 attention norm | loaded with `.ok()` (absent means none) | identity in layer 0 only | works, but a misnamed norm in another layer would be skipped **silently** |
| Attention | dense, softmax in f32 | eager equivalent | matches; no flash or fused path on CPU |
| BF16 weights | `VarBuilder` converts to the requested dtype | | load with `DType::F32`: FP32 computation |
| Tensor names | expects a `model.` prefix | | names in the checkpoint **unknown** (the safetensors header was not read); remap if needed and require every tensor to be used |

"Matches by reading" is not validation.

## Smallest implementation scope (if approved)

In `memory-inference`, behind the existing `candle` feature; no new dependency, no storage or schema change, nothing in adapters or defaults.

1. A small ModernBERT encoder of our own (about 150 lines, adapted from the Candle module, with its licence notice): activation read from the configuration and **refused if unknown**, every attention norm required except layer 0, unused or missing tensors are errors.
2. Manifest: runtime kind `candle-modernbert` (format stays safetensors).
3. Tokenizer: the pad id comes from the package configuration. Today the JSON tokenizer looks for `[PAD]` or `<pad>` and otherwise uses 0, which would be wrong here (masked, but not to be relied on); it also becomes an error instead of 0. Check that the pinned `tokenizers` with `fancy-regex` loads this tokenizer and yields the reference token ids, with the expected first and last special tokens.
4. Space: its own identity (weights and tokenizer hashes, runtime, pooling `cls`, templates `{text}`, precision `f32` computation from BF16 weights, 384 dimensions), never mixed with the E5 space. Stored vectors stay FP32; retrieval stays exact.
5. `max_tokens` 512 as for E5, **not** 32 768; chunking unchanged (1 000 characters). Longer inputs are out of this comparison.

## Numerical validation

Reference: the official `transformers` implementation, which is **already installed on this machine** (transformers 4.57.1, torch 2.7.0; the model was saved with 4.56.2; `sentence-transformers` is not installed and not needed). It runs offline from the verified local files (`HF_HUB_OFFLINE=1`, telemetry disabled, eager attention, CPU, float32), applying CLS pooling and L2 normalisation as in the card. Its versions are recorded with the outputs; the reference script and synthetic inputs go into the repository, not the weights.

Inputs: Turkish, English, mixed and code snippets; one token of content; 64, 65, 129, 200 and 512 tokens (around the local window); truncation; padded batches of very different lengths. Checks: identical token ids; hidden states and final vectors; **accept only if every final vector has cosine at least 0.9999 and the largest component difference is reported**; batch equals single within the same bound. A negative control runs the unmodified GELU path once and must fail, which shows that the check can see the difference. Stop if validation fails.

## Evaluation (after validation)

Against the E5 Small FP32 reference, exact retrieval, separate spaces: Turkish, English and cross-lingual retrieval (dev-v1 for any choice, heldout-v1 once as smoke evidence); query latency p50 and p95; document indexing throughput for the M5-C token and batch cells; cold start; retained and peak memory (not known for this model; require 3 GB free); package size. E5 figures from M5-C and M5-D are reused where the conditions match, and a difference in conditions is stated. The v1 sets are small and written by the harness author: **no production default without the independent v2 evaluation.**

## Disk, if more space is needed

Nothing has to be deleted for this step. Disposable build output, rebuilt by Cargo: `target/debug` 17 GB (of which `incremental` 3.4 GB) and `target/release` 1.4 GB. Retained and not to be deleted: approved model packages, and benchmark fixtures and results.
