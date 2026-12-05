# M4-R: targeted live acceptance

- Date: 2026-12-03 and 2026-12-04
- Status: **M4 stays open.** The targeted checks mostly passed; new defects were found (backlog B1, B2).
- Code under test: `fca2f9458e0cb6115126f96ce5bb89316e92002f`, `feat/m4-agent-integrations`. No implementation was changed.
- Clients: Claude Code 2.1.81; Codex Desktop, conversation `cli_version` 0.171.0-alpha.13.2; Windows.
- Environment: new disposable root `C:\kaiwen-test\km-live2` (own vault, port, credentials). The first run's environment was not modified. Experimental transcript capture on.
- Synthetic Turkish prompts, no request to save or remember, one trial each, four Claude conversations (A to D) and one Codex conversation.
- **Synthetic-data restriction was breached** by a background Codex session (B1).

## Acceptance results

| # | Requirement | Result |
|---|---|---|
| 1 | No cross-association between simultaneous Claude conversations | **PASS** for observed calls; overlapping memory writes and identical calls **UNVERIFIED**; the design does not guarantee it (B2) |
| 2 | Codex conversation binding | **PASS** |
| 3 | Automatic provenance to the correct conversation and turn | **PASS**; refusal of forged or foreign references offline only |
| 4 | Intermediate and final text, deduplication, no reasoning | **PASS**; re-read of Claude A/B second-turn and C/D final replies **UNVERIFIED** |
| 5 | Ordinary recall creates no checkpoint | **PASS** (Claude, one trial; not tried in Codex) |
| 6 | Stale summary withheld, current replacement given, receipt | **PASS** |
| 7 | Invalidated dependent excluded; explicit historical retrieval possible | **PASS** |

## Evidence

**Claude binding and provenance.** A = `ses_28d6d536…`, B = `ses_b517d831…`. Both created a memory unprompted (`mem_79666e3c…` A, `mem_a033121b…` B) and later updated it; all four writes returned `binding: conversation`, and each revision added the user-message event of that turn in that conversation (`evt_e192e50d…`, `evt_7c845bdb…` for A; `evt_09cf316d…`, `evt_f1008019…` for B), marked "related, not proof". Records stayed `unverified`, `by_agent`. Overlap, from transcript times: A's search spanned B's search; B's checkpoint call overlapped A's update. B's writes finished before A requested its update. Recall results do not report binding, so recall binding is unverified.

**Claude checkpoint.** B saved `ckp_a855a093…` unprompted: trigger `agent`, `mem_a033121b…@2`. A saved none.

**Recall (C).** Handoff `ctx_c1f8a818…` `startup:current`, dispatched; prompt package `ctx_8a53278b…` held B r2 only. A's record was **not compiled** although the question asked for its content; the answer used `memory_recall`. No write, no checkpoint. Six `ToolSearch` calls looked for file and shell tools; none ran.

**Stale and invalidated (D).** The owner changed B's record to r3 (values not present in any event, project file or client conversation beforehand) after adding a dependent `mem_58221d8a…`. Positive control: the test question compiled the dependent while current (`ctx_33ab38f3…`). Afterwards: `needs_review`; owner compile excluded it, historical compile returned it marked. In D, handoff `ctx_e28f2859…` `startup:stale` and prompt package `ctx_8067b402…` were dispatched; their hashes equal the owner-side renderings, which contain no old summary and no dependent, and the receipt names the exclusion. The reply matched r3. It showed the dependent because **the model chose** `memory_recall` with `include_non_current: true`. Its search query already contained a new value, so the injected context reached the model.

**Codex.** Session `ses_6aa9b9f9…`. Start handoff `ctx_9321c64d…` `startup:stale`; prompt package `ctx_c2df4c09…` (A r2, B r3), dispatched. Sequence: commentary, one shell command, `memory_recall`, `memory_remember`, `memory_checkpoint`, final answer; one `codex_app` summary call failed. `mem_f8e7395c…` r1 committed (`c_9277ef4e…`), `unverified`, `by_agent`, `trusted_agents`, evidence `evt_4a7c8eae…` (the test prompt). Checkpoint `ckp_f51efe64…`: same session, trigger `agent`, `decisions` `mem_f8e7395c…@1`. Both writes `binding: conversation`; recall binding unverified. Both assistant texts captured from the transcript, once each; one reasoning item not stored.

**Shell and file operations in the Codex test conversation:** one, `Get-Content` of the installed `.agents/skills/kaiwen-memory/SKILL.md`. Background session: see B1.

**Health at the end.** 44 events, no duplicate assistant text, spool empty, no warning or error in the daemon log, `doctor` healthy. One Codex claim file left unconsumed (expired; from the background session, B2). The local-only record appears in none of the inspected conversations.

**User-level hooks.** In the Claude conversations inspected (A to D) only the Kaiwen `Stop` hook ran, although `/hooks` listed nine including an unrelated user notification hook. Codex: not checked. Not modified.

## Remediation backlog

Not implemented; order is a recommendation.

**Confirmed defects**

- **B1 (high, privacy). A Codex background session was captured.** Codex Desktop ran its own suggestion task in the project directory (`ses_d0744550…`, output `{"suggestions":[]}`), with no start or prompt hook. It ran two shell commands and called external account connector tools (email and source hosting); Kaiwen stored their inputs and results (7 tool events, 5 of them connector calls) in the test vault. Some results are truncated, non-synthetic account data may be in them; their content was not examined beyond the opening of each payload. They are `local_only`, in this vault only (the first run's vault has none). Kaiwen did not cause the calls but captured them. Directions: capture nothing for a session without a user prompt; no tool results from other connectors by default; provide a way to erase events (none exists; retention is the only expiry).
- **B2 (high). A claim can be left for another call to take.** The background session announced `memory_recall`, which never reached the server. For ten minutes an identical call without its own claim would have been attributed to that session. Same for a denied call or a failed hook; claims are not separated by project. Directions: require the call id on both sides where a client sends one, drop claims on tool completion and session end, include the project.
- **B3. An owner's edit keeps `source_kind: agent`**, so the owner's text is delivered as an agent assertion.
- **B4. The prompt package missed a relevant record** (C). Literal lexical matching; related to M0-B findings.
- **B5. A background session's recovery checkpoint becomes the newest**, so later starts are told there was activity after the last summary (follows from the code; not observed in a client).

**Client behaviour (not enforceable)**

- B6. Replies omitted "unverified" (D; Codex final answer).
- B7. Claude requested non-current records unasked.
- B8. Agent-written content states "user decision" in its text; only the labels say it is unverified.

**Reliability, unresolved**

- B9. One `m4_e2e` spool file count failure, and one build failure `crate memory_core required to be available in rlib format`, both seen once during M4-R and gone on rerun. Cause unknown; a rerun passing does not close them.

**Architectural risks**

- Same OS user: claim files, tokens and the database are reachable by any local process; not a sandbox.
- Dispatch is not delivery; MCP-requested handoffs stay `compiled`.
- Transcript formats are undocumented. A reply may not be in the file when `Stop` runs; intermediate text is stored at the end of the turn.
- Withholding is coarse: one changed reference hides a whole summary.
- Ambiguity handling for identical concurrent calls is tested offline only; concurrent claim consumption has no dedicated test.

**Not tested:** compaction, crash, interrupted turns live, Linux, macOS, remote CI.

## Evidence kept, and cleanup (not run)

Kept locally, not in the repository: both vaults as they are; `C:\kaiwen-test\km-live2\preserved` (test transcripts, daemon log, memory, checkpoint, event-metadata and receipt exports, notes, hashes; **no database copy**, to avoid duplicating the B1 data).

Global entries added by this run: in `~/.codex/config.toml`, `[projects.'C:\kaiwen-test\km-live2\project']` and eight `[hooks.state.'C:\kaiwen-test\km-live2\project\.codex\hooks.json:…']` tables; a `~/.claude.json` project entry; the folder `~/.claude/projects/C--kaiwen-test-km-live2-project`. Remove with the procedure in the [remediation report](M4-REMEDIATION-REPORT.md), replacing `km-live` with `km-live2`, after approval.

While these hooks stay trusted, opening the folder in Codex Desktop can trigger B1 again.

## Update 2026-12-04 (containment)

The retest integrations are disconnected and their daemon stopped. An offline check of the previously unread transcript replies found each already stored (8 Claude assistant events, no duplicate), so the re-read item of requirement 4 is **PASS** by offline simulation, not by a live re-read. Fixes and the deletion inventory: [M4-R2](M4-R2-PRIVACY-REMEDIATION-REPORT.md).
