# M5 atomic initial sharing label: implementation (ADR-0052 part A)

> **Status:** implemented in a draft PR, awaiting review · **Date:** 2026-12-09 · Parts C and B are **not** implemented (not yet authorized).

## What changed

- `CommitRequest.initial_label: Option<InitialLabel { cap, gate }>` (`serde(default)`). The writer evaluates it inside the commit transaction (`exec_commit`):
  0. the principal must not be revoked (`disabled_at_us IS NULL`), else `PRINCIPAL_REVOKED` (HTTP 403). `DisablePrincipal` keeps the grant rows, so the grant check alone did not catch a revocation;
  1. the creator must still hold the write grant (and the read grant and a resolvable destination where the operation returns the record, i.e. `create_memory`), else `AUTHORIZATION_CHANGED` (403) / `SHARING_POLICY_UNKNOWN` (409);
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

## Authorization boundary (precise)

| Condition | Checked | Where |
| --- | --- | --- |
| credential valid (token, expiry) | before dispatch, by authentication | **not** rechecked at commit: a token that expires, rotates or is replaced after authentication does not abort the write, and an accepted durable event is processed under the authority its submitter has now (not revoked, grant held), never under the expiry of the transport credential |
| adapter-side consent | before dispatch, by the adapter | outside the daemon; not rechecked |
| principal not revoked | service, then **in the commit** | `PRINCIPAL_REVOKED` |
| write grant | service, then **in the commit** | `AUTHORIZATION_CHANGED` |
| read grant, destination resolves | service, then **in the commit**, only for `create_memory` (it returns the record) | `AUTHORIZATION_CHANGED`, `SHARING_POLICY_UNKNOWN` |
| providers, bindings, creator's default | read before the decisions, **compared in the commit** | `POLICY_CHANGED` |
| cap (held, restricted, extracted) | service decision enters the commit | label never above the cap |

These apply to the creation paths that carry an initial label (agent `create_memory`, event consolidation, extraction). **This is not a general authorization rewrite: every other write path (updates, relations, evidence, validity, owner writes) still relies on the service check made before the commit, and a revocation racing with those is not addressed here.**

## Event and extraction routes

| Route | Label | Notes |
| --- | --- | --- |
| structured event candidates, nothing waiting | `min(default, shareable)` in the commit | default label |
| structured candidates while the conversation is held (a user statement is waiting or unprocessed) | cap `local_only` | the owner may share explicitly later |
| direct write in a held conversation | cap `local_only` | held evidence note as before |
| extraction, owner policy `share = local_only` (default) | `local_only` | the agent's default does **not** apply (cap `local_only`) |
| extraction, owner policy `share = trusted_agents` | `trusted_agents` via the existing `FinishEvent` labels | the one explicit owner-configured way to share; written in the same transaction as the record |
| legacy marked statements (`statement_commit`) | no initial label | unchanged: they were never labelled by the default |
| owner (user) creations | no initial label | unchanged |

The explicit extraction label cannot override a restriction that requires `local_only`: the restrictions that exist are the held conversation and restricted candidates, which are evaluated only on the structured-candidate and direct paths and never on the extraction path, and extraction is skipped entirely for conversations that used external sources (`payload.external`). Extraction does not consult `held`; its sharing is governed by the owner's explicit policy alone (recorded below).

**Stale policy and events.** `POLICY_CHANGED` wrote nothing; an event that meets it is **retried** (state back to accepted, bounded by the event's attempts) and decides again under the then-current policy, not quarantined and never reported as processed. `PRINCIPAL_REVOKED`, `AUTHORIZATION_CHANGED` and `SHARING_POLICY_UNKNOWN` are permanent and quarantine the event, so the owner decides. Unit-tested as `retry_classification`; a deterministic end-to-end interleaving inside event processing is not available without a test seam and was not added.

**Dependencies of event batches.** A candidate's `depends_on` is checked with the submitter's current visibility when the commit is built, so a support the submitter cannot see quarantines the event and creates no record and no edge (tested). Record labels are deliberately outside the policy gate, so a narrowing of the support's own label in the interval between that check and the commit is not caught by it; disclosure is still decided per record at read time (the existing dependency-closure tests), so the new edge discloses nothing.

## Pre-existing issues outside the approved scope (recorded, not changed)

1. Other write paths do not recheck principal revocation or grants at the write boundary.
2. The record-label race for a dependency described above.
3. Event processing for an agent with no resolvable destination still labels by the default (the destination is not required for a durable event); `create_memory` refuses with `SHARING_POLICY_UNKNOWN` as before.
4. Extraction does not consult the held state.

## Dense isolation (`crates/memory-storage/tests/atomic_label_dense.rs`)

Two tests, each in the snapshot path and, with the dense fixture's warm mode, the segment-backed path: records created by the agent with a permitted label, a `local_only` default and a permissive default overridden by a restriction (`cap = local_only`); effective `privacy` metadata (2, 0, 0); the agent receives the permitted record and neither hidden one, the owner receives all; after a later owner narrowing the agent no longer receives it. The agent's observable result (titles, scores, completeness, unusable vectors, and whether another page exists, at limits 10 and 2) equals that of a vault that never contained the withheld records. Synthetic embedder, six small records per vault.

## Race evidence (deterministic)

`atomic_label.rs`: an external connection holds the SQLite write lock; a `create_memory` that returns `Timeout` has passed every service-side check and been admitted; the test changes the state inside the lock-holding transaction and releases it. Revoked principal, withdrawn write grant, withdrawn read grant, a changed default, a changed binding and a changed provider each leave no record and no label row; a positive control without a change commits with its label. A mutation check (the principal test with the revocation check disabled) fails, as it must. The refusal codes are asserted at the commit boundary (`the_commit_names_why_it_refused`).
