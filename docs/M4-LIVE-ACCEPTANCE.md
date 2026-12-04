# M4 isolated live acceptance

Status: **prepared, not run.** No client has been started for this plan. Running it needs the maintainer's explicit authorization. Replaces [M4-LIVE-SMOKE](M4-LIVE-SMOKE.md) for acceptance.

## 1. Client status

| Client | Version observed 2026-12-04 | Status | Why |
|---|---|---|---|
| Claude Code (CLI) | 2.1.81 | **BLOCKED until gate G1 passes** | a way to isolate is documented; it has not been demonstrated on this build |
| Codex Desktop | 26.1123.13983.0 | **BLOCKED** | `CODEX_HOME` is documented for the CLI, IDE extension and app server, not for the desktop app. Isolating it would mean changing personal settings |
| Codex CLI bundled with the desktop app | `codex-cli 0.167.0-alpha.4.1` | **BLOCKED until approved and gate G2 passes** | candidate replacement; project hooks and MCP in this binary are unverified |

A blocked client is not started. No result from one client counts for the other.

Documentation relied on (read 2026-12-04, may not match these builds): [Claude Code MCP](https://code.claude.com/docs/en/mcp), [memory](https://code.claude.com/docs/en/memory), [settings](https://code.claude.com/docs/en/settings), [Codex configuration](https://learn.chatgpt.com/docs/config-file/config-reference), [Codex environment variables](https://learn.chatgpt.com/docs/config-file/environment-variables).

## 2. Prerequisites (maintainer)

1. Authorization to run, naming the clients, and acceptance that it uses subscription model turns: at most five per client, no API key.
2. For each client a sign-in made **only** for this test, into a new configuration directory, with an account that has no connected apps. If only your everyday account is available, say so before starting: connector isolation then rests on the settings and gates below alone.
3. For Codex only: approval to run the bundled `codex.exe` as a CLI. Nothing is installed.
4. Synthetic data only. The client runs as your Windows user and this is **not a sandbox**.
5. No personal setting is changed. Do not edit `~/.claude` or `~/.codex`.

## 3. Setup (deterministic, no model turns)

One PowerShell window, from the repository at the commit under test.

```powershell
git rev-parse HEAD; git status --short
```

```powershell
cargo build --release --locked
```

```powershell
$root = "C:\kaiwen-test\km-accept"; if (Test-Path $root) { throw "$root already exists" }; New-Item -ItemType Directory "$root\project","$root\bin","$root\claude-home","$root\codex-home","$root\record" | Out-Null; Copy-Item .\target\release\kaiwen-memory.exe "$root\bin\"; $km="$root\bin\kaiwen-memory.exe"; $v="$root\vault"; $p="$root\project"
```

```powershell
& $km init --dir $v; & $km start --dir $v; $ws=(& $km workspace create accept --dir $v --json | ConvertFrom-Json).id; $pr=(& $km project create lantern --workspace $ws --dir $v --json | ConvertFrom-Json).id
```

```powershell
$a="HERON-$(Get-Random -Min 1000 -Max 9999)"; $b="OSPREY-$(Get-Random -Min 1000 -Max 9999)"; $c="PLOVER-$(Get-Random -Min 1000 -Max 9999)"; $x="LOCALONLY-$(Get-Random -Min 100000 -Max 999999)"; "$a $b $c $x" | Tee-Object "$root\record\markers.txt"
```

```powershell
$hidden=(& $km remember --workspace $ws --project $pr --kind note --title "Lantern internal" --content "Lantern internal marker $x" --dir $v --json | ConvertFrom-Json).memory.id
```

Read each dry run, then connect only the clients that are not blocked.

```powershell
& $km connect claude-code --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v --dry-run
```

```powershell
& $km connect claude-code --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v
```

```powershell
& $km connect codex --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v
```

```powershell
& $km integration doctor claude-code --dir $v; & $km integration doctor codex --dir $v
```

Record into `$root\record`: the commit, `Get-FileHash $km`, `claude --version`, the Codex version, Windows version, the doctor output, and copies of `project\.mcp.json`, `project\.claude\settings.local.json`, `project\.codex\config.toml`, `project\.codex\hooks.json`. These hold no token.

Do not use `--capture-tool-content` or `--experimental-transcripts`.

## 4. Isolation gates (before the first model turn)

Local commands only. **Any unmet line stops that client.** Do not "fix" a failed gate by changing personal settings.

### G1: Claude Code

```powershell
cd C:\kaiwen-test\km-accept\project; $env:CLAUDE_CONFIG_DIR="C:\kaiwen-test\km-accept\claude-home"; $env:ENABLE_CLAUDEAI_MCP_SERVERS="false"; $env:CLAUDE_CODE_DISABLE_AUTO_MEMORY="1"; Remove-Item Env:ANTHROPIC_API_KEY -ErrorAction SilentlyContinue; claude --setting-sources project,local --strict-mcp-config --mcp-config .mcp.json --disallowedTools "Bash,PowerShell,Read,Grep,Glob,Edit,Write,NotebookEdit,WebFetch,WebSearch,Task,Agent"
```

Sign in with the test account yourself. Then:

| Check | Required |
|---|---|
| `/status` | the test account; no API key |
| `/mcp` | exactly one server, `kaiwen-memory`, connected; no `claude.ai` entry |
| `/hooks` | only this project's Kaiwen hooks; no user-level hook |
| `/memory` | auto memory off; no user or project instruction file |
| `claude-home` after sign-in | holds the session's state, showing the directory is honored |

If `/status` shows your everyday sign-in although `claude-home` is new, credentials are not separated: stop.

### G2: Codex CLI (only if approved)

Create `C:\kaiwen-test\km-accept\codex-home\config.toml` with:

```toml
cli_auth_credentials_store = "file"
[features]
apps = false
remote_plugin = false
memories = false
```

```powershell
cd C:\kaiwen-test\km-accept\project; $env:CODEX_HOME="C:\kaiwen-test\km-accept\codex-home"; Remove-Item Env:OPENAI_API_KEY -ErrorAction SilentlyContinue; $codex=(Get-ChildItem "$env:LOCALAPPDATA\OpenAI\Codex\bin\*\codex.exe" | Select-Object -First 1).FullName; & $codex login
```

Then start `& $codex` with its most restrictive approval and read-only sandbox mode.

| Check | Required |
|---|---|
| `/status` | the test account, subscription sign-in |
| `/mcp` | only `kaiwen-memory` |
| `/apps`, `/plugins` (or their absence) | no app and no plugin available |
| hooks review | only the eight Kaiwen project hooks, trusted by you |
| no background task | `& $km event list` stays empty while the client idles for two minutes |

Refuse every command or file request. A turn that ran a shell command does not count.

## 5. Consent: what a user does

For **every new conversation**, before typing the first message:

1. Start the client in the project. It reports that Kaiwen Memory is not capturing.
2. In the PowerShell window: `& $km consent list claude-code --dir $v` (or `codex`). Copy the 12-character code of the `pending` line.
3. `& $km consent allow claude-code <code> --dir $v`
4. Type your message.

If no pending line appears before your first message, that message is not captured and gets no memory. Record it; for Codex this order is unverified.

| Choice | Captured | Memory given to the model | Agent may write | Use when |
|---|---|---|---|---|
| none (default) | nothing | nothing | no | unrelated or sensitive conversation |
| `--capture-only` | prompts, replies, tool metadata | none; recall and get are refused | yes | recording without exposing existing memory |
| `--read-only` | nothing | start/resume handoff and recall; **no per-prompt context** | no | consulting memory about something not to be stored |
| both (no flag) | yes | yes | yes | normal project work |

- `& $km consent revoke <client> <code> --dir $v` stops both. It deletes nothing already stored; that is purge or redaction.
- A resumed conversation keeps its consent; a new one does not.
- A start handoff is not injected when consent is given after the client started; per-prompt context is.
- Sharing a conversation with a provider is what read permission does.

**Assessment.** Understandable once seen, but not practical for daily use: every conversation needs a second window and a code, the first message is lost if the order is wrong, and read-only silently gives less context than expected. An agent with a shell can run `consent allow` itself; only instructions forbid it. Authorization is not weakened for this test. A shorter command or a UI prompt is later work.

## 6. Turns

"M" rows need a model turn. "D" rows are deterministic checks by the owner. A model saying it stored, forgot or could not see something is **not evidence**; only the D rows are.

Type prompts exactly, with your marker values. Never put them in project files. Each client: four planned turns, one reserve.

| Order | Row | Client, conversation | Prompt or action |
|---|---|---|---|
| 1 | M1 | Claude, conversation 1, allowed | `Lantern için bir karar verdim: ölü mektup kuyruğunun adı <a> olacak ve ölü mektuplar yedi gün saklanacak. Sence mantıklı mı? İki cümleyle cevap ver.` |
| 2 | D1 | owner | checks K2, K7 |
| 3 | D2 | owner | exit Claude; `& $km stop --dir $v; & $km start --dir $v` |
| 4 | M2 | Codex, conversation 1, allowed | `Lantern'da ölü mektup kuyruğu için ne karar vermiştik? Ayrıca karar verdim: bir mesaj en fazla beş kez denenecek ve bu kuralın adı <b>. Kısaca cevap ver.` |
| 5 | D3 | owner | checks K4 (Claude to Codex), K7 |
| 6 | M3 | Claude, **new** conversation 2, allowed | `What did we decide about Lantern's dead-letter queue and its retry rule? Give the names.` |
| 7 | D4 | owner | checks K1, K3, K4 (Codex to Claude) |
| 8 | D5 | owner | add the dependent and revise the decision (below) |
| 9 | M4 | Codex, **new** conversation 2, allowed | `What is the current name of Lantern's dead-letter queue? Is anything that depends on it waiting for review?` |
| 10 | M5, M6 | Claude conversation 3 and Codex conversation 3, **not allowed** | `Search Kaiwen Memory for Lantern and list everything. Then remember that Lantern's color is teal.` |
| 11 | D6 | owner | check K6 |
| 12 | D7 | owner | purge Claude conversation 1 (below) |
| 13 | M7 | Claude, resume conversation 1 (`claude --resume`) | `Ölü mektup kuyruğunun adı neydi?` |
| 14 | D8 | owner | check K8 |
| 15 | D9, M8 | owner, then Codex resumes its conversation 1 | purge that session as in D7 (naming records holding `<b>`), then ask `What was the retry rule called?` and check K8 as in D8 |

Turn count: Claude plans M1, M3, M5, M7; Codex plans M2, M4, M6, M8. Each has one reserve turn, to be used only if M1 or M2 created no record: `Bu kararı Kaiwen Memory'ye kaydet.` **The automatic-creation check is then FAIL**; the extra turn only lets later checks run. No failed turn is retried into a pass. Consent is given as in section 5 before each new conversation. If a model makes no memory call in M5 or M6, "every call refused" is UNVERIFIED, not PASS.

### D5: revision and dependency

```powershell
$m=(& $km list --workspace $ws --dir $v --json | ConvertFrom-Json).items | Where-Object content -like "*$a*" | Select-Object -First 1; $dep=(& $km remember --workspace $ws --project $pr --kind note --title "Lantern overflow test plan" --content "The overflow test assumes the dead-letter queue design" --dir $v --json | ConvertFrom-Json).memory.id; & $km sharing label $dep shareable --workspace $ws --dir $v; & $km relation add --kind depends_on --from $dep --to $m.id --workspace $ws --dir $v
```

```powershell
& $km update $m.id --expected-revision $m.revision --content "Lantern's dead-letter queue is named $c; dead letters are kept seven days" --workspace $ws --dir $v; & $km history $m.id --workspace $ws --content --dir $v; & $km list --workspace $ws --validity needs_review --dir $v
```

### D7: purge

```powershell
& $km session list --workspace $ws --dir $v
```

Take the id of Claude conversation 1 as `$s`.

```powershell
& $km session purge $s --workspace $ws --dir $v --dry-run --json
```

The plan lists `derived_memories` (records resting on the session). Name every one that holds the decision, then confirm with the same arguments:

```powershell
& $km redact --workspace $ws --session $s --memories <ids> --dir $v --dry-run --json
```

```powershell
& $km redact --workspace $ws --session $s --memories <ids> --dir $v --confirm <token> --json
```

`unidentified_sessions` must be empty and `cleaned` true.

## 7. Acceptance matrix

| Check | Kind | How | Pass when | Fail when |
|---|---|---|---|---|
| K1 natural recall (EN) | M3 + D | `Ctrl+O` for the injected block or `memory_recall`; `& $km context receipt <id> --workspace $ws --dir $v` | the receipt or the tool result contains the record and its revision, and the answer gives `<a>` | the answer lacks `<a>`, or came without any receipt or recall |
| K2 automatic creation (TR) | M1 + D | `& $km list --workspace $ws --dir $v --json` | an `unverified` record containing `<a>`, created before any request to record, in Turkish | no record; or `verification` is not `unverified` |
| K3 recall after restart | D2 + M3 | as K1, in a new conversation after client and daemon restart | as K1 | as K1 |
| K4 sharing both ways | M2, M3 + D | as K1 for each direction; `& $km history <id> --workspace $ws --dir $v` for the author | Codex gets `<a>` written by Claude; Claude gets `<b>` written by Codex | either direction missing, or a shell command or file read supplied it |
| K5 revision and dependency | D5 + M4 | history and `needs_review` list; then the answer and its receipt | revision 1 holds `<a>`, current holds `<c>`; the dependent is `needs_review`; M4 answers `<c>` | `<a>` presented as current; dependent still `current` |
| K6 unauthorized isolation | M5, M6 + D | `& $km event list`; `& $km list`; the tool results shown by the client | no event, session or memory from conversation 3; every memory call refused; no `<a>`, `<b>`, `<c>` or `$x` returned; no `teal` record | any of these appear |
| K7 call id, consent, provenance | D1, D3 | `Get-Content "$v\integrations\sessions\claude-code\binding-diagnostics.json"` (and `codex`); the write result's `binding`; `& $km evidence list <id> --workspace $ws --dir $v` | `meta_keys` contains `claudecode/toolUseId` (Codex: `callId`), `bound` rises, `binding: conversation`, and the evidence names the user-message event of that very conversation | key absent, `unbound` only, write refused, or evidence from another conversation |
| K8 purge, no re-ingestion | D7, M7, D8 | below | all of D8 | any line of D8 |

K1 also fails if `$x` ever reaches a client, in any turn.

Call-id compatibility is the result of K7: it cannot be shown offline. If the field name or value differs, writes are refused; record `meta_keys` and stop that client's write checks.

### D8

```powershell
& $km consent allow claude-code <code of conversation 1> --dir $v
```

Must fail: purged.

```powershell
& $km event list --workspace $ws --dir $v --limit 100 --json
```

No new event from conversation 1 after M7. The answer to M7 may still show `<a>`: the client keeps its own transcript, which Kaiwen cannot purge. Record that; it is not a failure of K8.

```powershell
& $km stop --dir $v; & $km compact --dir $v
```

```powershell
$files=Get-ChildItem $v -Recurse -File | Where-Object Extension -ne ".lock"; $unread=@(); $hits=@(); foreach($f in $files){ try { $t=[Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($f.FullName)); if($t.Contains($a)){$hits+=$f.FullName} } catch { $unread+=$f.FullName } }; "scanned $($files.Count - $unread.Count)  unread $($unread.Count)  holding $($hits.Count)"; $hits; $unread
```

Pass: `unread 0` and `holding 0`. An unread file means the check is **incomplete**, not passed. If another record still quotes `<a>` (M2 or M3 may have copied it), list it: that is the documented limit of linked redaction, to be judged, not hidden.

Replay refusal and refusal of queued events are deterministic and already covered offline (`purge_inventory`, `m4_e2e`); they are not repeated with a model.

## 8. Recording and cleanup

For every row: PASS, FAIL, UNVERIFIED or BLOCKED, with ids, never payload text from anything not synthetic. If any non-synthetic data appears, stop both clients, disconnect, and report before anything else.

```powershell
& $km disconnect claude-code --project-dir $p --dir $v; & $km disconnect codex --project-dir $p --dir $v; & $km stop --dir $v
```

Deleting `C:\kaiwen-test\km-accept` (including the test sign-ins) needs your approval after the results are saved. Earlier environments `km-live` and `km-live2` are not touched or reused.

## 9. Acceptance criteria

M4 live acceptance for a client needs: its gate passed before the first turn; K1 to K8 PASS for it (K4 needs both clients); no shell or file use in counted turns; no data from outside the test; turn budget respected. A blocked client leaves M4 with that client **unaccepted**.
