# M5-F second slice: the lexical evidence rule, fixed before measurement

> **Status:** pre-registration. Committed before the rule was implemented or measured; any later change is listed under Deviations with its reason. · **Date:** 2026-12-08

**Not blind:** the author has seen dev-v1 and the plain-fusion failures on it. The parameter below is a plain majority, not the result of trying values, and it is run once.

## Hypothesis

Lexical matches on common words give a record a second RRF term it has not earned, and so push it above a record only the dense channel found.

## Rule (`evidence-1`)

For the clauses of the query (as exact search builds them, duplicates removed), with `N` and `df` counted **only over the records eligible for this request**, in the same snapshot:

- `idf(c) = ln((N - df + 0.5) / (df + 0.5))`, floored at `1e-6` (the weight BM25 here already uses);
- `share(record) = sum of idf over the clauses the record matches / sum of idf over all clauses`, including clauses no record matches;
- a lexical candidate is **evidence** when `share >= 0.5`.

A candidate that is evidence contributes `1/(60 + lexical rank)` with its **original** lexical rank (ranks are not renumbered). One that is not contributes no lexical term: it stays only if the dense channel returned it or the identifier rule protects it. The dense ranking, `k` = 60, depth 50 and equal weights are those of plain RRF. BM25 and cosine scores are not combined. The lexical fallback is unchanged: exact lexical order, unfiltered.

## Identifier protection (independent of evidence)

Identifiers and whole-word matching as in [ADR-0050](adr/0050-experimental-rank-fusion.md). Among the lexical candidates:

- if some contain **all** identifiers of the query, exactly those are protected;
- otherwise, for each identifier, the best-ranked candidate containing it is protected.

So with one identifier every candidate containing it is protected, as before; with several, containing one of them is not enough to join a full match. Protected records come first, in lexical order, and keep their lexical term.

## Ties

Fused score, then the better counted lexical rank (a non-evidence candidate counts as having none), then the better dense rank. A channel's own tie order (newer commit first) still decides ranks.

## What would count as a benefit, on dev-v1

For **both** models, against plain RRF: nDCG@5 higher by at least 0.02, Recall@5 not lower, identifier success and multi-topic coverage not lower. The comparison with dense alone is reported separately. Anything less is a negative result: plain RRF stays the experimental baseline. A benefit here would justify only measuring the rule on independent v2 data, nothing else.

**Expected beforehand:** abstention will not change, because the dense channel still returns its candidates; and with 38 records, depth 50 cuts nothing.

## Known limits

- Clauses no record matches (another language, typos, inflections) lower every share, so in long or cross-lingual queries the lexical channel may count for little.
- A paraphrase hit on one rare word of a long query is not evidence.
- A full identifier match ranked below the 50 lexical candidates is not seen.
- In a very small eligible set `df` and `N` are coarse.

## Deviations

None.
