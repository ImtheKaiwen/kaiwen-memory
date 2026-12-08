# M5-F: policies fusion must satisfy before the Context Compiler may use it

> **Status:** proposal; **nothing here is wired**. The compiler is unchanged (`dacc-5`, `firewall-1`). · **Date:** 2026-12-08

Fusion could only ever **order optional candidates**. Eligibility, the privacy firewall, the budget and the receipt stay the compiler's.

| Concern | Proposed rule | State |
|---|---|---|
| Mandatory pinned memories | chosen by class before any relevance; never dropped, outranked or counted against by fusion; too small a budget stays an error | exists in the compiler; to be re-tested when wired |
| Dependency closure | a selected record brings its closure or is excluded; a support found by no channel is still included | exists; to be re-tested |
| Multi-topic coverage | no channel or topic quota in the first wiring; measure coverage on v2 before adding one | open: dev-v1 has 2 such queries, both covered by every system |
| Duplicates | one memory at its current revision per candidate; the compiler's identical-content exclusion stays | identity: done in fusion; content: exists |
| Irrelevant results | no cosine or BM25 threshold until chosen on a development split and confirmed on independent held-out data | **open**; the largest gap |
| Abstention | "the dense channel returned something" is not evidence of relevance. Until a rule exists, dense-only candidates should not enter a package by default | **open**: fusion answered 9 of 9 unanswerable dev queries |
| Token budget | selection stays whole-record, in rank order, within the existing byte cap and warning allowance; no truncation to fit | exists |
| Incomplete or unavailable index | lexical only, marked with the reason; never a silently partial dense ranking | done in `search_fused` |
| Lexical fallback | the fallback result is the exact lexical ranking, so the compiler's present behaviour is the floor | done in `search_fused` |
| Receipts and replay | the receipt records strategy, embedding space, `k`, candidate depth, channel used and fallback reason; `COMPILER_VERSION` is raised; replay uses recorded ids and revisions and never re-embeds; compare reports a different space or strategy as such | **not designed in code**; required before wiring |
| Isolation | no hidden record may change selected records, order, counts, coverage or the receipt; the interference test is repeated on the compile surface | tested for `search_fused` only |
| Query time | an end-to-end deadline including embedding and both searches | **open**, required before any adapter |

No learned reranker and no new index is proposed.
