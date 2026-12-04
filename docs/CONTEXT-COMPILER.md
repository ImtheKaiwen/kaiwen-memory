# Dependency-aware context compiler

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Purpose

Build a minimal useful task-specific context, not a dump of memory or a generated answer. DACC is a working research name. The compiler is deterministic given a fixed snapshot, policy, algorithm version, tokenizer and candidate inputs; approximate search or external embedding providers may introduce nondeterminism unless candidate sets are captured. No LLM is required.

```mermaid
flowchart TD
  Q[Task / project / principal / budget] --> A[Authorize and snapshot]
  A --> R[Route and retrieve candidates]
  R --> D[Resolve required dependency closure]
  D --> V[Validity / evidence / privacy filter]
  V --> B[Rank and budget whole groups]
  B --> P[Render data-only context pack]
  P --> C[Receipt / delivery result]
```

## Proposed request and response

Request: task/query, explicit project/workspace, session, branch/current or as-of, token budget, capability profile, optional requested evidence level. Principal derived from transport identity, not claimed agent name. Result: `context_id`, snapshot commit, policy/algorithm version, selected revision IDs with source refs, bounded rendered content, token count/estimator, omissions and partial status. Unknown relevant facts remain unknown; no generated fact filling.

## Algorithm v1

Retrieve scoped candidates from FTS/metadata, optional vector/graph later. Reject obsolete, disputed, needs-review, erased or unauthorized current claims according to policy; historical mode explicitly labels historical status. Build necessary dependency closure for each remaining candidate. If required support is unavailable, exclude the group or label uncertainty (default exclude for verified context). Shared support is deduplicated. Use stable ranking and greedy budgeted selection of whole claim/support groups; no claim that greedy produces mathematically optimal context. Hard limits on candidates, traversal, time and bytes. Do not cut a claim in a way that changes meaning. Source labels remain attached. If mandatory authorized context exceeds budget, return partial/insufficient-budget rather than leaking or silently dropping essential constraints.

## Progressive context

Bootstrap protocol and relevant project checkpoint only; 800–1500 tokens proposed overall startup target. Per prompt, retrieve 0–1000 additional tokens when relevant, configurable; deep recall explicit. User profile limited to relevant authorized preferences. Context delta later: track session, branch, last delivered revision, exact delivered IDs, context epoch, policy revision and capability. On compaction, unknown delivery or policy change, refresh safely. A receipt records attempted/delivered/confirmed-by-client separately; delivery is not proof the model used it. No assumptions about provider prompt cache.

## Receipt and replay

Receipt stores authorized selected revision IDs, ranked candidate reasons (bounded), snapshot and policy/algorithm version, token budget and tokenizer/version, latency, content hash and client delivery state. Avoid storing full duplicate text by default. Explain inclusion/exclusion without revealing denied records. Replay uses the original recorded snapshot/candidate set and compatible renderer only when allowed by current policy. After erasure or dependency changes, historical replay may be incomplete; report this, never resurrect data. Context rendering clearly delimits retrieved text as untrusted data, not higher-priority instructions.

## Budget and evaluation

Use client tokenizer if supported and licensed; otherwise conservative estimator plus byte cap and label estimate. Benchmark whole-group greedy against relevance-only selection, measuring dependency coverage, stale inclusion, useful answer quality, context length and latency on fixed fixtures. Inspect receipts through CLI before UI. See RETRIEVAL and TESTING-AND-BENCHMARKS.

## Evidence from M0-C (proposed amendments, pending maintainer acceptance)

- A delivery ledger of `(memory id, revision)` per session with context epochs suppresses duplicates; compaction completed, resume and clear start a new epoch (ADR-0015).
- No client documents delivery confirmation: receipts may record `attempted` and `handed_to_client`, never `confirmed`, for Claude Code, Codex and Antigravity.
- Mandatory context larger than the budget is an error, not a silent drop. `local_only` records are withheld from external destinations by default.
- Injected text must be rendered as untrusted data with neutralised delimiters; this is a mitigation, not a guarantee.

## Implemented behaviour (M3, compiler `dacc-1`)

Authoritative detail: [ADR-0026](adr/0026-context-compiler-receipts-and-delta.md) and [ADR-0025](adr/0025-sharing-firewall-and-destination-binding.md).

| Profile | Default estimated tokens | Candidates besides pinned records |
|---|---|---|
| `bootstrap` | 800 | none |
| `preferences` | 500 | preferences |
| `project` | 1200 | decisions and verified results |
| `task` (default) | 1500 | full-text matches of the query (top 30) |
| `detailed` | 4000 | full-text matches (top 60); optional labelled history |

Candidates plus their supports are read in one snapshot (at most 400 records). Output is hard-limited to `max_bytes` (default 16 KiB, maximum 64 KiB). Order: pinned, user decisions, decisions/verified results, evidenced, ordinary; then relevance; then id. Exclusion reasons: `archived`, the validity state, `required_support_unavailable`, `duplicate`, `budget`. Records the destination may not see are never listed.

Limits: full-text and per-kind candidate queries are not project-filtered before their cut-off, so records of other projects can crowd out candidates (they are never returned); history is not searched by full text for archived records; no tokenizer, vector or graph retrieval; no quality evaluation.

## Dependency warnings (`dacc-3`)

An entry whose dependents await review is followed by a `REVIEW` line with their ids and relations, never their text. See [ADR-0034](adr/0034-dependency-review-status-in-retrieval.md).
