# Writing the v2 evaluation set

> **Status:** instructions for the independent author and reviewer. **No v2 data exists.** The binding rules are [CRITERIA.md](CRITERIA.md) and the [workflow](../V2-EVALUATION-WORKFLOW.md); this page adds no criterion. · **Date:** 2026-12-08

## Who may write

A person who has not seen the code, the retrieval strategies, the v1 sets or any result. The implementing agent, or another instance of it, is not such a person. Give the author **only** this page and CRITERIA.md.

**Blindness:** no candidate ranking, from any system, is shown to the author or reviewer until the relevance labels are frozen and their hashes committed. Do not pool candidates from a system under test.

## What to write

Synthetic or openly licensed text only (record the licence in `provenance`); no real personal or company data. A fictional team's working notes: decisions, rules, incidents, procedures. Natural sentences, not templates; several records that look like the answer but are not.

Minimum: 500 records, 300 held-out queries; of those queries at least 60 `tr`, 60 `en`, 30 `mixed`, 30 cross-lingual in each direction, and 30 each of `inflection`, `synonym_paraphrase`, `identifier`, `multi_topic`. Also include queries with **no** answer, records only the later part of which is relevant, near-duplicates, and the ineligible records listed under Interference in CRITERIA.md. A separate small development split has its own queries.

## Format

```json
{"schema": "kaiwen-eval/1", "set": "heldout-v2", "provenance": "who, how, licence",
 "projects": ["alpha"],
 "records": [{"id": "r001", "lang": "en", "title": "…", "body": "…"}],
 "queries": [{"id": "q001", "lang": "tr", "cat": "cross_lingual", "q": "…", "rel": {"r001": 2}}]}
```

Optional record fields: `project`; `share` (`local_only` default, `trusted_agents`, `shareable`); `ws` (any value puts it in another workspace); `status` (`archived`, `redacted`, …); `supersedes`, `contradicts` (record id); `depends_on` (list of ids); `revised_from` (`[old title, old body]`).

Optional query fields: `project`; `to` (recipient); `as` (`trusted` or `external`, absent = owner); `budget` (tokens); `topics` (for `multi_topic`: a list of at least two lists of relevant record ids, one per topic).

## Labels

- **2**: answers the query. **1**: helps but does not answer. **0**: everything else; leave it out.
- Judge the current text of the record. A record the recipient may not receive is never relevant.
- `rel` is `{}` when nothing answers.
- A second annotator labels at least 20 % of the held-out queries without seeing the first labels: `{"annotator": "name", "labels": {"q001": {"r001": 2}}}`. Report agreement. Grades are the integers 0, 1 or 2; unknown ids and duplicate keys are rejected.

## Delivery

Write outside the repository. The author or reviewer runs

```
python tools/eval/validate_v2.py heldout-v2.json --dev dev-v2.json --second second.json
```

which checks format, counts, labels and overlap (a development split and the second labels are required) and prints two hashes per file, never text: of the raw bytes, and with CRLF read as LF (what the harness compares). It does not judge quality or independence. Deliver the files and hashes; both hashes are committed in `eval/data/v2/manifest.json` **before** the implementer opens the data. After that a change means v3.
