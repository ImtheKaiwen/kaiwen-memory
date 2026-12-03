# ADR-0026: Context compiler dacc-1, receipts, delta and replay

- Status: Accepted (M3 conditional acceptance by the maintainer; reviewed at M3 closure 2026-12-03)
- Date: 2026-12-03
- Builds on: ADR-0015

## Decision

Deterministic, model-free selection over one SQLite read snapshot: sharing firewall and project scope, candidate choice by profile, current-only (historical only for `detailed` + `include_historical`, labelled), dependency closure over `depends_on`/`derived_from`, deduplication, ranking by class then full-text score then id, greedy whole groups within a token **estimate** (`bytes/4`) and a hard byte limit.

Pinned records and their supports are mandatory: if they do not fit, compilation **fails** with `CONTEXT_BUDGET_INSUFFICIENT` and the needed size. A pinned record that cannot be delivered for another reason (not current, unavailable support) is listed as an exclusion and the receipt says `complete: false`.

Receipts store ids, revisions, reasons, versions, hashes and budgets; neither rendered text nor query text. Delivery: `compiled -> dispatched | unknown`, `dispatched -> confirmed | unknown`, reported by the client. A delta is produced only against a confirmed baseline with the same epoch, destination (and every base item still permitted), grant, profile, project and compiler; otherwise a full package with `fallback_reason`. Replay re-renders from immutable revisions under current sharing policy and reports `exact` (hash verified), `partial` or `unavailable`.

## Alternatives

- Truncate mandatory content: silently changes meaning.
- Store rendered packages: exact replay, but duplicates private content and outlives policy changes.
- Delta against any previous package: assumes delivery that nothing proves.

## Trade-offs

Greedy selection is not optimal. The token figure is an estimate. A client that never confirms always receives full packages. A full package supersedes earlier ones; it carries no removal notices.

## Verification

Compiler, budget, delta, replay and restart tests in `crates/memory-storage/tests/m3.rs`; M3 end-to-end test. No relevance or usefulness evaluation has been run.
