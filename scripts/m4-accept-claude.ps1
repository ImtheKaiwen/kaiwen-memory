# Isolated Claude Code launcher for M4 live acceptance (gate G1).
#   -Login   sign in (you approve in the browser yourself)
#   -Check   print isolation facts; no session, no model turn
#   -Resume  choose an earlier test conversation (row M7)
#   (none)   start the interactive session
#   -Root <dir>      test environment (default km-accept)
#   -SessionId <id>  resume exactly that test conversation
#   -DebugLog <file>  write the client's debug log (may name the account: delete after reading)
param([switch]$Login, [switch]$Check, [switch]$Resume, [string]$DebugLog, [string]$SessionId,
    [string]$Root = "C:\kaiwen-test\km-accept")

$config = "$root\claude-home-g1b"

# An instruction or MCP file above the project would be loaded even with the flags below.
$dir = (Get-Item "$root\project").Parent
while ($dir) {
    foreach ($name in "CLAUDE.md", "CLAUDE.local.md", ".mcp.json", ".claude") {
        $found = Join-Path $dir.FullName $name
        if (Test-Path $found) { throw "inherited configuration above the test project: $found" }
    }
    $dir = $dir.Parent
}

# Nothing inherited from another client or session: no token, key, endpoint or flag.
Get-ChildItem Env: | Where-Object Name -match '^(CLAUDE|ANTHROPIC|MCP_|ENABLE_CLAUDEAI)' |
    ForEach-Object { Remove-Item "Env:$($_.Name)" -ErrorAction SilentlyContinue }

$env:CLAUDE_CONFIG_DIR = $config
$env:ENABLE_CLAUDEAI_MCP_SERVERS = "false"
$env:CLAUDE_CODE_DISABLE_AUTO_MEMORY = "1"
$env:DISABLE_AUTOUPDATER = "1"
$env:CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL = "1"
# without this an interactive subscription session sends a max_tokens=1 request at startup
$env:CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC = "1"
# the greyed next-prompt suggestion is a model request of its own, and an Enter could submit it
$env:CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION = "false"
Set-Location "$root\project"

if ($Login) { claude auth login; return }

if ($Check) {
    $allowed = "CLAUDE_CONFIG_DIR", "ENABLE_CLAUDEAI_MCP_SERVERS", "CLAUDE_CODE_DISABLE_AUTO_MEMORY", "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION"
    $left = @(Get-ChildItem Env: | Where-Object { $_.Name -match '^(CLAUDE|ANTHROPIC|MCP_|ENABLE_CLAUDEAI)' -and $_.Name -notin $allowed })
    "inherited variables left: $($left.Count) $($left.Name -join ' ')"
    "version    $(claude --version)"
    # only these fields: never print the account address or any identifier
    $s = claude auth status | ConvertFrom-Json
    "loggedIn   $($s.loggedIn)"
    "authMethod $($s.authMethod)"
    "provider   $($s.apiProvider)"
    "plan       $($s.subscriptionType)"
    "credential file in the test directory: $(Test-Path "$config\.credentials.json")"
    # no `claude mcp list`: it runs without --strict-mcp-config and health-checks every server it finds
    return
}

$extra = @(); if ($Resume) { $extra += "--resume" }
if ($DebugLog) { $extra += "--debug-file", $DebugLog }
if ($SessionId) { $extra += "--resume", $SessionId }
claude @extra --setting-sources project,local `
    --settings "$root\isolation-settings.json" `
    --strict-mcp-config --mcp-config .mcp.json `
    --tools "Skill" `
    --disallowedTools "Bash,PowerShell,Read,Grep,Glob,Edit,Write,NotebookEdit,WebFetch,WebSearch,Task,Agent"
