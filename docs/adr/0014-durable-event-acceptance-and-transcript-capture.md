# ADR-0014: Durable event acceptance and incremental transcript capture

> **Status:** Accepted (contract level) (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted (contract level). Accepted at contract and synthetic-fixture level (maintainer, M0-C). The production durable event inbox is M3; per-client transcript parsers and runtime capture are M4 gates.

## Context

Capture must be automatic and never lose accepted data, and must not be confused with committing structured memory (ADR-0008).

## Requirements

R-05, R-11, R-15 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-C report](../reports/M0-C-INTEGRATION-VALIDATION-REPORT.md).

## Alternatives considered

- Offsets and records in one SQLite transaction (proposed).
- Offsets in a separate file (loses or duplicates on a crash).
- Re-scan whole files each time.
- Hooks only, no transcripts (misses assistant text on Antigravity).

## Proposed decision

Ingest only complete newline-terminated records in bounded windows; store events, quarantined rejections and the new offset in one transaction (`synchronous=FULL`), so the offset advances only after durable acceptance. Event ids derive from (source, byte offset, line hash) for idempotent re-reads; detect truncation (size < offset) and replacement (head fingerprint); quarantine malformed, oversize and invalid-UTF-8 records durably; enforce a path policy (no traversal, denied names, allowed roots); redact secrets before storage; key everything by (workspace, principal). Durable acceptance is distinct from a memory commit and from semantic extraction.

## Advantages and disadvantages

+ Crash before commit loses nothing and moves no offset; crash after commit duplicates nothing; bounded memory.
- Real client transcript formats are unstable and unverified: parsers must be version-gated; symlink handling untested; the durability boundary is the chunk, not the record.

## Security implications

Transcripts may contain secrets: redaction is pattern-based and imperfect; denied-path policy reduces but does not remove risk; same-OS-user processes can read the same files.

## Performance implications

One fsync per chunk; no throughput measured in M0-C.

## Verification criteria

tests/transcript_capture.rs (16 tests), including fault injection before and after COMMIT.

## Reversal conditions

Reconsider if per-record durability is required, or if a client offers a stable event stream that replaces transcript reading.
