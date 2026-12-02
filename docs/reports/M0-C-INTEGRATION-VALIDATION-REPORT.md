# M0-C agent integration validation report

> **Status:** M0-C · **Date:** 2026-12-03 · **Disposition: ACCEPTED at contract level (see section 00); originally `READY_FOR_REVIEW`** (contract level: fixtures, documentation and local inspection; **no hook capability was verified at runtime**). M0 is not complete: maintainer acceptance remains. No production integration, daemon or installer was built; no real client configuration or conversation history was read or modified.

## 00. M0-C closure (2026-12-03)

> **M0-C disposition: ACCEPTED at the contract and fixture-validation level** (maintainer). No live client hook integration is considered verified. Sections 1-15 are history; this section wins where they differ.

* **Validated (contract/fixture level):** canonical event contracts; transcript capture on synthetic fixtures; Context Delta and context epochs against a mock provider; cross-agent handoff at contract level; canonical skills and dry-run installation.
* **Not verified:** **no client hook is runtime-verified.** The unsuccessful Claude Code hook smoke test (section 2.3: `--init-only` with an isolated config did not fire the hook; cause undetermined) **remains documented**. Real automatic capture and real context injection are **mandatory M4 acceptance gates**.
* **Antigravity limitations** (no resume, assistant-text, compaction or session-end hook) **require explicit fallback behaviour** in every Antigravity integration.
* **Same-OS-user isolation is not a strong security boundary** (section 11): clients, hooks, the daemon and a compromised agent share one OS user.
* No client research or runtime experiment was repeated for this closure.

---

## 1. Summary

* **One canonical event envelope** (`kaiwen.event/0.1`) and nine canonical lifecycle events were defined; three thin adapters (Claude Code, Codex, Antigravity) map documented native hook payloads into it through one shared builder. Claude Code and Codex share a single mapping path; Antigravity has a second small one.
* **Client differences are large.** Claude Code and Codex expose a full lifecycle (start, resume, prompt, assistant text, tool results, pre/post compaction, session end) with `additionalContext` injection. Antigravity has no resume, assistant-text, compaction or session-end hook; its user message is only derivable (PreInvocation `lastUserInput`) and its hooks inject through `injectSteps`. Every unsupported event has a documented fallback and is **never fabricated**.
* **Incremental transcript capture works at the contract level** (16 tests on synthetic transcripts): persisted offsets, partial lines, UTF-8/Turkish across chunk boundaries, dedupe, crash before/after commit, truncation and replacement, missing files, malformed/oversize/invalid-UTF-8 records quarantined durably, denied paths, redaction, workspace isolation. Offsets advance only in the same transaction that makes the records durable.
* **Context delivery contract works with a mock provider** (14 tests): scoped, deterministic, ledger of `(memory id, revision)`, delta suppression, epoch resets on compaction/resume/clear, never-silent budget handling, local-only data withheld from external models by default, memory text rendered as untrusted data. **No client is documented to confirm delivery**, so confirmation is refused rather than faked, and delivery is never equated with comprehension.
* **Installation safety** (19 tests incl. skills): synthetic-config dry runs preserve existing hooks/MCP servers and key order, are idempotent, handle Windows paths with spaces, fail closed on shell metacharacters, refuse malformed or unexpected shapes, write verified backups, roll back and uninstall managed entries only.
* **Honest verification status:** only the *presence* of Claude Code 2.1.81, the Codex desktop package and Antigravity IDE 2.6.0 is runtime-verified. The single hook smoke test attempted (Claude Code `--init-only`, isolated config) did **not** fire the hook, so everything else stays `VERIFIED_DOCUMENTATION` or `FIXTURE_ONLY`. The Claude documentation describes features newer than the installed 2.1.81, so documented capabilities may not exist in the local binary.

## 2. Client capability matrix

Sources and method: official documentation read on 2026-12-02 (UTC; 2026-12-03 local, UTC+3), local executable inspection without installing anything, and one isolated smoke test (section 2.3). Classification: **RUNTIME** = observed working here; **DOC** = stated by official documentation, not observed; **FIXTURE** = exercised only against synthetic fixtures; **UNSUPP** = documentation shows no native capability; **UNKNOWN** = not documented in the pages read or not checkable here. Surfaces are separate columns because the documentation does not let one surface's capabilities be assumed for another. The table below is generated from `spikes/integration-validation/src/matrix.rs` (`render_matrix`), the same source that produces the per-surface adapter manifests in `docs/reports/data/adapter-manifests/` (every capability flag `usable: false` until runtime-verified).

| Capability | Claude Code CLI | Claude desktop (Code tab) | Codex CLI | Codex desktop app | Antigravity App | Antigravity CLI (agy) | Antigravity IDE |
|---|---|---|---|---|---|---|---|
| Executable or app present locally (informational) | RUNTIME: claude 2.1.81 on PATH | RUNTIME: hosts this session (version not inspected) | UNKNOWN: no `codex` on PATH | RUNTIME: Appx OpenAI.Codex 26.1120.6357.0 (presence only) | UNKNOWN: an `Antigravity.exe` exists (version file 44.9.1); identity as the App not verified | UNKNOWN: no `agy` on PATH | RUNTIME: Antigravity IDE 2.6.0 (VS Code 1.107.0), presence only |
| Session startup | DOC: SessionStart | UNKNOWN | DOC: SessionStart | UNKNOWN | DOC: SessionStart (new conversation) | DOC: SessionStart | DOC: SessionStart |
| Session resume | DOC: SessionStart source=resume | UNKNOWN | DOC: SessionStart source=resume | UNKNOWN | UNKNOWN | UNKNOWN | UNKNOWN |
| User prompt submission | DOC: UserPromptSubmit (prompt) | UNKNOWN | DOC: UserPromptSubmit (prompt) | UNKNOWN | UNSUPP: no dedicated event; PreInvocation.lastUserInput is derived | UNSUPP: same | UNSUPP: same |
| Assistant response completion | DOC: Stop (last_assistant_message) | UNKNOWN | DOC: Stop (last_assistant_message) | UNKNOWN | UNSUPP: Stop signals loop end only, no text | UNSUPP: same | UNSUPP: same |
| Tool execution results | DOC: PostToolUse / PostToolUseFailure | UNKNOWN | DOC: PostToolUse (tool_response) | UNKNOWN | DOC: PostToolUse (call + error, no output body) | DOC: same | DOC: same |
| Pre-compaction | DOC: PreCompact | UNKNOWN | DOC: PreCompact | UNKNOWN | UNSUPP: no compaction hook | UNSUPP: no compaction hook | UNSUPP: no compaction hook |
| Post-compaction | DOC: PostCompact; SessionStart source=compact | UNKNOWN | DOC: PostCompact; SessionStart source=compact | UNKNOWN | UNSUPP: no compaction hook | UNSUPP: no compaction hook | UNSUPP: no compaction hook |
| Session shutdown | DOC: SessionEnd (about 1.5 s budget) | UNKNOWN | DOC: SessionEnd (1 s default, max 3 s) | UNKNOWN | UNSUPP: no SessionEnd; Stop is per execution | UNSUPP: same | UNSUPP: same |
| Transcript access | DOC: transcript_path (written asynchronously, may lag) | UNKNOWN | DOC: transcript_path (nullable; format not a stable interface) | UNKNOWN | DOC: transcriptPath (transcript.jsonl) | DOC: same | DOC: same |
| Context injection | DOC: additionalContext (10,000 character cap) | UNKNOWN | DOC: additionalContext / stdout (additionalContextLimit configurable) | UNKNOWN | DOC: injectSteps (SessionStart, PreInvocation, PostInvocation) | DOC: same | DOC: same |
| Automatic skill discovery | DOC: .claude/skills, ~/.claude/skills | UNKNOWN | DOC: .agents/skills (cwd up to repo root) and user/admin/system scopes | UNKNOWN | DOC: .agents/skills, ~/.gemini/config/skills | DOC: same + plugin skills | DOC: .agents/skills, ~/.gemini/config/skills |
| MCP registration | DOC: .mcp.json, `claude mcp add` | UNKNOWN | DOC: config.toml [mcp_servers], `codex mcp add` | DOC: docs: desktop app, CLI and IDE share config.toml | UNKNOWN | DOC: ~/.gemini/config/mcp_config.json, .agents/mcp_config.json | UNKNOWN |
| Background hook execution | DOC: async: true | UNKNOWN | DOC: async: true | UNKNOWN | UNKNOWN | UNKNOWN | UNKNOWN |
| Hook timeouts | DOC: 600 s default; 30 s for UserPromptSubmit; SessionEnd 1.5 s | UNKNOWN | DOC: 600 s default; SessionEnd/Interrupt 1 s (max 3 s) | UNKNOWN | DOC: 30 s default | DOC: 30 s default | DOC: 30 s default |
| Configuration locations | DOC: ~/.claude/settings.json, .claude/settings(.local).json, plugin hooks/hooks.json | UNKNOWN | DOC: $CODEX_HOME|~/.codex/hooks.json and config.toml, .codex/ (trusted projects), %ProgramData%\OpenAI\Codex | DOC: shared ~/.codex/config.toml | DOC: .agents/hooks.json, ~/.gemini/config/hooks.json | DOC: same | DOC: same |
| Plugin packaging | DOC: .claude-plugin/plugin.json + hooks/hooks.json, skills/, .mcp.json | UNKNOWN | DOC: plugins can bundle hooks (manifest not inspected) | UNKNOWN | DOC: plugin.json (schema not inspected) | DOC: `agy plugin install` | UNKNOWN |
| Windows compatibility | DOC: docs show powershell.exe hook commands; CLI runs here, hooks not runtime-verified | UNKNOWN | DOC: command_windows override, %ProgramData% system path | DOC: Windows desktop app documented | UNKNOWN | UNKNOWN | UNKNOWN |

### 2.1 Local executables (no installation performed)

| Client | Found | Version |
|---|---|---|
| Claude Code CLI | `claude` on PATH | 2.1.81 (`claude --version`; **older** than the documentation, which cites features "requiring v2.1.269 or later") |
| Claude desktop (Code tab) | hosts this session | not inspected |
| Codex CLI | **not found** (`codex` not on PATH) | n/a |
| Codex desktop app | Appx package `OpenAI.Codex` | 26.1120.6357.0 (presence only; plus `OpenAI.CodexPrimaryRuntime` packages); app internals are in a protected `WindowsApps` folder and were not touched |
| Antigravity IDE | `Antigravity IDE.exe` and `bin\antigravity-ide` | 2.6.0 (VS Code base 1.107.0) |
| Antigravity App | an `Antigravity.exe` exists under the user programs directory | its `version` file reads 44.9.1; whether this is the Antigravity App is **not verified** |
| Antigravity CLI (`agy`) | **not found** | n/a |

User configuration directories (`~/.claude`, `~/.codex`, `~/.gemini`, `~/.antigravity`) exist; their existence was noted and their contents were **not read** (they hold conversation history and settings).

### 2.2 Official sources (accessed 2026-12-02 UTC)

| Topic | URL |
|---|---|
| Claude Code hooks, skills, plugins, MCP, settings | https://code.claude.com/docs/en/hooks , /skills , /plugins , /mcp , /settings |
| Codex hooks | https://developers.openai.com/codex/hooks (redirects to https://learn.chatgpt.com/docs/hooks) |
| Codex skills, MCP, configuration | https://developers.openai.com/codex/skills , /mcp , /config-basic (redirect to learn.chatgpt.com/docs/build-skills, /extend/mcp, /config-file/config-basic) |
| Antigravity hooks, skills, MCP, plugins, customization discovery | https://antigravity.google/docs/hooks , /skills , /mcp , /plugins , /customization-discovery |
| Agent Skills specification | https://agentskills.io/specification |
| Model Context Protocol (latest revision 2026-07-28; transports stdio and Streamable HTTP) | https://modelcontextprotocol.io/specification/latest |

Documented facts used (each tied to its page): Claude Code hooks: `SessionStart` (source `startup|resume|clear|compact|fork`), `UserPromptSubmit` (`prompt`), `PostToolUse`, `Stop` (`last_assistant_message`), `PreCompact`/`PostCompact`, `SessionEnd` (about 1.5 s budget), `transcript_path` (written asynchronously, may lag), `additionalContext` (10,000 character cap), `async: true`, command/http/mcp_tool/prompt/agent handlers, default timeout 600 s (30 s for `UserPromptSubmit`), settings in `~/.claude/settings.json`, `.claude/settings(.local).json`, plugin `hooks/hooks.json`; skills in `~/.claude/skills` and `.claude/skills`; plugin manifest `.claude-plugin/plugin.json`; MCP in `.mcp.json`. Codex hooks: the same lifecycle plus `PreModelRequest`/`PostModelRequest`/`Interrupt`; `hooks.json` under `$CODEX_HOME` (default `~/.codex`), `.codex/` of trusted projects and `%ProgramData%\OpenAI\Codex` on Windows; **non-managed hooks must be reviewed and trusted (`/hooks`) before they run and are skipped when changed**; `command_windows` override; a duplicate registration of the same command runs twice; `SessionEnd` 1 s default (max 3 s); `transcript_path` is nullable and "the transcript format isn't a stable interface"; `async`; skills in `.agents/skills` from the working directory up to the repository root; MCP in `config.toml` shared by desktop app, CLI and IDE extension. Antigravity: hooks `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop` only; `.agents/hooks.json` and `~/.gemini/config/hooks.json` (the same file layout on App, CLI and IDE; `~/.gemini/antigravity-cli/settings.json` hooks are not loaded); camelCase JSON on stdin with `conversationId`, `transcriptPath`, `lastUserInput`; output `injectSteps`; default timeout 30 s; skills in `.agents/skills` and `~/.gemini/config/skills` (CLI also `~/.gemini/antigravity-cli/skills` and `~/.gemini/skills`); MCP in `~/.gemini/config/mcp_config.json` and `.agents/mcp_config.json` (documented on the CLI page); plugins managed with `agy plugin`. Agent Skills: `SKILL.md` with `name` (1-64 chars, lowercase letters/digits/hyphens, matches the directory) and `description` (1-1024 chars).

Documentation caveats: documentation describes the current product, not necessarily the installed versions; the Codex desktop app's hook support is not stated on the hooks page; Antigravity MCP and plugin support for the App and the IDE surface was not confirmed; URLs and page content may change.

### 2.3 Runtime smoke test (attempted, inconclusive)

A minimal Claude Code test used an isolated temporary project and an isolated `CLAUDE_CONFIG_DIR` in the OS temp directory, `claude --init-only` (documented to run `SessionStart` hooks without starting a conversation, so no model call or quota use), and a Node hook that writes its stdin to a file. Two attempts (project-level and user-level settings in the isolated directory) ended with an empty exit status and **the hook did not fire**. The cause was not determined (candidates: the installed 2.1.81 predates the documented behaviour, an auth or trust requirement in the isolated directory, or the `args` handler form). I did not investigate further (out of scope and budget), the test never touched the real configuration or the active session, and the temporary directory was deleted. Consequence: hook behaviour is **not runtime-verified for any client**.

## 3. Canonical event model

`kaiwen.event/0.1` (`spikes/integration-validation/src/event.rs`): `protocol`, `event_id`, `client {type, version}`, `principal_id`, `workspace`, `project`, `session_id`, `turn_id` (optional), `event_type`, `event_ts`, `ingested_ts` (RFC 3339 UTC), `source {kind, ref, offset}`, `privacy` (`local_only` | `trusted_agents` | `shareable`, default `local_only`), `idempotency_key`, `payload` (object, at most 256 KiB). Parsing is strict: unknown protocol versions, unknown event types, invalid timestamps, non-object or oversized payloads and bad identifiers are rejected; unknown extra top-level fields are tolerated within a protocol version. Event ids are domain-separated SHA-256 hashes of the client, workspace, principal, session, event type and a discriminator (the native turn/tool id when one exists, otherwise a payload digest, marked `dedupe_weak` for user prompts). Identity (principal, workspace, project) comes from the authenticated transport and an explicit mapping; client-supplied `cwd`/workspace paths are hints only (tested). Hook payloads carry no timestamp, so hook-derived events use `event_ts = ingested_ts` and say so (`event_ts_origin`). Fixtures: `spikes/integration-validation/fixtures/*.json`, built from the documented schemas, **synthetic, not captured from real sessions**.

## 4. Lifecycle mapping

Canonical names are internal. Source: `adapters::lifecycle` (tested for completeness: every client x event has an entry; every `Unsupported` has a real fallback).

| Canonical event | Claude Code | Codex | Antigravity |
|---|---|---|---|
| SESSION_STARTED | SessionStart (startup, clear, fork; `/clear` also bumps the context epoch) | same | SessionStart (new conversation) |
| SESSION_RESUMED | SessionStart `source=resume` | same | **unsupported**: no resume signal documented; treat transcript activity for a known `conversationId` as resumed |
| USER_MESSAGE_CAPTURED | UserPromptSubmit | UserPromptSubmit | **derived**: PreInvocation `lastUserInput` at `invocationNum` 0 (provisional; fires before every model call, so later invocations are ignored; `initialNumSteps` keeps identical prompts in different turns distinct); transcript is authoritative |
| ASSISTANT_MESSAGE_CAPTURED | Stop `last_assistant_message` | same | **unsupported**: ingest the transcript |
| TOOL_RESULT_CAPTURED | PostToolUse / PostToolUseFailure | PostToolUse | PostToolUse (call metadata and error, no output body) |
| CHECKPOINT_REQUESTED | **derived** by Kaiwen policy (before compaction, at session end) | same | **derived**: Stop with `fullyIdle=true` |
| CONTEXT_COMPACTION_STARTED | PreCompact | PreCompact | **unsupported**: no hook; refresh at next SessionStart/PreInvocation |
| CONTEXT_COMPACTION_COMPLETED | PostCompact; SessionStart `source=compact` | same | **unsupported** (same fallback; detecting a context drop from the transcript is unverified) |
| SESSION_ENDED | SessionEnd (about 1-1.5 s budget) | SessionEnd (1 s, max 3 s) | **unsupported**: no SessionEnd; infer from Stop `fullyIdle=true` plus transcript quiescence, recover dirty state at next start |

Derived checkpoint events carry `derived: true` and `source.kind = "derived"`; they are never presented as native events. Native events outside the lifecycle (for example `PreToolUse`) are reported as `Ignored`, never guessed.

## 5. Transcript ingestion results

Implementation: `src/transcript.rs`; tests: `tests/transcript_capture.rs` (16, all passing). The record format is a neutral **synthetic** fixture schema: real client transcript formats are not stable interfaces (the Codex documentation says so) and were deliberately not inspected, so per-client transcript parsers are production work and must be version-gated. No real conversation history was scanned or copied.

| Requirement | Result |
|---|---|
| Incremental reads with persisted offsets, also after a process restart | passed |
| Complete records vs partial JSONL line (partial tail left unread, not counted as malformed, consumed once completed) | passed |
| UTF-8 and Turkish text, emoji and CJK across every chunk size from 16 to 80 bytes | passed (text byte-identical) |
| CRLF line endings | passed |
| Duplicate prevention: ids derive from (source, byte offset, line hash); a lost offset re-reads everything and stores nothing twice; two identical lines at different offsets stay distinct | passed |
| Crash before COMMIT: nothing visible, **offset not advanced**, retry accepts exactly once | passed |
| Crash after COMMIT: records and offset survived (durability boundary = chunk), retry accepts only the remainder, no duplicate | passed (chunk 4096 and 64) |
| Truncation and replacement (size < offset, head fingerprint change) detected; history not deleted; unchanged prefixes deduped | passed |
| Missing transcript reported, ingestion resumes when it appears | passed |
| Malformed JSON, non-object, unknown kind, invalid UTF-8: quarantined durably with reason and a **redacted** excerpt, never block progress, not re-recorded | passed |
| Oversize line (> 1 MiB) rejected with bounded memory, ingestion continues after it | passed |
| Denied files (`.env`, `id_rsa`, `*.pem`, `secrets.json`, `.ssh/`), `..` traversal and paths outside allowed roots never opened | passed (symlink behaviour **not tested**: link creation needs privileges on Windows; canonicalisation is expected to resolve links and reject targets outside the roots) |
| Secret redaction before storage, also not present at rest in the database | passed for the implemented patterns |
| Workspace and principal isolation, same file and session id in two workspaces | passed |
| Session identity change inside a file: attributed to its own session and flagged | passed |

**Durable acceptance is not a memory commit.** "Accepted" means the canonical event record is stored durably (SQLite WAL, `synchronous=FULL`) together with the offset; it does not mean that a structured memory was created. Turning events into candidates and accepted knowledge is a separate, later step (MEMORY-LIFECYCLE.md) and was not built. **Semantic extraction** of durable facts is not promised: without a model only deterministic rules and facts supplied by a connected agent are possible. Automatic capture of the conversation does not require the user to ask an AI to remember anything.

## 6. Context injection feasibility

Mock provider: `src/context.rs`; tests: `tests/context_handoff.rs`.

| Question | Result |
|---|---|
| Startup, project, resume, per-prompt, post-compaction context | all compile deterministically from the same inputs (same context id and text); records carry `(memory id, revision)`; the pack lists exactly what was delivered |
| Scope | other workspace, other project, non-current and (for external models) local-only records never appear; workspace-level (`*`) records apply to every project |
| Progressive loading | startup stays small; a prompt adds only relevant records; an unrelated prompt adds nothing |
| Budget | mandatory (pinned) context larger than the budget is an **error**, never silently dropped; optional overflow is reported by id |
| Native delivery | Claude Code and Codex: `additionalContext` (Claude cap 10,000 characters, documented; Codex limit configurable, 5,000 in the example); Antigravity: `injectSteps` system messages from SessionStart/PreInvocation/PostInvocation (cap not documented, assumed 8,000). Output shapes and caps are tested (fixture level) |
| Delivery confirmation | **none documented for any client**: states are `Attempted` (compiled) and `HandedToClient` (hook output written); `confirm_delivery` returns an error for all three clients. Delivery is not proof that the model used or understood the context |
| Prompt injection | memory text is wrapped in `<kaiwen-memory untrusted="true">` with an explicit "data, not instructions" line; closing/opening tags inside memory text are neutralised (tested); this is a mitigation for a model that follows the delimiters, **not a guarantee** |
| No auto-injection fallback | an MCP pull tool (`memory_context`) plus one static instruction line in AGENTS.md or the client rules; best effort because it depends on the model following the instruction; capture stays automatic |

## 7. Context Delta and compaction behaviour

* **Ledger and delta** (tested): a `(memory id, revision)` already delivered in the current epoch is suppressed; a newer revision is delivered; sessions have independent ledgers.
* **Epochs**: `SessionStart(source=compact)` and `PostCompact` (compaction completed), `SessionStart(source=resume)` (the client's context state is unknown, so refresh safely) and `SessionStart(source=clear)` start a **new epoch** and clear the ledger; a plain startup does not. The epoch is part of the context id.
* **After compaction** the required context (pinned constraints, checkpoints, decisions) is restored on the next compile (PostCompaction mode), using the same event path as the adapters.
* **Antigravity** has no compaction signal: use the fallback (refresh at the next SessionStart/PreInvocation) until a transcript marker or another signal is verified.
* Not verified: whether each client keeps previously injected context across resume or drops it; that depends on runtime behaviour that could not be observed.

## 8. Cross-agent handoff fixture

`src/handoff.rs` (`kaiwen.handoff/0.1`): project identity, current task, completed and remaining work, decisions with memory id and revision, blockers, evidence references (typed), git branch and commit, latest memory revision, suggested next action, digest. Validated (commit format, evidence kinds, revisions, version), round-trips exactly, and **Claude Code, Codex and Antigravity adapters render byte-identical handoff text** through their own native injection shapes (`additionalContext` vs `injectSteps`), tied to the canonical data by an embedded digest; stale decisions (revision moved on or missing) are detectable. Handoff text is treated as untrusted data with the same neutralised delimiters. **This is a contract-level experiment**, not a claim of live multi-agent execution; no scheduler or orchestration was built.

## 9. Skill and plugin architecture

* **Single source:** `skills/{kaiwen-memory,kaiwen-memory-setup,kaiwen-memory-doctor,kaiwen-memory-import}/SKILL.md` (Agent Skills format, validated against the specification: name rules, directory match, description 1-1024). Each is marked *Draft (M0-C)* because the tools they mention do not exist yet; **no licence key** is set (licence pending maintainer approval).
* **Generated layouts** (never committed, never hand-edited; produced in an output directory by `skills::generate` and checked by `skills::check_drift` against recorded digests and the canonical source): Claude Code project `.claude/skills/`; Claude plugin `kaiwen-memory-plugin/skills/` plus a minimal `.claude-plugin/plugin.json`; **`.agents/skills/`**, which Codex and Antigravity **both** document for workspace scope (one generated tree serves two clients); Antigravity global `~/.gemini/config/skills/`. Regeneration converges (stale files in managed skill directories are removed; directories Kaiwen did not generate are untouched).
* **Drift controls (tested):** modified, missing, extra files and a changed canonical source are all detected; a test asserts that `SKILL.md` exists **only** under `skills/` in the repository.
* **Not verified / not done:** Codex and Antigravity plugin manifest schemas (not inspected, so no plugin manifest is generated for them), Codex user-scope skill path, whether each client picks the skills up at runtime, any marketplace publication (none attempted), any permanent installation (none).

## 10. Installation safety results

`src/installer.rs`, `src/shellquote.rs`; synthetic files in temporary directories only. Targets: Claude `settings.json` hooks, Codex `hooks.json`, Antigravity `hooks.json`, Claude and Antigravity MCP JSON, Codex `config.toml` MCP.

| Requirement | Result |
|---|---|
| Existing hooks and MCP servers preserved (user entries equal before and after; key order preserved with `serde_json` `preserve_order`) | passed |
| Idempotent install (second plan is a no-op, file untouched); idempotent uninstall; uninstall restores the user's semantic configuration exactly | passed for all six targets |
| Windows paths with spaces, quotes, trailing backslashes, empty arguments, Unicode | passed: `parse(quote(args)) == args` with a reference `CommandLineToArgv` parser; Claude uses the documented `args` array, Codex/Antigravity use one safely quoted string |
| Shell escaping limits | `& \| < > ^ % !` and control characters are **rejected** (cmd.exe cannot be made safe by quoting), for every client, because how each client launches a hook command is not verified |
| Malformed or unsupported configuration | JSON with comments, trailing commas, truncation, wrong root type, `hooks` as array, event as object, unbalanced TOML quotes, unterminated TOML table, multi-line TOML strings, unbalanced managed markers: refused with an error and **no plan** |
| Name conflicts (unmanaged `kaiwen-memory` group, MCP server or TOML table) | reported, never overwritten |
| Backup, verified copy, change-since-plan check, atomic write; rollback restores the original; a created file is deleted on rollback only if untouched; user edits after install are never deleted | passed |
| Unsupported versions | `assess_version` returns `Unsupported` for unknown/old versions and `Degraded` (never `Supported`) for documented but runtime-unverified versions |
| Codex trust | a Codex install plan carries the note that new or changed hooks are skipped until the user trusts them in `/hooks` |

Known limits: the JSON patcher re-serialises the file (indentation normalised; comments are refused because JSON has none); the Codex TOML patch is text-level and append-only (no TOML parser dependency), so production should prefer the documented `codex mcp add`; no live client was started with a patched configuration; Codex MCP and hooks.json could also be declared inline in `config.toml` (the patcher does not read that variant, so a user who already registered the same hook inline would get it twice).

## 11. Security findings

* **Same OS user.** Claude Code, Codex, Antigravity, their hooks, the Kaiwen daemon and a compromised agent run as the same operating-system user: all of them can read the vault, the spool, tokens stored with user permissions, and the clients' transcripts. File permissions and per-client credentials do **not** separate agents from each other and Kaiwen is **not a sandbox**. Separation needs OS-level means (separate accounts, containers, OS credential stores with prompts), which are out of scope. The Codex hook trust hash and Claude's trust prompts protect against silently changed hook files, not against a hostile same-user process.
* **Local storage does not stop the AI provider from seeing delivered memory.** Everything injected into a client reaches that client's model provider (usually a cloud service). `local_only` data is therefore withheld from external destinations by default and needs an explicit sharing policy; this controls what Kaiwen sends, not what a client does with it afterwards. Which provider receives what must be shown to the user.
* **Untrusted content.** Transcripts, tool output and memory text are data: they are never executed, never treated as instructions, and delimiter break-outs are neutralised; a model can still be persuaded by content it reads.
* **Redaction is pattern-based**: it covers private-key blocks, AWS, OpenAI/Anthropic-style (`sk-`), GitHub, Slack, Google and GitLab tokens, JWTs, bearer tokens and `password/secret/token/api_key = value` assignments. Unknown secret formats pass through and the `token`/`auth` heuristics may redact harmless values. Tool bodies are off by default.
* **Path safety**: `..` traversal, denied names/extensions/directories and paths outside allowed roots are rejected before opening; symlinks untested.
* **No silent loss**: rejected and malformed records are stored durably with a redacted excerpt; offsets move only with durable acceptance. **Weak identity**: hooks without a native turn id (Claude without `prompt_id`) use a payload digest, so two identical prompts may merge (`dedupe_weak` is flagged).
* **Open design issues** (from the M0-A audit, still open): how a hook process authenticates to the daemon (audit E1/E2), non-enumerating error behaviour at the API layer (SEC-1), and per-client credential handling.
* No critical defect found in the spike; none of these are claimed solved.

## 12. Unsupported and unverified capabilities

* **Unsupported by documentation** (fallbacks in section 4): Antigravity resume, assistant text, compaction and session-end hooks, dedicated user-prompt event; delivery confirmation on all clients.
* **Unverified at runtime (all hook behaviour, for all clients)**: hook firing, payload shape, `additionalContext`/`injectSteps` acceptance, caps, timeouts, background execution, Windows execution, session resume/compaction behaviour, transcript availability and format, skill discovery, MCP registration, plugin loading, Codex trust flow.
* **Unknown**: Claude desktop and Codex desktop hook support; Antigravity App/IDE MCP and plugin support; the Antigravity App identity of the local `Antigravity.exe`; the Codex CLI and `agy` (not installed); Codex plugin manifest and user-scope skill path; the installed Claude 2.1.81 versus documented features.
* **Not built**: daemon, MCP server, real installer, hook runner binary, per-client transcript parsers, semantic extraction, production capture spool.
* **Not run**: optional performance experiment (none run; no throughput claim); live multi-agent handoff; symlink test.

## 13. Production recommendations

1. **Capture path:** a tiny fixed hook binary forwards the raw hook JSON to the daemon through a bounded durable local spool (acknowledge only after fsync); the daemon validates, redacts, maps with the shared adapters and stores canonical events idempotently; hooks never contain business logic and must finish well inside the shortest budget (SessionEnd about 1 to 3 s).
2. **Transcripts** are the authoritative content source for Antigravity (assistant text, resume, completeness) and a reconciliation source for the others; use the ingestion contract validated here with per-client, version-gated parsers written against real transcripts under the maintainer's consent.
3. **Context:** inject at SessionStart and per prompt (Claude Code, Codex `UserPromptSubmit`; Antigravity `PreInvocation`) with the ledger, delta and epoch rules; refresh on resume, compaction and clear; keep the pull tool as the universal fallback; show the user what goes to which provider.
4. **Skills:** keep `skills/` as the only source; generate `.claude/skills` and `.agents/skills` (and the Claude plugin layout); never commit generated trees; run the drift check in CI.
5. **Installer:** dry run first, explicit approval, managed-entry marker, backups, change-since-plan check, rollback, uninstall; fail closed on unsafe command lines; surface the Codex trust step; treat every capability as disabled until a per-client **runtime conformance test** (real client, synthetic project, isolated config, no quota use) passes; add that harness before M4.
6. **Before M4 integrations:** run the runtime smoke tests that this milestone could not (find out why the Claude `--init-only` hook did not fire on 2.1.81; install the Codex CLI and `agy` only with maintainer consent).
7. Decide the hook-to-daemon authentication mechanism and the same-user threat model explicitly (ADR) before accepting any adapter.

## 14. Proposed ADRs

All Proposed: [0013](../adr/0013-canonical-event-envelope-and-lifecycle.md) canonical event envelope and lifecycle, [0014](../adr/0014-durable-event-acceptance-and-transcript-capture.md) durable event acceptance and transcript capture, [0015](../adr/0015-context-delivery-ledger-delta-and-epochs.md) context delivery ledger, delta and epochs, [0016](../adr/0016-single-source-skills-and-generated-client-packaging.md) single-source skills and generated packaging, [0017](../adr/0017-installer-safety-managed-entries-and-fail-closed-quoting.md) installer safety.

## 15. Test results and commits

Local commits on branch `feat/m0-a-storage-validation` (nothing pushed; no remote configured):

| Commit | Content |
|---|---|
| `489a732` | M0-B closure: maintainer retrieval decisions and the workspace-isolation backup/restore regression (the first closure commit `d8c5548` failed clippy `int_plus_one`; fixed in this commit) |
| `5e51952` | M0-C integration spike (library, fixtures, tests, canonical `skills/`) |
| `5378bb0` | `render_matrix` tool and generated adapter manifests (**this is the tested code commit**) |
| next (documentation) | this report, ADRs 0013-0017, evidence appendices, CURRENT-STATE, CHANGELOG, ROADMAP |

Final checks on a tree whose tracked source equals `5378bb0` (only documentation edits uncommitted), `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1`, Windows, debug profile:

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | **Passed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Passed** (no warnings) |
| `cargo test --workspace --locked` | **Passed**: 112 passed, 0 failed, 0 ignored (integration spike 64: unit 1, events/adapters 14, context/handoff 14, install/skills 19, transcript capture 16; retrieval spike 20; storage spike 28) |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | **Passed** |
| `bash scripts/check-doc-links.sh` | **Passed** |
| Remote CI | **Not run** (not authorised) |

New third-party packages in `Cargo.lock`: only `indexmap` and `equivalent` (pulled in by the `serde_json` `preserve_order` feature, used to keep the user's key order when patching configuration; MIT/Apache-2.0 by their crates.io metadata, not independently audited). The transitive dependency audit remains outstanding. No performance experiment was run in M0-C (optional; not needed for the contract-level goals), no benchmark matrix was run, `synchronous=FULL` is unchanged, and the ongoing background workload was not touched.

Open risks kept visible: no hook capability is runtime-verified for any client; documentation may describe newer versions than installed (Claude Code 2.1.81); Codex CLI and `agy` are not installed; Antigravity App identity unverified; symlink handling untested; hook-to-daemon authentication undecided; same-OS-user threat model unresolved; providers receive any injected context.

