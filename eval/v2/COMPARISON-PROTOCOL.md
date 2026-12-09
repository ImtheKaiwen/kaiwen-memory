# v2 comparison protocol

> **Status:** prepared; **no v2 data exists** and nothing has been run. Adds no gate to [CRITERIA.md](CRITERIA.md) and changes none. · **Date:** 2026-12-08

## Systems

Seven, from one clean commit, each model in its own vault and space: BM25 (the baseline); dense E5 Small; dense Granite; plain RRF with E5; plain RRF with Granite; evidence-aware RRF (`evidence-1`) with E5; with Granite.

## Frozen configuration

Written down and committed **before** held-out data is opened: code commit, package and space identities, templates, `k` = 60, depth 50, `evidence_share` = 0.5, identifier protection on, compiler budget, harness commit. Decisions that shape it use development data only. dev-v1 is not used to tune any of these again; a v2 development split may be, and then that is said in the freeze record. Held-out data is delivered as hashes first ([AUTHORING.md](AUTHORING.md)).

## Runs

Held-out once per frozen configuration; every run logged with commit, configuration and result hashes, including failed and aborted ones. Repeated on two independently built vaults; order and metrics must be identical. Raw per-query results are kept.

## Report

- Per system: recall@5, nDCG@5, MRR, identifier success, multi-topic coverage, abstention measures and noise ([contract](../../docs/M5-F3-ABSTENTION-CONTRACT.md)), delivered tokens.
- Per language, cross-lingual direction and category, **with query counts**; a cell under 10 gives counts only, and a language group under 30 neither passes nor fails (CRITERIA).
- Differences are paired by query, with bootstrap 95 % intervals (`relevance_metrics.py --against`). Pre-named comparisons: each fused system against its dense model and against plain RRF, and each system against BM25. Other comparisons are labelled exploratory. Many cells are looked at; an interval excluding zero in one of them is not a finding by itself.
- Second-annotator agreement and the queries where the annotators disagree.

## Interference (required, zero tolerance)

As in CRITERIA, for every system and surface: for each query and recipient, the vault with the ineligible records against one without them (same revision history for the others): identical records, order and scores; a targeted case per ineligibility reason with more hidden matches than any candidate limit. For the evidence rule also: identical shares, counting and identifier-protection decisions.

## Decision

None follows automatically. A default needs the CRITERIA gates, confirmed licences, and written maintainer approval.
