# M5-A: evaluation foundation and baseline

> **Status:** **CLOSED / ACCEPTED for continued development** (maintainer, 2026-12-06; merged as PR #3, `ea90030`); frozen v1 data, criteria, manifests and baselines preserved; retrieval defaults unchanged; not production evidence · **Date:** 2026-12-06

## Summary

| Question | Result |
|---|---|
| Undeliverable records returned (both sets, 7 surface/strategy runs, owner and two agents) | **0 returned, 0 identifiers or texts disclosed** |
| Default (exact BM25) on held-out, compile | recall@5 0.769, nDCG@5 0.729, MRR 0.728 |
| Cross-lingual, exact | **0 of 10** held-out queries found |
| Turkish inflection, exact | recall@5 0.167 (6 queries); 1.0 with any prefix strategy |
| Records that may not be delivered still change recall scores | **yes: 78 of 90 held-out queries** ([finding F1](#f1-ineligible-records-change-recall-scores-open-security-relevant)) |
| 100 000 records, warm | [Scale](#scale) |

## What was built

- [eval/data](../../eval/data/): `dev-v1` (38 records, 42 queries) and `heldout-v1` (69 records, 90 queries), Turkish, English and mixed, in different invented domains, with [manifest](../../eval/data/manifest.json). [eval/GATES.md](../../eval/GATES.md): eligibility, metric definitions, acceptance and recommended gates.
- Harness: `crates/memory-storage/tests/m5_eval/`, through the application service only. Reading index size opens the temporary database read-only. [How to run](../../eval/README.md).
- Raw reports: [quality](data/m5a-baseline.json), scale [1 000](data/m5a-scale-1000.json), [10 000](data/m5a-scale-10000.json), [100 000](data/m5a-scale-100000.json). Each records commit, command, platform and set digests.

### Freezing and independence

The sets and criteria were committed and pushed before the harness existed (`30a2ae0`). They were corrected **once, before any measurement** (`a122e1a`): the first version gave projects to records that unscoped queries expected from context compilation, which excludes them. They have not changed since. The held-out set is held out from tuning only: **the same AI agent wrote the sets, the criteria and the harness, and knows the existing strategies.** Nothing was tuned on either set.

## Quality baseline (held-out, 90 queries, 76 with a relevant record)

| Surface, strategy | P@1 | P@3 | P@5 | R@1 | R@3 | R@5 | MRR | nDCG@5 | context precision / recall | irrelevant/query | abstention |
|---|---|---|---|---|---|---|---|---|---|---|---|
| search, exact (default) | 0.697 | 0.487 | 0.439 | 0.630 | 0.720 | 0.763 | 0.727 | 0.734 | n/a | 7.07 | 5/14 |
| compile, exact (default) | 0.697 | 0.485 | 0.443 | 0.630 | 0.729 | 0.769 | 0.728 | 0.729 | 0.164 / 0.789 | 4.87 | 4/14 |
| compile, prefix5 | 0.842 | 0.493 | 0.426 | 0.769 | 0.848 | 0.848 | 0.850 | 0.840 | 0.160 / 0.867 | 5.44 | 3/14 |
| compile, hybrid | 0.763 | 0.480 | 0.426 | 0.690 | 0.808 | 0.848 | 0.801 | 0.800 | 0.159 / 0.867 | 5.48 | 3/14 |
| compile, fallback | 0.763 | 0.511 | 0.461 | 0.690 | 0.808 | 0.848 | 0.801 | 0.800 | 0.166 / 0.867 | 5.22 | 3/14 |

Identifier success 8/8 and multi-topic coverage 5/5 in every run. `turkic_ascii` normalisation changed no aggregate figure on either set (a test checks that it is applied). Development set: same direction; figures in the raw report.

### Per language (recall@5 / nDCG@5)

| Language (queries) | search exact | compile exact | prefix5 | hybrid and fallback |
|---|---|---|---|---|
| Turkish (39) | 0.686 / 0.658 | 0.679 / 0.654 | 0.850 / 0.842 | 0.850 / 0.809 |
| English (45) | 0.800 / 0.765 | 0.819 / 0.757 | 0.819 / 0.810 | 0.819 / 0.757 |
| Mixed (6) | 1.0 / 1.0 | 1.0 / 1.0 | 1.0 / 1.0 | 1.0 / 1.0 |
| cross tr→en (5) | 0 / 0 | 0 / 0 | 0.2 / 0.2 | 0.2 / 0.2 |
| cross en→tr (5) | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |

Groups under ten queries support no decision on their own.

### Per category (compile exact → prefix5)

| Category (queries) | recall@5 | note |
|---|---|---|
| identifier (8), short (5), mixed (5), competing (5), multi-topic (5), diacritics and casing (5), isolation (4, 2 with an answer), sharing (7, 2 with an answer), stale and superseded (6, 3 with an answer) | 1.0 → 1.0 | exact terms are shared with the answer |
| natural (6) | 1.0 → 1.0 | nDCG 0.94 → 1.0 |
| long (4) | 1.0 → 1.0 | nDCG 0.77 → 0.91 |
| inflection (6) | 0.17 → 1.0 | five queries returned nothing under exact |
| synonym and paraphrase (6) | 0.67 → 0.67 | needs meaning, not word forms |
| cross-lingual (10) | 0 → 0.1 | the dense channel's reason to exist |
| dependency (2) | 1.0 → 1.0 | search finds 0.5: only compilation follows dependencies |
| budget (2) | 0.71 → 0.71 | |
| contradiction (1), no answer (3) | n/a | see abstention |

The per-category figures for hybrid and fallback, and for the development set, are in the raw report; every missed or noisy query is listed there under `failures`.

## Failure analysis (held-out, default)

| Cause | Queries | Detail |
|---|---|---|
| No translation channel | q024–q033 | tr→en mostly returns nothing or little; en→tr returns up to 14 unrelated English records matched on function words |
| Turkish inflection | q007, q008, q009, q011, q012 | exact terms do not match inflected forms; prefix strategies recover them |
| No synonym knowledge | q023 | `şifre` against a record that says `parola` |
| Budget | q086, q087 | one relevant record each is not selected within 230 and 250 tokens |
| Function words match | most English natural and long queries | no stop-word handling: context precision 0.16; "unanswerable" queries (q068, q072) still fill the context with permitted but unrelated records |
| Contradiction | q066 | the two disputed records are withheld as required; an unrelated record is returned instead of nothing |

Prefix strategies buy Turkish recall with more irrelevant records and slightly worse abstention.

## Integrity

Eligibility is derived from the set definitions, not asked of the product. For every query, run and recipient the harness requires: no ineligible record in the results, no vault identifier or title of a forbidden record and no body of any ineligible record or old revision anywhere in what was returned (including the receipt). This runs in CI for both sets. The title check was added in review after the baseline run; the committed raw reports predate it. **Limits:** the matrix covers the cases in these sets (other workspace, project scope, archived, redacted, superseded, disputed, stale dependency, revised text, `local_only`/`trusted_agents`/`shareable` against owner, trusted and external). It does not cover timing or score side channels, tags, history, diff, the daemon or adapters, and it is not a security review.

### F1: ineligible records change recall scores (open, security-relevant)

Full-text statistics (BM25) are computed over the whole index: all workspaces and records that may not be delivered. Measured:

- Removing the records that nobody may receive changed the score of at least one delivered record in 78 of 90 held-out queries (35 of 42 development queries). Rebuilding the same vault changed no score.
- Isolated probe: adding 30 records **only to another workspace** moved the score of one record in this workspace from **6.43 to 0.28** for the same query.

No record, identifier or text is disclosed. But recall returns scores, so a caller can infer something about word frequencies in workspaces or records it cannot read, and unrelated data can reorder its results. This does not meet the rule of [M5 architecture](../M5-ARCHITECTURE.md) and ADR-0036 that ineligible records do not change scores. It predates M5. **Not changed here** (it would change default retrieval). Needed: a maintainer decision (per-scope statistics, own ranking over eligible records, or not returning scores, each with an ADR); it should be closed before production and before fusion builds on these scores.

Found in the later M5-A review, also not changed: context compilation applies project, validity, privacy and dependency rules **after** taking the best 30 (detailed: 60) records, so records a caller may not receive can push an eligible one out. Both are the subject of M5-A1 (proposed separately).

### F2: result order is not reproducible between vaults

Equal scores are ordered by identifier, and identifiers are random. Two vaults built from the same set returned a different order for 3 to 23 queries depending on the run. No aggregate figure differed between the pairs measured, so acceptance criterion 1 was met, but a tie across a K boundary could change one. The order-based interference count in the raw report includes this noise; use the score-based one.

## Defects in the frozen criteria (not edited after measurement)

| Item | Problem | Suggested for the next set version |
|---|---|---|
| Q0 "interference not higher than baseline" | order-based interference is noisy (F2) and compile reports no scores | define it on recall scores |
| Q3 "+0.05 in each of tr, en, mixed" | mixed is already 1.0 on held-out: cannot be met | "not lower" where the baseline is above 0.95, and add harder mixed queries |
| Sets | small groups; cross-lingual 5 per direction; identifiers all found, so no headroom to detect improvement | larger v2 by an independent author |

## Scale

Seed `0x4b414957454e0005`, release build, commit `98dc969`, Windows 11, Intel i5-12450H (12 logical CPUs), 15.7 GB RAM with about 4 GB free at the start. **The machine was not idle** (browser and desktop applications open), and documents were being edited during the 100 000 run. 100 queries (a quarter each: identifier, one word, three words, twelve words), one warm-up pass, 5 repetitions; mean ± standard deviation over repetitions. Cold = first query on a newly opened store, 5 samples; **the operating system cache was not dropped**.

| Records | build | commit p50 / p95 / p99 | vault on disk | full-text index | peak process memory |
|---|---|---|---|---|---|
| 1,000 | 4 s | 3.8 / 6.1 / 11.7 ms | 8 MB | 0.3 MB | 16 MB |
| 10,000 | 73 s | 4.4 / 18.4 / 32.0 ms | 44 MB | 3.1 MB | 16 MB |
| 100,000 | 649 s | 4.4 / 16.9 / 28.8 ms | 378 MB | 27.7 MB | 22 MB |

Index size counts the stored full-text blocks, terms and sizes, not page overhead. Peak memory is the test process (build and queries), not the operating system file cache.

| Records | surface, strategy | cold ms | warm p50 ms | warm p95 ms | warm p99 ms |
|---|---|---|---|---|---|
| 1,000 | search, exact | 3 ± 0 | 3 ± 1 | 6 ± 0 | 7 ± 0 |
| 1,000 | compile, exact | 9 ± 2 | 7 ± 0 | 11 ± 2 | 15 ± 2 |
| 1,000 | compile, prefix5 | 8 ± 1 | 7 ± 0 | 16 ± 2 | 19 ± 1 |
| 1,000 | compile, hybrid | 15 ± 4 | 13 ± 1 | 73 ± 1 | 80 ± 3 |
| 1,000 | compile, fallback | 24 ± 8 | 15 ± 1 | 72 ± 2 | 79 ± 3 |
| 10,000 | search, exact | 25 ± 10 | 29 ± 1 | 51 ± 2 | 55 ± 3 |
| 10,000 | compile, exact | 51 ± 3 | 39 ± 4 | 64 ± 5 | 69 ± 3 |
| 10,000 | compile, prefix5 | 53 ± 15 | 39 ± 5 | 96 ± 3 | 108 ± 5 |
| 10,000 | compile, hybrid | 147 ± 51 | 79 ± 3 | 444 ± 13 | 495 ± 22 |
| 10,000 | compile, fallback | 127 ± 58 | 82 ± 3 | 448 ± 9 | 487 ± 12 |
| 100,000 | search, exact | 256 ± 62 | 277 ± 2 | 488 ± 3 | 510 ± 10 |
| 100,000 | compile, exact | 379 ± 26 | 347 ± 7 | 521 ± 13 | 545 ± 11 |
| 100,000 | compile, prefix5 | 395 ± 49 | 383 ± 16 | 881 ± 15 | 946 ± 19 |
| 100,000 | compile, hybrid | 975 ± 435 | 814 ± 37 | 4245 ± 349 | 4618 ± 460 |
| 100,000 | compile, fallback | 1228 ± 413 | 631 ± 195 | 3232 ± 1043 | 3532 ± 1115 |

Reading:

- Query time grows about linearly with the number of records. Commit time and process memory do not grow materially.
- The existing targets (full-text p95 under 50 ms, compilation p95 at most 150 ms) and gate Q5 are **not met by the current default at 100 000 records** (search 488 ms, compile 521 ms); search is already at 51 ms at 10 000.
- Hybrid and fallback have a warm p95 of 3 to 4 seconds at 100 000, with large variance for fallback. Neither should become a default without work on this.
- The workload is close to a worst case: a small vocabulary means common words match a large share of all records. It says nothing about retrieval quality or about latency on real text.
- These are single-machine figures; they are not certification (M7).

### One million records

**Not run.** Linear estimate from the 100 000 run, not a measurement: build about 1.8 hours; vault about 3.8 GB (keep 10 GB free); process memory under 100 MB, with file cache pressure on a machine like this one; search warm p50 about 3 s, hybrid p95 possibly 40 s; the full run of all five surfaces likely 8 hours or more. Linearity may not hold once the vault exceeds free memory. Reduce `QUERIES` or the surfaces before attempting it, on an idle machine, with approval.

## Requirements for comparing models and strategies

Frozen in [GATES.md](../../eval/GATES.md#comparing-embedding-models-and-strategies-m5-d-m5-e): same sets, budget, machine and build; tune on `dev` only; log every held-out run; FP32 exact search as reference; record model, revision, checksum, licence and configuration; per language and direction; an independent held-out set before any default changes. In addition (from F1, F2): report scores' dependence on ineligible records for each channel, and repeat across rebuilt vaults.

## Not done

Embedding inference, vector index, M5-B; model downloads; paid calls; live client tests; the 1 000 000 run; Linux or macOS performance; idle-machine certification (M7); independent authorship; quality at scale (scale texts are random words).
