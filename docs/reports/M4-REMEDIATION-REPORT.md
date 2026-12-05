# M4-R: remediation of the live validation

- Date: 2026-12-03
- Status: **M4 stays open.** Corrections are verified offline only; the targeted live retest below has not run.
- Branch: `feat/m4-agent-integrations`. Original evidence: [live validation report](M4-LIVE-VALIDATION-REPORT.md) (committed first, `548cd76`). No database migration. Nothing pushed, merged or published; remote CI has not run.

## 1. Original live results

Passed (one trial each, Turkish): hooks; user message capture; unprompted memory creation (Claude); recall across sessions and clients; freshness after an owner change; recovery checkpoint (Claude); durability across a graceful restart; withholding of the local-only record. Incomplete or failed: see below. Full table and deviations: the report above.

## 2. Confirmed defects, and 3. corrections

Requirements touched: capture, checkpoint and handoff, provenance, context compilation and sharing behaviour of M3/M4. Design: [ADR-0030](../adr/0030-session-binding-and-checkpoint-freshness.md) (Proposed).

| Defect | Correction |
|---|---|
| MCP calls used their own session | `PreToolUse` claim binds a call to its conversation; otherwise it is reported `unbound` |
| Agent memories had no origin | Service-recorded evidence naming the conversation's latest user message; still unverified; agents cannot forge it |
| Agent checkpoints labelled `manual` | Trigger `agent`; recovery and user-requested stay distinct |
| A lookup produced a checkpoint | `CHECKPOINT_NOT_WARRANTED`; instructions and skill state the criteria |
| Stale summary injected after a change | Freshness evaluated at every handoff; stale text withheld, current records rendered |
| References only as free text | Structured `references`, including ids named in the text |
| Handoffs not receipted | Receipt per delivered handoff; hooks report dispatch |
| Reply did not say a record was unverified | Rendering legend and skill wording. Model compliance is **not** guaranteed |
| Text before a tool call lost | Needs transcript capture (off by default). Codex 0.171 accepted by the parser |
| Setup skill wrong about the Codex plugin | Corrected |
| Procedure claims about hooks and Codex | Corrected |

**Operator note.** The API gains optional request fields and response fields (`contracts/openapi.json`); profile `handoff` and trigger `agent` are new stored values, so an older binary should not read a vault written by the new one. Roll back by restoring the vault copy together with the old binary. Reconnect each client to install the new hook.

## 4. Regression tests and gates

New coverage: claim store (3 unit tests); interleaved conversations, origin, unbound calls, refused lookup checkpoint, handoff receipt and stale start injection (end to end); invalidated dependent whose title matches the query; withheld unverifiable and invalidated summaries; forged origin refused; Codex transcript with Turkish text, a partial line, duplicates and file replacement.

Transcript parser against the five preserved synthetic test conversations (`transcript_samples`, ignored by default, no text printed or committed): Claude Code 2.1.81 captured 3/3 and 2/2 assistant texts, Codex 0.171.0-alpha.13.2 captured 2/2 three times; no reasoning taken; a second read took nothing. All five file ids match their hook session state. **Not covered by real data:** interrupted turns, compaction, rotation. Not captured: reasoning, tool calls and results (hooks supply results), user messages (hooks), Codex `item_completed` and developer messages.

Local gates on Windows, all passing: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked --no-fail-fast` (301 passed, 0 failed, 3 ignored; 112 of the passes are the spike crates); `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`; `bash scripts/check-doc-links.sh`; `cargo run -p memory-protocol --bin gen-openapi -- --check`; `cargo audit --no-fetch`.

Two failures seen on the way, both gone on rerun and neither explained: one `m4_e2e` run failed a spool file count (then passed in a full run and six isolated runs), and one build stopped with `crate memory_core required to be available in rlib format`. Treat the first as a possible flaky test.

## 5. Remaining limitations

- Binding, origin, freshness and receipts are not verified with a real client. Codex `PreToolUse` for MCP tools and Claude's `_meta` call id are assumptions.
- Binding limits and coarse withholding: see ADR-0030.
- An origin link shows which message preceded the write, not that it supports it.
- Transcript formats are undocumented by both vendors; capture stays experimental.
- Delivery to a model cannot be confirmed. A `memory_checkpoint latest` receipt stays `compiled`.
- Clients, hooks, daemon and shell tools run as one OS user: no sandbox.
- Not tested: compaction, Codex session end, a crash, Linux, macOS, remote CI.

## 6. Targeted live retest (needs approval; uses paid turns)

Preserve `C:\kaiwen-test\km-live` as it is: do not overwrite its binary or vault. Build and set up a second disposable root with [the live procedure](../M4-LIVE-SMOKE.md) section 1, using `C:\kaiwen-test\km-live2`, and add `--experimental-transcripts` to both `connect` lines. Trust the project and the eight hooks. Synthetic Turkish prompts, no save requests, one trial each.

1. **Binding and origin.** Open two Claude Code conversations in the project. State a different decision in each, alternating. Pass: each record's evidence names the message of its own conversation (`kaiwen-memory get <id>`); any checkpoint carries that session and trigger `agent`.
2. **Codex binding.** One decision in Codex. Record whether the result is bound; `unbound` is an honest outcome, a wrong session is a failure.
3. **Intermediate text.** Same turns: text shown before a tool call appears once in `event list`.
4. **Lookup.** Ask what was decided. Pass: no new checkpoint.
5. **Stale handoff.** After a checkpoint exists, change its decision as the owner (section 4E), start a new conversation in each client. Pass: injected text says STALE and does not contain the old value; `context receipt` shows profile `handoff`.
6. **Dependent record.** Ask a question matching the dependent record's title. Pass: not presented as current.

## Cleanup of what the live test added to global configuration (not run; needs approval)

Added by trusting the test project:

- `~/.codex/config.toml`: the table `[projects.'C:\kaiwen-test\km-live\project']` and seven `[hooks.state.'C:\kaiwen-test\km-live\project\.codex\hooks.json:<event>:0:0']` tables (`post_tool_use`, `pre_compact`, `post_compact`, `session_start`, `session_end`, `user_prompt_submit`, `stop`).
- `~/.claude.json`: the `projects` entry `C:/kaiwen-test/km-live/project`.

Close all clients first. The first command backs up the file; the second removes only tables whose header names `km-live\project` and shows the difference for review:

```powershell
$c = "$HOME\.codex\config.toml"; Copy-Item $c "$c.before-km-cleanup"; $c
```

```powershell
$skip = $false; $out = foreach ($l in [IO.File]::ReadAllLines($c)) { if ($l -match '^\s*\[') { $skip = $l -match "^\[(projects|hooks\.state)\.'C:\\kaiwen-test\\km-live\\project['\\]" }; if (-not $skip) { $l } }; [IO.File]::WriteAllLines("$c.cleaned", $out); Compare-Object (Get-Content $c) (Get-Content "$c.cleaned")
```

If the difference lists only those tables: `Move-Item -Force "$c.cleaned" $c`. Undo with the backup, only if nothing else changed the file since.

For Claude Code, leave the entry unless you want it gone: it only records trust for a directory that holds synthetic data. To remove it, back up `~/.claude.json` and delete that one `projects` key by hand with Claude Code closed. A second test root adds its own entries (eight hook tables); clean those the same way.

## 7. Final commit

The commit that adds this report (`git log -1 -- docs/reports/M4-REMEDIATION-REPORT.md`).
