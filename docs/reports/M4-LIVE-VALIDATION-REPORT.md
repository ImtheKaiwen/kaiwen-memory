# M4 live validation: original run

- Date: 2026-12-03
- Status: **M4 stays open.** The core shared-memory workflow worked; the defects below must be fixed and retested
- Code under test: `fc3c098faf48be2403ca028fd1ec203611961727`, `feat/m4-agent-integrations`
- Clients: Claude Code 2.1.81; Codex Desktop 26.1120.6357.0; Windows. The test conversations record Codex `cli_version` **0.171.0-alpha.13.2**, not the 0.167.0-alpha.4.1 reported by the `codex.exe` checked beforehand
- Synthetic data, disposable vault and project. Marked-line extraction and transcript capture off. Both principals `trusted`, new records `trusted_agents`.
- Prompts: ordinary Turkish, no prefixes, no request to save or remember. One trial each.
- Evidence: vault API, daemon log, receipts (ids read with a read-only database query), and what the maintainer observed in the clients.

## Results

| Check | Claude Code | Codex Desktop |
|---|---|---|
| Native hooks run | pass: start, prompt, tool, stop, end | pass: start, prompt, tool, stop (end not yet) |
| User message captured | pass | pass |
| Assistant message captured | **incomplete** | final reply only; intermediate text not checked |
| Memory created unprompted | pass (single trial) | not tested |
| Recall in a new session | pass | pass across clients, with the deviation below |
| Semantic checkpoint unprompted | not observed | created (see issues 3 and 4) |
| Recovery checkpoint | pass at session end | not yet |
| Context freshness after an owner change | pass (open session) | pass (new session; stale checkpoint also requested) |
| Local-only record withheld on explicit search | pass | pass |

## Evidence

**A. Claude Code, first session** (`ses_934c3e8c74ee1ecd1962cd50f1807df7`). Events `evt_06bd51a4…` (user), `evt_ced67544…` (`ToolSearch`), `evt_62ee8209…` (final reply). The model called `memory_recall` and `memory_remember`; the maintainer approved each call. Record `mem_9b91ebc16452c56c8d8be975a1d6ca40` r1, `note`, Turkish, commit `c_18eb7ee0b217feacb3cf245c9cab4ba3`, `source_kind: agent`, `unverified`, no evidence, `trusted_agents`. Context receipts `ctx_6e399e62…`, `ctx_cde2dd36…`: empty. A screenshot shows a Turkish explanation before `memory_remember` that no event holds.

**Session end.** `evt_d1214e9e…` (`prompt_input_exit`); session completed. Recovery checkpoint `ckp_2e3a3a619617343de086cf82b4658e25`: states it is not a summary; no progress, decisions or next action; 3 unsummarised items. Events, memories, checkpoints, sessions and commits were identical after a graceful daemon restart; integrity and foreign keys ok. No crash was tested.

**C. Claude Code, new session** (`ses_abc2b31cee99eb3418231728fe5cc5a0`). Start package empty; the recovery handoff did not contain the marker. Prompt package `ctx_aee95eec…`: record r1, 372 bytes, **compiled** and **dispatched**; delivery cannot be **confirmed**. No search or get request from the client. **Observed**: the reply gave the marker. The reply called it a decision without saying it is unverified.

**D. Codex Desktop** (principal `pr_72f217da75ba6b6c4826a2dd82e5830f`, session `ses_3fde4c075f30406d0a908d87d0ea155c`). Prompt package `ctx_a875f51a…`: same record r1, compiled and dispatched. One search request. The reply gave the marker, said the record is agent-made and unverified, and cited id and revision.

*Deviation from the procedure:* Codex ran one shell command, `Get-Content` of the installed `.agents\skills\kaiwen-memory\SKILL.md` (`evt_b4f7f244…`). The maintainer did not see it as a shell call. The file holds no test data, the context had been dispatched 7 seconds earlier, and no other command was captured. The strict "no command or file read" criterion was **not** met; contamination is not indicated.

Codex also saved checkpoint `ckp_d9a031b0f5a344f13765d1b6da326119` (`manual`) without being asked; it is committed and readable.

**Sharing so far.** No receipt contains the local-only record or its id, and a direct protocol probe (not a client) could not search or get it. This does not yet show a client being refused a matching record.

No duplicate memory was created. No event pending or spooled; no warning or error in the daemon log.

**E. Owner change** (CLI, owner credential). Record updated to r2 with a new marker present in no captured event (commit `c_405826808eeecd7b14e24a4722530472`). r1 stays in history. A dependent record `mem_fecf3dfc6b2d92db28a94473b1607bad` (`shareable`) became `needs_review`.

**Freshness, Claude Code, existing session** (`ses_abc2b31c…`). Prompt package `ctx_02cf3825…`: record **r2**, 387 bytes, compiled and dispatched. No MCP request. The reply gave the new design as current and the old one as history; the old one came from the conversation itself, not from a package.

**Freshness, Codex, new conversation** (`ses_dd4342c0…`). At session start the hook requested the handoff of checkpoint `ckp_d9a031b0…`, which states the old design (no newer recovery checkpoint, so no warning). Handoffs have no receipt; the Codex conversation file shows that this text, with the old marker, **was delivered** to the model at session start. Prompt package `ctx_82cfe873…`: record **r2**, dispatched. One skill-file read (as before), one search. The reply gave the new design at `@2`, agent-made and unverified. **Pass despite stale input, one trial.**

Codex then saved `ckp_1dde17ed1e44f62d4070139f130d84e7` unprompted (`manual`, commit sequence 5) in session `ses_c3e0e623…`, **not** the conversation session. `decisions` and `evidence` are empty: the record id and revision appear only as free text in `completed`. The tool accepts structured references in `decisions`; none were given.

**Dependency.** `mem_fecf3dfc…` is `needs_review` (cause: r2 of the supporting record); owner search omits it by default and returns it with `--validity any`. No client query matched it, so its exclusion from client context is **not demonstrated**.

No duplicate memory (the two earlier records plus the owner's dependent one). No pending or spooled event; no warning or error in the daemon log.

**F. Sharing, both clients.** Same Turkish request containing the record's English title. Positive control: owner search finds the local-only record, before and after. Claude (`pr_a1853d5e…`, session `ses_abc2b31c…`) searched with `limit 20, include_non_current true`; Codex (`pr_72f217da…`, session `ses_6cf338b5…`) with `limit 100, include_non_current true`. The actual tool responses in both conversation files contain exactly the Lantern record r2 and the dependent record r1 (`needs_review`, `support_changed`); neither the local-only marker nor its id appears anywhere in any of the five test conversation files, captured events or receipts. The prompt receipts (`ctx_7d8a7237…`, `ctx_93b0c940…`, `ctx_de64c470…`) are empty with no exclusion entry.

This was **explicit historical retrieval**: `include_non_current` makes a `needs_review` record visible on purpose. It does not show default current-context filtering. A later replay without a client through the same principals returned the same two ids with the flag set.

Codex saved a third checkpoint unprompted (`ckp_dc1bcbd3dd0814093d21f5687f485bc5`, `manual`, session `ses_328a06df…`) describing the search itself.

**Evidence preserved** (local, not in the repository): vault backup (sha256 `dfd1535c…`), configuration, logs, session state, evidence notes and the five synthetic conversation files, in `C:\kaiwen-test\km-live\preserved`. Each conversation file was matched to its test session by the session-state hash before being opened.

**Global configuration.** `~/.claude/settings.json` and `~/.codex/hooks.json` unchanged at the last check of each. Trusting the project and hooks in Codex Desktop added one project entry and seven hook-state entries to `~/.codex/config.toml` (to remove at clean-up).

## Open M4 issues

1. **Incomplete assistant capture.** Text shown before a tool call is lost without transcript capture.
2. **No provenance link** from a model-created record to the message or session it came from.
3. **MCP tools use their own session.** The Codex checkpoint belongs to `ses_8fe2e2bb…`, not the hook session `ses_3fde4c07…`. The checkpoint is not tied to the conversation, the hook session still counts its activity as unsummarised, and the extra session stays active.
4. **A pure lookup produced a semantic checkpoint**, which now is the newest summary that new sessions resume.
5. **Stale checkpoint text after a change.** The handoff of that checkpoint still states the old marker. The service reports `memory changed after the checkpoint` but `outdated: false`, and the hook injects the text without that reason. Effect on a client: to be observed.
6. The generated setup skill still says Codex has no plugin package.
7. Procedure: `/hooks` listed the maintainer's user-level `Stop` hook despite `--setting-sources project,local`; Codex reads skills through its shell, so "no command" needs an exception for installed skill files.

8. **Checkpoint origin is not recorded.** Agent-initiated checkpoints are labelled `manual`, like a user-requested one. They must be distinguishable.
9. **Handoffs are not receipted**, so what a client was given at session start cannot be audited.

No implementation was changed during this test.

## Corrections added after the run

The text above is the original record. Checked later against the preserved test conversations:

- **Issue 7, user-level hook.** `/hooks` listed the maintainer's user-level `Stop` hook, but every `stop_hook_summary` entry in the two Claude conversations shows `hookCount: 1`, the Kaiwen hook only. It was **listed but did not run** in those sessions. This was observed, not designed or documented by Kaiwen, and may change with the client. The hook was not modified. Codex was not checked.
- **Assistant capture.** The missing text exists in the Claude conversation file; transcript capture was off in this run.

## Deviations from the procedure

- Codex ran `Get-Content` on its installed skill file in all three conversations. No other command was captured or recorded in the conversation files.
- `/hooks` in Claude Code listed one user-level hook.
- Claude tool calls were approved one by one by the maintainer.
- The user-level `Ctrl+O` view was not reported.
- One `SESSION_ENDED` event before the test (from setup) is excluded.

## Not tested

Compaction, Codex session end, a crash, exclusion of an invalidated record from client context, phrasing further from the stored words, marked-statement extraction, transcript capture while running.
