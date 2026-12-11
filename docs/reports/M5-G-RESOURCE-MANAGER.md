# M5-G first slice: deterministic resource manager decisions

> **Status:** implemented, 2026-12-10; independent review pending. ADR-0037 stays **Proposed**. Requirements: M5 architecture §7/§8, M5-G exit criterion "deterministic tests with simulated hardware; no silent space change".

## What exists

`memory_core::resources` (pure: no I/O, clock, randomness or global state; only `serde`):

- `Probes` (every field `Option`; **unknown = unavailable**), `Settings` (hand overrides), `Thresholds`.
- `recommend(probes, settings, thresholds) -> Recommendation { profile, budgets, reasons, applied: false }`: highest supported profile (Lite, Balanced, Performance, Ultra), thread/RAM/batch budgets; an explicit profile is honoured and a shortfall stays visible as a reason. It never applies itself (`applied` is always `false`).
- `schedule(...) -> Schedule { pace: Run|Shrink|Pause, reasons }`: only ever slows (load, unknown load, battery unless allowed).
- `fallback(...) -> Fallback { backend: Preferred|CpuSameSpace|LexicalFallback, visible_notice, reasons }`: the preferred GPU is used only if its reproduction of the space was measured; otherwise (absent, different or not measured) the **same space on the CPU backend**, with a notice; lexical only when no CPU backend is known or the RAM budget is smaller than the model, always with a notice. There is no input or output that could name a different model, dimension or precision, so this function cannot change a space.

## Tests (simulated machines)

`crates/memory-core/tests/resources.rs`, 8 tests: determinism (50 repeats, identical serialized log); profile ladder and "never applied"; unknown is unavailable (RAM, backend, disk, empty probes); monotonicity (more RAM or threads never lowers the profile); explicit profile and visible shortfall; budgets and user limits; scheduling (worst pace wins, reasons kept); fallback cases. Mutation check: replacing the "worst pace wins" rule fails the tests.

## Limits found in review (read-only, Sonnet, 2026-12-10)

- A recommendation is a **point-in-time advisory** from current available RAM/disk and can drop when the machine is busy; it must never be re-applied automatically (that would change the model under pressure). "Pressure never changes the space" holds for `fallback`, not for a caller that applies `recommend` repeatedly.
- An explicit profile is honoured and only reported against capability; the caller must still call `fallback`. The disk guard does not lower it.
- Budgets are a quarter of the available RAM while profiles qualify at 4/8/16 GB, so a larger model can get `RAM_BUDGET_TOO_SMALL` right after being recommended; model sizes are not yet part of the thresholds.
- A GPU-only machine is recommended Lite (a CPU backend is required).
- No VRAM budget; `batch_size` depends only on the profile; `schedule` ignores disk/RAM; `max_threads = 0` becomes 1.
- Tests added for every threshold at its exact value and for the reason codes; the earlier tautological `applied` assertion was removed. The mutation check was run once by hand (replacing the worst-pace rule failed `indexing_slows_or_pauses_and_never_speeds_up`).

## Not done, and why

1. **No real probing.** Nothing reads CPU, RAM, disk, GPU, load or battery from the machine yet; platform probes (Windows/Linux/macOS) are the next slice and need per-platform tests.
2. **No integration** with indexing jobs, model lifecycle (lazy load, idle unload) or search results (the fallback notice is a value, not yet shown anywhere).
3. **Thresholds are provisional placeholders, not calibrated and not benchmarked** (`Thresholds::default`). Calibrating them, and the "typical target" column of the profile table, is an open **maintainer decision**.
4. The opt-in local microbenchmark of the architecture is not implemented.
5. Battery state and GPU backends are inputs only; their reproduction-of-space check (`gpu_reproduces_space`) has no producer yet.

## Slice 2: probes from the standard library and model fit (2026-12-10)

- `memory_daemon::probes::read()` reports what the standard library alone can: CPU threads everywhere; available RAM and the load average from `/proc` on Linux. **Free disk space, GPU memory, battery state and SIMD support stay unknown** (no `unsafe`, no child process, no new dependency): they need a reviewed platform integration or an approved dependency. On Windows today only the CPU thread count is known, so a recommendation there is `Lite` with reasons that say why. Unknown is never "enough".
- `resources::model_fit(budgets, probes, package_mb, runtime_ram_mb, thresholds)` takes the model package size and its **measured** runtime memory: unmeasured memory, unknown package size, memory above the budget, a package larger than the disk headroom, and unknown disk all report a reason and are never "fits".
- `kaiwen-memory resources [--model-package-mb N] [--model-ram-mb N]` prints probes, recommendation, indexing pace and model fit. Read only, advice only, nothing applied, nothing downloaded, no vault touched.
- Tests: parsers (including garbage), unknown stays unknown, model fit cases, the CLI command.
- Still not done: disk, GPU, battery and SIMD probes; scheduling integration with the indexer; lazy load and idle unload; the pressure behaviour wired to a real backend; calibration of the thresholds (provisional); ADR-0037 stays Proposed.

## Slice 3: the indexing worker in the daemon (2026-12-11)

`memory_core::index_scheduler::IndexScheduler` is the background worker; `DaemonOptions.index` enables it (default `None`: no worker, nothing runs). Per loop: owner pause; a fresh probe and `schedule` (Pause waits, Shrink uses a quarter batch and at least 100 ms between batches, the same guarantee as `run_until_idle`); a pending count per workspace (no model is loaded to ask); `recommend` + `model_fit` + `fallback` from the source's MEASURED `LoadPlan` (unmeasured or too big or no CPU backend of the space gives `LexicalFallback` with reasons, jobs stay queued); lazy `load` (a model of another space is refused, `SPACE_MISMATCH`); one `run_batch`; idle unload after `idle_unload`; `wake()` after new work; graceful `shutdown` (batch finishes, model released, thread joined BEFORE the store closes). `SchedulerStatus` (state, reasons, loaded, loads/unloads, counters, space id) is the explainable resource state; `Daemon::index_status()` returns it.

Honest limits: with the standard-library probes free disk is unknown, so unless the owner supplies a probe with a measured value (`IndexOptions.probe`) the worker stays in `LexicalFallback` (`DISK_UNKNOWN`); there is no GPU backend (a CPU backend of the same space is the only one); no real model is wired (the source is a trait, tested with the fake embedder); no REST/CLI surface exposes pause/status yet; thresholds remain uncalibrated placeholders. Tests: `m5g_scheduler.rs` (5, real store; a mutation disabling the shrink fails its test), `memory-daemon/tests/index_worker.rs` (3).

**Slice 3b (same day): the real engine as the scheduler's source.** `memory_inference::source::LocalEmbedderSource` serves exactly the package it was opened on (the space cannot change), reads the space once and releases the weights at construction, reloads lazily through the engine, and `EmbedderSource::release` (new, default no-op) frees the weights on idle unload and shutdown. `LoadPlan.runtime_ram_mb` is the owner- or benchmark-MEASURED value or `None` (then the scheduler stays in lexical fallback; the weight-file size is not read as a measurement); `cpu_backend` is true only if the selected backend is a CPU one. Test: `the_scheduler_drives_the_local_engine_lazily_and_releases_its_weights_when_idle` (reference backend, synthetic package, no model file, no download). Still not done: a CLI or config switch that enables the worker, a status/pause API surface, calibrated thresholds, a measured model RAM for a real model.
