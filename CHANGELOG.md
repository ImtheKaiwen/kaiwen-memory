# Changelog

> **Status:** M4, M5-A and M5-A1 closed/accepted for continued development; M5-B closed/accepted for continued development (PR #5, `99fc53f`); M5-C closed/accepted for continued development (PR #6); M5-D CLOSED / ACCEPTED WITH CONDITIONS for continued development (PR #7); M5-E started (E1 to E3) · **Date:** 2026-12-06

The changelog records actual repository changes, not features promised by a roadmap. Use an Unreleased section and dated release sections after release artifacts exist.

## [Unreleased] — 2026-12-06

- M5-E E1 to E3 ([ADR-0045](docs/adr/0045-derived-vector-segments.md) Accepted with conditions, [report](docs/reports/M5-E-VECTOR-SEGMENTS.md)). **Migration 11** (no in-place downgrade): `memory_vectors.chunk_count`, `vector_generations` with triggers, covering index `idx_current_compact`. New derived, memory-mapped vector segments (one `unsafe` module), compact eligibility masks, scalar and f32 exact kernels, bounded rayon pool; the SQLite scan stays the oracle and the fallback. `StoreOptions` gains `segments` and `purge_wait`. Dependencies `memmap2` and `rayon` become direct. **Behaviour change:** a missing chunk now makes a dense result `complete = false` (rows written after migration 11). Q5 not met (74.6 ms best at 100 000). Review fixes (2026-12-07): purge obligations are committed rows (`derived_purge_seq`, migration 11) fulfilled per workspace with directory removal and verification (a purge is never acknowledged while a managed file or mapping retains data); the f32 pre-score is used only for vectors with norm in [2^-48, 2^48] (scalar/f64 reference otherwise; margin scales with the dimension); mmap residual risk documented; controlled write-path A/B in the report. Test fix: CRLF-split reassembly case in the daemon transport tests uses patient deadlines (macOS timing flake). Closure (2026-12-07): `WriteCommand::workspace_hint`; a failed sweep refuses acknowledgement of commands about a workspace whose purge obligation is open; `wipe_derived_dir` reports failures and a restore propagates them. No release.
- E5 step 2, Granite Embedding 97M R2: [preflight](docs/M5-E5-GRANITE-PREFLIGHT.md) (proposal; nothing downloaded). Candle 0.11.1 ModernBERT hard-codes GELU while the checkpoint uses SiLU, so it cannot be used unchanged. Unresolved Windows CI timing failures, writer timeouts, purge intermittency, Q5, Q6 and the end-to-end deadline requirement stay open.
- E5 [preflight](docs/M5-E5-PREFLIGHT.md) for ONNX Runtime: **deferred** by the maintainer (2026-12-08; nothing downloaded or installed), Granite preflight next. **Reliability, unresolved:** at `4e8736f` (documentation only) the Windows CI job failed twice before passing: `eligibility_precedes_the_pinned_limit` (write `Timeout` while building the fixture), then `a_slow_segment_build_never_blocks_canonical_commits` (30 writes took 20.8 s, so the build was no longer running).
- M5-E E4 **closed as evaluated** (harness only, PR #13; FP32 retained, quantization deferred): FP16 and INT8 with exact FP32 rescoring at 1 000 and 10 000 records; exact, no bound violation; decision **keep FP32** ([report](docs/reports/M5-E-QUANTIZATION-SCREENING.md)). E5 model comparison [plan](docs/M5-E5-COMPARISON-PLAN.md) for review.
- M5-E bounded optimization: narrow sharing-policy reads, compilation from the eligibility snapshot with **migration 13** (two partial indexes; no in-place downgrade), slot-based lexical scoring with bit-identical results ([ADR-0048](docs/adr/0048-bounded-m5e-optimizations.md) Accepted with conditions; **A2/A3 CLOSED WITH CONDITIONS**, maintainer, 2026-12-08; [report](docs/reports/M5-E-OPTIMIZATION.md)). Lexical and compilation Q5 NOT MET; Q6 commit p95 not demonstrated (a controlled 10 000-record index-cost experiment was inconclusive). The compiler test now compares with the transcript of the pre-optimization code. A4 not started. Writer timeouts and the purge-test intermittency remain unresolved.
- M5-E A0/A1 ([report](docs/reports/M5-E-LEXICAL-PROFILE.md)). Cargo feature `profile` in `memory-storage` (phase timers, off by default, no behaviour change in default builds), a profile harness and probe in `tests/m5_eval/scale.rs`, raw data under `docs/reports/data/`, and the B0 design proposal [ADR-0047](docs/adr/0047-additional-vector-representations.md) (Proposed). No optimization implemented.
- M5-E eligibility slice ([ADR-0046](docs/adr/0046-materialized-eligibility-metadata.md) Accepted with conditions, [report](docs/reports/M5-E-ELIGIBILITY.md)). **Migration 12** (no in-place downgrade): `eligibility_generations` and triggers on `current_state` and `relations`. New in-memory eligibility snapshot (`StoreOptions::eligibility`, `eligibility_cache_bytes`), used by dense (segment path) and lexical search only when generation-fresh; the SQLite path remains the reference and fallback. `m5_eval` gains `eligibility_report`. Dense Q5 met in one 100 000-record run (36 ms p95); lexical Q5 not met (470 ms). Closure: `StoreOptions::eligibility_min_records` (default 1 000, small-workspace bypass), construction admission (256 bytes per record estimated), retired-snapshot accounting (`EligibilityCounters::retired_bytes`, `bypassed_small`, `skipped_over_budget`); the cache budget bounds the retained cache, not total process memory. No release.
- **M5-D merged (PR #7); ADR-0044 accepted; M5-D CLOSED / ACCEPTED WITH CONDITIONS for continued development** (maintainer, 2026-12-06). Conditions: Q5 NOT MET; Q2 numerically met on an insufficiently small dataset (5 queries per direction); the Windows writer timeout in `eligibility_precedes_the_pinned_limit` is unresolved; missing-chunk detection is not implemented (the read path cannot see chunks that were never stored); an end-to-end query deadline is mandatory before any adapter exposes dense retrieval; exact FP32 retrieval is the reference oracle; lexical stays the default; the independent v2 evaluation is required before any default changes. M5-E (E1 to E3) authorised, see [docs/M5-E-PLAN.md](docs/M5-E-PLAN.md).
- M5-D ([ADR-0044](docs/adr/0044-exact-dense-retrieval.md) Accepted, [report](docs/reports/M5-D-EXACT-DENSE-RETRIEVAL.md)). Experimental exact dense retrieval: `IndexStore::dense_search`, `MemoryService::search_dense`, `memory_core::dense` (FP32 cosine, bounded top-K, `QueryEmbedder`). **Behaviour change in `memory-inference`:** the model lock is held per group of at most 8 texts and 2 400 characters, waiting queries are served first, and a query whose model-lock wait exceeds its deadline fails with retryable `inference_busy` (the deadline does not bound loading or inference). `complete` is false when any eligible chunk vector is unusable. No schema change, no adapter exposure, lexical search unchanged. Evaluation on the unchanged frozen v1 sets, synthetic-vector scale measurement to 100 000 records (Q5 not met). M5-C was merged first (`b7fa6a5`, ADR-0043 Accepted); the Windows job of its main CI failed once in an unrelated store write timeout and passed on rerun.
- M5-C ([ADR-0043](docs/adr/0043-local-inference-runtime-and-model-packages.md) Accepted, [report](docs/reports/M5-C-LOCAL-INFERENCE-RUNTIME.md)). New crate `memory-inference` (model-package manifests, SHA-256 verification, offline install, tokenization, pooling, normalisation, `Embedder` for the index worker; Candle CPU backend behind the optional feature `candle`). **Behaviour change:** `eligible_vectors` now reports `complete` over the records the request may receive instead of the whole workspace (a record the caller cannot see no longer changes it). CI also tests the `candle` feature on all three OSes. Real-model validation of `intfloat/multilingual-e5-small` (maintainer-approved download, outside the repository, not the production default): ids identical to the Python reference, vectors within 2.2e-7, measurements in the report. Added the offline packaging tool `kaiwen_model`, query/document purposes (both templates, tokenizer implementation, token limit and inference semantics are part of the space identity) and single-read verification of loaded files. No dense retrieval, no schema change.
- **M5-B merged (PR #5, `99fc53f`); ADR-0042 accepted; M5-B CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06). Canonical writes, redaction and purge keep FULL durability; power-loss validation of the relaxed index flush is mandatory before production. Final tests 424 passed; commit p95 +6 % dense and +4 % sparse against indexing inactive.
- M5-B ([ADR-0042](docs/adr/0042-vector-index-storage-and-jobs.md) Proposed, [report](docs/reports/M5-B-EMBEDDING-INDEX-AND-JOBS.md)). **Migration 10** (no in-place downgrade): embedding spaces, durable leased index jobs, revision-aware vectors, deterministic fake embedder, reconcile, redaction/archive purge of vectors, eligibility read primitive, owner-only `index_*` service methods, `doctor` check. No real model, no dense search, no retrieval change. Commit path: one lookup when no space exists. Optimisation pass: batched job completions in one transaction, a bounded background lane in the writer (foreground first, quiet window, duty cap, starvation limit), relaxed flush for derived transactions; a running worker adds about 4 to 6 % to commit p95 in the harness (measured). Fixed: the spike backup test assumed at least 50 recorded operations at a fixed time and failed under load (test change only; no assertion weakened).
- **M5-A (PR #3, `ea90030`) and M5-A1 (PR #4, `2901bf6`) merged; CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06), limitations preserved. The automated review of PR #4 did not run (usage limit); a manual diff check was made.

- M5-A1 ([ADR-0041](docs/adr/0041-eligibility-scoped-lexical-ranking.md), [report](docs/reports/M5-A1-RETRIEVAL-ISOLATION.md)). **Behaviour change:** search and context compilation rank only records the caller may receive, so scores change once and records of other workspaces, projects, states or privacy labels no longer affect them or take candidate slots; equal scores list the newer revision first; redacted records are not found by the marker text. **Migration 9** (no in-place downgrade), compiler `dacc-5`. Review warnings have a reserved allowance inside the context budget (less room for records; shortened warnings say so). Pinned and per-kind limits count eligible records first. Fixed a test-helper race (BrokenPipe on Linux).
- M5-A: frozen synthetic Turkish/English evaluation sets, reproducible harness, baseline and scale reports ([report](docs/reports/M5-A-EVALUATION-BASELINE.md)). Tests and documents only; no behaviour change. Found: undeliverable and other-workspace records change recall scores (open, not fixed).
- M4 merged into `main` (`b26540c`); no release. Deferred reliability issues recorded; [M5-A plan](docs/M5-A-PLAN.md) prepared, not implemented.

- M5-A1 proposal: [ADR-0041](docs/adr/0041-eligibility-scoped-lexical-ranking.md) (Proposed), [plan](docs/M5-A1-PLAN.md), prospective [v2 criteria](eval/v2/CRITERIA.md), research prototype. No behaviour change. Found: compilation applies eligibility after its candidate limit.
- Fixed (pre-merge review; offline only): captured events could be stored without a session and escape session purge (**behaviour change:** at a session quota the text is now dropped and reported); transcript authorization compared whole seconds; a summary was lost behind ten recovery checkpoints (new `resumable=true` query on checkpoints). [Details](docs/reports/M4-FINAL-ASSESSMENT.md#pre-merge-review-findings-and-fixes-2026-12-06).
- **M4 closed, accepted with conditions** for continued development, not production ([decision](docs/reports/M4-FINAL-ASSESSMENT.md#closure-decision-maintainer-2026-12-06)). ADR-0028, 0029, 0030 (as amended by 0031) and 0031 accepted as architecture; 0032 stays Proposed. Deferred requirements recorded in the [roadmap](ROADMAP.md#deferred-requirements-from-m4). Documentation only; no code change.
- M4 [final assessment](docs/reports/M4-FINAL-ASSESSMENT.md): live K4e and Codex K6 pass; closure recommended with conditions, not yet decided. ADR-0040 accepted as architecture; ADR-0028 to 0032 reviewed, still Proposed.
- Fixed (offline only): `memory_batch` bypassed the extraction duplicate and review checks. One policy now covers agent memory writes, updates, evidence notes, consolidation and checkpoints (`REVIEW_REQUIRED`; held conversations stay `local_only`); batch records also cite the originating user message. [ADR-0040](docs/adr/0040-one-policy-for-agent-writes.md) (Proposed), [live run report](docs/reports/M4-R5-LIVE-RUN-REPORT.md).
- Added (opt-in, offline only): automatic extraction from authorized user messages with per-project policies `disabled|manual|balanced` (`automatic` reserved), memory candidates with `candidate list|approve|reject`, `ALREADY_RECORDED` for a model repeating an extracted statement, process-report counts `promoted|pending|duplicates`. **Migration 8** (no in-place downgrade). [ADR-0039](docs/adr/0039-hook-generated-memory-candidates.md) accepted (architecture), [report](docs/reports/M4-R5-AUTOMATIC-MEMORY-REPORT.md).
- M4 [consolidated acceptance](docs/reports/M4-CONSOLIDATED-ACCEPTANCE.md): NO_GO. [ADR-0039](docs/adr/0039-hook-generated-memory-candidates.md) proposed (not implemented).
- Fixed: `status` reported a false FTS5 checksum mismatch after writes.
- Codex cross-agent acceptance started; automatic memory creation failed in Codex ([diagnosis](docs/reports/M4-CODEX-DIAGNOSIS.md)). The input driver knows Codex's prompt and dialogs; the bridge can send Escape and Down.
- Claude Code K5/K6 live retest passed ([report](docs/reports/M4-K5-K6-RETEST.md)); boundary tests for the dependency review; the bridge accepts another launcher (`KM_LAUNCHER`).
- Get and search results report dependents awaiting review (`dependency_review`); compiled context adds `REVIEW` lines (compiler `dacc-3`, older packages are not replayable). MCP instructions, tool descriptions and skill explain current-only search. [ADR-0038](docs/adr/0038-dependency-review-status-in-retrieval.md) (Proposed), [report](docs/reports/M4-K5-REMEDIATION.md). Offline only; live K5 stays FAIL until retested.
- Removed a committed Python cache file that embedded a local path (still present in history).


- Claude Code live acceptance run ([report](docs/reports/M4-CLAUDE-LIVE-ACCEPTANCE.md)). Known defect: records awaiting review are invisible to `memory_recall` by default, with no hint.

- M4 test tooling: slash-command-only terminal driver with offline test, offline isolation probe, marketplace auto-install off in the launcher, [isolation investigation](docs/reports/M4-ISOLATION-INVESTIGATION.md). G1 stays BLOCKED.

### Changed

- Licensed under Apache-2.0 (`LICENSE`, `NOTICE`, Cargo metadata).

### Fixed (M4 preflight; offline only)

- Concurrent purge-ledger writes, ledger skipped on a busy log, silent or stale restores, processor batch aborted by a purge, stale temporary files. `--conversation` and `unidentified_sessions` for sessions without a recorded conversation. [Report](docs/reports/M4-PREFLIGHT.md).
- Live acceptance plan prepared, not run: [M4-LIVE-ACCEPTANCE](docs/M4-LIVE-ACCEPTANCE.md).

### Security (M4-R4; offline only)

- Owner redaction (migration 7) with dry-run and state-bound confirmation; `redact`, `compact`, `backups` commands; purge ledger applied on restore. ADR-0033 (Proposed). [Report](docs/reports/M4-R4-PRIVACY-LIFECYCLE.md).
- **Breaking:** `session purge` needs a plan token; `restore` needs a purge ledger or `--no-purge-ledger` when none is found.
- Hook-based context and handoff are linearized with revocation; a failed external-content marker now withdraws authorization; a direct API purge blocks re-ingestion.

### Security (M4-R3, independent review; offline only)

- **Breaking:** reading memory needs its own per-conversation permission; earlier authorizations are capture-only and queued events from them are discarded.
- Strict per-client call-id field, single consumption across processes, authorization generations, no storage of replies after recognised external content, purged conversations blocked. `SECURITY.md` rewritten. [Report](docs/reports/M4-R3-REVIEW-REMEDIATION.md).

### Fixed

- Correction: an earlier entry said a Windows checkout with line-ending conversion changed migration checksums and refused existing vaults. That was wrong: checksums already ignore CRLF. The first remote CI failure was a defect in the migration test, which converted CRLF text a second time. The test is fixed, the checksums are now pinned by a test, and `.gitattributes` keeps SQL files LF.

### Documentation (planning only)

- M5 architecture proposal and ADR-0034 to ADR-0037; ADR-0033 implementation steps; licence recommendation; public release audit.

### Added (M4-R2; experimental, off by default)

- `search.expansion`: `prefix5`, `hybrid`, `fallback` for context compilation; end-to-end Turkish evaluation. ADR-0032, ADR-0033 (Proposed). [Report](docs/reports/M4-R2-RETRIEVAL-EVALUATION.md).

### Security (M4-R2; offline only)

- **Breaking:** nothing is captured until the owner allows the session (`consent`); tool results are metadata only by default; MCP writes need call-id binding. Owner `session purge` (migration 6). Revision attribution. Fixed a Windows race in claim consumption. ADR-0031 (Proposed). [Report](docs/reports/M4-R2-PRIVACY-REMEDIATION-REPORT.md).

### Fixed (M4-R, after the live run; offline only)

- MCP calls are bound to their conversation by a new `PreToolUse` hook, or reported unbound. Agent memories record their originating message. Agent checkpoints have trigger `agent`, carry structured references and are refused for pure lookups. Stale or unverifiable checkpoint text is withheld at handoff; handoffs are receipted. Transcript parser accepts Codex 0.171. API gains optional fields; no migration. ADR-0030 (Proposed). [Report](docs/reports/M4-REMEDIATION-REPORT.md).

### Added (M4 consolidation; offline only)

- Standing instructions to agents; automatic recovery checkpoints (no summary); marked-statement candidates, opt-in per project (`events.extract_statements_projects`) and `local_only`; experimental transcript capture (`connect --experimental-transcripts`). Context is never replaced by pointers. ADR-0029 (Proposed). [Report](docs/reports/M4-CONSOLIDATION-REPORT.md).

### Added (M4 live validation preparation)

- `integration package codex` (local Codex plugin), `connect --plugin`, capture of Claude Code `PostToolUseFailure`. Live procedure rewritten for the installed versions; [report](docs/reports/M4-LIVE-PREPARATION-REPORT.md).

### Added (M4: agent integrations; branch `feat/m4-agent-integrations`; live behavior unverified)

- `memory-agent`: stdio MCP server with ten tools, Claude Code and Codex hook adapters, bounded spool, reversible installer, doctor, generated skills and a local Claude Code plugin. Agent token expiry (migration 5) and per-agent rate limit (`daemon.agent_requests_per_minute`). Skills rewritten for the real tools. Test-only dependencies `rmcp`, `tokio`. ADR-0028 (Proposed). [M4 report](docs/reports/M4-PRODUCTION-INTEGRATIONS-REPORT.md).

### Changed (M3 closure)

- **Breaking:** one disclosure gate applies the sharing policy to every operation; agent principals need an owner-set binding (ADR-0027). New `sharing default` and `PUT .../sharing/defaults`. Quotas for sessions, checkpoints and receipts (`QUOTA_EXCEEDED`). Deterministic fix of the flaky queue-saturation spike test. ADRs 0024-0027 accepted.

### Added (M3: automatic memory and context compiler; branch `feat/m3-automatic-memory-context`)

- Durable event inbox with quarantine, bounded retries, recovery, quotas and retention; incremental transcript capture from authorized directories; deterministic consolidation of explicit candidates; sessions, checkpoints and handoff; sharing firewall; context compiler with profiles, budgets, receipts, delivery states, delta and replay. Migration 4 (existing tables unchanged). New API operations and OpenAPI; CLI `event capture session checkpoint handoff context sharing`; config sections `events` and `capture`; a background processor in the daemon. ADRs 0024-0026 (Proposed). No new third-party dependency. [M3 report](docs/reports/M3-AUTOMATIC-MEMORY-CONTEXT-COMPILER-REPORT.md).

### M2 closure (conditional acceptance)

- Corrected the M2 report's final-commit reference (tip was `b5c0828`, not `1340c05`); ADR-0023 records the conditional acceptance of the custom transport, token-expiry / per-principal-limit / backup-retention policy, and mandatory pre-release fuzzing, independent review and cross-platform CI. Added transport regression tests (fragmentation, malformed lines/headers, conflicting `Content-Length`, `Transfer-Encoding`, body boundary, dribbling body). OR groups remain unimplemented; dependency performance is an M7 item.

### Added (M2: version, evidence and dependency engine; branch `feat/m2-version-dependency`)

- Version engine: commit log and inspection, structured revision/commit diffs, field-level blame, immutable tags, safe revert of a memory or a commit as a new commit (expected revisions, idempotency, structured `REVERT_CONFLICT`).
- Evidence registry (revision-bound states `asserted`/`integrity_checked`/`verified`/`user_approved`/`rejected`; only a user with the verify grant verifies; `tool_verified` derived), typed relations (`related_to`, `depends_on`, `derived_from`, `supports`, `contradicts`, `supersedes`), dependency engine (transitive, bounded, cycle-safe, revision-bound vs identity-level), validity model (`current`/`needs_review`/`disputed`/`superseded`), revalidation, read-only impact analyzer with a state token revalidated at commit, validity-aware recall. Migrations 2 and 3; 36 API operations; CLI `log show diff blame revert revalidate tag evidence relation impact token`. ADRs 0019-0022; `docs/reports/M2-VERSION-EVIDENCE-DEPENDENCY-REPORT.md`.
- M1 remediation: own strict HTTP transport replacing `tiny_http` (real deadlines, limits, connection cap), graceful stop incl. Ctrl+C, Windows credential ACL + `doctor` check, token rotation/revocation/offline reset, authentication throttling, verified pre-migration backup with all-or-nothing migration, encapsulated and tested `unsafe`. New dependency: `ctrlc` (CLI). Removed: `tiny_http`.

### Added (M1)

- M1 production memory core (branch `feat/m1-production-core`): crates `memory-core` (domain model, application service, storage port), `memory-storage` (SQLite vault, checksummed migration `0001_initial`, dedicated writer with bounded queue, read pool, FTS5/BM25, online backup, restore, doctor, reindex), `memory-protocol` (v1 DTOs, error mapping, generated `contracts/openapi.json` with drift test), `memory-daemon` (loopback-only authenticated HTTP daemon, structured logs without secrets, graceful shutdown), `memory-cli` (`kaiwen-memory`: init, start, stop, status, doctor, serve, workspace, project, remember, get, list, update, archive, recall, history, principal, grant, backup, restore, reindex). 72 production tests (184 workspace-wide), a real-binary end-to-end test with a daemon restart, [M1 guide](docs/M1-GUIDE.md), [M1 report](docs/reports/M1-PRODUCTION-MEMORY-CORE-REPORT.md). New dependencies: `tiny_http`, `utoipa` (+ `utoipa-gen`), `tempfile` (dev). One scoped `unsafe` module (two Win32 calls, `memory-cli/src/detach.rs`) so the detached daemon does not inherit a caller's captured stdout pipe.
- DEVELOPMENT.md: the canonical HTTP contract is the generated `contracts/openapi.json`.

- Initial M0 documentation baseline: eight root documents and sixteen design documents.
- Proposed local-first, versioned, evidence-driven memory architecture; explicit lifecycle, concurrency, dependency invalidation, context compilation and human editing designs.
- Requirements, release gates, security policy, research backlog and benchmark plan.

- M0 closure (2026-12-03): M0-C accepted at contract/fixture level; all ADRs resolved (ADR-0001 to ADR-0018: accepted baseline, experimental Turkish normalisation, contract-level integration ADRs); new ADR-0018 (production workspace and dependency policy); `docs/reports/M0-D-ARCHITECTURE-BASELINE.md` with dependency inventory (`cargo audit --no-fetch`: no vulnerabilities in the local advisory database), licence recommendation (Apache-2.0, not applied) and production order.
- M0-C (2026-12-03): integration validation spike (`spikes/integration-validation`): canonical event envelope, Claude Code/Codex/Antigravity adapters, incremental transcript capture with durable acceptance, mock context ledger with delta and epochs, cross-agent handoff, dry-run installer, canonical `skills/` with generated layouts and drift detection, capability matrix and adapter manifests generated from one source, 64 tests, `docs/reports/M0-C-INTEGRATION-VALIDATION-REPORT.md`, proposed ADRs 0013-0017, evidence appendices in INTEGRATION-SPEC, MEMORY-LIFECYCLE, CONTEXT-COMPILER and SECURITY-AND-PRIVACY. New dependencies: `indexmap`/`equivalent` (via serde_json `preserve_order`).
- M0-B closure (2026-12-03): maintainer retrieval decisions recorded in ADR-0009 to ADR-0012, RETRIEVAL.md and DEPENDENCY-ENGINE.md; Turkish pipeline marked experimental/configurable with documented false matches; targeted backup/restore workspace-isolation regression on the final schema; M0-B accepted under the revised scope.
- M0-B: retrieval validation spike (`spikes/retrieval-validation`): FTS5/BM25 with workspace-scoped index, nine tokenizer/normalisation configurations, bounded graph traversal, dependency validity and invalidation, Reciprocal Rank Fusion, exact synthetic-vector search, labelled Turkish/English corpus, 20 tests, bounded preliminary benchmark, `docs/reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md`, proposed ADRs 0009-0012, evidence appendix in `docs/RETRIEVAL.md`.
- M0-A closure: workspace-scoped identity `(workspace, id)` with composite keys and workspace-scoped idempotency keys (fixes the cross-workspace existence oracle; former ignored security test now passes), ADR-0008 closure decisions, ADRs 0002/0003/0005/0006/0007 conditionally accepted, M0-A accepted under the revised scope.
- M0-A review remediation: write-phase timings, backup/restore verification at 10k and 100k records, masked cross-workspace errors (SEC-1 documented), documentation audit (`docs/reports/M0-A-DOC-AUDIT.md`), partial contention benchmark data, idle-machine benchmark scripts; revised M0 validation strategy (performance certification deferred to M7).
- M0-A: Cargo workspace with an experimental SQLite storage spike (`spikes/storage-validation`), 21 automated tests, benchmark driver and raw results, seven Proposed ADRs (`docs/adr/`), CI workflow, doc-link check script, and `docs/reports/M0-A-STORAGE-VALIDATION-REPORT.md`.

### Not implemented

- Branches/merge/cherry-pick/bisect/as-of retrieval, Context Compiler and receipts, transcript capture and event inbox, hook adapters, MCP server, client installation, vectors, advanced graph retrieval, UI, SDKs, cloud sync, permanent erasure, installer and release assets. The spikes are not a stable API.
- No client compatibility tests or security audit results. Benchmarks are single-run measurements from one machine (see the M0-A report for limits).

## Release convention

Use SemVer once the first API is released. Before 1.0, explicitly communicate breaking API or storage changes. Record migration instructions, compatibility ranges and security fixes. Never list a proposed feature as shipped.
