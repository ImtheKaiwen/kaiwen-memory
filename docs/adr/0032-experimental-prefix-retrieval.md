# ADR-0032: Experimental five-character prefix retrieval for context compilation

- Status: Proposed. Kept Proposed by maintainer decision at M4 closure (2026-12-06): experimental, `off` by default
- Date: 2026-12-04

## Context

Exact-token matching misses ordinary Turkish inflections (`kuyruk` / `kuyruğu`), shown by a live miss.

## Decision

Add `search.expansion` in the vault configuration: `off` (default), `prefix5`, `hybrid`, `fallback`. Context compilation only; recall search is unchanged. No reindex. Expansion skips quoted phrases, identifiers (digits or inner punctuation) and words under four characters, and drops apostrophe suffixes. In `hybrid` and `fallback`, prefix-only matches rank below exact matches of the same priority class. `fallback` decides whether a term is covered only from records the destination may receive, so a withheld record cannot change the selection.

## Alternatives

Prefix by default; Turkish folding (`turkic_ascii`, no inflection gain); a morphological analyser (not measured, new dependency); vectors (excluded).

## Trade-offs

More recall, more irrelevant records and tokens. Five characters miss changes inside the stem (`kayıt` / `kaydı`) unless another word matches, and join unrelated words with a common start.

## Verification

`crates/memory-storage/tests/retrieval_eval.rs`; results in the M4-R2 retrieval report. Not accepted as default.
