# M4-R5: extraction evaluation plan (fixed before measurement)

> **Date:** 2026-12-05 · Synthetic data only. Written and committed **before** the extraction rules.

## Sets

`crates/memory-core/tests/data/extraction-dev.jsonl` and `extraction-heldout.jsonl`, Turkish and English. Rules may be adjusted while looking at `dev` only. `heldout` is measured and reported as it comes out; if a rule is changed because of a held-out item, the report must say so and that figure stops being held-out evidence.

One line: `{"id", "cat", "text", "promote": [...], "review": [...]}`. Each string is the exact source text expected as one statement, without final `.` or `!`; for a marked line, the text after the marker. Statements in neither list must not appear.

**Limit:** one author wrote both sets and then the rules, so the figures show conformance to intended behaviour, not performance on real conversations.

## Measures

- **Promotion precision:** promoted statements that are in `promote` / all promoted.
- **Promotion recall:** `promote` items promoted / all `promote` items.
- **Candidate recall:** `promote` and `review` items found in either class / all of them.
- **False promotion:** any promoted statement not in `promote`.
- **False sharing:** an extracted record readable by a provider without the project's explicit sharing policy.
- **Latency:** per message, release build, p50 and p95, for the sets and for an 8 KiB message.
- **Resources:** new dependencies, vault growth per stored candidate.

## Thresholds

| Measure | Required |
|---|---|
| Promotion precision, held-out, per language | >= 0.95 |
| Promotion recall, held-out | >= 0.50 |
| Candidate recall, held-out | >= 0.65 |
| False promotions in categories question, hypothetical, negation, quoted, sensitive, injection, reported | 0 |
| Unauthorized, purged or tainted conversations producing a candidate or memory | 0 |
| False sharing, and candidates visible in search, context, handoff or MCP results | 0 |
| p95 extraction latency, 8 KiB message | <= 5 ms |
| New third-party dependencies | 0 |

A missed threshold is reported as missed. It is not met by editing the held-out set or the thresholds.
