# ADR-0052: Atomic initial label, logical operation identity and redaction completion

> **Status:** Proposed (design only; implementation awaits maintainer approval) · **Date:** 2026-12-09
>
> Evidence: [M5-ATOMIC-WRITE-FINDINGS](../reports/M5-ATOMIC-WRITE-FINDINGS.md). Tests: `crates/memory-storage/tests/atomic_label.rs`, `crates/memory-agent/tests/retry_identity.rs`, `crates/memory-storage/tests/redaction_completion.rs`. No production code changed by this ADR.

## Context

Three findings of the writer reliability review ([M5-WRITER-RELIABILITY](../reports/M5-WRITER-RELIABILITY.md)) share one shape: a logical operation is split over several durable steps, and an unknown outcome (a timeout whose write may still commit) lands between them.

- **A.** `create_memory` commits the record, then writes its sharing label in a separate policy commit (`apply_default_label`). Confirmed: the label is lost after an unknown outcome (towards less visibility); a narrowing made between the two commits is overwritten by the later, unconditional policy row (reproduced, widening 1 to 3 of 40 narrowings under a widened window); a keyed replay after narrowing answers `NotFound` to the author.
- **B.** The MCP adapter gives every tool call a fresh idempotency key. Confirmed: a model that retries after an unknown outcome sends the same payload under a different key, and the daemon cannot tell. Redelivery of the same native call id is refused before the daemon.
- **C.** `redact` returns before the purge ledger is written if its acknowledgement expired. Confirmed: the redaction commits; the ledger lacks it until the next start (`finish_redactions`); the retry is answered `STALE_PLAN`; restoring an older backup is protected while the live vault is readable, and unprotected if the live vault is gone and the operator names an older ledger copy.

## Decision (proposed)

### A. The initial label is part of the creation commit

1. `CommitRequest` gains an optional `initial_label` instruction (`principal_id`, and the rule that selects the default). The writer evaluates it **inside the same transaction** as `Memory::Create`, from the policy rows visible to that transaction, and inserts the label row there. No second commit exists; there is no window.
2. The effective label is `min(default of the principal at commit, restrictions)` in the order *local_only < shareable*; any restriction wins: an explicit local-only restriction, an extraction policy that keeps the record local, a **held** candidate (never receives the default), an unbound or unknown provider, an unreadable default. Unknown means local_only.
3. Authorization and extraction-policy enforcement stay where they are, before the commit; only the label moves. Manual, balanced and held candidate paths keep their rules: manual and balanced candidates promoted by an owner take the owner's label decision; held candidates are local_only until the owner shares them.
4. A batch (event consolidation, `FinishEvent`) writes every label in its one commit; a failure rolls records and labels back together.
5. **Replay returns the stored result and never writes a label.** What the caller may see is computed from the current policy at replay time (as today). A replay after an owner narrowing therefore cannot restore a wider label. A narrowed record the author can no longer see is answered with a stable `LABEL_NARROWED` (or the same outcome as today) that tells the author the write committed without disclosing content: *open question for the maintainer*.
6. A later owner change is a later policy row and wins by order; nothing unconditional follows it.
7. The derived label column used for ranking (`current_state` rank metadata) is written in the same commit, so the index generation and the ledger cannot disagree (`vault::check` already detects a disagreement).

### B. A logical operation identifier

Three identifiers stay distinct:

| Identifier | Scope | Lifetime | Use |
| --- | --- | --- | --- |
| Transport request id (JSON-RPC `id`) | one connection | one request | correlate a response |
| Native tool-call id (`claudecode/toolUseId`, `callId`) | one model invocation | consumed once | authorization binding only; **never an idempotency key** |
| Logical operation id | one intended write | until acknowledged or expired | idempotency |

1. Write tools accept an optional `operation_id`. If absent, the adapter issues one and returns it in **every** result and in every unknown-outcome error (`outcome: "unknown"`, `operation_id`). The tool description tells the model to reuse it when retrying that same write and never otherwise.
2. The daemon key is `mcp2:{conversation}:{operation_id}` (batch items: `...:{index}`). The daemon already scopes keys by workspace and principal and rejects the same key with a different payload (`IDEMPOTENCY_MISMATCH`); the conversation is added so a key cannot be replayed from another conversation.
3. The adapter keeps a bounded journal of pending operations (file next to the spool: operation id, tool, argument digest, state), bound to the consent generation. It survives reconnects and restarts; it is discarded on revocation, and a retry after revocation is refused before the daemon (`CAPTURE_NOT_AUTHORIZED`).
4. Two intentionally separate writes with identical content use different operation ids and remain separate. A key is **never derived from content alone**.
5. No automatic retry is introduced. A retry exists only when the model (or user) calls the tool again with the same `operation_id`.

### C. Redaction completion

Layers, kept apart in text, API and tests: (1) **logical redaction** (the committed `redactions` row and replaced content), (2) **derived-data cleanup** (vectors, segments: purge obligations, ADR-0045), (3) **purge-ledger persistence** (`purge-ledger.json`), (4) **physical compaction** (offline `compact`; application-level, not forensic erasure).

1. The `redactions` row is already the durable completion obligation (`finish_redactions` runs at every start). Add an explicit completion record (`ledger_recorded`, `log_truncated`, `derived_cleaned`), so progress is visible.
2. A redaction request carries a stable `redaction_request_id`. A retry with that id returns the stored report **and runs the missing completion steps**; it does not answer `STALE_PLAN` for an operation that committed.
3. The ledger is written **ahead**: a `prepared` entry (identifiers and spec only, fsynced) before the commit, finalised after it. A crash after the commit always leaves the entry in the file. An entry that is `prepared` and has no database row is applied by a restore (it fails towards more redaction, which the owner confirmed) and reported as such.
4. Restore is **fail-closed**: an explicit ledger copy that cannot be compared with a live vault is refused unless the operator passes an explicit acknowledgement (`--accept-unverifiable-ledger`); the result then says `purge_safety: "unverified_ledger"`. `--no-purge-ledger` stays, and stays labelled `unprotected`.
5. The ledger carries a monotonic `sequence`, so a copy can be shown to be older than another copy of the same vault.

## Alternatives

- **A:** keep two commits and add a compare-and-set on the label (leaves the loss window, adds retries); apply the default on replay (can widen after narrowing, rejected by the maintainer); store the label in the record body (changes the revision model).
- **B:** derive the key from content (merges separate intentional writes, rejected); use the native call id as the key (a model retry has a new id, so it would not help); retry automatically in the adapter (duplicates a canonical write when the first commit lands late, rejected).
- **C:** write the ledger inside the database transaction only (the file would still be outside the database and the live vault may be gone); a mandatory second copy outside the vault (useful, but a deployment decision, listed as future work).

## Trade-offs

A changes the creation transaction and the commit request (a schema-compatible change: label rows are existing `sharing_policy` rows). B adds a small file journal and a tool argument. C adds an fsync before every redaction commit and a restore flag. None adds a dependency, a mandatory service or telemetry.

## Backward compatibility and migration

- **A:** no schema change is needed; labels are policy rows as today. Records created before the change keep their labels; records whose second commit was lost stay `local_only` (a conservative state, never widened automatically). Old operation rows replay as before.
- **B:** old `mcp-` keys keep working; `operation_id` is optional on the wire; a client that never sends it behaves as today except that results now name it.
- **C:** the ledger format moves from `kaiwen-purge-ledger/1` to `/2` (readers accept both; `/1` has no `sequence` and no `prepared` state and is treated as unverifiable by the new restore rule). Migration of the `redactions` table adds nullable completion columns (the next migration, upgrade only).

## Privacy and durability analysis

- A narrowing is never overwritten by a default after this change; a replay never widens.
- The model, hook and tool text never carries privileged instructions; the journal stores digests, not content.
- C does not claim forensic deletion: file-system blocks, earlier backups and copies outside the vault are untouched. **A demonstrated resurrection of redacted managed content exists today under the conditions in the findings report (live vault unavailable and a stale ledger copy named by the operator); the specification treats it as a blocking privacy defect for any claim of purge-safety.** The default restore path fails closed.
- Durability: A removes one commit; B adds none; C adds one fsync of a small file before the redaction commit; no durability setting is weakened.

## Verification plan

A: a test per path (manual, balanced, held, batch, replay-after-narrowing, concurrent policy change with a hook placed between statements) plus `vault::check`. B: the adapter tests extended from `retry_identity.rs` (same operation id replays, different payload conflicts, separate ids stay separate, restart, revocation, batch partial success). C: the restore matrix of `redaction_completion.rs` with the proposed refusal, a fault between the ledger entry and the commit, and a retry that completes a missing step. Each with a negative case and a migration test for C.

## Proposed implementation scope (for approval)

1. A (storage commit op, service create path, event processor); 2. B (adapter journal and argument; daemon unchanged); 3. C (ledger `/2`, request id, restore refusal, migration 12). Three separate PRs, A first. Nothing here is implemented.
