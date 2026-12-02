# ADR-0016: Single-source skills with generated client packaging

> **Status:** Accepted (contract level) (M0-D architecture baseline, 2026-12-03) · See [M0-D baseline](../reports/M0-D-ARCHITECTURE-BASELINE.md)

## Status

Accepted (contract level). Accepted (maintainer, M0-C): one canonical `skills/` source, generated client layouts, drift detection. Client discovery at runtime is unverified (M4).

## Context

Claude Code, Codex and Antigravity each discover skills from different paths; copies that drift independently are a maintenance and safety risk.

## Requirements

R-14, R-19 (see [REQUIREMENTS](../REQUIREMENTS.md)); evidence in the [M0-C report](../reports/M0-C-INTEGRATION-VALIDATION-REPORT.md).

## Alternatives considered

- One canonical `skills/` directory; client layouts generated, never committed (proposed).
- Hand-maintained copies per client.
- Symlinks (privilege problems on Windows).

## Proposed decision

Keep `skills/<name>/SKILL.md` (Agent Skills specification) as the only source. Generate `.claude/skills/` (and a Claude plugin layout), `.agents/skills/` (documented by both Codex and Antigravity) and `~/.gemini/config/skills/` with recorded digests; detect drift (modified, missing, extra files, changed source); regeneration converges; never publish to a marketplace or install without approval.

## Advantages and disadvantages

+ One source, one generated tree serves two clients, drift is machine-checkable.
- Codex and Antigravity plugin manifest schemas and Codex user-scope paths are unverified; runtime discovery was not observed.

## Security implications

Skill text is instruction content for the model: review it like code; skills must not embed secrets; generated trees are build outputs.

## Performance implications

Negligible.

## Verification criteria

tests/install_skills.rs: specification validation, generation, drift detection, single-source test.

## Reversal conditions

Reconsider if a client requires a different skill format or a plugin manifest that cannot be generated from the canonical files.
