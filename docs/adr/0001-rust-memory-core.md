# ADR-0001: Rust-based memory core

> **Status:** Accepted (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted. Approved architecture direction (maintainer, M0-D). Production core is Rust; spikes stay reference-only.

## Context

The core must be a reusable local library with predictable latency, low idle memory (target <=50 MB idle RSS), safe concurrency and one codebase behind CLI, daemon, MCP and later SDK/Tauri adapters (see [ARCHITECTURE](../ARCHITECTURE.md)).

## Requirements

R-01, R-13, R-15 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-A report](../reports/M0-A-STORAGE-VALIDATION-REPORT.md).

## Alternatives considered

- Rust library crate(s) with a thin daemon/CLI on top.
- Go or C# core with a native SQLite binding.
- TypeScript/Node core (shares language with the UI; weaker memory/latency profile, runtime dependency).
- Python core (fast prototyping; packaging, GIL and idle memory conflict with R-15 and install goals).

## Proposed decision

Implement the core in Rust (stable toolchain, edition 2024). Production crates are created in M1; M0-A only has a spike crate. A single `memory-core` application service owns business logic; adapters never touch the database.

## Advantages and disadvantages

+ Memory safety, no GC pauses, single static binary per OS, mature SQLite binding.
+ Strong typing of the revision/commit state machine.
- Higher contributor barrier; slower iteration than scripting languages.
- A C toolchain is required on Windows (MSVC) to build bundled SQLite (observed: works with VS 2022 Build Tools).

## Security implications

Memory-safe language reduces the memory-corruption defect class. `unsafe` is denied workspace-wide; the spike has exactly one small FFI shim (process memory counters), spike-only.

## Performance implications

Spike: point reads are measured in microseconds in release builds (see report). First build of bundled SQLite is slow (minutes), later builds are incremental.

## Verification criteria

Workspace builds on Windows/Linux/macOS CI with `--locked`; `cargo clippy -D warnings` clean; no `unsafe` in production crates without an ADR.

## Reversal conditions

Reconsider if the contributor base or SDK strategy proves unworkable in Rust, or if a verified platform cannot build the toolchain.
