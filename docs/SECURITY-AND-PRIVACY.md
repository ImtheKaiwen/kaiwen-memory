# Threat model, security and privacy

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Assets and trust boundaries

Private transcripts, preferences, employer code, evidence, graph, history, credentials, derived indices, context packs and backups are sensitive. Actors: owner, authorized local client, compromised agent, malicious document, unrelated local process and remote web origin. Local-first does not mean local-only once an external model receives context. A privileged OS user can bypass application controls; this is not a sandbox against an administrator.

| Threat | Required mitigation |
|---|---|
| Cross-workspace or cross-agent leak | least privilege; scope filter on read/write, graph expansion, cache and receipts |
| Local endpoint abuse / browser attack | loopback only, random scoped tokens, OS file ACL, strict Origin/Host/CORS and CSRF protections for browser UI; no public bind |
| Prompt injection / memory poisoning | data not instructions; source trust and explicit promotion rules; never execute stored text |
| False verification | typed evidence and verifier authority; agent assertion remains unverified |
| Credential capture | deny known secret fields, configurable redaction, tool bodies off by default, user review; filtering is not perfect |
| Malicious import / path traversal | bounded parser, path allowlist, reject symlinks/traversal, size/hash checks; no imported code execution |
| Stale writes / destructive edits | optimistic revisions, protected records, authorized revert/erase |
| Denial of service | bounded queues, payloads, graph traversal, cache, workers, deadlines and retry budgets |
| Supply chain | pinned dependencies, checksums, SBOM, audit, release provenance, no unreviewed install scripts |
| Unsafe Git export | opt-in separate destination, preview, explicit consent; never auto-push or commit private data |

## Authorization and data classification

Scopes: workspace, project, session and agent; explicit shared scope grants. Default deny. Operations: read, append_event, propose, edit, verify, manage_links, export, merge, erase, admin. Protected user decisions require owner-authorized override. A local daemon token is not a universal grant. Use revocable per-client credentials stored with OS permissions; rotate/revoke, invalidate caches and recheck queued writes. No privilege inferred from client-supplied names.

Classify records as local-only, trusted-agents, or shareable within granted scope. Local-only is never delivered to a cloud-backed or unverified destination by default. Connected local agent identity alone does not prove local inference; destination capability must be declared and checked conservatively. Show user what may leave the machine. No external telemetry by default. Logs contain metadata, not payloads or tokens.

## Retention and erase

Capture is opt-in per workspace/client; raw retention 30 days proposed and configurable. Archive hides active information but preserves authorized history. Permanent erase is explicit, previewed and privileged: remove content from current/historical revisions, events where applicable, evidence, blobs, derived summaries, FTS/vector caches, receipts and queued jobs. Apply dependency review; preserve only minimal non-content audit/tombstones where appropriate. Prevent replay/restore resurrection using erasure ledger and restore policy; do not claim complete erasure of external agent transcripts or exported copies. Check backup inventory and instruct owner to delete/rotate affected external backups. SQLite page/WAL and SSD remanence mean logical erase is not guaranteed forensic erasure; use encryption/storage policy for stronger needs. Time travel/replay may be incomplete after erase and must report that.

## Verification and disclosure

Tests cover access denial, graph scope traversal, permission changes, cache leakage, malicious input, secret fixtures, import paths, log redaction, erase and restoration. No external red team or audit has been completed. At-rest full disk encryption is recommended; application encryption is an evaluated later capability, not a current guarantee. Follow root SECURITY for reporting.

## Evidence from M0-C (proposed amendments, pending maintainer acceptance)

- **Same-user limit:** the clients, their hooks, the Kaiwen daemon and a compromised agent run as the same OS user and can read the same files; per-client credential files do not separate them. Kaiwen is not a sandbox against same-user code.
- **Providers see delivered memory:** local storage does not prevent an external AI provider from receiving whatever is injected into its client. `local_only` data is withheld from external destinations by default and needs an explicit sharing policy; users must be shown what leaves the machine.
- Transcript ingestion applies a path policy, redaction before storage and durable quarantine; redaction is pattern-based and imperfect. Open: hook-to-daemon authentication, symlink handling, per-client transcript formats.
