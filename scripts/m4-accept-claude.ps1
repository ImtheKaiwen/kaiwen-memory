# Isolated Claude Code launcher for M4 live acceptance (gate G1).
#   -Login   sign in the test account (you do this yourself)
#   -Check   print isolation facts; no session, no model turn
#   -Resume  choose an earlier test conversation (row M7)
#   (none)   start the interactive session
param([switch]$Login, [switch]$Check, [switch]$Resume)

$root = "C:\kaiwen-test\km-accept"

# Nothing inherited from another client or session: no token, key, endpoint or flag.
Get-ChildItem Env: | Where-Object Name -match '^(CLAUDE|ANTHROPIC|MCP_|ENABLE_CLAUDEAI)' |
    ForEach-Object { Remove-Item "Env:$($_.Name)" -ErrorAction SilentlyContinue }

$env:CLAUDE_CONFIG_DIR = "$root\claude-home"
$env:ENABLE_CLAUDEAI_MCP_SERVERS = "false"
$env:CLAUDE_CODE_DISABLE_AUTO_MEMORY = "1"
$env:DISABLE_AUTOUPDATER = "1"
Set-Location "$root\project"

if ($Login) { claude auth login; return }

if ($Check) {
    $allowed = "CLAUDE_CONFIG_DIR", "ENABLE_CLAUDEAI_MCP_SERVERS", "CLAUDE_CODE_DISABLE_AUTO_MEMORY"
    $left = @(Get-ChildItem Env: | Where-Object { $_.Name -match '^(CLAUDE|ANTHROPIC|MCP_|ENABLE_CLAUDEAI)' -and $_.Name -notin $allowed })
    "inherited variables left: $($left.Count) $($left.Name -join ' ')"
    "version    $(claude --version)"
    # only these fields: never print the account address or any identifier
    $s = claude auth status | ConvertFrom-Json
    "loggedIn   $($s.loggedIn)"
    "authMethod $($s.authMethod)"
    "provider   $($s.apiProvider)"
    "plan       $($s.subscriptionType)"
    "credential file in the test directory: $(Test-Path "$root\claude-home\.credentials.json")"
    "--- claude mcp list"
    claude mcp list
    return
}

$extra = @(); if ($Resume) { $extra += "--resume" }
claude @extra --setting-sources project,local `
    --settings "$root\isolation-settings.json" `
    --strict-mcp-config --mcp-config .mcp.json `
    --tools "Skill" `
    --disallowedTools "Bash,PowerShell,Read,Grep,Glob,Edit,Write,NotebookEdit,WebFetch,WebSearch,Task,Agent"
