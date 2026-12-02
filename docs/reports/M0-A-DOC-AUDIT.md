# M0-A documentation review and cross-document consistency audit

> **Status:** M0-A review remediation · **Date:** 2026-12-02 · Findings are **proposals**. No canonical design document was changed; no major architectural decision was altered.

## 1. Review coverage

All 24 original Markdown documents were read in full: the eight root documents and the sixteen under `docs/`. The previous report said several long documents were only partly read; this pass re-read the long-line sections of CONTEXT-COMPILER, DEPENDENCY-ENGINE, INTEGRATION-SPEC (adapter manifest, API, SDK, validation), MEMORY-LIFECYCLE, RETRIEVAL and UI-AND-UX, and a script confirmed which lines exceeded 600 characters so that none was skipped. External references in RESEARCH.md (URLs, upstream versions, the quoted MCP specification date) were **not** fetched or verified in M0-A.

## 2. Findings

Severity: **H** needs a decision before M1, **M** should be resolved in M1 design, **L** clarification.

### Requirements versus architecture

| # | Sev | Finding | Proposed minimal correction |
|---|---|---|---|
| A1 | H | CONCURRENCY defines two acknowledgement levels (`accepted` = durable intake, `committed` = mutation saved). ARCHITECTURE says writes are acknowledged "only after commit" and never mentions durable intake. The M0-A spike validates only commit acknowledgement behind an **in-memory** bounded queue. | State in ARCHITECTURE that hook events use durable intake (`accepted`) while MCP/CLI/UI writes acknowledge on commit; add a durable-intake spike or M1 gate (kill between accept and commit). |
| A2 | M | R-26 (0.1: published limits, error codes, protocol versioning, migration compatibility) is not assigned to any ROADMAP milestone gate. | Add R-26 to the M1 gate (error-code table is partly in INTEGRATION-SPEC). |
| A3 | M | R-15 says "single vault writer"; CONCURRENCY also requires a process-level ownership lock. The spike showed SQLite locking plus revision checks keep two writer handles consistent (test `a_second_writer_process_handle_is_still_safe`). | Clarify that the lock protects daemon identity/queue semantics, not data safety. |
| A4 | L | ARCHITECTURE lists `rmcp`, Axum, Tokio as the stack; none is validated, and the spike adds no async runtime. | None; keep "evaluate in M0/M1" wording. |

### Data model versus concurrency

| # | Sev | Finding | Proposed correction |
|---|---|---|---|
| B1 | H | DATA-MODEL requires "explicit branch/view and workspace in every scoped key" and opaque stable public IDs. The spike keys memories by a client-chosen global string id. That makes error behaviour an existence oracle (see security section of the report). | Production key = `(workspace, id)` or server-generated opaque id; see invariant SEC-1. |
| B2 | M | DATA-MODEL indexes `(workspace, project, status, updated_at)`; the spike indexes `(workspace, commit_seq)` only (no project/status columns yet). | Re-run `EXPLAIN QUERY PLAN` tests against the real schema in M1. |
| B3 | M | DATA-MODEL's `jobs`/outbox and CONCURRENCY's "persist job outbox in the commit transaction" are untested. | Include outbox insert in M1 write-protocol tests. |
| B4 | M | CONCURRENCY tests "long reader/WAL growth". The spike showed a long reader pins WAL frames and prevents truncation. | Daemon must bound read-transaction lifetime; add a limit to the read-pool design. |

### Version control versus dependency invalidation

| # | Sev | Finding | Proposed correction |
|---|---|---|---|
| C1 | H | VERSION-CONTROL says the DAG schema "anticipates later branches"; the M0-A spike deliberately enforces a strictly linear history (`UNIQUE parent_seq`, `CHECK parent = seq-1`). Fine for v0.1, but not DAG-ready. | Record in ADR-0006 (done): moving to branches replaces the CHECK/UNIQUE with a refs table; plan a migration test. |
| C2 | M | DEPENDENCY-ENGINE says invalidation is persisted "with the commit" and large fan-out uses a dirty epoch barrier. The spike has no invalidation; transaction size and write-lock hold time with a large fan-out are unmeasured. | M2 spike: fan-out benchmark inside the writer transaction with the budget/dirty barrier. |
| C3 | M | VERSION-CONTROL commit types include `archive/link/unlink/verify` and `mark_needs_review`; the spike supports only create/update. | None for M0-A. |
| C4 | L | Revert "never restores erased data" versus immutability triggers: erasure must be a privileged exception to the triggers; not designed. | Design in M2 with SECURITY-AND-PRIVACY erasure ledger. |

### Context Compiler versus evidence and revision handling

| # | Sev | Finding | Proposed correction |
|---|---|---|---|
| D1 | M | CONTEXT-COMPILER rejects `needs-review` claims "according to policy"; DEPENDENCY-ENGINE says unresolved records are excluded "or clearly labelled". The default is ambiguous. | Declare default = exclude from verified context; label only in explicit review mode. |
| D2 | M | Receipts store "snapshot commit"; with only a linear global sequence the snapshot is a commit seq, but after branches it must be (branch, commit). | Receipt schema carries the ref name. |
| D3 | L | COMPILER requires a token estimator label; no estimator is defined. | M3 decision. |

### Security versus agent integrations

| # | Sev | Finding | Proposed correction |
|---|---|---|---|
| E1 | H | SECURITY: per-client credentials "stored with OS permissions". INTEGRATION-SPEC hooks run as the user. Any same-user process (including a compromised agent) can read a token file, so credential files do not separate agents from each other. | State this limit explicitly; evaluate OS credential stores/ACLs and a per-process handshake in M4. Not a sandbox against same-user code. |
| E2 | M | INTEGRATION-SPEC producer identity is "server-bound", but the mechanism by which a hook process proves its identity is unspecified. | Specify in M4. |
| E3 | L | SECURITY retention (30 days, opt-in) versus MEMORY-LIFECYCLE raw tool bodies opt-in: consistent. | None. |

### Roadmap versus milestone scope

| # | Sev | Finding | Proposed correction |
|---|---|---|---|
| F1 | M | ROADMAP M0 lists spikes A/B/C; M0-A covers only A. | Status note already added to ROADMAP. |
| F2 | M | TESTING-AND-BENCHMARKS targets are "under declared baseline load" with no load model; 32 closed-loop zero-think-time clients (used in M0-A) is far harsher than an agent workload. | Define request mix and think time (see the report's proposal). |
| F3 | L | R-17 (backup/restore, v0.1) is listed in M4's gate but the storage design (ADR-0007) belongs to M1. | Move backup verification into the M1 gate. |
| F4 | L | DEVELOPMENT lists `cargo clippy --workspace --all-targets` while AGENTS/CI use `--locked -- -D warnings`. | Align DEVELOPMENT.md. |
| F5 | L | Every document carries "M0 design baseline (draft)" in its header; only CURRENT-STATE reflects M0-A progress. | Fine; revisit at M0 acceptance. |

## 3. Conclusion

No finding contradicts a baseline decision outright. The items that most affect the next step are A1 (acknowledgement semantics and durable intake), B1/SEC-1 (scoped identifiers), C1 (linear-only schema), E1 (same-user credential limit) and F2 (load model). None was resolved by editing canonical documents; each needs maintainer direction.
