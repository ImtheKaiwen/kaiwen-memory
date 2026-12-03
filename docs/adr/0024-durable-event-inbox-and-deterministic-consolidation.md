# ADR-0024: Production event inbox and deterministic consolidation

- Status: Accepted (M3 conditional acceptance by the maintainer; reviewed at M3 closure 2026-12-03)
- Date: 2026-12-03
- Builds on: ADR-0013, ADR-0014

## Decision

The inbox lives in the vault and is written by the existing single writer. Three facts are kept apart: **accepted** (event row committed; the acknowledgement returns only after commit), **processed** (consolidation ran) and **committed** (`processed_commit_seq` names a memory commit).

States: `accepted -> processing -> processed`; `processing -> accepted` (transient failure, bounded by `max_attempts`, or crash recovery at daemon start); `processing -> quarantined` (permanent failure or attempts exhausted); `quarantined -> accepted | rejected` (user workspace administrator). `processed` and `rejected` are terminal. The state change to `processed`, the memory commit and any checkpoint are one transaction.

Identity: workspace and principal come from authentication; the event id derives from (workspace, principal, idempotency key). Same key and digest is a duplicate acknowledgement; a different digest is refused. A batch is all-or-nothing.

Consolidation is model-free. Only an explicit `payload.candidates` list (and `payload.checkpoint` on `CHECKPOINT_REQUESTED`) writes anything; candidates are always `unverified`, cite `event:<id>`, and are applied under the submitter's authority at processing time. No text is interpreted.

Transcript capture reads one named file inside a configured root (default: none), for a user principal only; records and cursor commit together.

## Alternatives

- Process synchronously in the submit request: loses the distinction between acceptance and processing and couples capture latency to commits.
- A separate queue store: a second durability and backup story for no benefit.
- Heuristic or LLM extraction: unreliable or a mandatory model; rejected for this milestone.

## Trade-offs

Clients must supply structure. Event rows are never deleted (retention only drops payloads of finished events), so the table grows; it is bounded by the event quotas. Processing on request requires a user principal. Quarantined payloads are kept until an administrator decides.

## Verification

`crates/memory-storage/tests/m3.rs` (acceptance, retry after injected fault, bounded quarantine, crash recovery, spoofing, quotas, retention, capture) and `crates/memory-cli/tests/m3_e2e.rs`.
