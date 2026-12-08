# M5-E step 2: Granite Embedding 97M R2 against E5 Small

> **Status:** **accepted** (maintainer, 2026-12-08: Granite is a credible alternative, not a demonstrated overall winner). No default changes; lexical search stays the default and dense retrieval stays experimental and unexposed. · **Date:** 2026-12-08

## What was done

- The approved 11 files (220 240 069 bytes) of `ibm-granite/granite-embedding-97m-multilingual-r2` at `d0638e6c9b1f30388df3fd3187951b547c422883` were downloaded once, outside the repository. Every size and upstream hash matched (SHA-256 for the two LFS files, git blob hash for the other nine). The package pins a SHA-256 for every file, keeps the upstream `LICENSE` and `README.md`, and adds the [notice](../model-notices/granite-embedding-97m-multilingual-r2.NOTICE.txt) with the GPT-OSS tokenizer attribution. Package digest `9a1f143cb95cc521c4834c0bf0e2fbdd5f04d15e4b4596c5ac8cf3edc99dddba`.
- A bounded ModernBERT encoder in `memory-inference` ([ADR-0049](../adr/0049-own-modernbert-encoder.md), Proposed), runtime kind `candle-modernbert` (about 370 lines, more than the preflight estimate of 150, because of strict loading, configuration checks and tracing). No new dependency, no schema or storage change.
- Padding id: taken from the model configuration and checked against the tokenizer, together with the opening and closing tokens. The previous silent fallback to 0 is removed. E5 behaviour is unchanged (its 7 real-model tests pass).

## Input limit (added before merge)

The reviewed implementation accepted any length up to the checkpoint's 32 768 positions, with dense quadratic attention. It now supports at most **512 tokens**: larger manifest limits are refused, and `forward` and `trace` refuse longer inputs before allocating (`m5e_modernbert.rs`). Both embedding-space identities are unchanged (asserted in the real-model tests: Granite `spc_e359730378c3bcd1e35d98f9b8d49929`, E5 `spc_9a6298da5a0f2ce4c515253e7d267a2a`) and the Granite package is unchanged. The quality and speed measurements below were not repeated.

## Numerical acceptance: passed

Reference: `transformers` 4.57.1, `torch` 2.7.0, CPU, float32, eager attention, offline, no remote code (`tools/reference/granite_reference.py`). Tolerances were committed (`e4cf34b`) before the first comparison.

| Check | Result |
|---|---|
| Token ids, 30 synthetic cases (Turkish, English, mixed, code, identifiers, empty, lengths 3 to 513 around the local window and the limit) | identical |
| Final vectors | worst cosine 1.000000000, largest component error 2.5e-7 |
| Hidden states (8 cases, embeddings, 12 layers, final norm) | worst token cosine 0.99999999; largest absolute error 0.12 in states 10 to 12, whose values reach about 3 000 (relative about 4e-5); final state 4.3e-3 |
| Padded batches (with a 512-token member) against single | worst cosine 1.000000000, largest component error 1.8e-7 |
| GELU negative control | cosine 0.793 to 0.972; all 21 tested cases fail the 0.9999 bound |
| Flipped byte in weights, tokenizer or configuration | refused at open and at reload (`model_integrity`) |
| Unload and reload | bit-identical |

## Retrieval quality

Exact FP32 retrieval, 384 dimensions, separate spaces, existing chunking, 512 tokens. Nothing was tuned. One run per model on each frozen set; heldout-v1 is smoke evidence only. Both sets are small and written by the harness author. Raw reports: `data/m5e-step2-eval-*.json`. Safety for both models: 0 violations, 0 leaks, 0 interference.

Each cell is recall@5 / nDCG@5 / MRR.

**dev-v1** (38 records, 42 queries)

| Group (queries with an answer) | BM25 | E5 Small | Granite |
|---|---|---|---|
| All (33) | .788 / .770 / .765 | **1.000 / .955 / .940** | .970 / .938 / .939 |
| Turkish (16) | .750 / .714 / .703 | **1.000 / .977 / .969** | .938 / .906 / .906 |
| English (15) | .800 / .798 / .800 | 1.000 / .926 / .902 | 1.000 / **.963 / .967** |
| TR to EN (2) | 0 / 0 / 0 | 1.000 / **.815 / .750** | 1.000 / .750 / .667 |
| EN to TR (2) | 0 / 0 / 0 | 1.000 / .443 / .267 | 1.000 / **1.000 / 1.000** |
| Identifier success | 4 of 4 | 4 of 4 | **3 of 4** |
| Abstention (9) | 3 | 0 | 0 |

**heldout-v1** (69 records, 90 queries; smoke only)

| Group (queries with an answer) | BM25 | E5 Small | Granite |
|---|---|---|---|
| All (76) | .763 / .734 / .727 | .898 / .877 / .885 | .961 / .931 / .931 |
| Turkish (35) | .686 / .658 / .649 | .907 / .863 / .865 | .971 / .889 / .874 |
| English (35) | .800 / .764 / .759 | .886 / .888 / .899 | .943 / .961 / .976 |
| TR to EN (5) | 0 / 0 / 0 | .400 / .212 / .187 | 1.000 / .539 / .383 |
| EN to TR (5) | 0 / 0 / 0 | .400 / .286 / .292 | 1.000 / 1.000 / 1.000 |
| Identifier success | 8 of 8 | 8 of 8 | **7 of 8** |
| Abstention (14) | 5 | 0 | 0 |

Where Granite is worse: identifiers (one miss on each set), dev-v1 short queries (recall@5 .50 against 1.00, 2 queries), heldout synonym and paraphrase (.83 against 1.00, 6 queries). Neither model abstains.

**Reading:** on the development set, the one meant for choices, E5 Small is slightly ahead overall; the large Granite advantage is cross-lingual, mainly on heldout-v1, with five queries per direction. This is a signal, not a decision.

## Resources

Same machine (16 logical CPUs, release build, CPU), alternating runs. Round 1 was 2 to 3 times slower for **both** models (unexplained machine load), so speed figures are the ranges of rounds 2 and 3; all three rounds are in `data/m5e-step2-bench-*.json`. No network endpoint was observed.

| Measure | E5 Small | Granite |
|---|---|---|
| Installed package | 487.7 MB | 220.2 MB |
| Open (verify, read, build), files in the OS cache | 1.00 to 1.09 s | 0.89 to 0.92 s |
| Reload and first embedding | 1.02 to 1.12 s | 0.88 to 1.00 s |
| Retained working set while loaded | about 715 to 728 MiB | about 420 to 428 MiB |
| Peak working set | 1 177 MiB | 836 MiB |
| Same query text, p50 / p95 (16 and 14 tokens) | 17.9 to 18.4 / 26 to 27 ms | 13.7 to 13.9 / 14 to 15 ms |
| 45-token document, p50 | 24.8 to 27.4 ms | 25.1 to 26.2 ms |
| Same 1 000-character chunks per second (304 and 329 tokens) | 5.3 to 5.7 | 4.3 to 4.7 |
| 512 tokens, batch 1 and 8, tokens per second | 1 004 to 1 279 | 1 113 to 1 218 |

Not a cold-disk start. The same-text chunks are repetitive synthetic text. Granite indexes the same characters about 15 to 20 % more slowly and uses about 40 % less retained memory.

## Verdict and recommendation

- **Granite is a credible alternative to E5 Small**: numerically verified, under half the package size, clearly less memory, similar speed, better cross-lingual results. It is not shown to be better overall: identifiers are weaker and dev-v1 does not favour it.
- **Do not change any default.** The independent v2 evaluation decides; identifier matching has to be covered by lexical retrieval (M5-F, not started).
- **E5 Base and Qwen3: not justified now.** Both cost more memory and time than either small model, and the current sets cannot separate close candidates. Revisit if v2 shows a quality gap that neither small model closes.

## Limitations and open items

- Inputs above 512 tokens and Granite's long context are not evaluated. Only CPU on one Windows machine; other platforms run the synthetic tests only (CI has no model).
- `model.sig` upstream was not downloaded or verified.
- Unchanged and open: end-to-end query deadline before any adapter exposes dense retrieval, Q5 (lexical, compilation) and Q6, the intermittent Windows writer timeouts and CI timing failures, the purge-test intermittency, and the independent v2 evaluation. At `d553367` (PR #16) the Windows job failed again on the same fixture write (`add_relation: Timeout`, [run 48075368585](https://github.com/ImtheKaiwen/kaiwen-memory/actions/runs/48075368585)) before reaching the Candle steps; unresolved, and a later pass does not resolve it.
