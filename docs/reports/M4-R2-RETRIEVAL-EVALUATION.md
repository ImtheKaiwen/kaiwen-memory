# M4-R2: Turkish retrieval evaluation and synchronization

- Date: 2026-12-04
- Status: **M4 stays open (NO_GO).** Offline only; no live client or model turn. Default retrieval is unchanged.

## GitHub synchronization: not done

`ImtheKaiwen/kaiwen-memory` exists and is empty, but its visibility is **public**. The authorization covered a private repository, so nothing was pushed, no remote was added and no pull request was made. Also: a draft pull request needs a base branch on the remote and none exists, and opening one runs the CI matrix on three operating systems.

History audit (613 blobs, all commit messages): no private key, no real access token, no database, WAL or transcript, no e-mail address in file content, no user profile path. Synthetic items that look sensitive: two test-vault owner tokens and databases under `crates/memory-storage/tests/fixtures/`, and made-up `sk-…` strings in redaction tests. Commit metadata held a personal e-mail address (replaced before publication). Reports describe the privacy incident and local test paths. `.gitignore` was extended for tokens, credentials, integration files, transcripts and logs.

## Method

Through the production service: ranking, policy, dependencies and compilation at **800 tokens**. Release build, temporary synthetic vaults, `cargo test --release -p memory-storage --test retrieval_eval -- --ignored --nocapture`. P@3 and R@3 are over compiled order. "Turkic ASCII" is the product's existing normalisation; the Python suffix stripper of the earlier report is not product code and was not repeated.

The held-out set was written before any strategy ran on it and not edited afterwards, by the same author as the code. The padded variant (same records, long bodies) was added after the first run showed the budget never filled.

## Results

| Set | Strategy | Precision | Recall | False pos. | P@3 | R@3 | Multi-topic | Lost to budget | Irrelevant tokens/query | Context tokens/query |
|---|---|---|---|---|---|---|---|---|---|---|
| M0-B (38 records, 39 queries) | exact | 0.57 | 0.81 | 32 | 0.77 | 0.86 | 7/11 | 0 | 29 | 129 |
| | prefix5 | 0.49 | 0.96 | 52 | 0.77 | 0.93 | 11/11 | 0 | 49 | 160 |
| | hybrid | 0.49 | 0.96 | 52 | 0.77 | 0.93 | 11/11 | 0 | 49 | 160 |
| | fallback | 0.58 | 0.90 | 34 | 0.80 | 0.91 | 9/11 | 0 | 31 | 139 |
| | Turkic ASCII | 0.58 | 0.85 | 32 | 0.82 | 0.92 | 7/11 | 0 | 29 | 134 |
| Held-out (20, 29) | exact | 0.56 | 0.78 | 20 | 0.68 | 0.79 | 3/4 | 0 | 41 | 145 |
| | prefix5 | 0.45 | 1.00 | 39 | 0.68 | 1.00 | 4/4 | 0 | 80 | 211 |
| | hybrid | 0.45 | 1.00 | 39 | 0.67 | 0.98 | 4/4 | 0 | 80 | 211 |
| | fallback | 0.48 | 1.00 | 34 | 0.72 | 0.98 | 4/4 | 0 | 69 | 200 |
| | Turkic ASCII | 0.56 | 0.78 | 20 | 0.68 | 0.79 | 3/4 | 0 | 41 | 145 |
| Held-out, long records | exact | 0.76 | 0.78 | 8 | 0.68 | 0.79 | 3/4 | 0 | 55 | 284 |
| | prefix5 | 0.58 | 1.00 | 23 | 0.68 | 1.00 | 4/4 | 0 | 161 | 451 |
| | hybrid | 0.56 | 0.97 | 24 | 0.67 | 0.98 | 3/4 | 1 | 167 | 450 |
| | fallback | 0.61 | 0.97 | 20 | 0.72 | 0.98 | 3/4 | 1 | 139 | 422 |
| | Turkic ASCII | 0.76 | 0.78 | 8 | 0.68 | 0.79 | 3/4 | 0 | 55 | 284 |

All strategies: exact identifiers ranked first (5/5 and 2/2), no duplicate items, compile latency p50 5–8 ms and p95 6–13 ms (differences are noise at this size).

The conversation C miss is reproduced: exact and Turkic ASCII compile only record B; prefix5, hybrid and fallback also compile A.

Guarantees tested under every strategy: other workspace and project, superseded revision text and withheld records never selected; invalidated dependants excluded; budget never exceeded. Checkpoint handoff does not use query retrieval and was not changed.

## Recommendation

**Keep exact as the default now; take `fallback` forward as the candidate.** It keeps precision at or near the baseline (0.58 vs 0.57 on M0-B) while raising recall (0.90 vs 0.81; 1.00 vs 0.78 held-out). Costs: lower recall than prefix5 on M0-B (0.96) and fewer multi-topic queries covered there; under budget pressure it lost one relevant record, which prefix5 did not; on held-out data it still adds 14 false positives. `hybrid` was never better than `fallback` on these sets.

Before making it the default: a larger set by another author, longer real-shaped records, and a look at common words (`ve`, `ile`) that cause many false positives in every strategy.

Limits: small synthetic sets; one budget; no scale, English-heavy or non-Turkish evaluation of expansion.

## Remaining blockers

1. Call-ID equality unproven live in Claude Code and Codex.
2. No verified way to exclude account connectors in Codex Desktop.
3. Purge misses derived memories and revision history: [ADR-0033](../adr/0033-owner-redaction-of-immutable-history.md) proposed, not built.
4. Backups keep purged content (same ADR).
5. Per-session consent is manual; its message in the clients is unverified.
6. Unexplained: one `m4_e2e` spool-count failure, one `memory_core … rlib format` build error, one gate run with a failed doc step and no test result.
7. Linux, macOS, remote CI, compaction, crash: untested.

The live acceptance plan is unchanged: [section 7 of the preparation report](M4-R2-CLEANUP-ACCEPTANCE-PREP.md). It uses the default retrieval.

## Test results

Local, Windows: `fmt --check`, `clippy -D warnings`, workspace tests **311 passed, 0 failed, 4 ignored** (the fourth ignored test prints the comparison table and was run separately), spike tests, `rustdoc -D warnings`, doc links, OpenAPI check, `cargo audit --no-fetch`: all passed. Remote CI has not run.
