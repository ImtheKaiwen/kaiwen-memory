# M5-A1: retrieval isolation (bounded implementation plan)

> **Status:** **CLOSED / ACCEPTED** for continued development (maintainer, 2026-12-06; merged as PR #4, `2901bf6`) ([report](reports/M5-A1-RETRIEVAL-ISOLATION.md)) · **Date:** 2026-12-06

Goal: no ineligible record changes any score, order, candidate set, fallback decision or compiled selection. Requirements: R-02, R-09, R-10, M5 architecture §6.

## Steps, each with its exit test

| Step | Work | Exit |
|---|---|---|
| 1 | Scorer parity, outside the production path: phrases, prefixes, weights, tokenizer, both normalisations | equals FTS5 `bm25` within 1e-9 with everything eligible, on dev, held-out and identifier cases. **If not reachable, stop and return to the ADR** |
| 2 | One eligibility predicate in the service, used by recall and compilation; migration 9 (token count, privacy label) | migration test from schema 8, crash test, label change atomic with the ledger; doctor check |
| 3 | Recall and compilation use the scorer; limits apply after eligibility; deterministic ties | targeted interference test per ineligibility reason with more matches than every limit: 0 score, order and selection differences; `candidate_displacement` flipped |
| 4 | Re-measure | M5-A harness on the unchanged v1 sets: 0 violations; v1 quality figures reported before and after; 1 000 and 10 000 workloads, then **one** 100 000 run |

## Gates

| Gate | Condition |
|---|---|
| Isolation | zero measurable score and ranking interference ([v2 definition](../eval/v2/CRITERIA.md#interference-q0)) |
| Quality | on v1, no aggregate figure changes by more than ties and the removal of ineligible statistics explain; every changed query listed |
| Latency (transitional, not production targets) | warm p95 at most 2× the M5-A default at 10 000 records; at 100 000, 2× is the review ceiling: above it, investigate bounded optimisations and evaluate option C before asking for acceptance. Final M5 targets are unchanged: search p95 below 50 ms, compile p95 at most 150 ms |
| Purge | redaction inventory test extended to the new columns; no ledger or marker regression |
| Platforms | CI on Windows, Linux, macOS |

## Not in scope

Embeddings, vectors, M5-B; changing the retrieval strategy default; stop words or morphology; the dependency rules themselves; tags, history and diff disclosure (still open from ADR-0040); timing side channels.

## Rollback

Before merge: drop the branch. After a release containing migration 9: restore the pre-migration backup with the previous binary.

## Maintainer decisions (2026-12-06)

Option B with C as fallback; tie order by revision commit sequence, then identifier; the latency gates above; M5-A1 mandatory before M5-B. No million-record run.
