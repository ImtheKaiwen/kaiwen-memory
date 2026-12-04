# M4-R3: independent review remediation

Date: 2026-12-04. Offline, synthetic data only. No live client was started. **M4 remains NO_GO.**

## Method

Each code finding was reproduced with a throwaway probe on commit `8a779ba` (the reviewed head). A probe passes when the defect is present; all five passed. The probes are not committed; the regression tests below assert the fixed behaviour.

## Findings

| Finding | Verdict | Source at `8a779ba` | Reproduction | Regression test | State |
|---|---|---|---|---|---|
| C1 unauthorized conversations read memory | CONFIRMED | `mcp.rs` gated only writes | unbound recall, get and history returned a shareable record | `m4_e2e::memory_is_read_only_by_conversations_the_owner_allowed_to_read` | Fixed |
| C2 loose call-id extraction | CONFIRMED | `binding.rs` searched all of `_meta` | an id under `progressToken` bound the call | `binding` tests (strict shapes) | Fixed; live id equality UNRESOLVED |
| C3 duplicate claim consumed twice | CONFIRMED | consumption marker was per claim file | two announcements gave two successful claims | `binding` duplicate, thread and separate-process tests | Fixed |
| C4 revoke and spool race | CONFIRMED | same consent key after re-allow; unlocked check-then-send | an event queued before revoke was delivered after a new allow | `m4_e2e::events_queued_before_a_revoke_are_not_delivered_after_a_new_allow` | Fixed |
| C5 indirect sensitive capture | CONFIRMED | `Stop` stored the whole reply | a reply repeating a connector result was stored | `m4_e2e::replies_and_writes_after_external_content_are_not_stored` | Mitigated only |
| D privacy purge incomplete | CONFIRMED | session purge removes two columns | `purge_inventory` | `purge_inventory`, `m4_e2e::a_purged_conversation_cannot_be_re_ingested` | UNRESOLVED: redaction not implemented |
| E macOS failure of `fragmented_but_timely_requests_are_reassembled` | UNRESOLVED | the test shared the 300 ms deadline of the deadline tests | 8 ms sender pauses reproduce a timeout on Windows | the test now has its own 30 s deadline; production limits unchanged | Cause on the macOS runner not proven |

## Limits of the fixes

- C5: shell and network commands, a missed `PostToolUse` hook, text the user pastes and unverified Codex connector tool names are not caught. This is not redaction.
- C1 to C4: enforced by the adapter with files of the same OS user. Not a boundary against an agent with shell access.
- Call-id field names are observations, not published client contracts. If a client sends neither, every tool is refused.
- Purge: see [ADR-0033](../adr/0033-owner-redaction-of-immutable-history.md). Restoring a backup restores purged text; a direct API purge does not block re-ingestion.

## Correction to an earlier report

The Windows failure in the first remote CI run was reported as a product defect (changed migration checksums). It was a test defect. A separate minimal pull request (#2) fixes the test against `main`.

## Observations kept open (not explained)

- One `m4_e2e` spool-count assertion failed once in an earlier session.
- One build failed with a `memory_core` rlib format error and passed on rerun.
- One local gate run reported a failed documentation step.
- The macOS timeout above.

## Not done

Licence, `NOTICE` and manifest metadata (holder unconfirmed); enabling private vulnerability reporting (owner setting); ADR-0033 redaction; live acceptance; M5.
