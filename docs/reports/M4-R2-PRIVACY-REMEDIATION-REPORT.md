# M4-R2: privacy, session integrity and remediation

- Date: 2026-12-04
- Status: **M4 stays open (NO_GO).** Fixes are verified offline only. No model turn was run.
- Branch: `feat/m4-agent-integrations`, base `fca2f94`.

## 1. Incident and containment

A Codex Desktop background task in the retest directory (`C:\kaiwen-test\km-live2`) was captured: session `ses_d0744550…`, 9 events, of which 7 tool results; 5 of those are external account connector calls (email and source hosting) (3 non-empty). Real account data must be assumed. All `local_only`.

Done: both integrations of that environment disconnected (hooks, MCP, skills and agent tokens removed) and its daemon stopped. The vault is untouched and not yet deleted.

Search for the connector values (held in memory, never printed): found only in `C:\kaiwen-test\km-live2\vault\vault.db-wal`. No match in the other files of that environment (including preserved copies and the daemon log), the first run's environment (one lock file unreadable), the repository worktree (build output and `.git` objects skipped), git history, the test scratch files or the assistant's session log. Client-native history was not scanned.

Not contained: the first run's environment (`C:\kaiwen-test\km-live`) still has trusted hooks and a running daemon, with the old code. No connector event was found in its vault. Disconnecting it changes preserved evidence and needs approval.

## 2. Sanitized evidence kept

Test outcomes, counts, identifiers, runtime versions and findings: [targeted report](M4-TARGETED-ACCEPTANCE-REPORT.md). Locally, `km-live2\preserved` holds the daemon log, memory and checkpoint exports, event metadata without payloads, receipts, notes and hashes.

## 3. Deletion inventory (awaiting approval; nothing deleted)

| Path | Why |
|---|---|
| `C:\kaiwen-test\km-live2\vault\` (whole folder: `vault.db`, `-wal`, `-shm`, config, test owner token, integration backups and session files, one claim file, logs) | holds the data (in the WAL); the database files are one unit |
| `C:\kaiwen-test\km-live2\preserved\transcripts\` (4 Claude test transcripts, 1 Codex rollout copy) | no match found, but not needed as sanitized evidence and may hold client system text |

Kept: the rest of `preserved\`, client-native history, real accounts and credentials, `C:\kaiwen-test\km-live`. Spool and vault backups are empty. This is ordinary file deletion, **not forensic erasure**: SSD blocks, shadow copies, cloud or antivirus copies may remain.

## 4. Root causes

1. Capture was gated by directory trust alone, so any process of a client in that directory was captured.
2. Raw tool input and output were stored by default, connectors included.
3. A call was tied to a session by argument digest when ids did not match, so a leftover claim could be inherited.
4. No erase operation existed.
5. An owner revision kept the agent's source with nothing showing who revised it.
6. Retrieval miss: **candidate retrieval**. Matching is by exact token; `kuyruk`/`kuyruğu`, `kapasitesi`/`Kapasite` and `Lantern'da` (searched as the phrase "lantern da") share no token, so the record was never a candidate. Ranking, budget and deduplication were not involved.

## 5. Implemented fixes

See [ADR-0031](../adr/0031-capture-authorization-and-session-purge.md). `consent list|allow|revoke`; the gate covers hooks, transcripts (nothing from before authorization), spool (rechecked, destroyed after revocation), MCP writes, and therefore inbox, extraction and checkpoints. Metadata-only tool events. Call-id binding; every MCP result reports `binding`; field names of `_meta` are recorded for diagnosis. `session purge <id> [--dry-run]`. `revision_author_kind` in get and history, "revised_by_" in context and handoff text.

Found while testing and fixed: on Windows several server processes could consume the same claim, because concurrent deletes all succeed.

**Retrieval was not changed**: the cause is reported first. Proposed next: drop the suffix after an apostrophe in query terms, then evaluate prefix matching against the Turkish risks in ADR-0010.

## 6. Test results (local, Windows)

`fmt --check`, `clippy -D warnings`, workspace tests (**308 passed, 0 failed, 3 ignored**, twice), spike tests, `rustdoc -D warnings`, doc links, OpenAPI check and `cargo audit --no-fetch` passed. In one earlier run of the same gate block the workspace test step printed no result and the doc step failed; the output was discarded, both passed in two reruns with logs, and the cause is unknown.

## 7. Remaining limitations

- Same OS user: an agent with shell access can write consent or claim files, run `consent allow`, or read the vault. Not a sandbox.
- Authorization is enforced by the adapter. The HTTP API accepts events from a holder of the agent token.
- Subagent detection relies on an `agent_id` field not verified in a live client. Session types are not classified.
- Whether Codex sends a call id in MCP `_meta` is **unknown**. If not, all its MCP writes are refused.
- An allowed conversation's own text, including a reply quoting connector data, is captured.
- Purge keeps memories, checkpoint rows, receipts and event digests. A memory's text can be revised or archived, but earlier revisions remain. Earlier backups and pre-migration backups keep the data. Purge does not revoke consent: also run `consent revoke`.
- Receipts store references only, so revision attribution is read from the referenced revision. Recall results carry no attribution field of their own.
- Unexplained, not reproduced in 25 repeated end-to-end runs: one spool-count failure and one `memory_core ... rlib format` build error; also the failed gate run in section 6. Unproven hypotheses: the failing assertion counts the `refused/` folder as an entry; concurrent cargo processes shared the target directory.
- Model behaviour (saying "unverified", avoiding non-current search) is instructed, not guaranteed.
- Linux, macOS, remote CI, compaction and crash: not tested.

## 8. Required live acceptance (needs approval; not run)

New disposable directory and vault, new migration, client profiles **without any account connector** (confirm in the client before the first turn), synthetic data, one Claude Code and one Codex conversation.

1. Before `consent allow`: no event, no file containing the prompt marker; the allow message is visible (or `consent list` shows the session).
2. After allow: prompt and reply captured; a shell result is metadata only.
3. A memory create and update report `binding: conversation` in each client. For Codex, record the `_meta` field names from `binding-diagnostics.json`.
4. A second conversation in the same directory, not allowed, and any background task, leave nothing.
5. `consent revoke`, then `session purge`: marker absent from the database files.
6. Owner revision shows as revised by the user and stays unverified.
