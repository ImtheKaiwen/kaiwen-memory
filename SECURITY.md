# Security policy

## Status

**Experimental. Not production-ready.** No release or package has been published. Do not store sensitive, personal or company data in it.

## Supported versions

| Version | Security fixes |
|---|---|
| Released versions | none exist |
| `main` | best effort, no guarantee |
| Feature branches and open pull requests | unsupported |

## Reporting a vulnerability

Do not put exploit details, memory content, tokens or personal information in a public issue, pull request or discussion.

Use GitHub private vulnerability reporting: "Report a vulnerability" under the repository's Security tab (<https://github.com/kaiwen-technologies/kaiwen-memory/security/advisories/new>), enabled since 2026-12-15. If that is unavailable to you, open an issue that says only that you need a private channel, with no details.

Include in the private report: commit, operating system, client and version, steps using synthetic data, observed and expected behaviour, impact. Do not access other people's data or test systems you do not own.

There is no response-time commitment and no bounty.

## Known limitations

- Conversation authorization is enforced by the local adapter, using files of the same operating-system user. A process or agent with shell access as that user can change them. It is not a sandbox.
- Sensitive text can reach a conversation indirectly (connectors, web pages, shell commands, pasting). Capture is reduced for recognised sources only; nothing detects or redacts sensitive text reliably.
- Session purge removes only the session's own events and checkpoints. Derived memories and their history are removed only by owner redaction of records the owner names ([ADR-0033](docs/adr/0033-owner-redaction-of-immutable-history.md), accepted as architecture, not production). Workspace, project, principal and client names cannot be redacted. A backup restored without the purge ledger brings the text back. Client transcripts and copies outside the vault are not touched. Nothing here is forensic erasure.
- The vault is not encrypted at rest.
- No independent security or privacy review has been done. It is required, together with stronger security boundaries, before any production release ([roadmap](ROADMAP.md#deferred-requirements-from-m4)).

See [security and privacy design](docs/SECURITY-AND-PRIVACY.md).
