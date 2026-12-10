# Bounded reliability investigation: writer timeouts and two timing tests

> **Status:** for review. The cause of the Windows writer timeouts is **not established**. · **Date:** 2026-12-08

No production timeout, durability setting or assertion was changed, and no retry was added.

## Writer timeouts

### Recorded occurrences

All on `windows-latest` in test fixtures unless said otherwise: `eligibility_precedes_the_pinned_limit` (several: M5-C and M5-D merges, `000b5eb`, `7038eea`), `add_relation` at `d553367`, `disputed_records_do_not_interfere` at `15ac604`; and, on the development machine during M5-E, one while indexing synthetic vectors at 100 000 and one in a 10 000 write round. Passing reruns do not resolve any of them.

### What `Timeout` can mean

| Origin | Limit | What happened to the write |
|---|---|---|
| Acknowledgement wait | `request_timeout_ms`, 10 s | admitted: **unknown**, may commit later |
| SQLite busy or locked | `busy_timeout`, 5 s | nothing of that group committed |
| Read connection not free | 5 s | that step did not start |

Queue admission is a different error (`QueueFull`). Until now the three were indistinguishable, which is why no occurrence could be explained.

### Added: diagnostics

The store records, for the last timeout: origin, time actually waited, whether and when the writer took the job, the writer's phase (lock wait, execute, commit including WAL flush and automatic checkpoint, after commit) and for how long, whether it was running a background transaction, and whether the reply was already there when the wait expired (late scheduling). The failing M5-A1 fixtures print it. **The next occurrence in them should say which origin it is**; this slice has none to show.

### Reproduced deterministically (`writer_timeouts.rs`, 6 tests)

An external connection holds the write lock, so no sleep decides an outcome; small limits are test options.

| Case | Result |
|---|---|
| Acknowledgement expires while the writer waits for the lock | commits afterwards, once; retry with the same key replays |
| A second write behind it | reported as queued, not taken; commits once |
| Same, retried **without** a key | **duplicate** (only a key makes a retry safe) |
| SQLite busy | nothing committed; the retry is a first write |
| Read pool exhausted | its own origin |
| `add_relation` with unknown outcome | one relation; retry replays |
| Agent write with a default sharing label, unknown outcome | record stays `local_only`, also after the keyed retry |

Not reproduced: a slow COMMIT or WAL flush (no fault point was added for it), and the CI failure itself.

### Established, and not

- **Correctness and durability:** an acknowledged write is committed with `synchronous=FULL`; a timed-out one is never reported as done and may or may not commit; a keyed retry does not duplicate. No lost acknowledged write was seen.
- **Defect-like behaviour found (not changed):** the agent's default label is a second write after the commit; after a timeout or crash between them a replay does not apply it. It fails towards **less** visibility. Applying it on replay could undo an owner's later narrowing, so a fix needs a design (apply it in the same commit).
- **Read from the code, not tested:** the MCP server makes a new idempotency key for each tool call, so a model that repeats a call after `TIMEOUT` can create a duplicate; the CLI retries up to three times with the same key. A redaction whose acknowledgement expires skips the service's immediate ledger write and log truncation, which are repeated at the next start.
- **Bounded progress:** a caller's wait is bounded; the writer's own work is not, and a stuck flush would stall every write.
- **Hypothesis, not shown:** in the failing fixtures one synchronous caller owns each vault, there are no index jobs and the vaults are small, which makes queue waiting, the read pool and a competing writer unlikely. That leaves the writer being slow for over 10 s (flush, checkpoint, antivirus or runner scheduling) while 15 fsync-heavy tests run in parallel. If so it is a bounded-progress matter on slow storage rather than a correctness one. The diagnostics exist to test this.

## macOS deadline test

`the_deadline_bounds_the_lock_wait_not_the_inference_that_follows` slept 100 ms and assumed the lock holder still had about 300 ms. **Cause established:** adding 200 ms there fails it the same way (500 ms; CI saw 585). It now waits until the backend is entered, checks that two passes ran one after the other, and for the `inference_busy` case holds the holder in the backend with a gate. The contract asserted is the same: the deadline bounds only the lock wait.

## Purge reader-lease test

`an_outstanding_reader_lease_…_not_reported_complete` failed once under full-suite load during M5-E; which assertion was not recorded. **A mechanism was reproduced:** its search after the purge starts a segment rebuild, and while a build is in flight the final sweep correctly refuses completion within the test's 300 ms; a slowed build makes it fail every time. The test now waits for builds to be idle before that sweep. All its assertions remain. Whether this was the historical failure cannot be shown.

## Occurrence during review

`16e1abd` (run 48113783841, Windows): `a_slow_segment_build_never_blocks_canonical_commits` failed with `Timeout` in the shared dense fixture (`set_sharing`, `dense_common/mod.rs:128`). That fixture did not yet print the diagnostics, so **the origin was again not captured**; it does now. Ubuntu and macOS passed; Windows tests after that file did not run.

## Remaining risks

Windows writer timeouts unexplained; no end-to-end write or query deadline; the label and MCP findings above; other timing-based sleeps remain in the suite and were not audited; Q5 NOT MET, Q6 NOT DEMONSTRATED; earlier durability, authorization and platform findings unchanged.

## Next

Wait for a diagnosed occurrence before changing anything in the writer. Separately, decide whether to design (1) the default label inside the commit and (2) a stable idempotency key for MCP writes.

## Occurrence at 338c77d (Windows): a test-design race, not a writer timeout

CI run 48116583412 failed on Windows only, in `m2::concurrent_dependency_changes_never_leave_a_stale_dependent_marked_current`
(`m2.rs:2209`, "no relation exists"), not with a `Timeout`; the fixture diagnostics added at 338c77d therefore
did not fire. This is a different failure from the writer timeouts above.

- **Established by code reading:** `apply_add_relation` returns `Conflict` when the support's revision changed
  between the service read and the commit. The test's eight dependents retried only five times (2 ms apart) and then
  returned without error, so on a slow runner all of them could give up while the editor was still writing and the
  final non-empty assertion failed. No product invariant (`f.invariants()` runs before it) was violated.
- **Not reproduced:** five runs with a 30 ms writer delay passed. The cause is therefore a code-reading finding, not a
  reproduction.
- **Change (test only):** retry until a 30 s wall-clock deadline (not a retry count, so a slow runner cannot stretch it); exceeding it now panics instead of returning silently. The
  assertion and the invariants are unchanged. Three local runs pass. A passing CI run is not evidence of the cause.

`last_timeout()` is a store-wide diagnostic snapshot of the latest timeout. It is not a per-request causal trace:
under concurrent failures it may describe another caller's timeout, and a later report overwrites an earlier one.

## First diagnosed occurrence (main CI at bb7ad95, Windows, 2026-12-09)

`m5a1_isolation::eligibility_precedes_the_pinned_limit` failed in the fixture's `set_sharing` with
`TimeoutReport { origin: AckWait, waited: 10.0008 s, taken_after: Some(38.1 µs), writer_phase: Commit, phase_for: 10.0006 s, writer_background: false, reply_was_ready: false }`
(run 48330363243). Kept apart:

- **Established writer phase:** the caller waited for the acknowledgement; the writer took the job within 38 µs (no queue wait, no lock wait before it began); it was inside the **COMMIT phase for the whole 10 s**, not in begin, execute or post-commit work; no reply was ready.
- **Possible contributors (none established):** slow storage or a slow synchronisation inside COMMIT, WAL checkpoint activity, and operating-system or runner scheduling. The same test file took 132 s and another test in it reported more than 60 s, which fits a slow runner but does not identify the cause. It is **not** inferred that disk synchronisation itself is responsible.
- **Unknown:** the root cause; whether the commit eventually succeeded is not recorded.

No timeout was raised, durability was not changed, no job was rerun to provoke it. `last_timeout()` remains a store-wide snapshot, not a per-request trace; here only one fixture call failed.

## Windows CI commit stall: evidence analysis, 2026-12-10 (OPEN — no root cause established)

Symptom: intermittent `Timeout` in `rust (windows-latest)`, test binary `m5a1_isolation` (fixture builders), `TimeoutReport { origin: AckWait, waited ≈ 10.0 s, taken_after: 22–38 µs, writer_phase: Commit, phase_for ≈ 9.99 s, writer_background: false, reply_was_ready: false }`. The writer took the job at once; it stalled inside `tx.commit()` (the probe's `Commit` phase spans the WAL write, the `synchronous = FULL` fsync **and** SQLite's automatic WAL checkpoint; the existing data cannot separate them).

| Run | Commit | Outcome | Binary time |
| --- | --- | --- | --- |
| main | 6dcaba1 | pass | 98.8 s |
| PR #22 | 3983d78 | pass | 77.7 s |
| main | 8299263 (docs only), attempt 1 / 2 | FAIL create_memory / add_relation | 138.9 s / 133.8 s |
| PR #23 | 3a9fddc / 3a14797 | pass | 117.5 s / (pass) |
| main | 9dec27f | FAIL set_sharing (+ `eligibility_precedes…`) | — |

Observations (not causes): the failing binaries are the slowest ones; the test does ≈ 1,215 sequential `synchronous = FULL` commits (60–100 ms each even when it passes; ≈ 34 s on the maintainer's machine, 3× that on the runner); `journal_mode = WAL`, `synchronous = FULL`, `secure_delete = ON`, default `wal_autocheckpoint`; a SQLite busy wait would end at 5 s with `SqliteBusy`, not run 10 s as `AckWait`; nothing issues `wal_checkpoint(TRUNCATE)` on those vaults; tests use separate temporary directories, so in-process lock contention is very unlikely. No CPU, disk or memory data of the runner is logged.

Hypotheses, by fit (inferred, **none observed**): a disk synchronization or I/O stall inside COMMIT (~50 %), runner pressure or OS scheduling (~25 %), real-time scanning of the temporary files (~15 %), checkpoint I/O inside COMMIT (~10 %, a sub-case of the first), in-process contention (< 5 %).

Done in response (test-only, no production timeout, durability or SQLite setting changed): the fixture now records the latency of every write and, on a failure, reports the failing step, its duration, the vault's age, the p50/p99/max of the earlier writes, the number of fixtures alive in the binary and the CPU count. The next occurrence therefore carries the evidence that separates "everything was slow" from "one commit stalled".

Proposed, **not run** (each needs repeated CI jobs on a throwaway branch): (A) a commit-latency probe with `wal_hook`, to see whether stalls land on checkpoint boundaries; (B) the same binary with `--test-threads=1` versus the default, repeated, plus a raw `FlushFileBuffers` loop on the runner's temporary drive. A passing rerun does not close this finding.

## Windows commit stall: bounded diagnostic plan (2026-12-10, fixed BEFORE any run)

Maintainer authorization (2026-12-10): small, controlled experiments on existing synthetic fixtures; **at most four dedicated Windows diagnostic CI runs** (standard PR CI is not counted and is not used to provoke the failure); no production timeout increase, no weakening of `synchronous`/WAL/durability, no antivirus or OS settings changes, no new dependency, unsafe integration or paid runner. The hypothesis percentages above are **not measured probabilities** and are not used as a technical conclusion.

**Question.** Where does the time go when a commit takes about 10 s: the disk flush, a checkpoint inside the commit, contention between parallel writers, or interference from file creation and deletion?

**Instrument.** `crates/memory-storage/tests/diag_commit_latency.rs` (`#[ignore]`, diagnostic only) and the manually triggered workflow `diag-windows.yml` (Windows, read-only permissions). One run executes, in this order, on the runner's temporary drive with the product's pragmas (`WAL`, `synchronous=FULL`, `secure_delete=ON`), 1,500 commits of 5 x 1 KiB rows each per loop:

| Variant | What differs | What it separates |
|---|---|---|
| v0 | no SQLite: 4 KiB write + `sync_all` | the disk flush alone |
| v1 | one writer, product pragmas | SQLite commit on this disk |
| v2 | four writers at once, four directories | contention between parallel test threads |
| v3 | as v1 with `wal_autocheckpoint=0` on the probe's own scratch database (observation only) | commits that pay for a checkpoint |
| v4 | as v1 while another thread creates and deletes small files | cleanup and file-system churn |

**Measured per variant:** n, p50, p90, p99, max, number of commits over 1 s and over 5 s, number of growths of the database file seen (in WAL mode only a checkpoint writes it, so a growth marks a checkpoint boundary), and the latency of those commits. (The first draft counted WAL shrinks; the WAL file is reused rather than truncated, so that detector never fired locally and was replaced before any CI run.) The runner facts (CPU, memory, drives) are printed first.

**Comparison method.** Within one run, v1 against v0 (is a slow commit a slow flush?), v2 and v4 against v1 (does contention or churn move the tail?), v3 against v1 (do the slow commits sit on checkpoint boundaries?). Across runs, the same variant's tail (p99, max, over1s, over5s) is compared to judge run-to-run variance. A cause is only named if a variant reproduces a commit of seconds that the others do not, and the same holds in a second run. A passing run with no tail proves nothing.

**Run budget:** 0 of 4 used (a run is counted when the workflow starts). Planned: run 1 (all variants), run 2 (repeat), run 3 only to resolve an ambiguity found in 1 and 2, run 4 reserved. If nothing is established, the finding stays an open production blocker.

**Not run yet, and why:** serial versus parallel execution of the real `m5a1_isolation` binary is not part of the probe workflow (it adds about 3 minutes per variant and the probe's v2 models the parallel case); it remains available as a later run only if the probe is ambiguous.

### Diagnostic run 1 of 4 (2026-12-10, run 48566642685, GitHub-hosted `windows-latest`, AMD EPYC 9V45, 4 logical CPUs, 16 GB)

**No stall was reproduced; no cause is established.** Per variant (n = 1,500 commits; seconds):

| Variant | p50 | p99 | max | over 1 s | checkpoint commits seen, max latency of one |
|---|---|---|---|---|---|
| v0 raw write + flush | 0.0042 | 0.171 | 0.508 | 0 | - |
| v1 SQLite, one writer | 0.0050 | 0.039 | 0.158 | 0 | 6, 0.085 |
| v2 SQLite, four writers (each of 4) | 0.0294 | 0.07 | 0.40 to 0.42 | 0 | 6, 0.18 to 0.25 |
| v3 no automatic checkpoint (probe only) | 0.0043 | 0.011 | 0.043 | 0 | 0 |
| v4 SQLite + file churn (798 directories cycled) | 0.0069 | 0.056 | 0.364 | 0 | 6, 0.115 |

Readings that the data supports (not causes): four parallel writers raised the median about six-fold and the maximum to 0.4 s but produced no commit over 1 s; a commit that pays for a checkpoint was 2 to 3 times slower than the maximum of the rest only in v2; the raw disk flush alone reached 0.5 s once. The failing test binary shows a p99 of about 1.1 s and maxima of 1.6 s before the 10 s stall (PR #24, PR #31: writes 905 and 818), a heavier tail than this probe produced, so **the probe is too light to reproduce the condition** (one small table, no indexes or full-text, no writer thread, no concurrent readers, no concurrent fixtures). What the probe does show is that a 10 s commit is not what the disk, a checkpoint, four parallel writers or file churn produce on this runner type in 1,500 commits each.

Next, run 2 (planned, budget 2 of 4): the real `m5a1_isolation` binary, two times serial (`--test-threads=1`) and two times with default parallelism in the same run, with the existing evidence line. One run gives a handful of samples, so it can show that the stall appears in one mode and not the other only if it appears at all; it cannot prove its absence.

### Diagnostic run 2 of 4 (2026-12-10, run 48572518118): real `m5a1_isolation` binary, serial and parallel, twice each

Wall time of the whole `cargo test` invocation including the test run (the binary was already built): serial 57.8 s and 60.5 s; default parallelism 80.0 s and 79.3 s. **The result lines were lost**: the step wrapped the pipeline in `Measure-Command`, which discards its output, so pass/fail and any `Timeout:` evidence line were not captured. The step is `continue-on-error`, so a failure would not have shown in the job conclusion either. What can honestly be said: the parallel runs took about 20 s longer than the serial ones in both repetitions, and no run was long enough to contain a 10 s stall on top of a normal serial run's duration in a way that would single out one mode; the difference is not explained by the data, and **no stall was observed or excluded**. Run 2 is therefore a defect of the diagnostic, not evidence. Budget used: 2 of 4; the next run (3) must capture the output (write it to a file inside the step) and will repeat the comparison once, with run 4 kept in reserve. The cause remains **unknown**; the stall stays an **open production blocker** for Windows (PR CI stalls recorded on PR #24 write 905 and PR #31 write 818).

### Diagnostic run 3 of 4 (2026-12-10, run 48577415127): real `m5a1_isolation` binary, output captured

| Mode | Repetition | Result | Time |
|---|---|---|---|
| serial (`--test-threads=1`) | 1 | 15 passed | 85.0 s |
| default parallelism | 1 | 15 passed | 82.5 s |
| serial | 2 | 15 passed | 84.3 s |
| default parallelism | 2 | **1 failed**, 14 passed: `eligibility_precedes_the_pinned_limit`, AckWait 10 s in the commit phase of `create_memory`, **write #905**, earlier writes p50 0.031 s, p99 0.92 s, max 1.59 s | 111.0 s |

What the data supports, and no more:

- The stall was reproduced once in four runs, only in a parallel run; the serial runs passed twice (2 of 2). Four runs are too few to say that serial execution prevents it.
- The failing write is again **#905 of the same test** (`eligibility_precedes_the_pinned_limit`), as in the PR #24 failure; the PR #31 and PR #33 failures were at writes 818, 618 and 202 in tests of the same binary. A repeated ordinal in one test is a reason to suspect something tied to a position in the run (for example database or WAL growth) rather than pure chance, but the ordinal depends on how many fixtures run in the binary at the same time, so this is **not** established.
- The preceding latency tail (p99 0.9 to 1.3 s, max 1.6 to 6.0 s in the failing runs) is heavier than the synthetic probe of run 1 (no commit over 0.5 s), which stayed far from the stall.
- Nothing here identifies the stalled operation (the writer thread's commit phase for 10 s with the reply not ready); the cause is **unknown**.

Run 4 is reserved. The next diagnostic step that fits the allowed measurements is a bounded observation inside the failing binary itself (commit latency and checkpoint boundary per write, printed when a commit exceeds 1 s), not another blind repetition; it needs a code change in test support only. Until a cause is proven this remains an **open production blocker on Windows**; no timeout was raised and no durability setting was changed.

**Additional observation (PR #33, third Windows failure of the day in this test, write #904 `add_relation`).** Every stall this week that was examined (PR #24 write 905; run 3 write 905; PR #33 writes 904, then earlier 618 and 202 in other tests of the same binary) lies in `m5a1_isolation`. `eligibility_precedes_the_pinned_limit` performs about 810 sequential writes by itself (405 memories and 405 relations) at a median of about 33 ms each, so it is the longest single burst of commits in the repository's tests (tens of seconds), and its failures cluster at 904 to 905 of the binary-wide write counter. This fits "the chance of a stall grows with the length of an uninterrupted burst of commits on this runner", but it equally fits a size or position effect; it was **not** tested. The next measurement (run 4, reserved) is therefore the in-binary observation described above, ideally running this one test alone and in parallel with the rest, with per-commit timing printed beyond 1 s.

### Mitigation of the test's contention (2026-12-10, not a fix of the finding)

Since the stall now fails most Windows PR runs, `m5a1_isolation` lets one test at a time build and use its fixtures (a process-wide, re-entrant gate in `Vault::new`/`drop`). This follows from run 4 (the same writes take about 7 s alone and about 70 s beside other fixtures) and costs nothing in total time (the binary takes about 42 s locally). It removes the concurrent-fixture load that run 4 associated with the slowdown; it does **not** explain the 10 s stall, does **not** say anything about a single production vault with one writer, and does **not** close the finding. If a stall still occurs with this gate, that is new evidence of a single-vault stall and must be treated as a production blocker. No production code, timeout or durability setting changed.
### Diagnostic run 4 of 4: scope and measurements, fixed before the run (2026-12-10)

Note on the ordinal: the "write #N" in the failure line counts the timed fixture writes **of one vault**, not of the binary; the failures at #904 and #905 are therefore the same position in the same test (`eligibility_precedes_the_pinned_limit`, whose three kinds of write cycle `create_memory`, `set_sharing`, `add_relation`), which makes a position or size effect more plausible than pure chance, but it is still not shown.

Change (test support only, no production code): `Vault::timed` prints a `DIAG` line for every fixture write slower than 0.5 s and one every 100 writes, with the step, the vault age, the number of active fixtures and the size of `vault.db`, `-wal` and `-shm`. The workflow input `alone` runs, after one build: `eligibility_precedes_the_pinned_limit` alone four times, then the whole binary at default parallelism twice, each with its log kept and the `DIAG`, `Timeout:`, `test result` lines printed.

Comparison to be made afterwards: (a) whether a stall occurs alone (no concurrent fixtures) at the same ordinal; (b) the WAL size and the previous slow writes at the ordinal of a stall; (c) whether slow writes cluster at a WAL size boundary. Reading rules: a stall alone points away from cross-test contention; no stall alone and a stall in parallel points to contention; no stall anywhere means run 4 is inconclusive, and the finding stays open. A passing rerun is never reported as a cause.

### Diagnostic run 4 of 4: results (run 48596885115, 2026-12-10). The experiment budget is now used up.

| Mode | Outcome | Time | Slow writes (over 0.5 s) |
|---|---|---|---|
| `eligibility_precedes_the_pinned_limit` alone, 4 repetitions | 4 of 4 passed | 9.9, 15.8, 10.2, 10.6 s | **none**; about 5 ms per write at the 800th write, 3 ms at the 900th |
| whole binary, default parallelism, 2 repetitions | 2 of 2 passed (no stall this time) | 91 s and 93 s | from write ~180 on, a slow write about every 40 writes; 0.5 s early, 1.0 to 1.7 s from write ~450 to ~1190, with 3 to 7 fixtures active |

Reading by the rules fixed before the run:

- (a) The test alone never stalled and never slowed down: the same 810 writes take about 7 s alone and about 70 s in parallel, a tenfold increase in the same vault with the same files. A stall alone did not occur, which points away from a pure position or size effect inside one vault.
- (b) The write ordinal alone does not explain it: the slow writes in the parallel mode occur at no fixed ordinal, and the write counter around 905 showed nothing special (write 902 took 1.0 s, 900 took 0.013 s).
- (c) The WAL size stays near 4.2 MB (the auto-checkpoint size) throughout, and the main file grows steadily; no slow write coincides with a size boundary that the data could single out.
- The slowdown grows with the time the binary has been running and with the number of fixtures active at once (4 logical CPUs, one disk); the 10 s stall of other runs would be the far tail of that.
- The 10 s stall did **not** occur in run 4's two parallel repetitions, so run 4 neither reproduced nor ruled it out.

**Conclusion (what is and is not established).** Established: the commit slowdown on `windows-latest` is a cross-fixture effect; one vault alone is fast; several vaults in one process on one disk slow each other by an order of magnitude and occasionally past the 10 s acknowledgement wait. Not established: which resource they contend for (disk flush, the operating system's file-system work, antivirus scanning of the temporary directory, CPU), and whether a single production vault with a single writer can see the same stall. The root cause is **unknown**. The finding stays **open** and is a production blocker only if a single-vault single-writer stall is ever shown; until then it is a **test-infrastructure reliability problem with an unproven production relevance**. No production timeout, SQLite durability setting or operating-system setting was changed and none is proposed here. Possible next steps (not taken, they need either a maintainer decision or a different budget): run this binary's heavy fixtures with limited concurrency on Windows in CI (a mitigation that would hide, not explain, the contention); measure on a different runner type; capture per-process disk counters. A passing rerun is never recorded as a fix.
