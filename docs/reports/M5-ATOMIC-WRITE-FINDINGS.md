# M5 atomic write and retry findings

> **Status:** investigation for [ADR-0052](../adr/0052-atomic-write-and-retry-contract.md) (accepted as direction; implementation order A, C, B, only A authorized) · **Date:** 2026-12-09 · Synthetic data and disposable vaults only. No production code changed.

Each finding is classed **confirmed** (a test in this PR shows it), **code reading** (not exercised) or **hypothesis**.

## A. Initial sharing label (`crates/memory-storage/tests/atomic_label.rs`)

| # | Finding | Class |
| --- | --- | --- |
| A1 | The default label of an agent is a second commit after the record (`apply_default_label` in `service_m3.rs`); an unknown outcome loses it, towards `local_only` | confirmed (`writer_timeouts.rs`, earlier slice) |
| A2 | A keyed replay after the owner narrowed the record does **not** re-apply the default and does not widen: label stays `local_only`, no second record | confirmed (`a_keyed_replay_never_restores_a_more_permissive_label`) |
| A3 | That replay is answered `NotFound` to the author (the record is no longer visible to the agent): nothing leaks, but the author cannot learn that its write committed | confirmed (same test) |
| A4 | An owner narrowing made between the record commit and the default label commit is **overwritten** by the later policy row (policy is an append-only log, last row wins, the insert is unconditional) | confirmed under a widened window (`the_default_label_commit_can_overwrite_a_narrowing_made_between_the_two_commits`, `#[ignore]`, run on demand): 3 runs with a 10 ms writer delay: 2, 1 and 3 of 40 narrowings widened. The unwidened window is microseconds; its frequency in ordinary use is **not** measured |
| A5 | The same two-commit shape exists in the event processor (`FinishEvent`, then `apply_default_label`) | code reading |
| A6 | A stale default read (the owner changes the default between the policy read and the label write) | hypothesis, same window as A4 |

**Maintainer classification: A4 is a blocking authorization and privacy defect** (a label widened against a later owner action), not a replay defect. It requires an owner narrowing in a microsecond window; its frequency in ordinary use is not measured. **B is a write-integrity and retry-identity defect.**

## B. MCP retry identity (`crates/memory-agent/tests/retry_identity.rs`, fake loopback daemon)

| # | Finding | Class |
| --- | --- | --- |
| B1 | A retry with a new native call id and identical arguments reaches the daemon under a **different** key; the daemon cannot deduplicate it | confirmed |
| B2 | Redelivery of the **same** native call id is refused (`CAPTURE_NOT_AUTHORIZED`) before the daemon: the claim is consumed once | confirmed |
| B3 | Every batch call gets a fresh event key; both are accepted | confirmed |
| B4 | Keys carry time, process id and a counter, so a restart cannot reproduce one | confirmed |
| B5 | The adapter does not retry automatically; `transient()` is used by the spool for hook events only | code reading |

The daemon already rejects the same key with a different payload (`IDEMPOTENCY_MISMATCH`); what is missing is a key that survives the model's retry.

## C. Redaction completion (`crates/memory-storage/tests/redaction_completion.rs`)

| # | Finding | Class |
| --- | --- | --- |
| C1 | If the acknowledgement expires, the redaction **still commits** and the live content is replaced; the service returns before the ledger step, so the ledger file does not contain it | confirmed |
| C2 | The next start writes the ledger (`finish_redactions`): the interval closes at start, not at retry | confirmed |
| C3 | Retrying the same confirmation after the commit is answered `STALE_PLAN`; it does not complete the ledger and does not tell the caller the redaction happened | confirmed |
| C4 | Restoring an older backup while the live vault is readable is **protected**: the ledger is rebuilt from the database first | confirmed |
| C5 | An explicit stale ledger copy is **rejected** while the live vault can be compared | confirmed |
| C6 | With the live vault unavailable the default flow fails closed (an error asks for a ledger or `--no-purge-ledger`). If the operator names a stale ledger copy, the restore succeeds and the content of a redaction that committed but is not in that copy **is back** | confirmed (`without_the_live_vault_a_stale_ledger_cannot_be_told_from_a_current_one`) |
| C7 | A process stop between the commit and the ledger write is **simulated** by the state the service leaves on return (ledger lacks the entry). **Actual process termination was not tested.** | limitation |
| C8 | A restart that does not happen (the vault is lost) means the ledger is never reconciled | hypothesis consistent with C6 |

**Maintainer classification: C6 is a blocking privacy defect for protected restoration and purge-safety claims.** It is demonstrated under an explicit stale-ledger restore with the live vault unavailable. It is **not** a failure of the current default restore path, which fails closed. The existing CLI text already warns that later redactions than the ledger copy cannot be detected. No forensic deletion is claimed: earlier backups and copies outside the vault are untouched by design.

## Status of the tests

`atomic_label.rs`, `retry_identity.rs` and `redaction_completion.rs` in this PR **characterise existing defects; they are not desired permanent behaviour**. The A tests are replaced by regression tests of the corrected behaviour in the implementation PR; the report keeps the historical evidence.

## Commands run (local, Windows)

```
cargo test --locked -p memory-agent --test retry_identity                      4 passed
cargo test --locked -p memory-storage --test atomic_label                      1 passed, 1 ignored
cargo test --locked -p memory-storage --test atomic_label -- --ignored         3 runs, race reproduced each time
cargo test --locked -p memory-storage --test redaction_completion              5 passed
```

CI results are recorded in the PR.

## Not done

No implementation, no migration, no change of a timeout or durability setting, no retry added, no live agent, no benchmark.
