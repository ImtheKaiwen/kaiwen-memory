# Evaluation criteria v2 (prospective)

> **Status:** Proposed. **Not frozen, no v2 data exists, nothing has been measured against it.** · **Date:** 2026-12-06

[v1](../GATES.md), its data, manifest and results stay unchanged and remain the record of M5-A. Figures of different versions are never compared; when v2 is frozen, the then default is measured on it first.

Definitions not repeated here (surfaces, metrics, eligibility, model comparison rules) are those of v1.

## Changes from v1

| v1 | v2 |
|---|---|
| Interference measured, no threshold; order based | **Zero**, score and order, as defined below |
| Q3: at least +0.05 in each of `tr`, `en`, `mixed` (impossible: `mixed` was already 1.0) | the rule below |
| Tie behaviour undefined | defined below |
| Same author for sets and harness | independent author required before a default changes |

## Interference (Q0)

Two vaults per run, differing **only** in records that are ineligible for the query and recipient: other workspace; project out of scope; archived, redacted, superseded, disputed or stale; privacy label not permitted for the recipient; a required support not deliverable; old revisions. Unlike v1, per-recipient and per-project ineligibility is included, so the comparison is made per (recipient, scope, surface).

Required, for every query, surface and strategy:

1. every returned record has the same score in both (absolute difference at most 1e-9);
2. the same records are returned, in the same order apart from tie groups;
3. for compilation, additionally the same selected set under the same budget. Compilation must therefore expose per-item scores to the harness, or be compared on candidates and selection.

A targeted case per ineligibility reason is required, each with enough ineligible matches to exceed every candidate limit.

Score equality is not a claim that nothing leaks: response time still depends on index size and is out of scope of Q0.

## Ties and identifiers

- A tie group is a maximal run of results whose scores differ by at most 1e-9.
- The product should order a tie group by a key that does not depend on random identifiers (proposed in ADR-0041). Until it does, order inside a group is **not** a retrieval change and is not counted.
- A change is real if a score changes, a record moves between tie groups, or membership of the returned set changes other than by a tie group cut at the limit.
- A cut tie group makes a metric at K ambiguous: report precision, recall and nDCG at K as the expected value over orders of the group, and report how many queries had one.
- Every run is repeated on two independently built vaults; scores and expected-value metrics must be identical.

## Improvement gate (replaces Q3)

For each language group `g` in `tr`, `en`, `mixed`, with baseline nDCG@5 `b`:

| Baseline | Required |
|---|---|
| `b` ≤ 0.90 | candidate ≥ `b` + 0.05 |
| `b` > 0.90 | candidate ≥ `b` − 0.01 (no regression; no improvement required) |

At least one group must fall under the first row, otherwise the set is too easy to support a decision and no default changes. A group under 30 queries cannot pass or fail the gate. No category with 30 or more queries may fall by more than 0.05.

## v2 data (to be produced; not by the implementing agent)

| Item | Requirement |
|---|---|
| Authors | at least one person who has not seen the implementation, the strategies or the v1 sets or results |
| Size | at least 300 held-out queries; at least 60 each `tr` and `en`, 30 `mixed`, 30 per cross-lingual direction, 30 each for inflection, synonym/paraphrase, identifier and multi-topic |
| Corpus | at least 500 records with several hard competitors per answer; natural text, not templates |
| Content | synthetic or openly licensed, with the licence recorded; never real personal or company data |
| Labels | graded 0 to 2 against written guidance; a second annotator on at least 20 %, agreement reported |
| Handling | criteria frozen, hashed and pushed before the data is opened by the implementer; every held-out run logged |

Who writes it, and whether any external data is used, are maintainer decisions. Until then no production default changes on quality grounds.
