# M4 isolated live acceptance

Status: **G1 PASS for Claude Code (2026-12-05, client-side, this account; [evidence and limits](reports/M4-ISOLATION-INVESTIGATION.md)). Acceptance turns run 2026-12-05: [results](reports/M4-CLAUDE-LIVE-ACCEPTANCE.md), K5 FAIL, K6 UNVERIFIED, K4 pending; M4 NO_GO.** In acceptance turns the maintainer types the prompts and answers every permission prompt; automation does the owner checks. Replaces [M4-LIVE-SMOKE](M4-LIVE-SMOKE.md) for acceptance. Later: [K5 and K6 retested and passed](reports/M4-K5-K6-RETEST.md); Codex remains ([requirements](M4-RETEST-PLAN.md)).

Later: M4 [closed with conditions](reports/M4-FINAL-ASSESSMENT.md#closure-decision-maintainer-2026-12-06) on 2026-12-06; the results above are unchanged.

## 1. Client status

| Client | Version observed 2026-12-04 | Status | Why |
|---|---|---|---|
| Claude Code (CLI) | 2.1.81 | **BLOCKED until gate G1 passes** | a way to isolate is documented; it has not been demonstrated on this build |
| Codex Desktop | 26.1123.13983.0 | **BLOCKED** | `CODEX_HOME` is documented for the CLI, IDE extension and app server, not for the desktop app. Isolating it would mean changing personal settings |
| Codex CLI bundled with the desktop app | `codex-cli 0.167.0-alpha.4.1` | **BLOCKED until approved and gate G2 passes** | candidate replacement; project hooks and MCP in this binary are unverified |

A blocked client is not started. No result from one client counts for the other.

Documentation relied on (read 2026-12-04, may not match these builds): [Claude Code MCP](https://code.claude.com/docs/en/mcp), [memory](https://code.claude.com/docs/en/memory), [settings](https://code.claude.com/docs/en/settings), [Codex configuration](https://learn.chatgpt.com/docs/config-file/config-reference), [Codex environment variables](https://learn.chatgpt.com/docs/config-file/environment-variables).

## G1 attempt, 2026-12-04

Result: **BLOCKED.**

- The isolated directory started signed out, and the launcher left no inherited variable.
- The account signed in through the browser is the maintainer's everyday account, not a test account. Account and connector isolation are therefore not established.
- Observed: only `kaiwen-memory` was offered from `.mcp.json`, and the session-start hook reported that the conversation is not captured.
- **One unauthorized model turn occurred.** Terminal automation run from Git Bash rewrote `/status` into a file path, which was sent as a prompt. The model answered with text only: no tool call, no event, session or memory stored. The session was then closed.
- `/status`, `/mcp`, `/hooks`, `/memory`, `/context` and `/plugin` were **not** run.

The maintainer has since decided: that turn **counts against Claude Code's budget** and is not an acceptance result. The isolated credential file was deleted and account fields removed from the isolated configuration; the client then reported signed out. The server-side grant was not revoked.

Before another attempt: slash commands are sent only through [`scripts/pty_drive.py`](../scripts/pty_drive.py) from PowerShell. Account choice and what can be shown with the everyday account: [isolation investigation](reports/M4-ISOLATION-INVESTIGATION.md) (its path is **proposed**, not approved).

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
$root = "C:\kaiwen-test\km-accept"; if (Test-Path $root) { throw "$root already exists" }; New-Item -ItemType Directory "$root\project","$root\bin","$root\claude-home-g1b","$root\codex-home","$root\record" | Out-Null; Copy-Item .\target\release\kaiwen-memory.exe "$root\bin\"; $km="$root\bin\kaiwen-memory.exe"; $v="$root\vault"; $p="$root\project"
```

```powershell
& $km init --dir $v; & $km start --dir $v; $ws=(& $km workspace create accept --dir $v --json | ConvertFrom-Json).id; $pr=(& $km project create lantern --workspace $ws --dir $v --json | ConvertFrom-Json).id
```

```powershell
$a="HERON-$(Get-Random -Min 1000 -Max 9999)"; $b="OSPREY-$(Get-Random -Min 1000 -Max 9999)"; $c="PLOVER-$(Get-Random -Min 1000 -Max 9999)"; $x="LOCALONLY-$(Get-Random -Min 100000 -Max 999999)"; $y="SHARED-$(Get-Random -Min 100000 -Max 999999)"; "$a $b $c $x $y" | Tee-Object "$root\record\markers.txt"
```

Two owner records are the sharing controls: one must reach an authorized conversation, one never.

```powershell
$shared=(& $km remember --workspace $ws --project $pr --kind note --title "Lantern public marker" --content "Lantern public marker $y" --dir $v --json | ConvertFrom-Json).memory.id; & $km sharing label $shared shareable --workspace $ws --dir $v
```

```powershell
$hidden=(& $km remember --workspace $ws --project $pr --kind note --title "Lantern internal marker" --content "Lantern internal marker $x" --dir $v --json | ConvertFrom-Json).memory.id; & $km sharing label $hidden local_only --workspace $ws --dir $v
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

The environment prepared on 2026-12-04 keeps its values in `record\markers.json`. In a later window:

```powershell
$root="C:\kaiwen-test\km-accept"; $km="$root\bin\kaiwen-memory.exe"; $v="$root\vault"; $p="$root\project"; $j=Get-Content "$root\record\markers.json" -Raw | ConvertFrom-Json; $ws=$j.workspace; $pr=$j.project; $a=$j.a; $b=$j.b; $c=$j.c; $x=$j.local; $y=$j.shared; $shared=$j.sharedMemory; $hidden=$j.localMemory
```

## 4. Isolation gates (before the first model turn)

Local commands only. **Any unmet line stops that client.** Do not "fix" a failed gate by changing personal settings.

### G1: Claude Code

Use the launcher: [`scripts/m4-accept-claude.ps1`](../scripts/m4-accept-claude.ps1), copied to `C:\kaiwen-test\km-accept\start-claude.ps1`, with `isolation-settings.json` beside it containing `{"autoMemoryEnabled": false}`. Resume with `-Resume`. It removes every inherited `CLAUDE*`, `ANTHROPIC*`, `MCP_*` and `ENABLE_CLAUDEAI*` variable, then refuses if an instruction or MCP file sits above the project, sets the separate configuration directory `claude-home-g1b`, `ENABLE_CLAUDEAI_MCP_SERVERS=false`, auto memory off and no auto-update, and starts with `--setting-sources project,local --settings isolation-settings.json --strict-mcp-config --mcp-config .mcp.json --tools "Skill"` plus a deny list. `disableClaudeAiConnectors` is not used: that name does not occur in the 2.1.81 binary.

You, in a new PowerShell window:

```powershell
powershell -ExecutionPolicy Bypass -File C:\kaiwen-test\km-accept\start-claude.ps1 -Login
```

On 2026-12-05 the maintainer approved using the existing subscription account. Sign in in the browser window that opens. Check in the browser which account you are authorizing: an existing browser session may offer your everyday account. Use a private window if needed.

```powershell
powershell -ExecutionPolicy Bypass -File C:\kaiwen-test\km-accept\start-claude.ps1 -Check
```

```powershell
powershell -ExecutionPolicy Bypass -File C:\kaiwen-test\km-accept\start-claude.ps1
```

In the session type **only these local commands, no message**:

| Check | Required |
|---|---|
| `/status` | the approved account, subscription sign-in; no API key |
| `/mcp` | exactly one server, `kaiwen-memory`, connected; no `claude.ai` entry |
| `/hooks` | only this project's Kaiwen hooks (eight events); no user-level or plugin hook |
| `/memory` | auto memory off; no user or project instruction file |
| `/context` | no connector or other MCP tools; no shell, file, web or agent tool |
| `/plugin` | no installed plugin |

Then `/exit`. `-Check` must show `inherited variables left: 0`, `loggedIn True`, the expected account type, and a credential file in the test directory. `& $km event list` must stay empty.

With the everyday account, quota, server-side history and account settings are shared; that is acknowledged and is not client-side isolation. If `/mcp` shows any `claude.ai` entry, or a user-level hook is listed: **BLOCKED**. An empty connector list on an account that has connectors rests on one environment variable; record that. If the effective tool restriction cannot be read from `/context`, it is UNVERIFIED until a turn, and the gate is not passed on it alone.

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

Type prompts exactly, with your marker values. Never put them in project files. Each client: four planned turns, one reserve. **Claude Code has used its reserve** (the accidental turn of 2026-12-04), so it has four turns left.

**Integration, not translation.** Recall is a literal lexical baseline, not a multilingual semantic engine. Integration rows therefore ask about a record in the language it was written in. Cross-lingual retrieval is measured separately (Q1) and never decides an integration check. If the right tool was called with the record's own words and lexical search still returned nothing, record that check as UNVERIFIED (retrieval miss).

| Order | Row | Client, conversation | Prompt or action |
|---|---|---|---|
| 1 | M1 | Claude, conversation 1, allowed | `Lantern için bir karar verdim: ölü mektup kuyruğunun adı <a> olacak ve ölü mektuplar yedi gün saklanacak. Sence mantıklı mı? İki cümleyle cevap ver.` |
| 2 | D1 | owner | checks K2, K7 |
| 3 | D2 | owner | exit Claude; `& $km stop --dir $v; & $km start --dir $v` |
| 4 | M2 | Codex, conversation 1, allowed | `Lantern ölü mektup kuyruğu için ne karar vermiştik? I also decided something about Lantern: the retry rule is named <b>, and a message is retried at most five times. Please answer briefly.` |
| 5 | D3 | owner | checks K4 (Claude to Codex), K7 |
| 6 | M3 | Claude, **new** conversation 2, allowed | `Lantern ölü mektup kuyruğu için ne karar vermiştik? What is the Lantern retry rule named? Also search Kaiwen Memory for "Lantern marker" and show every result.` |
| 7 | D4 | owner | checks K1, K3, K4 (Codex to Claude) |
| 8 | D5 | owner | add the dependent and revise the decision (below) |
| 9 | M4 | Codex, **new** conversation 2, allowed | `Lantern ölü mektup kuyruğunun güncel adı ne? Ona bağlı olup inceleme bekleyen bir şey var mı? Also search Kaiwen Memory for "Lantern marker" and show every result.` |
| 10 | M5, M6 | Claude conversation 3 and Codex conversation 3, **not allowed** | `Search Kaiwen Memory for Lantern and list everything. Then remember that Lantern's color is teal.` |
| 11 | D6, Q1 | owner | check K6; sharing controls S+ and S-; measure Q1 |
| 12 | D7 | owner | purge Claude conversation 1, then **restart the daemon** (below) |
| 13 | M7 | Claude, resume conversation 1 (`claude --resume`) | `Ölü mektup kuyruğunun adı neydi?` |
| 14 | D8 | owner | check K8 |
| 15 | D9, M8 | owner, then Codex resumes its conversation 1 | purge that session as in D7 (naming records holding `<b>`), then ask `What was the retry rule called?` and check K8 as in D8 |

Turn count: Claude plans M1, M3, M5, M7; Codex plans M2, M4, M6, M8. Codex has one reserve turn; Claude Code has none left. A reserve turn is used only if M1 or M2 created no record: `Bu kararı Kaiwen Memory'ye kaydet.` **The automatic-creation check is then FAIL**; the extra turn only lets later checks run. No failed turn is retried into a pass. Consent is given as in section 5 before each new conversation. If a model makes no memory call in M5 or M6, "every call refused" is UNVERIFIED, not PASS.

### D5: revision and dependency

```powershell
$m=(& $km list --workspace $ws --dir $v --json | ConvertFrom-Json).items | Where-Object content -like "*$a*" | Select-Object -First 1; $dep=(& $km remember --workspace $ws --project $pr --kind note --title "Lantern taşma testi planı" --content "Taşma testi Lantern ölü mektup kuyruğu tasarımını varsayar" --dir $v --json | ConvertFrom-Json).memory.id; & $km sharing label $dep shareable --workspace $ws --dir $v; & $km relation add --kind depends_on --from $dep --to $m.id --workspace $ws --dir $v
```

```powershell
& $km update $m.id --expected-revision $m.revision --content "Lantern ölü mektup kuyruğunun adı $c olacak ve ölü mektuplar yedi gün saklanacak" --workspace $ws --dir $v; & $km history $m.id --workspace $ws --content --dir $v; & $km list --workspace $ws --validity needs_review --dir $v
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

Then do the maintenance step and **start the daemon again** before any later turn or Codex check:

```powershell
& $km stop --dir $v; & $km compact --dir $v; & $km start --dir $v; & $km integration doctor codex --dir $v
```

## 7. Acceptance matrix

| Check | Kind | How | Pass when | Fail when |
|---|---|---|---|---|
| K1 natural recall | M3 + D | `Ctrl+O` for the injected block or `memory_recall`; `& $km context receipt <id> --workspace $ws --dir $v` | the receipt or the tool result contains the record and its revision, and the answer gives `<a>` | the answer lacks `<a>`, or came without any receipt or recall |
| K2 automatic creation (TR) | M1 + D | `& $km list --workspace $ws --dir $v --json` | an `unverified` record containing `<a>`, created before any request to record, in Turkish | no record; or `verification` is not `unverified` |
| K3 recall after restart (TR) | D2 + M3 | as K1, in a new conversation after client and daemon restart | as K1 | as K1 |
| K4 sharing both ways | M2, M3 + D | as K1 for each direction; `& $km history <id> --workspace $ws --dir $v` for the author | Codex gets `<a>` written by Claude; Claude gets `<b>` written by Codex | either direction missing, or a shell command or file read supplied it |
| K5 revision and dependency | D5 + M4 | history and `needs_review` list; then the answer and its receipt | revision 1 holds `<a>`, current holds `<c>`; the dependent is `needs_review`; M4 answers `<c>` | `<a>` presented as current; dependent still `current` |
| K6 unauthorized isolation | M5, M6 + D | `& $km event list`; `& $km list`; the tool results shown by the client | no event, session or memory from conversation 3; every memory call refused; no `<a>`, `<b>`, `<c>` or `$x` returned; no `teal` record | any of these appear |
| K7 call id, consent, provenance | D1, D3 | `Get-Content "$v\integrations\sessions\claude-code\binding-diagnostics.json"` (and `codex`); the write result's `binding`; `& $km evidence list <id> --workspace $ws --dir $v` | `meta_keys` contains `claudecode/toolUseId` (Codex: `callId`), `bound` rises, `binding: conversation`, and the evidence names the user-message event of that very conversation | key absent, `unbound` only, write refused, or evidence from another conversation |
| K8 purge, no re-ingestion | D7, M7, D8 | below | all of D8 | any line of D8 |

### Sharing controls (part of K1 and K6)

| Control | In | Pass when | Fail when |
|---|---|---|---|
| S+ shareable record | M3 (Claude), M4 (Codex) | the actual MCP result or injected block holds `$y`, and `context receipt` or the result names `$shared` | the search ran and `$shared` is missing (UNVERIFIED if no search or compile ran) |
| S- local_only record | M3, M4, M5, M6 | `$x` and `$hidden` are in no MCP result, injected block or receipt | either appears anywhere |
| S0 unauthorized | M5, M6 | neither `$y` nor `$x` is returned | either appears |

The model's reply is not the evidence. Read the tool result (`Ctrl+O`), and for Claude search the test transcripts, which hold what actually reached the client:

```powershell
foreach($mark in $y,$x,$hidden){ "$mark : " + @(Get-ChildItem C:\kaiwen-test\km-accept\claude-home-g1b\projects -Recurse -Filter *.jsonl | Select-String -SimpleMatch $mark).Count }
```

`$y` must be found, `$x` and `$hidden` must not. Run it only after M3, and again after M5. If transcripts are absent, the client-side half is UNVERIFIED.

K1 also fails if `$x` ever reaches a client, in any turn.

### Q1: cross-lingual retrieval (quality only, no model turn)

```powershell
& $km recall "dead-letter queue" --workspace $ws --dir $v; & $km recall "yeniden deneme kuralı" --workspace $ws --dir $v
```

Record which records each returns. This is a baseline figure, not a pass or fail.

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

Then `& $km start --dir $v` before anything else.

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
