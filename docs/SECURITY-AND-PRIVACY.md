# Threat model, security and privacy

> **Status:** M2 implemented on `feat/m2-version-dependency` (READY_FOR_REVIEW) · **Date:** 2026-12-03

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

## Implemented controls (M1 remediation and M2, 2026-12-03)

- **Same-OS-user limit unchanged.** A process running as your user can read the token file and the database whatever the ACL says. Credential ACLs (Windows `icacls`: current user only, inheritance removed; Unix 0700/0600), verified by `doctor`, protect against other OS accounts and accidental sharing, **not** against same-user code. ADR-0022.
- **Transport** (ADR-0020): loopback only; real socket deadlines for headers and body; hard header/body/connection limits; `Transfer-Encoding`/`Expect`/`Upgrade`/duplicate `Content-Length` rejected; `Origin` and foreign `Host` refused; no CORS; failed-authentication throttle (tarpit + 429, valid tokens never blocked). Not fuzzed or externally reviewed.
- **Graceful stop**: stop (API, handle, Ctrl+C) finishes in-flight requests and drains queued writes; an acknowledged mutation is already durable (`synchronous=FULL`, acknowledgement after COMMIT); tested with in-flight writes and a restart.
- **Tokens**: rotation (old token dead at once), revocation, offline owner reset, atomic token-file replacement, never in arguments, logs or normal output.
- **Migrations**: verified pre-migration backup, all-or-nothing upgrade, checksum immutability.
- **Evidence and trust (M2)**: only a user principal with the verify grant can verify, approve or reject evidence; agents can supply references (state `asserted`) but never verify, approve, reject, record `user_decision` evidence, set `tool_verified` (derived only) or alter decisions, preferences, verified results or confirmed memories — including through relations and revert. An attached URL, Git SHA or hash proves nothing by itself; an `integrity_checked` state proves only that supplied bytes hash to the stated digest; the service never fetches URLs or runs tools. Evidence, relations, marks and commits are workspace-scoped and follow the same non-enumerating access rules as memories.
- **Human control**: user decisions are flagged `needs_review`, never silently replaced; revalidation and confirmation are explicit user actions.

Policy (ADR-0023): token expiry and per-principal quotas are mandatory pre-release items; pre-migration backups are never deleted automatically (pruning only by an explicit owner command); the custom HTTP transport requires fuzzing, an independent review and Windows/Linux/macOS CI before release.

Open: per-principal rate limits, token expiry, OS keychain/DPAPI, encrypted backups, fuzzing of the HTTP parser, redaction and the event inbox (M3), external security review (M7).

## Implemented controls and limits (M3, 2026-12-03)

Controls: one disclosure gate applies the sharing policy to every operation, so an agent principal needs an owner-set binding to read anything ([ADR-0027](adr/0027-central-disclosure-gate-and-operational-quotas.md)); identity from authentication only (unknown request fields are refused); agent input is always unverified; sharing firewall with server-side destination binding that fails closed ([ADR-0025](adr/0025-sharing-firewall-and-destination-binding.md)); receipts and replay re-check the current policy; stored context is delimited as untrusted data with delimiter neutralisation; pattern-based secret redaction of event payloads, checkpoint text and rendered context; capture limited to configured directories, user principals, regular files, with traversal, link and sensitive-name refusal; bounded payloads, batches and inbox.

Known limits, none of which may be presented as solved:
- Commit sequence numbers reveal that other activity exists; workspace and project names are visible to granted principals; evidence of a visible record is part of it.
- The destination binding is an attestation; the daemon cannot verify where text goes.
- Redaction catches known patterns only; delimiting does not prevent prompt injection.
- Memory content written through M1/M2 operations is not redacted at rest.
- Hard links inside an authorized root cannot be detected; capture is not race-free against a hostile process of the same OS user.
- Sessions, checkpoints and receipts have quotas but no retention command; the policy ledger has neither.
- The stored query digest of a short query can be guessed by someone who can read the database.
- The same-OS-user limit and all M2 pre-release requirements ([ADR-0023](adr/0023-m2-closure-conditions-and-credential-backup-policy.md): fuzzing, independent review, cross-platform CI, token expiry, per-principal limits, no automatic deletion of recovery backups) still apply.

## Implemented controls and limits (M4, 2026-12-03)

Controls: per-client agent principal (read and write only), owner-set sharing binding, expiring token in a restricted file, per-agent rate limit, loopback-only address check and daemon-ownership check before the token is sent, redaction before submit and spool, no tokens in arguments or client configuration, no client trust setting written, directory containment by canonical path.

Limits: **a coding agent with shell access runs as the same OS user and can read the owner token or the database; the sharing policy protects the authorized APIs only.** The spool and session state are redacted but unencrypted files. Pattern redaction is incomplete. Hooks capture prompts, replies and tool input and output from connected directories by default. Fuzzing, independent review and cross-platform CI are still outstanding.

### Consolidation and transcript capture (M4)

Extraction of marked statements is off by default and opt-in per project; its candidates are unverified and `local_only` until the owner shares them ([ADR-0029](adr/0029-consolidation-checkpoints-transcripts.md)). A model can still record pasted material itself despite instructions, under the client's default label. Transcript reading is experimental, off unless the owner authorizes a directory, opens only the hook-named file inside the client's transcript root, and never takes reasoning. Any agent principal can label an event as coming from a hook; this adds no authority beyond what it can already write.

Conversation binding ([ADR-0030](adr/0030-session-binding-and-checkpoint-freshness.md)) rests on short-lived claim files of the same OS user; it separates honest concurrent conversations, not hostile code. An origin link is recorded by the service, names an identifier only and proves nothing. Handoff receipts hold identifiers and hashes, never text.

## Implemented controls and limits (M4-R2, 2026-12-04)

Per-session capture authorization, metadata-only tool events by default, call-id binding, owner session purge ([ADR-0031](adr/0031-capture-authorization-and-session-purge.md), Proposed). Three different things: **logical deletion** (archive; content stays in history), **application purge** (event payloads and checkpoint text of one session destroyed and the log truncated; memories, digests, receipts and earlier backups remain) and **forensic erasure** (not provided). Authorization is adapter-enforced and does not protect against a process of the same OS user.
