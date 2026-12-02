# ADR-0010: Application-owned Turkish text normalisation (Turkic case mapping, ASCII fold, prefix queries)

> **Status:** Proposed · **Date:** 2026-12-02 · **Milestone:** M0-B · Maintainer review pending. Evidence comes from a small contended spike and does not make this Accepted.

## Status

Proposed

## Context

The product must work for Turkish and English memories. FTS5's built-in tokenizers fold case with Unicode rules that do not follow Turkish dotted/dotless I, and none stems Turkish.

## Requirements

R-08, R-20 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-B report](../reports/M0-B-RETRIEVAL-VALIDATION-REPORT.md).

## Alternatives considered

- Default `unicode61` unchanged (V1).
- `porter` English stemmer (V3).
- `trigram` (V4).
- Turkic case mapping only (V5).
- Turkic mapping + ASCII fold (V6).
- V6 + prefix-5 queries (V7, proposed).
- Trigram + fold (V8).
- A Turkish stemmer/analyser or custom FTS5 tokenizer (deferred, availability and licence unverified).

## Proposed decision

Normalise both indexed text and queries in application code: Turkic lowercase (I to dotless i, dotted capital I to i), then ASCII fold of Turkish letters, keep the original text; index with `unicode61 remove_diacritics 0`; for query terms of 4+ characters use a prefix query on the first 5 characters. Identifiers (hyphenated tokens) and quoted segments become phrases of sub-tokens. Revisit with a real analyser if real data shows the heuristic is insufficient.

## Advantages and disadvantages

+ Measured on the small labelled corpus: Recall@5 0.833 (default) to 1.000 (V7); fixes dotless-ı and ASCII-typed queries; cheap; no dependency; reversible (index is derived).
- Prefix matching is a heuristic (vowel harmony, consonant softening, suffix chains untested) and loses precision; ASCII fold merges distinct words; the corpus is tiny, assistant-written and not native-reviewed, so V7's 1.000 may be overfit.

## Security implications

Normalisation is deterministic and local; no model or service. Folded text must never replace stored content.

## Performance implications

Normalisation is O(length); prefix queries enlarge posting scans (not measured).

## Verification criteria

Category tests in tests/retrieval.rs pin per-tokenizer behaviour; expand to a native-speaker-reviewed corpus before acceptance; measure precision loss from folding/prefixes on real data.

## Reversal conditions

Reconsider when a real Turkish analyser is evaluated, or if folding/prefix precision loss on real memories is unacceptable.
