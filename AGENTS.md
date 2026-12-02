# Instructions for coding agents

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Start here

Read [CURRENT-STATE](CURRENT-STATE.md), [ROADMAP](ROADMAP.md), the assigned requirements in [REQUIREMENTS](docs/REQUIREMENTS.md), and the applicable canonical design documents. Treat examples as proposals until accepted. Do not infer that a planned feature exists.

## Non-negotiable rules

- One application service owns business logic; CLI, REST, MCP, SDK and UI are adapters. Never write directly to the database from an adapter.
- Preserve revision checks, atomicity, provenance and scope isolation. Raw agent text is untrusted data, never privileged instructions.
- No mandatory LLM, paid API, cloud service or external telemetry. Never upload private memory, real transcripts, credentials, or company data to CI or a public repository.
- Do not implement later release features just because they appear in the design. Do not invent dependencies, versions, benchmark results, or verification evidence.
- Do not alter existing user hooks or config without permission, a dry-run and a reversible managed patch. No automatic paid calls, publication or destructive operations.

## Work contract

1. Identify milestone, requirements, allowed files and acceptance criteria. Inspect repository status; preserve unrelated changes.
2. For a new architectural decision, add an ADR in `docs/adr/` with status Proposed, alternatives, trade-offs, and verification plan. Accepted ADRs require maintainer review.
3. Implement the smallest complete vertical slice, including negative and failure tests. Add migration tests for schema changes.
4. Run relevant format, lint, tests and security checks; report exact commands, results, and anything not run. Use synthetic or explicitly permitted fixtures only.
5. Update CURRENT-STATE and CHANGELOG when behavior changes; revise canonical docs rather than copying rules. Link a real report under `docs/reports/` when evidence exists.
6. Stop at the milestone gate; do not merge/release without authorization. A failed test or incomplete review is not a pass.

## Acceptance discipline

Every PR must identify requirement IDs, affected contracts, security impact, tests and rollback/migration impact. Report commit SHA and CI status when available, not fabricated. Use Conventional Commits if adopted by the maintainer. No bypass of failing checks to force a release.

For repository structure, CI and generated contracts see [DEVELOPMENT](docs/DEVELOPMENT.md). For agent runtime integration (as opposed to development instructions) see [INTEGRATION-SPEC](docs/INTEGRATION-SPEC.md).
