# Receipt and replay contract for fused retrieval in the Context Compiler

> **Status:** implemented as an internal experimental path on 2026-12-11 (see [the report](reports/M5-F-HYBRID-COMPILE.md)); not exposed through any adapter. Revised after review (space identity, sanitisation, delta). Extends [M5-F-FUSION-POLICIES](M5-F-FUSION-POLICIES.md). · **Date:** 2026-12-08

## Receipt

`Receipt` gains one optional block, absent for today's lexical compilation, so existing receipts keep their meaning:

```text
retrieval {
  strategy        "fused" | "lexical"
  rule            "plain-1" | "evidence-1"
  requested_space the space the query embedder asked for
  used_space      the space whose vectors were ranked; absent when the dense channel was not used
  k, depth, evidence_share
  channels        { lexical: "used", dense: "used" | "unavailable" | "incomplete_refused" }
  fallback_reason stable code (no_active_space, space_mismatch, dense_index_incomplete, inference code)
  dense_complete  every eligible record had a usable vector
  abstained       full retrieval only: no optional candidate left (mandatory and dependency
                  records never count); absent under partial retrieval and for every fallback
}
items[].provenance { lexical_rank?, dense_rank?, lexical_counted, protected }   // absent: mandatory or dependency
```

- Never stored: query text (the existing digest stays), vectors, scores of either channel, anything counted over ineligible records.
- Provenance is kept only for delivered items. Exclusions keep their present form.
- **Sanitisation when permissions narrow.** A rank counts the records that were ahead, so the ranks of a record still visible can reveal that something now hidden was eligible then. Provenance (all ranks, `lexical_counted`, `protected`) is therefore returned only if, at read time, the reader's destination and grant equal those recorded in the receipt, the workspace's **policy revision is unchanged**, and every item of the receipt is still visible to the reader. Otherwise the provenance of **all** items is withheld, and so are `abstained` and `dense_complete`, with one stable reason (`provenance_withheld`) that does not say which condition failed. This is deliberately coarse. Redaction, archive or supersession of any item has the same effect, even though they are not permission changes.
- `complete` keeps its meaning (a relevant record left out for budget or support). `dense_complete` is separate: a lexical fallback is today's behaviour, not a partial package.
- Wiring raises `COMPILER_VERSION`.

## Replay

Replay renders the recorded item ids and revisions, as today. It **never embeds, searches or ranks**, so it needs neither the model nor the space, and a retired space changes nothing. Withheld, redacted and no-longer-current handling is unchanged. Replay never requires model inference or an installed package. The `retrieval` block is reported (sanitised as above), not recomputed; no claim is made that a new compilation would select the same records.

## Delta

Items are compared by id, revision, label, review and supports, as today. A delta is allowed only if `strategy`, `rule`, `requested_space`, `used_space`, parameters, **both channel states, the fallback reason and `dense_complete`** equal those of the base. Any difference, including a lexical fallback or the return from one, gives a full package with reason `retrieval_changed`: records dropping out because a channel was missing must not read as knowledge that changed. This replaces the earlier proposal of allowing a delta across availability changes. An invalidated record is still reported whatever retrieval did.

## One snapshot

Candidates must come from the same database state as the compiler's snapshot (same `head_seq` and policy revision), under the **compile** eligibility (project plus workspace-level records, deliverable supports), which is not that of `search_fused`. Statistics for the evidence rule are counted over that same set. This needs a store operation that does both in one read transaction.

## Selection order

Mandatory records and dependency supports never depend on the abstention outcome: they are selected by steps 1 and 3 whether step 6 applies or not.

1. **Mandatory pinned records** and their closure, before any ranking. Never subject to abstention, evidence or quotas. If they do not fit: `BudgetInsufficient`, as today.
2. **Optional candidates** in fused order, if they qualify: a counted lexical rank or identifier protection. A dense-only candidate needs an abstention rule that does not exist yet; until then it does not enter.
3. **Dependency closure**: a chosen record brings its supports whether or not any channel found them, or is excluded. Supports carry no provenance.
4. **Topic coverage**: no quota. Identifier protection already places the best record of each identifier of a multi-identifier query first.
5. **Budget**: whole groups in that order within the byte cap and warning allowance; one that does not fit is excluded and later smaller ones may still enter.
6. **Abstention**: if nothing qualifies, the package holds only mandatory material and says `abstained`. It is not an error and nothing is filled in to use the budget.

**Unresolved tension:** rule 2 removes dense-only candidates, which are exactly where dev-v1 shows the dense channel helping (paraphrase and cross-lingual). Resolving it needs a relevance rule for dense candidates chosen and confirmed on independent data.
