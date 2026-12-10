# M5-F3 slice 1: the abstention pipeline (infrastructure, no rule)

> **Status:** implemented, merged when its PR is; experimental and internal. **No rejection or abstention rule is implemented, proposed or tuned.** Nothing here is quality evidence.

## What exists

`memory_core::abstention` defines the pipeline a rule would run in and enforces the invariants in the pipeline, not in the rule:

- roles: mandatory (pinned), dependency support, optional; only optional candidates can be rejected, whatever ids a rule names (an id of a mandatory or dependency candidate, or an unknown id, is ignored);
- partial or unavailable retrieval: nothing is judged, the state is `NotApplicable`, never "nothing relevant" (the contract's separate strata);
- abstention means every optional candidate was rejected and at least one existed; mandatory and dependency material may remain;
- calibration identity: a rule's calibration names the embedding space, the rule id and the rule version; a mismatch is refused (`CalibrationMismatch`) instead of applying another space's numbers;
- the outcome carries rule id and version, space id and calibration, and the decision is a pure function of its inputs, so a receipt can replay it without re-embedding;
- the only rule shipped is `KeepAll` (rejects nothing).

## Verification

`crates/memory-core/tests/abstention.rs`, six tests with synthetic rules (a hostile rule that names everything; calibrated rules with matching and mismatching space, rule id and version; replay equality). Mutation: letting the pipeline reject any named id fails two tests.

## Not done (needs the independent v2 data or a maintainer decision)

- any real relevance or abstention rule, thresholds, calibration data;
- integration with the Context Compiler's budget and receipts (design in the contract; an internal experimental mode only, no default change);
- the interference test of the service layer (hidden records change no decision) for a real rule;
- per-language reporting, which belongs to the evaluation tooling (`tools/eval/relevance_metrics.py`).
