# Contributing

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

The project is licensed under [Apache-2.0](LICENSE). Unless you state otherwise, a contribution you submit is under the same terms (section 5 of the licence). No separate contributor agreement or sign-off policy has been decided. The project is experimental and unreleased.

## Workflow

Open an issue describing the user problem, expected behavior, requirements and acceptance tests. Discuss significant design changes before implementation. Keep PRs narrow; do not combine schema changes, large refactors and new integrations without justification. Use synthetic fixtures and redact logs. Read [AGENTS](AGENTS.md) and [DEVELOPMENT](docs/DEVELOPMENT.md).

## PR checklist

- [ ] Requirement IDs and milestone are identified.
- [ ] Canonical contracts and docs are updated if behavior changed.
- [ ] Positive, negative and failure tests cover the change.
- [ ] Concurrency, privacy, migration and compatibility implications are addressed.
- [ ] Commands and actual results are recorded; unrun checks disclosed.
- [ ] No private memory, API credentials, copied unlicensed code, or generated binaries are committed.
- [ ] Breaking changes and rollback/restore instructions are documented.

## Dependency and upstream policy

Prefer mature maintained components; evaluate license, MSRV, platform builds, maintenance and supply chain. Do not copy upstream code until its license and notices are checked. An idea or a research reference is not a license grant. Pin reproducible dependencies and keep generated clients derived from the canonical contract.

## Review and conduct

Review for correctness and user control first, speed second, feature breadth last. Treat accessibility and portability as product requirements. Be respectful, factual, and disclose conflicts of interest. Security reports follow [SECURITY](SECURITY.md), not public issues containing sensitive details.
