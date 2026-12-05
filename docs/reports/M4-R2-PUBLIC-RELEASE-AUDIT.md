# M4-R2: public release audit

- Date: 2026-12-04
- Status: history sanitized locally before the first public push. M4 stays open (NO_GO).

## Found in the first audit

Personal e-mail in commit metadata, machine-specific paths and configuration details, and account names in the incident reports. No private key, real access token, transcript, database of real data or captured account content was found.

## Sanitization (history rewrite approved by the maintainer)

Commit e-mail replaced with the GitHub noreply address; local paths replaced with portable examples; synchronised-folder location, unrelated hook name, process ids and connected-service names generalized. Commit order, ancestry, messages' meaning and dates are kept, so commit ids differ from earlier local ones. Technical findings of the privacy incident, root causes, remediation, test results and open defects are unchanged. Incident severity is unchanged: a test captured results of external account connectors, and real account data had to be assumed.

## Synthetic items that look sensitive

Two test-vault databases and owner tokens under `crates/memory-storage/tests/fixtures/` (invented records; each token opens only its fixture) and made-up `sk-` strings in redaction tests.

## CI

`ci.yml` runs on pull requests and pushes to `main`, on standard hosted runners (free for public repositories).
