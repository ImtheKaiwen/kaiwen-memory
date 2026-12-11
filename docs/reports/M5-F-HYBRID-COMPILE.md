# M5-F: hybrid retrieval inside the Context Compiler (internal, experimental)

> **Status:** implemented as an internal experimental path, 2026-12-11. No adapter (daemon, CLI, MCP, SDK) offers it; **lexical remains the default** of `compile_context`. Quality, model choice and any threshold wait for the independent v2 evaluation. Contracts: [M5-F2-RECEIPT-DESIGN](../M5-F2-RECEIPT-DESIGN.md), [M5-F3-ABSTENTION-CONTRACT](../M5-F3-ABSTENTION-CONTRACT.md).

## What exists

`MemoryService::compile_context_hybrid(p, ws, input, &HybridCompile)` runs the ordinary compilation with the optional candidates of a task or detailed query chosen by fused lexical and dense retrieval:

1. The query is embedded once, before any read (inference never runs inside the retry loop).
2. **Compile eligibility, not search eligibility.** Both channels are read by `hybrid_search` in one read transaction with the compiler's own eligibility (project plus workspace-level records, deliverable supports, current validity, the destination's minimum privacy). Evidence statistics (`evidence-1`) are counted over that same set.
3. **One snapshot.** The read carries the workspace commit head and the policy revision; the compiler's snapshot must show the same head and revision, else the candidates are read again (three attempts, then `WORKSPACE_CHANGING`).
4. Fusion (plain RRF or evidence-aware RRF) is the existing code (`fuse_hits`, shared with `search_fused`).
5. **Qualification (no invented threshold).** A candidate qualifies through a counted lexical rank or identifier protection. A dense-only candidate does not enter unless the explicit synthetic strategy `DenseOnly::Include` is set. The M5-F3 pipeline then runs the rejection rule (only `KeepAll` exists), which can touch optional candidates only.
6. The qualified order replaces the full-text matching of the snapshot; the compiler's selection (mandatory pinned records first, dependency closure, whole groups within the budget, deterministic order) is unchanged. A pinned record or a dependency support never depends on retrieval or abstention; a query that nothing matches yields a package of mandatory material with `abstained = true`.
7. **Fallback.** An unavailable query embedding, an unavailable dense channel or an incomplete index (default policy) gives the ordinary lexical package; the receipt says why (`dense = unavailable | incomplete_refused`, `fallback_reason`). Fallback is not abstention.

## Receipt

`Receipt.retrieval` (absent for the lexical compiler) holds strategy, rule, requested and used space, k, depth, channel states, fallback reason, `dense_complete`, `abstained` and the qualification rule name and version. `Item.provenance` holds lexical rank, dense rank, `lexical_counted` and `protected` for optional records only. Never stored: query text, vectors, scores. `COMPILER_VERSION` is now `dacc-6` (older baselines get a full package with `compiler_changed`).

- **Delta.** A delta is allowed only if the retrieval block (except `abstained`) equals the base's; any difference, including lexical versus fused, a failed channel or another rule, gives a full package with `retrieval_changed`.
- **Narrowing.** `inspect_receipt` returns provenance, `abstained` and `dense_complete` only when the reader's destination and grant equal those of the compilation, the policy revision is unchanged and nothing was removed from the view; otherwise all are withheld (`withheld` names the reason).
- **Replay** renders the recorded items; it takes no embedder and never embeds, searches or ranks.

## Evidence (`crates/memory-storage/tests/m5f_compile.rs`, 9 tests, real vault and service, synthetic data, deterministic fake embedder)

Lexical compiler unchanged and without a block; fused order and provenance, no score or query text in the receipt; dense-only exclusion and the explicit synthetic inclusion; **hidden (local_only) records that match the query better change no item, order, provenance, retrieval block or abstention**; pinned and dependency records independent of retrieval, and abstention keeps the mandatory record; lexical fallback and incomplete-index refusal reported; `retrieval_changed` for lexical, failed channel and another rule, and a delta for the same retrieval; replay exact, provenance withheld after a delivered record is withdrawn; a commit between the candidate read and the snapshot is never mixed. Mutation checks: removing the head/revision comparison and removing the `retrieval_changed` rule each fail a test.

## Independent review (2026-12-11) and what changed

An independent read-only review found no privacy leak and five important deviations, all fixed with tests: (1) exclusions and `complete` were lost on the fused path (the full-text clauses now stay in the snapshot to report matches that may not be delivered; a match with an undeliverable support is reported exactly as the lexical compiler reports it); (2) the delta key now includes identifier protection, the evidence share and whether dense-only candidates may enter; (3) narrowing now also covers archiving, supersession or invalidation of a delivered item, and the withheld reason is the stable `provenance_withheld`; (5) when writes keep landing the compilation degrades to the lexical package with `fallback_reason = workspace_changing` instead of failing, and a store failure of the candidate read is the same kind of fallback. (4) **Corrected (maintainer, 2026-12-11):** replay no longer requires the current compiler version. `REPLAYABLE_COMPILERS = [dacc-5, dacc-6]`: replay rebuilds the text from immutable revisions with the renderer (not the compiler, model, space or retrieval strategy), still under current authorization and redaction, and the recorded text hash decides `exact` versus `partial`. Only an unknown version is `unavailable`. A confirmed dacc-5 BASELINE is an incompatible baseline: the next compile is a full package with `compiler_changed` (accepted). Test: `a_dacc_5_receipt_still_replays_exactly_...`.
Known and left: the fused lexical channel uses the plain query clauses at depth 50 (no prefix expansion, profile `fts_limit` not applied), and a pinned record that is also a candidate is judged as an optional candidate for `abstained`.

## Not done

- No real embedding model was run; no quality measurement; no threshold, no real rejection rule, no model or strategy choice (need the independent v2 data).
- No adapter exposure; the end-to-end request deadline (embedding wait is bounded only for lock acquisition) must exist before any exposure.
- Detailed profile with `include_historical`, and delta with historical records, were not specially tested on the fused path.
