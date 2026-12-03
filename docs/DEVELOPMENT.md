# Development, repository and release process

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Workspace evolution

M1 implemented `crates/memory-core`, `memory-storage`, `memory-protocol`, `memory-daemon`, `memory-cli`, tests and SQL migrations (see the [M1 guide](M1-GUIDE.md)). Add `memory-mcp`, contracts, adapters and skills as implemented. Later add SDKs and `apps/web`, `apps/desktop`; shared React components and generated typed clients. Avoid empty crate proliferation. See ARCHITECTURE for planned layout. Rust toolchain/MSRV and exact dependency versions are M0 decisions; pin lockfiles for applications and release builds.

## Single source of truth

| Concern | Canonical source |
|---|---|
| DB schema | migrations |
| HTTP API | `contracts/openapi.json`, generated from `memory-protocol` (`cargo run -p memory-protocol --bin gen-openapi`; a test fails on drift) |
| Events | contracts/events schemas |
| Domain behavior | application service + tests |
| MCP schemas | derived/shared DTOs with contract tests |
| Skills | skills/ canonical files |
| Client capabilities | adapter manifests + verified reports |
| UI | shared React/shadcn frontend |
| Decisions | docs/adr/; current status in CURRENT-STATE |

Generated artifacts must be reproducible; never manually patch generated SDKs. Changes to a contract require compatibility review, regeneration and tests. Do not duplicate business logic in Tauri or JS. Keep adapters small. Use versioned migrations and test old vault upgrades. No actual workflows or source files are included yet.

## Planned CI

| Workflow | Checks |
|---|---|
| ci.yml | Rust fmt, clippy with warnings policy, unit/integration tests; frontend lint/typecheck/build when present |
| concurrency.yml | race, idempotency, fault injection, backup restore |
| security.yml | dependency/license audit, secrets, security fixtures |
| contracts.yml | schemas, generated drift, API/MCP/SDK contract tests |
| integration.yml | adapter fixture matrix, real clients where lawful and feasible |
| desktop.yml | platform matrix, installer smoke tests |
| benchmark.yml | reproducible workload; scheduled/manual heavy runs |
| docs.yml | relative links, Markdown and contract reference validation |
| release.yml | platform binaries, SBOM, checksums, provenance, approved publishing |

Prefer fast PR checks and separate expensive release/benchmark jobs. No external API secrets for ordinary CI; use least privilege, pin third-party actions, avoid untrusted PR secrets, protect release environments and require reviewed tags. Public runner costs/limits must be verified before release; no assumption of unlimited resources. Test Windows first then macOS/Linux. Build platform installers only where verified.

## Commands (once workspace exists)

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, plus frontend scripts once defined. These are planned commands, not recorded execution. Report exact results. Use synthetic fixtures and local mock clients. Keep benchmark scripts separate from unit tests.

## Release checklist

License and notices approved; package IDs verified; migration/restore tested; critical gates pass; docs accurate; artifacts built from reviewed commit; SHA-256 and provenance published; supported OS/client matrix; no private data; maintainer explicitly approves release. Record failed/unrun checks. Never publish from an unreviewed branch or bypass security gates.

## Notes from M2

* Production crates: `memory-core` (domain, service, `deps` engine, `diff`, storage port), `memory-storage` (SQLite, migrations, ACL, backup), `memory-protocol` (DTOs, generated OpenAPI), `memory-daemon` (router + `transport`), `memory-cli`. Migrations are append-only: never edit an applied file; add `000N_*.sql` and a test.
* Contract: `cargo run -p memory-protocol --bin gen-openapi` after any DTO/route change (a test fails on drift; routes are listed in `openapi.rs`).
* Test fixtures: `crates/memory-storage/tests/fixtures/m1-vault/` is a synthetic vault created by the M1 build (the `.fixture` suffix avoids the `*.db` ignore rule); never add real memory.
* Windows: `cargo test` spawns real detached daemons; tests stop them on exit. If a test run is killed, stop leftovers with `taskkill /F /IM kaiwen-memory.exe`.
