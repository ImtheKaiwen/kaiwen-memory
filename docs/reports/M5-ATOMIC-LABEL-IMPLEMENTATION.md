# M5 atomic initial sharing label: implementation (ADR-0052 part A)

> **Status:** implemented in a draft PR, awaiting review · **Date:** 2026-12-09 · Parts C and B are **not** implemented (not yet authorized).

## What changed

- `CommitRequest.initial_label: Option<InitialLabel { cap, gate }>` (`serde(default)`). The writer evaluates it inside the commit transaction (`exec_commit`):
  1. the creator must still hold the write grant, else `AUTHORIZATION_CHANGED` (HTTP 403);
  2. `policy_gate` (revision of every provider and binding row and the creator's own default) must equal the value the service read **before** its decisions, else `POLICY_CHANGED` (HTTP 409). Nothing is written in either case, so repeating the request under the same key cannot duplicate;
  3. `label = min(cap, the creator's default read in this transaction)` with `local_only < trusted_agents < shareable`; unknown or absent is `local_only`; a `local_only` result writes no row;
  4. one `sharing_policy` row per created record, in the same transaction. The existing triggers keep `current_state.privacy` equal to the ledger.
- Service: `create_memory_from` and event processing (`FinishEvent`) read the gate first and set the cap (`local_only` for a held conversation, a restricted conversation, or text extracted from messages). `apply_default_label` and its post-commit write are **removed**.
- Replay is answered before any of this and writes nothing. A replayed record that the caller can no longer see is still answered `NotFound`.
- `InboxReads::policy_gate` is new. Manual and balanced extraction labels were already part of the `FinishEvent` transaction and are unchanged.
- No schema change, no dependency, no timeout, durability or default change. Records whose label was lost earlier stay `local_only`; nothing widens them.

## Affected creation paths

| Path | Before | Now |
| --- | --- | --- |
| agent `create_memory` | record commit, then label commit | one commit |
| event consolidation, batches (`FinishEvent`) | `FinishEvent`, then label commits | one commit with the event state |
| extracted text, restricted conversation, held conversation | no default label | unchanged (cap `local_only`; the grant and gate are still checked) |
| manual / balanced candidate labels | in the `FinishEvent` transaction | unchanged |
| owner (user) creations | no default label | unchanged |

## Tests (`crates/memory-storage/tests/atomic_label.rs`, replacing the characterisation)

Every privacy level and the effective metadata; label and record roll back together (fault after the label row); unknown acknowledgement then a keyed retry keeps the label and does not duplicate; replay after narrowing answers `NotFound`, writes nothing and never widens; owner narrowing concurrent with creation always wins (40 rounds, widened writer delay, 0 overwritten; the same shape of test overwrote 1 to 3 of 40 before the change); a default, binding, provider or write-grant change after the decision fails closed and writes nothing (deterministic, at the commit boundary); the label never exceeds the cap or the default; an event batch of three is created and labelled in one commit or not at all (fault injection, then retry); lexical visibility to another agent follows the label and a later narrowing hides the record; `diagnose` "ranking metadata" passes after each scenario. `writer_timeouts.rs`: the "label lost" characterisation became `an_unknown_outcome_keeps_the_default_sharing_label`.

**Not covered by a new test:** dense retrieval visibility (the existing `m5a1_isolation` and `m5e_eligibility` suites pass; they read the same `privacy` metadata); consent changes (adapter-side, see ADR-0052 A.4); a kill of the process (not injected anywhere in this work); a concurrent-narrowing test that does not rely on a widened timing window is replaced by the deterministic gate tests above, and the stress test is kept as an additional check only.

## Results (local, Windows)

`cargo fmt --all -- --check` clean; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --workspace --no-fail-fast`: 588 passed, 0 failed, 14 ignored. CI results are recorded in the PR.

## Compatibility

Old commits and operation rows replay as before. Agent creations can now answer `POLICY_CHANGED` (409) or `AUTHORIZATION_CHANGED` (403) when policy or grant change while the request is in flight; the adapter treats 409 as non-transient, so a caller repeats the request deliberately under the same key. The wire format, the schema (version 13) and the response of a successful creation are unchanged.

## Remaining risks

The gate and grant checks apply to agent creations only; other write paths still rely on the service's earlier grant check (a pre-existing gap, not widened). Consent revocation after dispatch is outside the daemon. Parts B and C (retry identity, redaction completion, protected restoration) remain open and blocking for production readiness. The Windows writer timeout cause (below) remains unresolved.
