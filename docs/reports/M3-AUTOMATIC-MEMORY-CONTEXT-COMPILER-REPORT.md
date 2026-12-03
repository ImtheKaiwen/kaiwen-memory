# M3: Automatic memory and context compiler

> **Status:** `READY_FOR_REVIEW` · **Date:** 2026-12-03 · **Branch:** `feat/m3-automatic-memory-context` (base `b9c1b03`) · not pushed or merged; remote CI has not run

## 1. Delivered

Durable event inbox; incremental transcript capture; deterministic consolidation of explicit candidates; sessions, checkpoints and handoff; sharing firewall; context compiler with five profiles, budgets, receipts, delivery states, delta and replay; HTTP API, generated OpenAPI and CLI; migration 4; background processor with startup recovery.

"Automatic" is limited: the daemon processes what clients submit. Nothing watches a client, discovers transcripts, summarises text or extracts meaning. No client integration exists.

## 2. Architecture and surface

One application service (`memory-core/src/service_m3.rs`) over the existing version engine, evidence registry, relations, authorization and single writer. New modules: `event`, `inbox`, `capture`, `context`, `redact` (core), `inbox` (storage), routes (daemon), DTOs (protocol), commands (CLI). Production crates do not depend on spike crates. No new third-party dependency.

API: 24 new operations (61 total) for events, capture, sessions, checkpoints, handoff, sharing and context. CLI: `event`, `capture`, `session`, `checkpoint`, `handoff`, `context`, `sharing` ([guide section 10](../M1-GUIDE.md)). Decisions: ADR [0024](../adr/0024-durable-event-inbox-and-deterministic-consolidation.md), [0025](../adr/0025-sharing-firewall-and-destination-binding.md), [0026](../adr/0026-context-compiler-receipts-and-delta.md), all Proposed.

## 3. Event and acknowledgement semantics

- `accepted` is returned only after the transaction commits. It does not mean processed.
- `processed`: state change, memory commit and checkpoint are one transaction. `processed_commit_seq` is set only if memory was committed.
- Transient failures return to `accepted` (at most 3 attempts); permanent ones go to `quarantined`; an administrator retries or rejects.
- Same idempotency key and content: duplicate acknowledgement. Different content: refused.
- Event identity and rows are immutable; payloads of finished events are purged after the retention period.
- Capture records and cursor commit together.

## 4. Compilation

Firewall and project scope; candidates by profile (pinned always); current records only, historical only on request and labelled; dependency closure (an unavailable support excludes the group); deduplication; ranking; greedy whole groups under estimated-token and hard byte limits; deterministic rendering inside an untrusted-data block; receipt. Pinned content that does not fit is an error; other undeliverable pinned content marks the package incomplete. Delta only against a confirmed, compatible baseline. See [CONTEXT-COMPILER](../CONTEXT-COMPILER.md).

## 5. Test results (Windows 11, local)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | pass |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | pass |
| `cargo test --workspace --locked` | 267 passed, 0 failed, 2 ignored |
| of which production / spike | 155 / 112 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | pass |
| OpenAPI regeneration | no drift (also a test) |
| Local Markdown link targets (anchors not checked) | pass |
| `cargo audit --no-fetch` (local advisory database) | no vulnerabilities reported |

**Flaky test (pre-existing, not fixed):** `queue_saturation_gives_backpressure_and_never_drops_acknowledged_writes` in `spikes/storage-validation` is timing-dependent. One full run failed on it, it failed 5 of 8 isolated repeats, and the following full run (`--no-fail-fast`) passed with the counts above. M3 changes no spike code. A green run therefore needs luck on this test; it should be fixed before CI is relied on.

M3 coverage: `memory-storage/tests/m3.rs` (17), two M3 migration tests (a real M2 fixture to schema 4 with backup/restore; injected migration failure rolled back), one end-to-end test. M3 has no dedicated daemon-level HTTP test file; its routes are exercised by the end-to-end test. Config parsing of the new sections has no dedicated test.

Not run: performance smoke or benchmarks (none claimed), fuzzing, Linux/macOS, remote CI, power loss. `synchronous=FULL` is unchanged.

## 6. End-to-end result

`memory-cli/tests/m3_e2e.rs` passes with the real binary and daemon on a temporary vault: setup with two synthetic agent principals; conversation and tool events; acceptance, duplicate and spoof refusal; candidates with event evidence and a dependency; checkpoint; compile and receipt; confirmation; changed support leading to `needs_review`; delta with update and removal; handoff (refused to an external recipient, delivered to a trusted one); local-only exclusion; daemon restart; persistence and exact replay. This is not evidence of any live client integration.

## 7. Security findings

Found and fixed during M3 review:
- A non-author reading a checkpoint received identifiers of referenced records the firewall withheld. References are now filtered.
- Pinned records were cut off silently past a fixed candidate limit. They are now loaded first, and compilation fails if they cannot all be loaded.
- A pinned record excluded as non-current left `complete: true`.

The last two have no dedicated regression test.

Open (not defects in the M3 scope, but a reviewer must accept them):
- **Direct memory/search/history reads are not filtered by sharing labels.** An agent with a read grant can read `local_only` records that way. Decide before M4 exposes tools to agents.
- Destination binding is owner attestation.
- Redaction is pattern-based; delimiting is not prompt-injection prevention.
- The same-OS-user limit and the ADR-0023 pre-release requirements remain.

No independent security review was performed.

### Closure addendum (2026-12-03)

The direct-read finding above is **closed** by [ADR-0027](../adr/0027-central-disclosure-gate-and-operational-quotas.md); a further leak found while closing it (`commit revert` could name a withheld dependent) is fixed with a regression test. Pinned-omission/completeness now has dedicated tests. Sessions, checkpoints and receipts have quotas. The flaky M0 test `queue_saturation_gives_backpressure_and_never_drops_acknowledged_writes` was a test-assumption race (the writer could free a queue slot between filling and probing), not a product defect; it now holds an outside write lock, and passed 50 of 50 isolated runs. The limitations below that mention quotas predate this addendum. M3 closure gates: 277+ tests pass, 2 ignored, locally on Windows; remote CI has not run.

## 8. Limitations

Synthetic transcript schema only; consolidation needs structured input from the client; token counts are estimates; no tokenizer, vector or quality evaluation; candidate queries are not project-filtered before their cut-off; a client that never confirms never gets deltas, and no known client documents confirmation; handoff creates no receipt; receipts, checkpoints, sessions and policy entries have no quota or retention; checkpoint lists are filtered after the page limit; quarantined payloads are kept until resolved; hard links are not detected; rollback after migration means restoring the pre-migration backup.

Migration and rollback: [DATA-MODEL](../DATA-MODEL.md).

## 9. Commits

`2046f5c` (core, storage), `5e6fdf0` (API, CLI), `2ec6337` (tests), followed by the commit that adds this report. The final tip is given in the completion message; a file cannot contain its own commit hash.

## 10. Recommended M4 scope

1. Decide the read-API policy for agent principals (finding in section 7) before any tool surface.
2. A per-client conformance harness, then one adapter (Claude Code) before a second (Codex): hooks, real transcript parser, idempotency keys, honest delivery states.
3. MCP server as a thin adapter over the existing API.
4. Reversible installer with dry run, and doctor.
5. Token expiry and per-principal limits (ADR-0023), plus quotas for sessions and receipts.
6. Cross-platform CI, HTTP and transcript-parser fuzzing.
