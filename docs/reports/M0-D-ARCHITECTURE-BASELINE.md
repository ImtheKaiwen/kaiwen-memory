# M0-D architecture baseline

> **Status:** M0 closed as **ACCEPTED under the revised architectural validation scope** · **Date:** 2026-12-03. This document freezes the approved baseline at the end of the research phase and starts production implementation (M1). Performance certification, runtime client integration and several security items are explicitly deferred (section 6).

## 1. What M0 established (and what it did not)

| Milestone | Outcome |
|---|---|
| M0-A storage | SQLite WAL + `synchronous=FULL`, single writer / multiple readers, workspace-scoped identity, optimistic revisions, idempotency, crash and kill recovery (process level), online backup and restore. 0 lost, duplicated, partial or stale outcomes in the tests and measurements. Performance numbers are preliminary contention measurements; write p95 < 25 ms under many closed-loop clients was **not** met; power-loss durability **unverified**. |
| M0-B retrieval | FTS5 + BM25 baseline with workspace-scoped index; Turkish normalisation **experimental**; explicit dependency validity removed stale results; graph/vector signals gave no measured recall gain in a small assistant-written corpus. |
| M0-C integration | Contract and fixture level only: canonical events, adapters, transcript capture, context delta/epochs, handoff, skills, dry-run installer. **No hook runtime-verified.** |

Evidence quality is stated in each report: single runs, a contended machine, tiny synthetic corpora. Nothing here is accepted as proof of production performance or of live-client behaviour.

## 2. Accepted decisions (approved baseline)

* Rust production core; SQLite WAL as canonical persistence; `synchronous=FULL` (never weakened for speed).
* Single writer / multiple readers with a bounded queue; backpressure instead of unbounded buffering.
* Workspace-scoped identities; principal-scoped idempotency keys; no cross-workspace existence oracle.
* Local-first, model-independent: no mandatory LLM, cloud API or telemetry.
* Transactional revision and commit foundation with current-state projection; linear history per scope.
* **Durable event acceptance and committed structured-memory acknowledgement are separate** (ADR-0008); only committed acknowledgement is validated; the production durable event inbox is M3.
* FTS5/BM25 retrieval baseline; original text always preserved; workspace and authorization filtering mandatory; dependency validity filtering mandatory; bounded graph traversal and closure supported (not unconditional).
* Canonical event protocol (contract level); canonical `skills/` with generated client layouts; shared application service for every interface; API-first integration.
* Future UI: React, TypeScript, shadcn/ui and Tauri. Human-editable, version-controlled memory.

## 3. Experimental decisions

* Turkish normalisation (Turkic case mapping, ASCII folding, five-character prefix matching): experimental and configurable, default off, needs an independent evaluation corpus written without tuning on its test queries.
* Context epochs and delta rules (ledger resets on compaction/resume/clear): validated against a mock only.
* Installer patching of client configuration: validated on synthetic files only.

## 4. Deferred features (kept on the roadmap)

Vector search and RRF (optional), ANN indexes, USearch, sqlite-vec, SQLite Vec1, Tantivy; the full Dependency Engine; Git-style diff, revert, branch and merge; the production Context Compiler and receipts; the production durable event inbox and transcript capture; production hook adapters, MCP server and real client installation; SDKs; desktop/web UI; cloud synchronisation; permanent erasure (needs history, backup and derived-data semantics first); marketplace publication.

## 5. Outstanding security requirements

* Authentication and credential storage, per-principal permissions and workspace scoping must be validated in production (M1 builds the first version; dedicated security validation continues).
* Same-OS-user isolation is **not** a strong boundary: a compromised agent running as the same user can read the vault, tokens stored with user permissions and client transcripts. Stronger separation needs OS-level means and is out of scope.
* Local storage does not prevent a cloud AI provider from receiving context that is injected into its client; `local_only` data is withheld from external destinations by default and needs an explicit policy.
* Hook-to-daemon authentication (audit E1/E2), non-enumerating errors at the API layer (SEC-1; implemented and tested at the storage layer in M0), secret redaction beyond pattern matching, symlink handling in path policies, permanent-erasure semantics.
* Dependency audit: see section 8.

## 6. Outstanding validation deferred past M1

* **Runtime integration (mandatory M4 gates):** real automatic capture and real context injection for Claude Code and Codex (and Antigravity with its fallbacks); the Claude Code hook smoke test that did not fire must be understood first; Codex CLI and `agy` are not installed locally.
* **Performance (M7):** repetitions, variance, idle-machine runs, cold-read cause, 100k+ scale, power-loss durability, write p95 targets under a defined workload.
* Turkish evaluation corpus; real embeddings; graph/vector benefit measurements.

## 7. Production implementation order

M1 production memory core (workspaces, projects, memories, commits, FTS, daemon, CLI, backup/restore) → M2 version engine basics (diff, revert, evidence, dependency relations, validity filtering) → M3 durable event inbox, checkpoints, deterministic Context Compiler and receipts → M4 client adapters, MCP server, skills install, runtime conformance gates → M5 graph expansion, optional vectors, branches/merge, time travel → M6 UI, SDKs, remaining adapters → M7 hardening, performance certification, security review, release.

## 8. Dependency inventory and audit status

The workspace lock file (spikes only at this point) resolves **36** external packages for the `x86_64-pc-windows-msvc` target (from `cargo metadata --offline --locked`). Licence expressions (as declared in each crate's manifest): 24 MIT OR Apache-2.0, 4 Apache-2.0 OR MIT, 3 MIT, 3 MIT/Apache-2.0, 1 Zlib (`foldhash`), 1 Unlicense OR MIT (`memchr`). **No copyleft and no missing licence declarations.** SQLite is public domain (bundled through `libsqlite3-sys`).

* **Tools available locally:** `cargo audit` 0.23.0 is installed; `cargo deny`, `cargo license` and `cargo about` are not (not installed: out of scope).
* **Run:** `cargo audit --no-fetch` against the local RustSec advisory database (1,591 advisories, database last updated 2026-11-30) over 54 locked crates: **no vulnerabilities reported**. The database was not refreshed during this closure (no network fetch), so recent advisories may be missing.
* **Not done / unresolved:** a licence-text audit beyond manifest declarations; `cargo deny` policy checks (tool unavailable); supply-chain provenance review; the audit must be re-run after M1 adds dependencies (it is repeated in the M1 report).

<details><summary>Packages in the current lock (name, version, declared licence)</summary>

| Package | Version | Licence |
|---|---|---|
| bitflags | 2.13.2 | MIT OR Apache-2.0 |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 |
| cc | 1.12.0 | MIT OR Apache-2.0 |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 |
| const-oid | 0.10.3 | Apache-2.0 OR MIT |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 |
| digest | 0.11.3 | MIT OR Apache-2.0 |
| equivalent | 1.0.3 | Apache-2.0 OR MIT |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 |
| fastrand | 2.5.0 | Apache-2.0 OR MIT |
| find-msvc-tools | 0.1.16 | MIT OR Apache-2.0 |
| foldhash | 0.2.0 | Zlib |
| getrandom | 0.4.3 | MIT OR Apache-2.0 |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 |
| hashlink | 0.12.2 | MIT OR Apache-2.0 |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 |
| indexmap | 2.14.2 | Apache-2.0 OR MIT |
| itoa | 1.0.19 | MIT OR Apache-2.0 |
| libsqlite3-sys | 0.40.0 | MIT |
| memchr | 2.8.3 | Unlicense OR MIT |
| once_cell | 1.21.4 | MIT OR Apache-2.0 |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 |
| rusqlite | 0.43.0 | MIT |
| serde_core | 1.0.229 | MIT OR Apache-2.0 |
| serde_json | 1.0.154 | MIT OR Apache-2.0 |
| sha2 | 0.11.3 | MIT OR Apache-2.0 |
| shlex | 2.0.1 | MIT OR Apache-2.0 |
| smallvec | 1.16.6 | MIT OR Apache-2.0 |
| tempfile | 3.27.0 | MIT OR Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| vcpkg | 0.2.15 | MIT/Apache-2.0 |
| windows-link | 0.2.1 | MIT OR Apache-2.0 |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 |
| zmij | 1.0.23 | MIT |

</details>

## 9. Licence and distribution recommendation (not applied)

* **Recommended licence: Apache-2.0** for the project (explicit patent grant, widely accepted for infrastructure and by contributors, compatible with every dependency licence found). Acceptable alternative: dual MIT OR Apache-2.0 (the Rust ecosystem convention). Avoid copyleft unless a hosted-service concern justifies AGPL.
* **Distribution policy proposal:** open-source source distribution on the public repository; signed or attested release archives with SHA-256 checksums built from reviewed tags; no installer that changes client configuration without an explicit dry run and approval; third-party notices file generated from the dependency inventory; no telemetry; no cloud component in the default distribution; package registry names reserved only after maintainer approval.
* **No licence file, licence field or notice was added**: the maintainer must approve first. The GitHub repository is public and currently carries no licence (all rights reserved by default); add one before accepting contributions.
* No remote was added, nothing was pushed, merged or published.
