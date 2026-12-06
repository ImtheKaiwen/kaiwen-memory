# ADR-0038: Dependency review status in retrieval

- Status: Accepted (architectural direction, maintainer, 2026-12-05). Not a production acceptance; the limits below stand.
- Numbered 0034 until 2026-12-05; renumbered because the M5 derived-index ADR already used that number.
- Date: 2026-12-05

## Context

Live check K5 failed ([report](../reports/M4-CLAUDE-LIVE-ACCEPTANCE.md)). Revision and invalidation were right, but current-only search omits a `needs_review` dependent and nothing said one existed, so the model answered that none did.

## Decision

Search stays current-only. `memory get` and every search hit carry `dependency_review`:

| Field | Meaning |
|---|---|
| `needs_review_count` | dependents in `needs_review` that were found; a lower bound when incomplete |
| `dependents[]` | `memory_id`, `relation` (`depends_on`, `derived_from`), `validity`, `depth`; no title or content |
| `complete` | every visible dependent examined and every found one listed |

- Bounds: depth 8, 100 dependents examined, 10 listed.
- Disclosure: the traversal uses the ADR-0027 gate. A withheld record is not counted, named, walked through or charged to a bound, so the answer is the same as if it did not exist. `complete` therefore means complete over what the caller may see.
- Scope: a project-scoped read considers that project and project-less records. A `get` of a project-less record considers all projects the caller can already read.
- Consistency: record and status are read in one read transaction. Search re-reads its hits there.
- Context compiler (`dacc-3`): an entry with something to review is followed by a `REVIEW` line (ids and relations). Entry and line are budgeted together: neither is delivered without the other being decided. (Amended 2026-12-06 by [ADR-0041](0041-eligibility-scoped-lexical-ranking.md#review-warning-allowance-maintainer-2026-12-06): warnings now have a reserved allowance.) The warning is stored in the receipt, filtered by current policy on inspect and replay, and a changed warning makes a delta resend the entry. If the workspace keeps changing during compilation the warning says the check is incomplete.
- No schema migration: receipts gain an optional field.

## Alternatives

| Alternative | Why not |
|---|---|
| Include non-current records in search by default | presents unverified text as current memory |
| Prompt and skill wording only | the information was absent, not misread |
| A separate `memory_impact` tool | needs the model to ask the question it did not know to ask |
| Traverse through withheld records | reveals that a hidden path exists |

## Trade-offs and limits

- A visible dependent reachable only through a withheld record is not reported to that caller.
- Dependents of a record that was superseded are not attributed to its successor.
- Handoff text does not carry `REVIEW` lines; checkpoint staleness is unchanged (ADR-0030).
- A long warning can push an entry out of a small budget; the package then says incomplete.
- Extra reads per hit and per compiled candidate; not benchmarked.
- A package compiled by `dacc-2` can no longer be replayed, and the next delta is a full package.

## Verification

`crates/memory-daemon/tests/dependency_review_http.rs`, the K6 test in `crates/memory-cli/tests/m4_e2e.rs`, and the [retest plan](../M4-RETEST-PLAN.md). Offline results do not show that a model uses the status. [Live retest](../reports/M4-K5-K6-RETEST.md): the injected `REVIEW` line was used; the response field was not exercised by a model.
