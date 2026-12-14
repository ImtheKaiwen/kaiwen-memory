# Architecture Decision Records

**M0-D baseline (2026-12-03): all ADRs are resolved.** Accepted: 0001-0009, 0011, 0018; accepted as optional with deferrals: 0012; **experimental and configurable**: 0010; accepted at contract/fixture level (runtime and production validation still required at the milestone named in each ADR): 0013-0017. Accepting one requires maintainer review; a working spike is evidence, not acceptance. Sections: Status, Context, Requirements, Alternatives, Decision, Advantages/Disadvantages, Security, Performance, Verification, Reversal.

| ADR | Title | Status |
|---|---|---|
| [0001](0001-rust-memory-core.md) | Rust-based memory core | Accepted |
| [0002](0002-sqlite-canonical-persistence.md) | SQLite as the canonical persistence layer | Accepted |
| [0003](0003-single-writer-multiple-readers.md) | Single writer, multiple readers, bounded intake | Accepted |
| [0004](0004-model-independent-local-first-core.md) | Model-independent, local-first core | Accepted |
| [0005](0005-storage-location-and-sync-separation.md) | Storage location and separation from synchronised directories | Accepted |
| [0006](0006-transactional-version-history-and-projection.md) | Transactional version history with current-state projection | Accepted |
| [0007](0007-crash-durability-and-backup.md) | Crash durability and backup strategy | Accepted |
| [0008](0008-m0-a-closure-decisions.md) | M0-A closure decisions | Accepted |
| [0009](0009-fts5-lexical-baseline-with-workspace-scoped-index.md) | FTS5 as the lexical baseline with a workspace-scoped index | Accepted |
| [0010](0010-turkish-text-normalisation.md) | Application-owned Turkish text normalisation (Turkic case mapping, ASCII fold, prefix queries) | Experimental |
| [0011](0011-bounded-graph-and-dependency-validity.md) | Bounded SQL-backed graph traversal and explicit dependency validity | Accepted |
| [0012](0012-hybrid-ranking-and-vector-search.md) | Optional hybrid ranking (RRF) and exact vector search first | Accepted as optional; extensions deferred |
| [0013](0013-canonical-event-envelope-and-lifecycle.md) | Canonical event envelope and lifecycle | Accepted (contract level) |
| [0014](0014-durable-event-acceptance-and-transcript-capture.md) | Durable event acceptance and incremental transcript capture | Accepted (contract level) |
| [0015](0015-context-delivery-ledger-delta-and-epochs.md) | Context delivery ledger, delta suppression and context epochs | Accepted (contract level) |
| [0016](0016-single-source-skills-and-generated-client-packaging.md) | Single-source skills with generated client packaging | Accepted (contract level) |
| [0017](0017-installer-safety-managed-entries-and-fail-closed-quoting.md) | Installer safety: managed entries, dry run and fail-closed quoting | Accepted (contract level) |

The licence recommendation is in the M0-A report (needs a maintainer decision; no licence is applied).
| [0018](0018-production-workspace-and-dependency-policy.md) | Production workspace layout and dependency policy | Accepted |
| [0019](0019-generated-openapi-json-as-the-canonical-api-artifact.md) | Generated OpenAPI JSON is the canonical API artifact | Accepted |
| [0020](0020-local-http-transport-and-tiny-http-evaluation.md) | Local HTTP transport: tiny_http evaluated, replaced by a strict std::net transport | Accepted |
| [0021](0021-version-evidence-relation-and-validity-model.md) | Version engine, evidence registry, typed relations and validity model (M2) | Accepted |
| [0022](0022-migration-protection-credential-files-and-token-lifecycle.md) | Migration protection, credential-file protection and token lifecycle | Accepted |
| [0023](0023-m2-closure-conditions-and-credential-backup-policy.md) | M2 closure conditions and credential/backup policy | Accepted |
| [0024](0024-durable-event-inbox-and-deterministic-consolidation.md) | Production event inbox and deterministic consolidation | Accepted (M3 closure) |
| [0025](0025-sharing-firewall-and-destination-binding.md) | Sharing firewall and server-side destination binding | Accepted (M3 closure) |
| [0026](0026-context-compiler-receipts-and-delta.md) | Context compiler, receipts, delta and replay | Accepted (M3 closure) |
| [0027](0027-central-disclosure-gate-and-operational-quotas.md) | Central disclosure gate and operational quotas | Accepted (M3 closure) |
| [0028](0028-agent-integration-architecture.md) | Agent integration architecture (MCP, hooks, installer) | Accepted (architecture; not production); MCP security validation open |
| [0029](0029-consolidation-checkpoints-transcripts.md) | Consolidation, recovery checkpoints, experimental transcript capture | Accepted (architecture; not production) as amended |
| [0030](0030-session-binding-and-checkpoint-freshness.md) | Conversation binding, memory origin and checkpoint freshness | Accepted (architecture; not production) only as amended by 0031 |
| [0031](0031-capture-authorization-and-session-purge.md) | Per-session capture authorization, call-id binding, session purge | Accepted (architecture; not production) as amended |
| [0032](0032-experimental-prefix-retrieval.md) | Experimental prefix retrieval for context compilation | Proposed |
| [0033](0033-owner-redaction-of-immutable-history.md) | Owner redaction of immutable history | Accepted (architecture; not production) |
| [0034](0034-derived-index-and-embedding-spaces.md) | Derived vector index and embedding spaces | Proposed |
| [0035](0035-local-inference-runtime-and-model-packages.md) | Local inference runtime and model packages | Proposed (refined by 0043) |
| [0036](0036-channel-fusion-and-eligibility.md) | Retrieval channels, fusion and one eligibility rule | Proposed |
| [0037](0037-hardware-profiles-and-resource-manager.md) | Hardware profiles and resource manager | Proposed |
| [0038](0038-dependency-review-status-in-retrieval.md) | Dependency review status in retrieval | Accepted (architecture; not production) |
| [0039](0039-hook-generated-memory-candidates.md) | Hook-generated memory candidates with controlled automatic promotion | Accepted (architecture; not production) |
| [0040](0040-one-policy-for-agent-writes.md) | One review and disclosure policy for agent writes | Accepted (architecture; not production) |
| [0041](0041-eligibility-scoped-lexical-ranking.md) | Ranking sees only records the caller may receive | Accepted (architecture) |
| [0042](0042-vector-index-storage-and-jobs.md) | Vector index storage, durable jobs and the eligibility read primitive | Accepted (2026-12-06) |
| [0043](0043-local-inference-runtime-and-model-packages.md) | Local inference runtime and model packages: Candle CPU, safetensors, pinned packages | Accepted (2026-12-06) |
| [0044](0044-exact-dense-retrieval.md) | Exact dense retrieval: FP32 cosine, eligibility first, bounded top-K, query lane (experimental) | Accepted (2026-12-06, with conditions) |
| [0045](0045-derived-vector-segments.md) | Derived memory-mapped vector segments, coverage metadata, bounded parallel exact search (M5-E E1 to E3) | Accepted with conditions (2026-12-07) |
| [0046](0046-materialized-eligibility-metadata.md) | Materialized eligibility metadata with a canonical generation, evaluated per request (M5-E eligibility slice) | Accepted with conditions (2026-12-07) |
| [0047](0047-additional-vector-representations.md) | Additional derived vector representations (FP16, INT8 with exact rescoring) next to the FP32 reference: storage and memory accounting, exactness contract (screened; FP32 retained, quantized representations deferred) | Accepted (2026-12-08) |
| [0048](0048-bounded-m5e-optimizations.md) | Narrow policy reads, snapshot-backed context compilation and slot-based lexical scoring (M5-E) | Accepted with conditions (2026-12-08) |
| [0049](0049-own-modernbert-encoder.md) | A bounded ModernBERT encoder of our own (M5-E5) | Accepted with conditions (2026-12-08) |
| [0050](0050-experimental-rank-fusion.md) | Experimental reciprocal rank fusion of exact lexical and dense search (M5-F) | Accepted as experimental reference (2026-12-08) |
| [0051](0051-lexical-evidence-rule.md) | A lexical evidence rule for experimental rank fusion (M5-F) | Accepted as experimental rule (2026-12-08) |
| [0052](0052-atomic-write-and-retry-contract.md) | Atomic initial sharing label, logical operation identity and redaction completion (design) | Accepted as direction; A authorized, C and B not yet (2026-12-09) |
| [0053](0053-restore-lineage-and-ledger-anchoring.md) | Restore lineage identity and ledger-head anchoring outside the ledger and the database (design) | Proposed (2026-12-10) |
| [0054](0054-branches-and-three-way-merge.md) | Branches as overlays, snapshots and three-way merge (design; maintainer directions recorded) | Proposed (2026-12-11) |
| [0055](0055-ui-transport-and-authentication-boundary.md) | UI transport and authentication boundary: Tauri command layer first, separate local Web UI listener (design) | Proposed (2026-12-15) |
