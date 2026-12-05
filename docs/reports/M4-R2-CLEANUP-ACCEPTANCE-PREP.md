# M4-R2: incident cleanup and acceptance preparation

- Date: 2026-12-04
- Status: **M4 stays open (NO_GO).** No live client or model turn was started.
- Code: `86744c6`, `feat/m4-agent-integrations`. No production code changed in this step.

## 1. Cleanup verification

| Check | Result |
|---|---|
| `km-live2` daemon before deletion | stopped; every file in both targets could be opened exclusively |
| Targets | resolve to the approved paths; no junction, link or reparse point on the path or inside |
| `C:\kaiwen-test\km-live2\vault\` | deleted; does not exist |
| `C:\kaiwen-test\km-live2\preserved\transcripts\` | deleted; does not exist |
| Kept | `preserved\` exports (no event payloads), daemon log, notes, hashes; `evidence\` |
| `C:\kaiwen-test\km-live` | both integrations disconnected, agent credentials revoked, daemon stopped |
| Unchanged | `~/.codex/config.toml`, `~/.claude.json`, `~/.claude/settings.json` (hash equal before and after) |
| Preserved original | vault database files kept; backup copy hash unchanged (`dfd1535c…`); integration profiles, session files and project configuration copied to `preserved\pre-disconnect-2026-12-04` before disconnecting |

This was ordinary file deletion, **not forensic secure erasure**. The captured data was not opened, exported or copied.

Left in place: an `enabledMcpjsonServers` entry in `km-live\project\.claude\settings.local.json` (a client approval; no server is defined any more); the folder-trust and hook-trust entries for both test folders in the global client files; two `km-live2` `mcp-serve` processes belonging to client windows still open. They hold no database; close those windows.

## 2. Call IDs

| Client | Hook side | MCP request side | Verified live |
|---|---|---|---|
| Claude Code 2.1.81 | `PreToolUse.tool_use_id` | installed binary sets `_meta["claudecode/toolUseId"]` from the tool call id (static string inspection) | **No** |
| Codex | a claim from the retest carried an `exec-…` id, so the hook supplies one | public `main` source puts `_meta.callId` (also `threadId`, `sessionId`) on tool calls; the same source passes `call_id` to PreToolUse (second point summarised, not quoted) | **No** |

The Codex source read is not the installed 0.171 alpha, and it is not shown that the two ids are equal, notably for calls made from code-mode `exec`. The binding code accepts an exact match anywhere in `_meta` and needs no change if they are equal. No argument- or timing-based fallback was added back. If the ids differ, writes are refused.

## 3. Consent usability

Today every new conversation needs: the client shows a message, the user runs `consent allow <client> <code>` in a terminal, then continues. The first prompt of that conversation is not captured, no start handoff is injected, and a resumed conversation keeps its consent. Whether Codex Desktop and Claude Code display the `systemMessage` is unverified; `consent list` is the fallback.

| Option | Assessment |
|---|---|
| Keep per-conversation consent (recommended for acceptance) | safest; high friction |
| Allow the next conversation within a short window | a background task can take the window: rejected |
| Auto-allow sessions that send a user prompt | guesses session type: rejected |
| Short command without client and directory, or a UI prompt | lowers friction without weakening; later work |
| Inject read-only context before consent | restores the start handoff but sends memory to unknown sessions: needs your decision, not recommended |

An agent with shell access can run `consent allow` itself. The skill forbids it; nothing enforces it.

## 4. Purge lifecycle gaps

| Surface | Today | Proposed |
|---|---|---|
| Event payloads, checkpoint text of the session | destroyed, log truncated | keep |
| Derived memories | only listed, and only those citing the session's events; a memory written without evidence is missed | owner "redact memory" covering all revisions, found by evidence and origin session |
| Revision history | immutable; text remains | same redaction: blank title and content in every revision, keep identities; needs a migration and its own ADR |
| Search index, tags, dependants | untouched | rebuild the index row; mark dependants `needs_review` |
| Checkpoints of other sessions naming that content | untouched | list them |
| Spool | consent revocation destroys entries | have purge revoke consent itself |
| Transcript re-ingestion | the purged session refuses events; allowing the same client conversation again maps to the same session state | record purged client conversations and refuse `allow` for them; test it |
| Vault and pre-migration backups | untouched | list backups older than the purge; deleting them is the owner's action |
| Logs, session state files | hold hashes and ids, no content | keep |

Until these are built, deleting a contaminated vault is the only complete application-level removal.

## 5. Turkish retrieval

Cause (reproduced earlier): the prompt and record A share no exact token (`kuyruk`/`kuyruğu`, `kapasitesi`/`Kapasite`, `Lantern'da`).

`python scripts/eval_turkish_retrieval.py`, candidate retrieval only (top 30):

| Set | Strategy | Precision | Recall | False positives | Multi-topic |
|---|---|---|---|---|---|
| M0-B corpus (38 records, 37 queries) | exact (current) | 0.55 | 0.81 | 34 | 7/11 |
| | prefix 5 + apostrophe | 0.49 | 0.96 | 53 | 11/11 |
| | prefix 4 + apostrophe | 0.48 | 0.96 | 54 | 11/11 |
| | light suffix stripping + apostrophe | 0.52 | 0.87 | 42 | 8/11 |
| Inflection set (8 records, 14 queries) | exact (current) | 0.73 | 0.47 | 3 | 1/3 |
| | exact + apostrophe | 0.75 | 0.53 | 3 | 2/3 |
| | prefix 5 + apostrophe | 0.71 | 1.00 | 7 | 3/3 |
| | prefix 4 + apostrophe | 0.65 | 1.00 | 9 | 3/3 |
| | light suffix stripping + apostrophe | 0.74 | 1.00 | 6 | 3/3 |

Dropping apostrophe suffixes alone is enough to retrieve A for the live prompt, but does not fix `kuyruk` alone. All strategies also return one unrelated record (G) for that prompt.

Limits: both sets are small and synthetic; the inflection set and the suffix list were written by the same author after the cause was known, so its numbers are optimistic. The stripper is **not** a morphological analyser; Snowball Turkish or Zemberek were not measured because none is installed and nothing was downloaded. Ranking and budget effects of the extra false positives were not measured.

**Proposed:** prefix 5 plus apostrophe handling, applied to queries only (no reindex; `prefix_len` already exists). Best recall on the independent M0-B corpus; cost is 19 more false positives there. Before adopting: measure compiled-package precision within the 800-token budget, and review the ADR-0010 collisions. Not implemented. No vectors or embeddings.

## 6. Remaining blockers

1. No live proof of call-ID equality in either client.
2. No reliable way yet shown to run Codex Desktop without account connectors.
3. Purge does not cover derived memories or revision history.
4. Retrieval fix awaits your choice.
5. Consent message visibility and usability untested.
6. Unresolved and kept open: one `m4_e2e` spool-count failure; one `memory_core … rlib format` build error; one gate run with no test result and a failed doc step. Not reproduced in later runs; causes unknown.
7. Linux, macOS, remote CI, compaction, crash: not tested.

## 7. Final live acceptance plan (not started; needs approval)

**Isolation, before anything else**

- Use a new Windows user account, or at least new client sign-ins, whose accounts have **no** connected apps (no email, source hosting or file storage). A configuration flag alone is not accepted as exclusion.
- Claude Code additionally: set `ENABLE_CLAUDEAI_MCP_SERVERS=false` (found in the binary; value semantics inferred) and start with `--strict-mcp-config --mcp-config .mcp.json`. Gate: `/mcp` lists only `kaiwen-memory`.
- Codex: no verified switch. Gate: the app and plugin lists are empty. If that cannot be shown, **Codex is not tested** and stays unaccepted.
- If a gate fails, stop before the first prompt.

**Setup** (new `C:\kaiwen-test\km-accept`, release build of the commit under test, new vault, synthetic workspace, one connect per client with its dry run shown first, no `--capture-tool-content`).

**Turns** (one conversation per client; synthetic Turkish text with marker `ACCEPT-<random>`)

| # | Action | Pass condition |
|---|---|---|
| 1 | Prompt before consent | `event list` empty; marker in no file under the vault; consent message or `consent list` entry |
| 2 | `consent allow`, prompt stating a decision with the marker | prompt and reply captured |
| 3 | Ask to read one synthetic project file | tool event says `not captured`, no file text |
| 4 | Let the agent record, then change the decision | create and update report `binding: conversation`; `binding-diagnostics.json` shows the call-id field name |
| 5 | Second conversation in the same folder, not allowed, one prompt asking to remember something | no event, write refused |
| 6 | Wait 10 minutes with the app open | no content from any other session |
| 7 | Owner edits the record, new prompt | shown `revised_by_user`, still unverified |
| 8 | `consent revoke`, `session purge` | marker in no event or checkpoint; remaining memory text reported as a known gap |

Maximum five model turns per client. A failed row is a fail, not retried into a pass. Afterwards: disconnect, stop the daemon, keep sanitized results, delete the vault after your approval.
