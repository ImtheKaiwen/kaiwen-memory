# ADR-0048: Narrow policy reads, snapshot-backed context compilation and slot-based lexical scoring (M5-E)

- Status: **Accepted with conditions** (maintainer, 2026-12-08, review of `52d8d7a`). Both migration-13 indexes are kept. Conditions: lexical and context-compilation Q5 NOT MET; Q6 NOT DEMONSTRATED (the index-cost experiment is inconclusive; the observed write-latency regression is neither explained nor attributed to machine noise alone); dense Q5 met in one controlled run, not certified; the unresolved timeout, purge, durability, security and end-to-end deadline requirements stay open
- Date: 2026-12-08
- Related: [ADR-0027](0027-central-disclosure-gate-and-operational-quotas.md) (disclosure gate), [ADR-0041](0041-eligibility-scoped-lexical-ranking.md), [ADR-0046](0046-materialized-eligibility-metadata.md), [report](../reports/M5-E-OPTIMIZATION.md)

## Context

The [A1 profile](../reports/M5-E-LEXICAL-PROFILE.md) measured three costs: every agent request rebuilt the sharing policy from the whole ledger; compilation ran eligibility in SQLite and scanned every permitted record to list pinned ones; lexical scoring spent time in hash maps and temporary vectors.

## Decision

1. **Policy.** Authorization loads providers, bindings and the revision `R`. A label is read when first needed with `rev <= R`, through `idx_policy_subject`. The ledger is append-only, so the answer at `R` never changes; there is no cache beyond one operation and no cached authorization decision. A label that cannot be read is `local_only`. Inside a read view the view's own connection is used.
2. **Compilation** uses the eligibility snapshot under the generation rule of ADR-0046, with SQLite as reference and fallback. **Migration 13** adds two partial indexes so that pinned and kind listings are read in order and stop when both limits are reached. Eligibility still precedes every limit.
3. **Lexical scoring** keeps eligible rows in slots (dense array, map when scattered). Arithmetic and statistics are unchanged.

## Alternatives

- **Cache the full policy keyed by revision:** rejected. It still pays the full load after every label change (agents with a default label change it on each write), and needs invalidation reasoning across restore and purge.
- **Current-label table or `current_state.privacy` for labels:** `current_state` holds the label of now, not of `R`; reading it would mix revisions inside one request.
- **No new index; filter pinned rows in the eligibility snapshot:** the snapshot does not hold update time, so ordering would still need the wide rows.
- **Derived postings, pruning (A4):** not authorized.

## Trade-offs

Migration 13 has no in-place downgrade and adds index maintenance to writes. A reader error during a label lookup withholds the record silently (fail closed) instead of failing the request. Point label reads cost one query per distinct record a response mentions.

## Verification

`m5e_policy` (narrow reads equal the full rebuild at every historic revision; revocation; one-reader; concurrency; restore), `m5e_compile` (compilation, receipts, replay and deltas reproduce the transcript of the pre-optimization code, with SQLite eligibility and with the snapshot), a query-plan test for the label lookup, and a bit-for-bit differential test of the scoring against the previous implementation.

Write cost of migration 13: a controlled 10 000-record experiment was inconclusive for latency; `idx_current_kind` costs about 125 bytes per record and 2 to 3 WAL pages per revision-changing write ([report](../reports/M5-E-OPTIMIZATION.md)). Q6 remains not demonstrated.
