# Security reporting and support policy

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

**Pre-release:** no supported production version exists. The project should not be trusted with sensitive data before the relevant security gates are met.

## Reporting a vulnerability

Once the public repository exists, use its private vulnerability reporting facility if enabled. The maintainer must configure a private contact before release. Do not open a public issue containing exploit details, private memory, tokens or personal information. If no private channel exists yet, request one without disclosing the vulnerability.

Include affected version/commit, OS/client, reproducible steps using synthetic data, observed versus expected behavior, impact and any mitigation. Do not access other users’ data or run destructive tests against systems you do not own.

## Security priorities

Critical: cross-workspace leakage, arbitrary command execution, auth bypass, unsafe import, silent data loss, or secrets exfiltration. High: corrupt history, stale information presented as verified after invalidation, destructive config changes, and unbounded resource consumption. Exact triage is case-dependent.

## Release policy

Before beta, enable a private report route, security scanning and documented supported versions. Publish fixes and advisories without leaking affected user data. Do not promise a response SLA before a maintainer has agreed to one. For detailed threats and controls see [SECURITY-AND-PRIVACY](docs/SECURITY-AND-PRIVACY.md).
