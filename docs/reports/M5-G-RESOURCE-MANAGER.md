# M5-G first slice: deterministic resource manager decisions

> **Status:** implemented, 2026-12-10; independent review pending. ADR-0037 stays **Proposed**. Requirements: M5 architecture §7/§8, M5-G exit criterion "deterministic tests with simulated hardware; no silent space change".

## What exists

`memory_core::resources` (pure: no I/O, clock, randomness or global state; only `serde`):

- `Probes` (every field `Option`; **unknown = unavailable**), `Settings` (hand overrides), `Thresholds`.
- `recommend(probes, settings, thresholds) -> Recommendation { profile, budgets, reasons, applied: false }`: highest supported profile (Lite, Balanced, Performance, Ultra), thread/RAM/batch budgets; an explicit profile is honoured and a shortfall stays visible as a reason. It never applies itself (`applied` is always `false`).
- `schedule(...) -> Schedule { pace: Run|Shrink|Pause, reasons }`: only ever slows (load, unknown load, battery unless allowed).
- `fallback(...) -> Fallback { backend: Preferred|CpuSameSpace|LexicalFallback, visible_notice, reasons }`: GPU to CPU **in the same space** only when the GPU does not reproduce the space (measured result, `None` = does not), otherwise lexical, always with a notice. There is no input or output that could name a different model, dimension or precision, so pressure cannot change a space.

## Tests (simulated machines)

`crates/memory-core/tests/resources.rs`, 8 tests: determinism (50 repeats, identical serialized log); profile ladder and "never applied"; unknown is unavailable (RAM, backend, disk, empty probes); monotonicity (more RAM or threads never lowers the profile); explicit profile and visible shortfall; budgets and user limits; scheduling (worst pace wins, reasons kept); fallback cases. Mutation check: replacing the "worst pace wins" rule fails the tests.

## Not done, and why

1. **No real probing.** Nothing reads CPU, RAM, disk, GPU, load or battery from the machine yet; platform probes (Windows/Linux/macOS) are the next slice and need per-platform tests.
2. **No integration** with indexing jobs, model lifecycle (lazy load, idle unload) or search results (the fallback notice is a value, not yet shown anywhere).
3. **Thresholds are provisional placeholders, not calibrated and not benchmarked** (`Thresholds::default`). Calibrating them, and the "typical target" column of the profile table, is an open **maintainer decision**.
4. The opt-in local microbenchmark of the architecture is not implemented.
5. Battery state and GPU backends are inputs only; their reproduction-of-space check (`gpu_reproduces_space`) has no producer yet.
