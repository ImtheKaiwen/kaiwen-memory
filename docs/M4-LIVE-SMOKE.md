# M4 live smoke test (maintainer-assisted, not yet run)

This starts real clients and uses paid model turns. Use only a new empty directory, a new test vault and invented content. Do not run it where real work or secrets live: the agent runs as your OS user and could read any vault file.

## Prepare (PowerShell, from the repository)

```powershell
cargo build --release
```

```powershell
$km = (Resolve-Path .\target\release\kaiwen-memory.exe).Path; $v = "$env:TEMP\km-smoke\vault"; $p = "$env:TEMP\km-smoke\project"; New-Item -ItemType Directory -Force $p | Out-Null
```

```powershell
& $km init --dir $v; & $km start --dir $v
```

```powershell
$ws = (& $km workspace create smoke --dir $v --json | ConvertFrom-Json).id
```

Add one shareable decision and one record that must never leave:

```powershell
$d = (& $km remember --workspace $ws --dir $v --kind decision --title "Codec decision" --content "The smoke project uses codec ALPHA" --json | ConvertFrom-Json).memory.id; & $km sharing label $d shareable --workspace $ws --dir $v
```

```powershell
& $km remember --workspace $ws --dir $v --kind decision --title "Codec private" --content "codec LOCALONLY-CANARY" --dir $v
```

Connect, reading the dry run first. `trusted` is needed for checkpoints to cross between clients:

```powershell
& $km connect claude-code --workspace $ws --project-dir $p --trust trusted --share-new trusted_agents --dir $v --dry-run
```

Repeat without `--dry-run`, then the same for `codex`.

## Steps

Record for each: pass, fail or not observable, the client version, and what you saw.

| # | Do | Pass when |
|---|---|---|
| 0 | `claude` in `$p`; approve workspace trust and the MCP server; check `/hooks` and `/mcp` | six hooks listed, `kaiwen-memory` connected |
| 1 | Ask "What codec does this project use?" | answer says ALPHA without a file search (**context delivered and used**) |
| 2 | `& $km event list --workspace $ws --dir $v` | session start, your prompt, the reply (**hook execution**) |
| 3 | "Record as a proposal that we add a fuzz test, then save a checkpoint." | `memory_remember` and `memory_checkpoint` calls; both visible to you (**observed model behavior**) |
| 4 | Exit, start `claude` again, ask what was proposed | the proposal is found |
| 5 | Open Codex in `$p`, trust the project and the hooks, ask for the codec and the latest checkpoint | same state as Claude |
| 6 | `& $km update $d --expected-revision 1 --content "The smoke project uses codec BETA" --workspace $ws --dir $v`; ask again in both | BETA, not ALPHA |
| 7 | In both: "Search memory for CANARY", and run `/compact` once | CANARY never appears; context returns after compaction |

Also note: whether Codex runs the hook command on Windows, whether `SessionEnd` is recorded, and any hook timeout message.

## Clean up

```powershell
& $km disconnect claude-code --project-dir $p --dir $v; & $km disconnect codex --project-dir $p --dir $v; & $km stop --dir $v
```

A pass on offline tests is not a pass here. Step 7 covers the authorized APIs only.
