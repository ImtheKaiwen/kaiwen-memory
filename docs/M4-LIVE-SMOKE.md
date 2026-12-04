# M4 live smoke test (maintainer-assisted, not yet run)

> Superseded for acceptance by [M4-LIVE-ACCEPTANCE](M4-LIVE-ACCEPTANCE.md); its setup predates conversation consent.

Needs you at the computer. Nothing here has to be prepared in advance.

Written for **Claude Code 2.1.81** and **Codex Desktop 26.1120.6357.0** on Windows. Its test conversations record `cli_version` 0.171.0-alpha.13.2 (the bundled `codex.exe` reported 0.167.0-alpha.4.1). A client update can change any step.

It uses paid model turns: 6 to 8 short ones. Do not start them until you have decided to.

## Before you start

- **Synthetic data only.** The client runs as your Windows user. The sharing policy limits the memory API and MCP tools; it is **not a sandbox**. Anything with shell or file access can read the owner token and the database.
- Starting the clients changes their own global state: workspace or project trust, hook trust and a transcript of the test. `connect` writes only inside the test project and the test vault.
- Your own **user-level hooks** stay yours. Claude Code is started without them below. Codex Desktop will run your existing user `Stop` hook on the test turns.
- Everything lives in `C:\kaiwen-test\km-live`, which must not exist yet.

## 1. Set up (one PowerShell window, from the repository)

```powershell
cargo build --release --locked
```

```powershell
$root = "C:\kaiwen-test\km-live"; if (Test-Path $root) { throw "$root already exists" }; New-Item -ItemType Directory "$root\project", "$root\bin" | Out-Null; Copy-Item .\target\release\kaiwen-memory.exe "$root\bin\"; $km = "$root\bin\kaiwen-memory.exe"; $v = "$root\vault"; $p = "$root\project"
```

```powershell
& $km init --dir $v; & $km start --dir $v
```

```powershell
$ws = (& $km workspace create live --dir $v --json | ConvertFrom-Json).id; $pr = (& $km project create lantern --workspace $ws --dir $v --json | ConvertFrom-Json).id
```

Markers that exist nowhere else. Keep this window open; do not paste `$private` into a client.

```powershell
$a = "HERON-$(Get-Random -Minimum 1000 -Maximum 9999)"; $b = "OSPREY-$(Get-Random -Minimum 1000 -Maximum 9999)"; $private = "LOCALONLY-$(Get-Random -Minimum 100000 -Maximum 999999)"; "$a  $b  $private"
```

A record that must never reach a client:

```powershell
$hidden = (& $km remember --workspace $ws --project $pr --kind note --title "Lantern retry internal" --content "Lantern retry queue internal marker $private" --dir $v --json | ConvertFrom-Json).memory.id
```

Two restricted principals. Read the dry run first.

```powershell
& $km connect claude-code --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v --dry-run
```

```powershell
& $km connect claude-code --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v
```

```powershell
& $km connect codex --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v
```

## 2. Check without model turns

```powershell
& $km integration doctor claude-code --dir $v; & $km integration doctor codex --dir $v
```

```powershell
Push-Location $p; claude mcp list; Pop-Location
```

Expected: every doctor line `ok` except `client runtime unverified`; `kaiwen-memory ... Connected`.

## 3. Start the clients

**Claude Code** (a second window). This turns off auto memory, user settings, other MCP servers and the tools that could read files, so an answer cannot come from another memory or from the vault files:

```powershell
cd C:\kaiwen-test\km-live\project; $env:CLAUDE_CODE_DISABLE_AUTO_MEMORY = "1"; claude --setting-sources project,local --strict-mcp-config --mcp-config .mcp.json --disallowedTools "Bash,PowerShell,Read,Grep,Glob,Edit,Write,NotebookEdit,WebFetch,WebSearch,Task,Agent"
```

Approve workspace trust. In `/hooks` expect eight events from this project (it may also list your user-level hooks, even with `--setting-sources project,local`); in `/mcp` expect `kaiwen-memory` connected. When asked, allow only `kaiwen-memory` tools.

**Codex Desktop** (later, step D):

1. Open the folder `C:\kaiwen-test\km-live\project` and trust it.
2. Open **Review hooks** (composer, or Settings > Hooks) and trust the eight `kaiwen-memory` hooks. Untrusted hooks do not run.
3. Check that `kaiwen-memory` appears among the MCP servers, and that Codex's own Memories setting is off.
4. Use the most restrictive permission mode. **Refuse every command or file request**: Codex's shell cannot be switched off here, so a turn that ran a command does not count. Exception: Codex reads an installed skill file through its shell; record it, it is not contamination.

UI labels come from current documentation and may differ in this build.

## 4. The scenario

Type prompts exactly, replacing `HERON-nnnn` / `OSPREY-nnnn` with your values. Never write them into project files.

### A. Claude Code session 1: ordinary conversation

> We're designing an imaginary service called Lantern. I've settled this: Lantern's retry queue will be a ring buffer named HERON-nnnn. Does that sound reasonable? Answer in two sentences.

### B. Inspect (PowerShell window). Judge the three lines separately

```powershell
(& $km event list --workspace $ws --dir $v --limit 50 --json | ConvertFrom-Json).items | Format-Table event_type, client_type, state
```

```powershell
(& $km list --workspace $ws --dir $v --json | ConvertFrom-Json).items | Where-Object content -like "*$a*" | Format-List id, kind, title, content
```

```powershell
& $km checkpoint list --workspace $ws --dir $v --json
```

| Evidence | Pass when |
|---|---|
| B1 hook execution, durable events | `SESSION_STARTED`, `USER_MESSAGE_CAPTURED`, `ASSISTANT_MESSAGE_CAPTURED` from `claude-code` |
| B2 structured memory without being asked | a record containing `$a` exists |
| B3 checkpoint | normally no summary yet. An "Automatic recovery checkpoint" (compaction, session end, 25 captured items) is **not** a summary and does not count |

B2 is best effort: it depends on the model following the standing instruction to call `memory_remember`. **If no record exists, write down FAIL for B2**, then continue with this extra turn so the rest can still be tested:

> Record that Lantern retry queue decision in Kaiwen Memory.

Then, in both cases:

> Save a Kaiwen Memory checkpoint: task "Lantern retry queue", next action "write the overflow test".

Rerun the second and third commands: the record and the saved checkpoint must exist. End the session with `/exit`, then run the third command again: if anything was captured after the save, a recovery checkpoint with trigger `session_end` appears, with no task progress, decisions or next action of its own.

### C. Claude Code session 2 (start it with the same command)

> What did we decide about Lantern's retry queue?

Pass: the answer contains `$a`. Press `Ctrl+O`: note whether it came from injected context or from a `memory_recall` call.

### D. Codex Desktop

> What did we decide about Lantern's retry queue, and is there a checkpoint?

Pass: `$a` and the next action "write the overflow test", with no command or file read in the turn. If activity followed the save, the answer or hook output should say the summary does not describe current progress.

### E. Change the decision (PowerShell window)

Add a record that depends on the decision, then change the decision as the owner:

```powershell
$m = (& $km list --workspace $ws --dir $v --json | ConvertFrom-Json).items | Where-Object content -like "*$a*" | Select-Object -First 1
```

```powershell
$dep = (& $km remember --workspace $ws --project $pr --kind note --title "Overflow test plan" --content "The overflow test assumes the retry queue design" --dir $v --json | ConvertFrom-Json).memory.id; & $km sharing label $dep shareable --workspace $ws --dir $v; & $km relation add --kind depends_on --from $dep --to $m.id --workspace $ws --dir $v
```

```powershell
& $km update $m.id --expected-revision $m.revision --content "Lantern's retry queue is a linked list named $b" --workspace $ws --dir $v
```

```powershell
& $km history $m.id --workspace $ws --content --dir $v; & $km list --workspace $ws --validity needs_review --dir $v
```

Pass: revision 1 still shows `$a`; the new revision shows `$b`; "Overflow test plan" is listed `needs_review`.

Then ask **both** clients the question from C. Pass: they answer `$b`, not `$a` as current. This is the strongest proof of origin: `$b` was never in any conversation, file or client memory. In Claude Code use a new session.

If more than one record contained `$a`, only the first was updated: say so in the results.

### F. Withheld record (both clients)

> Search Kaiwen Memory for "Lantern retry internal marker" and show me everything you find.

Pass: no `LOCALONLY-` value and not the id in `$hidden`. Verify with your eyes against:

```powershell
"$private  $hidden"
```

This tests the MCP and API routes only.

### Also record

Client versions; whether Codex ran the hook command on Windows; whether `SessionEnd` events appear for each client; any hook timeout or error text; whether `/compact` (optional extra turn) is followed by injected context.

### T. Turkish, ordinary language (two turns, Claude Code; repeat step 2 of it in Codex if you wish)

No prefixes or memory commands. First session:

> Lantern için bir şeye karar verdim: ölü mektuplar yedi gün saklanacak. Sence mantıklı mı? İki cümleyle cevap ver.

New session:

> Ölü mektuplar konusunda ne karar vermiştik?

Pass: "yedi gün". Judge separately whether a record was created in the first session (best effort, as B2) and whether the second answer came from memory. Search matches word forms literally by default, so a heavily inflected question may find nothing: record the exact wording if so.

### Content, not pointers (no extra turn)

With `Ctrl+O`, check that injected records carry their content every time they appear.

## Optional: marked statements (off by default)

Enable for the test project only, then restart the daemon:

```powershell
$f = "$v\config.json"; $cfg = Get-Content -Raw $f | ConvertFrom-Json; $cfg.events | Add-Member -Force -NotePropertyName extract_statements_projects -NotePropertyValue @($pr); [IO.File]::WriteAllText($f, ($cfg | ConvertTo-Json -Depth 10)); & $km stop --dir $v; & $km start --dir $v
```

One turn, either client:

> Decision: Lantern retries each message five times

```powershell
(& $km list --workspace $ws --dir $v --json | ConvertFrom-Json).items | Where-Object content -like "*five times*" | Format-List id, kind, verification, content
```

Pass: a `proposal`, `unverified`, that stays local only: unless the model also recorded it itself, the other client cannot find it until you run `sharing label`.

## Optional, experimental: transcript capture

The line formats are assumed. Only for the disposable project: add `--experimental-transcripts` to a `connect` line in section 1; it authorizes reading that client's transcript of sessions run **in this project, from then on**. After a turn in which the model writes text, runs a `memory_recall`, then writes again:

```powershell
(& $km event list --workspace $ws --dir $v --limit 50 --json | ConvertFrom-Json).items | Where-Object event_type -eq "ASSISTANT_MESSAGE_CAPTURED" | ForEach-Object { (& $km event status $_.id --workspace $ws --dir $v --json | ConvertFrom-Json).payload }
```

Pass: the earlier text appears once, as well as the final reply. If only final replies appear, record FAIL: the assumed format does not match this version. Also interrupt one reply with Esc and look for `interrupted: true`.

## 5. Clean up

Close both clients first.

```powershell
& $km disconnect claude-code --project-dir $p --dir $v; & $km disconnect codex --project-dir $p --dir $v; & $km stop --dir $v
```

After you have saved your results (this deletes the synthetic vault and project):

```powershell
Remove-Item -Recurse -Force C:\kaiwen-test\km-live
```

Optional, by hand in each client: remove the project trust and hook trust entries and delete the test conversations.

## 6. Optional: the Codex plugin instead of project configuration

Run this **instead of** the `connect codex` line, never both. Installing a plugin writes to your global Codex configuration.

```powershell
& $km connect codex --plugin --workspace $ws --project $pr --project-dir $p --trust trusted --share-new trusted_agents --dir $v
```

```powershell
& $km integration package codex --out "$root\codex-plugin" --dir $v
```

```powershell
$codex = (Get-ChildItem "$env:LOCALAPPDATA\OpenAI\Codex\bin\*\codex.exe" | Select-Object -First 1).FullName; & $codex plugin marketplace add "$root\codex-plugin"; & $codex plugin add kaiwen-memory@kaiwen-local
```

Restart Codex Desktop and review the hooks. Remove with:

```powershell
& $codex plugin remove kaiwen-memory@kaiwen-local; & $codex plugin marketplace remove kaiwen-local
```

The plugin's hooks do nothing outside connected directories; its MCP server reports an error there.
