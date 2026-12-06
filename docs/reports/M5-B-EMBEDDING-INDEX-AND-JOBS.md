# M5-B: embedding spaces and durable indexing jobs

> **Status:** **CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06); PR #5 merged as `99fc53f` (head `ddeac18`), CI green; not released. Power-loss validation of the relaxed index flush is mandatory before production and has not been done. · **Date:** 2026-12-06
> **Reviewed HEAD 3279933:** direction accepted (maintainer, 2026-12-06), not accepted for merge until the three points of the finalization were done (below).
> **Design:** [ADR-0042](../adr/0042-vector-index-storage-and-jobs.md) (Proposed), [ADR-0034](../adr/0034-derived-index-and-embedding-spaces.md) · **Architecture:** [M5 §4, §6](../M5-ARCHITECTURE.md)

## What exists

Migration 10; `memory_core::index` (space identity and validation, `IndexStore`, chunking, `Embedder`, deterministic `FakeEmbedder`, `IndexWorker`); `memory_storage` index module (jobs, vectors, activation, reconcile, purge, eligibility read); owner-only `index_*` service methods; a `doctor` check. **No** real model, model download, dense search channel, fusion, adapter, paid API or live client. No retrieval result changes (the frozen baseline is identical to the post-M5-A1 one).

## Correctness evidence

| Claim | Test (`m5b_index.rs` unless noted) |
|---|---|
| Existing and new records are indexed; activation refused while incomplete; duplicate space refused | `a_space_indexes_existing_and_new_records_and_activates_only_when_complete` |
| A commit does not wait for a busy model (worker blocked inside the embedder, five commits finish) | `a_commit_never_waits_for_inference` |
| Kill and restart: leased jobs of a dead worker are taken over, the late completion is refused, rerun changes nothing | `a_crash_between_claim_and_completion_converges_after_restart` |
| Fault after vectors are written: nothing half written, job recoverable | `a_fault_while_storing_vectors_leaves_nothing_half_written` |
| Old-revision vectors never served; a late result for an old revision stores nothing | `vectors_of_old_revisions_are_never_read_and_late_results_are_dropped` |
| Archive and redaction remove vectors and jobs in every space; reconcile and rebuild do not bring them back | `archived_and_redacted_records_leave_every_space_and_no_job_remains`, `a_redacted_record_is_not_restored_into_the_index_by_reconcile` |
| Eligibility on every vector read (project scopes, privacy floor, other workspace); agents cannot administer | `eligibility_is_applied_to_every_read_of_vectors` |
| Spaces never mix; one active pointer; active space cannot be discarded | `spaces_never_mix_and_the_pointer_switches_in_one_step` |
| Rebuildable after losing every derived row | `the_index_is_rebuildable_from_the_canonical_records` |
| A batch decides each item on its own; a fault rolls the whole batch back; foreground commits are neither blocked nor is indexing starved | `a_batch_decides_each_item_and_a_fault_rolls_the_whole_batch_back`, `indexing_in_the_background_neither_starves_nor_blocks_canonical_commits` |
| Backoff, dead jobs, error stored as a code only, administrator retry | `failures_back_off_then_die_and_can_be_retried_by_an_administrator` |
| Space validation, wrong-sized or non-finite vectors refused | `a_space_must_describe_itself_completely` |
| No space: no rows written; orphan vector reported and removed | `a_workspace_without_a_space_pays_nothing_...` |
| Migration 9 to 10 keeps records; interrupted migration 10 leaves schema 9 and can be repeated | `migration.rs` |

Earlier suites (purge inventory, restore, migration, isolation, rank parity) pass unchanged except the schema version number.

## Cost

Baselines: **post-M5-A1** (`data/m5a1-*.json`) is the immediate baseline; **M5-A** (`data/m5a-*.json`) for cumulative change. Frozen harness, release build, same machine, warm p95 ms. Raw: `data/m5b-scale-*.json`, `data/m5b-baseline.json`.

| Surface | 10 000: M5-A | M5-A1 | M5-B |
|---|---|---|---|
| search | 51 | 41 | 28 |
| compile, exact | 64 | 71 | 56 |
| compile, prefix5 | 96 | 125 | 116 |
| compile, hybrid | 444 | 226 | 170 |
| compile, fallback | 448 | 217 | 207 |

M5-B changes nothing on the read path, so the differences are machine load, not a speed-up. At 1 000 records: search 5.2, exact 17.5, prefix5 26, hybrid 68, fallback 75. Quality figures and result order are identical to `m5a1-final-baseline.json` (no difference in any compared field). No 100 000 or larger run was made.

### CI failure on main: `backup_of_10k_records_under_concurrent_writes_restores_exactly_to_its_boundary`

Windows run 47603367059 (main at `2901bf6`) failed at `spikes/storage-validation/tests/backup.rs:80`: `left: 49, right: 50`.

- **Line 80 is `assert_eq!(v.idempotency_probed, 50)`**, not the enforcement count. The spike probes 50 recorded operations; it can probe only as many as the backup holds.
- **Cause: the test, not idempotency.** The backup is taken a fixed 300 ms after four writer threads start. The vault holds 10 commits from populating plus however many updates the writers committed in that time. On a loaded machine that is fewer than 50 operations, so fewer than 50 probes exist. Not reproducible in 25 sequential local runs; reproduced in every run of 16 test processes started together (16 of 16 failed in several rounds, `probed` 40 to 48, which equals the operation count of the backup).
- No probe that was issued failed to be rejected as an idempotency mismatch in any run that reached the check; the enforcement assertion was never reached in the failing runs, so this is stated for the passing runs only (50 of 50, and 48 of 48 under the same 16-process load after the fix).
- **Fix without weakening anything:** the test now waits (bounded, 120 s) until the live vault holds at least 80 operations before taking the backup; the assertions `probed == 50` and `enforced == 50` are unchanged. The probe function now reports "needs N recorded operations, the backup holds M" in `problems` instead of silently probing fewer, and records what happened to any probe that was not rejected as a mismatch. 48 of 48 runs pass under the 16-process load that failed 16 of 16 before.
- The Windows job of PR #5 at `3279933` passed; main still has the red run until this fix is merged.

### Commit latency and indexing: optimisation pass

Method: `m5b_cost.rs`, interleaved rounds (median of 5 for the final run), a fresh vault per run (2 000 records, 400 commits back to back, or 200 at 50 per second), the worker with a backlog of the 2 000 base records for the whole run so that it works as hard as it may. Raw files `data/m5b-cost-*.json`. Single runs of every variant, the baselines included, show outliers of 20 to 30 ms that are machine noise, which is why the median of rounds is used.

**1. CPU against writer contention.** An embedding thread that spins on inference and writes nothing changed commit p95 by +3 % and +7 % in the two 5-round runs (`opt4`, `final`); in 3-round runs it showed +5 % and +63 %, the latter from outlier rounds. A worker with an instant embedder (writer only, no inference CPU) with batched completions and the background lane but before the other steps: p50 7.7 against 3.8 ms, p95 12.9 against 6.2 ms. The cost is writer occupancy, mostly the flush at each background COMMIT and collisions with foreground commits, not inference CPU on this machine.

**2. What was changed**, one step at a time (medians; files `m5b-cost-opt1` to `opt4` and `final`; "dense" = back-to-back commits):

| Step | Dense foreground, full worker | Indexed per second | Worker alone |
|---|---|---|---|
| First implementation (one job per transaction, same queue) | p50 +40 to 55 %, p95 +65 to 85 % (`m5b-cost-run*.json`) | 100 to 300 | 180 to 330 |
| 1. Batched completions (`complete_jobs`, savepoints), separate bounded background queue, foreground first | p50 7.8 ms (3.8 baseline), p95 17.8 ms (6.2 baseline) | 720 | 1 630 |
| 2. Background transactions with `synchronous=NORMAL` | p50 5.4 ms, p95 12.0 ms | 995 | 3 240 |
| 3. Quiet window (2 ms) and starvation limit (500 ms) | p50 3.9 ms, p95 6.2 ms (+4 %) | 27 to 35 | 2 370 to 2 470 |
| 4. Rest of 15 times the job's duration while foreground is active (duty cap) | p50 3.9 ms, p95 6.4 ms (+6 %) | 27 | 1 180 (rest still active after the setup commits) |
| Worker batch of 4 or 8 instead of 16 (tested, not adopted) | not run | sparse foreground p95 13.5 ms either way, no better than 16 | |

Steps 1 to 3 met the target for back-to-back commits. With **sparse** foreground (50 commits per second) step 3 left the worker with a backlog chaining transactions in every gap: p95 13.0 ms against 9.4 ms inactive (+39 %), 427 records/s. Step 4 fixed that (below). Batch size did not matter: what costs is how often the writer is busy, not how long one transaction is.

**3. Result against the target (at most 20 % commit p95 against the same implementation with indexing inactive)**, `data/m5b-cost-final.json`, 5 rounds, median p95:

| Foreground | Indexing inactive | Full worker | Overhead | Records indexed per second |
|---|---|---|---|---|
| back to back (about 260 commits/s) | 6.06 ms (no space), 9.34 ms (space, no worker; one noisy round) | 6.43 ms | +6 % against no space | 27 |
| 50 commits per second | 10.71 ms (space, no worker) | 11.15 ms | +4 % | 98 |
| none for more than 1 s (backlog catch-up, worker alone) | | | | about 1 200 to 2 400 |

The target is met in this harness. Commit p50 is unchanged (3.9 ms against 3.8 ms back to back). **The price is indexing speed while canonical writes are active:** a backlog of 2 000 records takes about 75 s at 27 per second under saturated foreground writes, and under sustained writes a new record may wait a long time for its vector. Without a recent foreground write (1 s) the index catches up at full speed. The fixed policy values (2 ms, 15 times, 500 ms, 1 s) were chosen from these runs only.

Before the optimisation (first implementation, `data/m5b-cost-run*.json`): worker alone 180 to 330 records/s; with a worker running commit p50 +40 to 55 %, p95 +65 to 85 %.

Worker alone (idle, `worker_alone` in the final file): 1 182 records/s when started right after the commits (rest still active), 2 400 to 3 200 in the earlier stages; the figures are for the fake embedder and say nothing about a real model.

Storage: about 880 bytes per indexed record at 64 dimensions including SQLite overhead (the earlier figure of 1.8 KB included records written during that run).

## Limitations

- Brute-force eligible reads are linear in vectors; nothing uses them yet.
- `eligible_vectors` is a primitive; the dense channel and fusion (M5-C, M5-F) must still keep the ADR-0041 isolation properties and re-check at delivery.
- Deleting rows does not erase bytes from free pages until compaction.
- Timing side channels of ADR-0041 remain; no new side-channel analysis for vectors.
- No fairness across workspaces; one worker per space is assumed (leases make more safe, not tuned).
- Background transactions skip the log flush (see ADR-0042 point 9). Power loss can drop the last background transactions; jobs then reappear as leased or pending and results are recomputed. Not tested by pulling power.
- Under sustained foreground writes, indexing is deliberately slow (see above). A bounded indexing latency would need a policy decision.
- The duty-cap constants are fixed, not configurable, and tuned on one Windows machine.
- Windows results only; Linux and macOS come from CI.

## Not done

No real embedder or model, dense search, fusion, M5-C, 100 000 or million-record benchmark, release, or merge.
