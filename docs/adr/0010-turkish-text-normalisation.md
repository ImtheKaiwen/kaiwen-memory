# ADR-0010: Application-owned Turkish text normalisation (Turkic case mapping, ASCII fold, prefix queries)

> **Status:** Proposed; **experimental and configurable** (maintainer direction, M0-B closure, 2026-12-03) · **Milestone:** M0-B

## Status

Proposed. By maintainer direction (2026-12-03) the Turkic case mapping, ASCII folding and five-character prefix matching are **experimental, configurable strategies, not a validated production language standard**.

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

## Maintainer direction and caveats (M0-B closure, 2026-12-03)

* The pipeline is an **experimental, configurable strategy**, selectable per workspace and replaceable; it is not a validated Turkish standard.
* **Preserve original text.** Normalisation applies only to the derived FTS index and to query text; stored memory content is never destructively normalised.
* **Potential false matches and collisions** (not exhaustively measured):
  * ASCII folding merges distinct Turkish words that differ only by ç/c, ğ/g, ı/i, ö/o, ş/s, ü/u: for example `cam` (glass) and `çam` (pine), `kul` (servant) and `kül` (ash), `sac` (sheet metal) and `saç` (hair), `uc` (tip) and `üç` (three).
  * Prefix-5 matching relates unrelated words that share a stem: `yazı` (text) matches `yazıcı` (printer), and `hava` (air) matches `havale` (money transfer).
  * Prefix matching misses stem changes (consonant softening such as `kitap`/`kitabı`) and long suffix chains.
* **Overfitting risk:** the corpus is small (44 records, 45 queries), written by one author (an AI assistant), not native-speaker reviewed, and the prefix strategy was designed after seeing earlier failures; the 1.000 score is feasibility evidence only.
* **Required before any acceptance:** an independent Turkish evaluation corpus, written by native speakers separately from the implementation, split into a development set and a frozen test set; test queries must never be used for tuning; report precision (false matches), not only recall.

## Reversal conditions

Reconsider when a real Turkish analyser is evaluated, or if folding/prefix precision loss on real memories is unacceptable.
