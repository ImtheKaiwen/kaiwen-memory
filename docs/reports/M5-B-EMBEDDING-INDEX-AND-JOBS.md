# M5-B: embedding spaces and durable indexing jobs

> **Status:** implemented, awaiting maintainer review; draft PR, not merged, not released · **Date:** 2026-12-06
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

### Commit latency (`m5b_cost.rs`, 2 000 records, 400 commits per phase, three runs)

| Phase | p50 ms | p95 ms |
|---|---|---|
| no space | 4.3 to 4.7 | 7.2 to 7.4 |
| space exists, jobs queue, no worker | 4.3 to 4.9 | 7.5 to 11.7 |
| space, worker running (5 ms between batches) | 6.5 to 7.0 | 11.9 to 13.5 |
| space, worker running (100 ms between batches) | 5.6 to 5.8 | 11.5 to 12.3 |

- Enqueueing alone adds no measurable p50; the p95 spread (7.5 to 11.7) is within run-to-run noise on this machine, which varied by 2 to 3 times between unrelated earlier runs.
- **A running worker raises commit p50 about 40 to 55 % and p95 about 65 to 85 % in this harness.** It competes for the single writer (claims and completions are writer commands) and, in this harness, for CPU with the fake embedder. A pause between batches reduces it only to about 30 %. The acceptance wording "commit latency unaffected" is therefore met in the sense that **commits never wait for inference** (tested), **not** in the sense of no measurable cost while indexing. Batched completions or a lower-priority path are candidates for M5-C.
- Worker throughput (fake embedder, dimension 64): about 180 to 330 records per second alone. Not a model figure.
- Storage: about 1.8 KB per indexed record at 64 dimensions including SQLite overhead and records written during the run (about 256 bytes of vector per chunk).

## Limitations

- Brute-force eligible reads are linear in vectors; nothing uses them yet.
- `eligible_vectors` is a primitive; the dense channel and fusion (M5-C, M5-F) must still keep the ADR-0041 isolation properties and re-check at delivery.
- Deleting rows does not erase bytes from free pages until compaction.
- Timing side channels of ADR-0041 remain; no new side-channel analysis for vectors.
- No fairness across workspaces; one worker per space is assumed (leases make more safe, not tuned).
- Windows results only; Linux and macOS come from CI.

## Not done

No real embedder or model, dense search, fusion, M5-C, 100 000 or million-record benchmark, release, or merge.
