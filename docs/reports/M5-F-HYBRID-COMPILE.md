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
Known and left: the fused lexical channel uses the plain query clauses at depth 50 (no prefix expansion, profile `fts_limit` not applied). (The pinned-candidate issue is fixed by WP-01, below.)

## WP-01 finalization (2026-12-12)

**Roles, rejection and abstention.** The rejection rule now runs on candidates of the compiler's snapshot (same head and policy revision), after the final destination is known, with roles from `mandatory_records` (exactly the mandatory material `select` delivers to that destination): a pinned candidate in it is mandatory and a support of a delivered pinned record is a dependency; a hidden or undeliverable pinned record gives no candidate a role (interference test); the rule cannot reject either and neither counts for `abstained`. Every other qualified candidate is optional; a rejected support of a kept optional record still comes as its dependency (closure). `abstained` is `Some(true|false)` only for a full retrieval (no optional candidate left), `None` under partial retrieval and for every fallback (unavailable channel, refused incomplete index, store failure, `workspace_changing`, `query_deadline_exceeded`). Budget omission stays `complete = false` with `budget` exclusions, never abstention. The rendered text is unchanged, so `COMPILER_VERSION` stays `dacc-6`.

**Authentic `dacc-5` compatibility.** `tests/data/dacc5/` holds a synthetic vault written by the pre-PR-51 compiler at `831efe4` (schema 16; generator and recipe beside it). The current code upgrades a copy to 17 and: replays both legacy receipts exactly without reaching any search, snapshot or graph read and with no embedder in the API; withholds a record narrowed to `local_only` from the SAME agent that compiled the receipt (and all `trusted_agents` records when its provider drops to `external`; no replay at all after its workspace read is revoked); never returns a redacted record's title or content; gives a confirmed legacy baseline a full package with `compiler_changed`. Unknown compiler versions and unsupported policy versions stay `unavailable` (`replay_supported`, unit test). No production trigger was changed.

**Real models.** `crates/memory-inference/tests/wp01_real_compile.rs` runs the whole path over the installed Multilingual E5 Small and Granite Embedding 97M Multilingual R2 packages (nothing downloaded): package verification, space parameters from the manifest, indexing with the existing worker (7 of 7), real query vectors, fused selection with the pinned record, dependency closure, a hard token budget, receipt metadata, exact replay with the model unloaded (not reloaded, nothing embedded), lexical fallback on an incomplete index, and a restricted agent that never sees a `local_only` record and whose items, order and ranks do not change when a better-matching hidden record is added. Both pass. Functional only: no quality claim and no model choice.

**Review (independent, read-only, 2026-12-12).** Fixed: the fixture database was ignored by `*.db` (now an explicit `.gitignore` exception, synthetic data only); `qualify` took role roots from every pinned record of the snapshot, including hidden or undeliverable ones (now `mandatory_records` for the final destination; mutation-checked against the old logic); the compile retry checks were `attempt == 3` and could be skipped by `continue` (now `>= 3`; the added termination test does not reproduce the exact skipped sequence, the fix rests on inspection); the deadline table overstated two bounds (corrected below); one redundant fixture assertion removed.

**Deadline guarantees (what is established, exactly).**

| Stage | Bound now |
| --- | --- |
| Admission | at most `MAX_WAITING_QUERIES` (8) queries per engine are admitted (waiting for the model or running their forward pass); one more is refused at once with the retryable `inference_busy` |
| Queue wait / model lock | at most what is left of `query_deadline` since the compilation started |
| Query inference (and a lazy model load) | **not bounded**: synchronous, runs to completion once the lock is held; no hard cancellation |
| Candidate read and compilation | no candidate read starts after the deadline; a vector or candidate read that is ready after it is discarded and the lexical package is delivered with `query_deadline_exceeded`; the lexical compilation itself is not bounded by the deadline |
| Late results | never used, never cached; nothing keeps running after the call returns (no detached task) |

So no dense work STARTS after `query_deadline`, and nothing dense that finishes after it is used. Work already in progress at the deadline runs to its end before being discarded: one model load and one forward pass, or one candidate read; the compiler snapshot and the rejection rule after an on-time candidate read can also end after it. The lexical compilation is not bounded by the deadline. **Blocker for a hard end-to-end deadline:** stopping an inference that holds the model needs either a backend with cooperative cancellation between layers (Candle offers none today) or running inference in a separate, killable worker process; both are new runtime architecture and out of this package. Smallest proposed step: a per-engine inference worker thread with a bounded request queue and a caller-side timed wait, combined with a policy that a query never triggers a lazy model load (the indexing scheduler loads it); hard stop still needs process isolation.

## Not done

- No quality measurement; no threshold, no real rejection rule, no model or strategy choice (need the independent v2 data). Real models were run only for functional integration (WP-01).
- No adapter exposure. The dense deadline is bounded as tabled above, but an in-progress inference cannot be stopped: a hard end-to-end deadline is still an exposure gate.
- (Detailed with `include_historical`, historical records in a delta and dense-state transitions are now tested: WP-01.)
