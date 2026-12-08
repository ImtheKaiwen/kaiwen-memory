# Receipt and replay contract for fused retrieval in the Context Compiler

> **Status:** design only; **nothing here is implemented or wired**. Extends [M5-F-FUSION-POLICIES](M5-F-FUSION-POLICIES.md). · **Date:** 2026-12-08

## Receipt

`Receipt` gains one optional block, absent for today's lexical compilation, so existing receipts keep their meaning:

```text
retrieval {
  strategy        "fused" | "lexical"
  rule            "plain-1" | "evidence-1"
  space_id        embedding space of the query; absent when none was used
  k, depth, evidence_share
  channels        { lexical: "used", dense: "used" | "unavailable" | "incomplete_refused" }
  fallback_reason stable code (no_active_space, space_mismatch, dense_index_incomplete, inference code)
  dense_complete  every eligible record had a usable vector
  abstained       no optional candidate qualified
}
items[].provenance { lexical_rank?, dense_rank?, lexical_counted, protected }   // absent: mandatory or dependency
```

- Never stored: query text (the existing digest stays), vectors, scores of either channel, anything counted over ineligible records.
- Provenance is kept only for delivered items. Exclusions keep their present form. A gap between ranks says that some other record was eligible **then**; when a receipt is read after permissions narrowed, provenance is withheld together with the entry.
- `complete` keeps its meaning (a relevant record left out for budget or support). `dense_complete` is separate: a lexical fallback is today's behaviour, not a partial package.
- Wiring raises `COMPILER_VERSION`.

## Replay

Replay renders the recorded item ids and revisions, as today. It **never embeds, searches or ranks**, so it needs neither the model nor the space, and a retired space changes nothing. Withheld, redacted and no-longer-current handling is unchanged. The `retrieval` block is reported, not recomputed; no claim is made that a new compilation would select the same records.

## Delta

Items are compared by id, revision, label, review and supports, as today. A base whose `strategy`, `rule`, `space_id` or parameters differ is incompatible: full package, reason `retrieval_changed` (otherwise a change of ranking would read as records dropping out). A difference only in channel availability still allows a delta; records that fall out are `no_longer_selected`, which does not say they are wrong. An invalidated record is reported whatever retrieval did.

## One snapshot

Candidates must come from the same database state as the compiler's snapshot (same `head_seq` and policy revision), under the **compile** eligibility (project plus workspace-level records, deliverable supports), which is not that of `search_fused`. Statistics for the evidence rule are counted over that same set. This needs a store operation that does both in one read transaction.

## Selection order

1. **Mandatory pinned records** and their closure, before any ranking. Never subject to abstention, evidence or quotas. If they do not fit: `BudgetInsufficient`, as today.
2. **Optional candidates** in fused order, if they qualify: a counted lexical rank or identifier protection. A dense-only candidate needs an abstention rule that does not exist yet; until then it does not enter.
3. **Dependency closure**: a chosen record brings its supports whether or not any channel found them, or is excluded. Supports carry no provenance.
4. **Topic coverage**: no quota. Identifier protection already places the best record of each identifier of a multi-identifier query first.
5. **Budget**: whole groups in that order within the byte cap and warning allowance; one that does not fit is excluded and later smaller ones may still enter.
6. **Abstention**: if nothing qualifies, the package holds only mandatory material and says `abstained`. It is not an error and nothing is filled in to use the budget.

**Unresolved tension:** rule 2 removes dense-only candidates, which are exactly where dev-v1 shows the dense channel helping (paraphrase and cross-lingual). Resolving it needs a relevance rule for dense candidates chosen and confirmed on independent data.
