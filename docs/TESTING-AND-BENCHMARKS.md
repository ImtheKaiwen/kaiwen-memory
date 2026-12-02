# Testing, benchmarks and acceptance gates

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Test layers

Unit: validation, revision checks, rank fusion, graph cycle handling, token budget, evidence state transitions. Integration: migrations, transaction atomicity, API/MCP parity, config installer and backup restore. Property/fuzz: idempotency, merge invariants, parser/path bounds, graph traversal, repeated operations. Fault injection: crash before/after ack, disk full, stale indexes, queue saturation, process restart. End-to-end: actual supported clients, project switch, resume, compaction, cross-agent handoff, manual correction. Security: scope, privacy, erasure and malicious fixtures.

## Proposed initial SLOs (not measured)

Fixture: local SSD, declared OS/CPU/RAM, release build, 100k structured memories (median ~1 KiB text; record distribution), 200k edges proposed, 32 concurrent clients, 90/10 read/write workload. Publish exact generator seed, cold/warm runs and request sizes. Record p50/p95/p99, throughput, RSS, disk and WAL size. Adjust targets transparently after M0 evidence.

| Metric | Initial target / scope |
|---|---|
| Exact read p95 | <10 ms local daemon |
| FTS query p95 | <50 ms, top 20 scoped results |
| Committed single write p95 | <25 ms under declared baseline load |
| Durable hook intake p95 | <100 ms, bounded event, excludes client overhead separately reported |
| Context compilation p95 | <=150 ms, no embedding inference |
| Internal cache hit p95 | <1 ms, separately measured |
| Idle daemon RSS | <=50 MB, model/UI excluded |
| Lost committed updates / scope leaks | 0 in all defined tests |
| Handoff | 20/20 synthetic scenarios |
| Current decision retrieval | >=95% on frozen labeled suite |
| Backup/export roundtrip | all non-erased logical records and relationships preserved |
| Install | <5 min on supported fixture; no extra mandatory API cost |

Run scales 10k, 100k, 1m, 10m where feasible; 1/8/32/128 clients; 90/10, 50/50, 10/90 loads. Mark unrun sizes, not passes. Separate embedding computation from index search, warm/cold cache, DB-only vs end-to-end. Test performance under concurrent invalidation and historical query load; avoid noisy CI hard latency gates until calibrated.

## Retrieval research

Use frozen Turkish/English fixtures with ground-truth relevant/current/obsolete IDs and evidence. Compare A: FTS+metadata, B: vector only, C: hybrid, D: graph expansion, E: dependency-aware context compilation with matched inputs and budgets. Report Recall@K, MRR/nDCG, stale inclusion rate, dependency coverage, abstention, token count, latency and memory. Keep extraction model, answer model and corpus fixed when comparing retrieval; report answer correctness separately. Public LongMemEval/LoCoMo are candidates subject to dataset license and split verification. No private transcripts in published fixtures.

## Memory assertions (planned format)

```yaml
id: current_codec
scope: synthetic-speech
query: Which codec is current?
expect:
  includes: [mem-mimi]
  excludes_current: [mem-custom-codec]
  require_evidence: true
  max_tokens: 500
```

Test deterministic repeatability given same snapshot/policy, stale exclusion and dependency semantics. Timing assertions are benchmark gates rather than flaky unit tests. Compare real user workflows with/without memory across matched tasks; log repeated explanations, token cost, incorrect decisions and task completion time. No superiority claims before evidence.

## Reports

Store actual outputs under `docs/reports/` and benchmark metadata/artifacts with commit, command, environment, sample count, metrics, failures and limitations. No placeholder success reports. Critical correctness/security failure blocks release irrespective of speed.
