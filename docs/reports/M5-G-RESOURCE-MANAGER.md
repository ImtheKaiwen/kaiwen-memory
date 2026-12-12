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

## WP-02: a usable local indexing subsystem (2026-12-12)

**What works, end to end, with the real executable.** A build with `--features inference` (Candle CPU) runs the indexing worker inside the daemon when `config.json` enables it; the default build stays lexical-only and reports `failed / INFERENCE_NOT_BUILT` if indexing is configured. Nothing is downloaded or chosen: the owner names an installed package and the space created from it.

```sh
cargo build --release -p memory-cli --features inference
kaiwen-memory index create-space --workspace <ws> --package <installed package dir>   # loads the model ONCE to read its identity
kaiwen-memory stop    # then edit config.json, then: kaiwen-memory start
kaiwen-memory index status | index pause | index resume
kaiwen-memory index spaces --workspace <ws>  |  index activate --workspace <ws> --space <spc_...>
kaiwen-memory resources --model-package-mb 466 --model-ram-mb 1168   # advice, measured probes
```

```json
"indexing": {
  "enabled": true,
  "model_package": "C:\\models\\multilingual-e5-small-662428a3c657eae1",
  "space_id": "spc_9a6298da5a0f2ce4c515253e7d267a2a",
  "measured_runtime_ram_mb": 1168,
  "ram_budget_mb": 2048,
  "profile": null, "max_ram_mb": null, "max_threads": null, "allow_on_battery": false,
  "batch": 16, "pause_ms": 0, "idle_unload_secs": 300, "pressure_unload_secs": 60, "poll_ms": 5000
}
```

**Lifecycle.** `LocalEmbedderSource::lazy` reads only the manifest and package structure (no digest, no weight) and refuses a package whose declared parameters differ from the stored space (`SPACE_MISMATCH`); the scheduler's fit check (measured probes, `recommend` with the source's CPU backend, `model_fit`, `fallback`) runs before any weight is loaded; the scheduler's load step (after the fit check, only with due work) verifies the whole package and loads it (`LocalEmbedder::preload`), refusing any identity other than the stored space: a model that cannot load is `load_failed` with exponential backoff (up to 5 minutes, since each retry re-verifies the package), and no job is claimed or failed for it. The model is released between batches only: after `idle_unload_secs` without due work, or `pressure_unload_secs` paused (owner or pressure) or in lexical fallback; `release` takes the engine's model lock, so it waits for an inference in progress (test). Status distinguishes `not_loaded` (source constructed), `loaded` and `active`, read without the model lock.

**Scheduler fixes.** The pacing pause is a monotonic deadline (wake-ups cannot shorten it; mutation-checked); a sustained pause or pressure releases the model (mutation-checked); `IndexScheduler::start` returns the thread-creation error and the daemon reports `failed / SCHEDULER_START_FAILED`; an unreadable queue is `store_failed / STORE_ERROR` and retried after `poll`, never "empty" (mutation-checked); a daemon whose configured space is missing, whose source cannot be built or declares another space reports `failed` with the code and serves lexically.

**Control.** `GET /v1/admin/indexing`, `POST /v1/admin/indexing/pause|resume` (vault owner or human administrator: `is_admin` and kind `user`; agents get 403); `GET|POST /v1/workspaces/{ws}/index/spaces`, `POST .../spaces/{id}/activate` (workspace administrator, user). The status holds no path, credential or machine detail. OpenAPI regenerated.

**RAM budget.** New `ram_budget_mb` (owner grant): the budget is the grant but never more than the MEASURED free RAM minus 1 GB headroom (unknown free RAM gives 0); without it, a quarter of the free RAM. Unmeasured model RAM still never fits.

**Platform probes (`memory_daemon::probes::Prober`).** Fixed read-only utilities, fixed paths and arguments, no shell, directories in environment variables, an 8 s timeout, a 10 s cache. Measured on this Windows 11 machine (12 threads): free RAM about 3.6 to 4.1 GB, free disk of the vault volume about 13.8 GB, power `on_battery = false` (battery present, on AC). **Load is unknown here**: `Win32_Processor.LoadPercentage` is empty and the `Win32_PerfFormattedData_PerfOS_Processor` class is absent on this machine, so the worker shrinks (`LOAD_UNKNOWN`: quarter batches, at least 100 ms between them). Linux: `/proc`, `df -Pk`, `/sys/class/power_supply`; macOS: `vm_stat`, `sysctl vm.loadavg`, `df -Pk`, `pmset -g batt` (compiled and unit-tested on CI, not run against a real Mac here). GPU, VRAM and SIMD stay unknown.

**Real daemon validation** (final code, after the review fixes; `tools/measure/wp02_real_daemon.ps1`, data `docs/reports/data/wp02-real-daemon.json`, Windows 11, release build with `inference`, 6 synthetic TR/EN memories, sequential):

| | E5 Small | Granite 97M R2 |
| --- | --- | --- |
| package on disk | 466 MB | 211 MB |
| peak working set while creating the space (one load) | 1 168 MB | 820 MB |
| daemon before load / after indexing (retained) / peak | 8.9 / 713.9 / 1 173 MB | 9.0 / 425.8 / 833 MB |
| after idle unload | 17.2 MB | 18.2 MB |
| fit refused before any load when RAM unmeasured | yes (`MODEL_RAM_NOT_MEASURED`, loads 0) | yes |
| indexed 6 with batch 1 and 300 ms pause | 6.35 s (paced minimum 1.5 s) | 6.62 s |
| idle unload, reload for new work | unloads 1, loads 2 | same |
| pause: nothing stored while paused; resume | yes | yes |
| restricted agent on status, pause, spaces | 403, 403, 403 | same |
| stop and start: same space, pending 0, dead 0 | yes | yes |
| package missing: `failed / PACKAGE_INVALID`, lexical recall works | yes | yes |

Peak includes the verified package buffer read at load (weights are read once into memory and then materialised as tensors); the retained figure is what stays while the model is loaded.

**Limits.** Load is unknown on this Windows machine (see above); thresholds remain uncalibrated placeholders; no GPU; a configured space must exist before the daemon starts (create it, then restart); the measured RAM is the owner's figure in `config.json` (the script shows how it was measured here), not measured by the daemon itself; macOS probes were not run on real hardware.

**Independent review (read-only, 2026-12-12) and fixes.** No critical issue; authorization, lazy loading, unload-versus-batch locking and shutdown order were confirmed. Fixed: (1) a package that could not load failed every job (and re-hashed the package per job) while the status said running: the load now happens in the source's `load`, so it is `load_failed` with backoff and no job is touched (test; mutation-checked); (2) a failed workspace list was read as an empty queue (`idle`): the list is now fallible and a failure is `store_failed` (test; mutation-checked); (3) a persistent store failure kept the model resident and one unreadable workspace stopped all: store failures now count as blocked time (model released after `pressure_unload_secs`) and readable workspaces keep indexing with `STORE_ERROR` among the reasons; (4) a pause or shutdown that arrived while probing could still load the model or start a batch: both are re-checked under the lock just before; (5) the probe now runs only when work is due (no PowerShell every 10 s on an idle daemon); (6) relative directories are made absolute and one unmeasurable directory no longer erases RAM, load and power; (7) a probe child that cannot be killed is given up after 2 s instead of blocking shutdown. Findings 4 and 7 are covered by inspection only.

**Closure corrections (maintainer findings, 2026-12-12).** (2.1) Consecutive batch-level store failures keep ONE blocked interval: it is cleared only by a successful batch or by an idle queue, so a resident model is released after `pressure_unload_secs` of them (test with a claim that always fails; mutation-checked). (2.2) A failed load sets a monotonic retry deadline; wake-ups and new-work notifications cannot bring the next package verification forward (test under a wake-up storm; mutation-checked), while pause, resume and shutdown stay immediate; the batch pacing deadline is kept across rapid pause/resume (test; mutation-checked). (2.3) RAM pressure while the model is resident: the load budget is not required again (the weights are already counted as used by the operating system); instead the measured free RAM must stay at or above `Thresholds::min_ram_headroom_mb` (1 GB, the existing provisional headroom). Below it no batch starts (`pressure_paused / RAM_LOW_WHILE_LOADED`) and a sustained low releases the model; a later load passes the full fit check again. An unknown free-RAM value is not read as pressure (the measurement failed, nothing is invented). Test: 1.5 GB free keeps a resident model indexing, 0.5 GB stops it and releases it, recovery reloads (mutation-checked).

Bounded review of these corrections (read-only): one important finding, fixed. Without a reset at load, a model released for sustained store failures was reloaded and released every poll. Now a successful load starts a fresh blocked interval, and a release caused by store failures sets the same exponential reload backoff as a load failure; the failure count resets only after a successful batch (test: at most 9 reloads in 2 s while every batch fails, 21 without the backoff). Two timing bounds in tests were relaxed by one pacing interval for observation lag.
