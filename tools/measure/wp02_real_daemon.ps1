<#
WP-02 functional validation of the opt-in indexing worker with the REAL executable, a disposable
synthetic vault and an installed local model package. Nothing is downloaded or installed; the
package is only read. Windows PowerShell 5.1. Run one package at a time.

  powershell -NoProfile -File tools\measure\wp02_real_daemon.ps1 `
      -Exe target\release\kaiwen-memory.exe -Package <installed package dir> -Root <empty scratch dir>

Writes a JSON summary to <Root>\summary.json. Memory figures are Windows process working sets
(Get-Process WorkingSet64 / PeakWorkingSet64), in MB.
#>
param(
    [Parameter(Mandatory)] [string]$Exe,
    [Parameter(Mandatory)] [string]$Package,
    [Parameter(Mandatory)] [string]$Root
)
$ErrorActionPreference = 'Stop'
# native programs report on stderr without failing the script; exit codes are checked instead
$PSNativeCommandUseErrorActionPreference = $false
$Exe = (Resolve-Path $Exe).Path
$Package = (Resolve-Path $Package).Path
New-Item -ItemType Directory -Force $Root | Out-Null
$Vault = Join-Path $Root 'vault'
if (Test-Path $Vault) { throw "$Vault exists: use an empty scratch directory" }
$log = [ordered]@{ package = (Split-Path $Package -Leaf); steps = [ordered]@{} }
function Step($name, $value) { $log.steps[$name] = $value; Write-Host "[$name] $(ConvertTo-Json $value -Compress -Depth 6)" }

function Km {
    $out = & $Exe @args --dir $Vault --json
    if ($LASTEXITCODE -ne 0) { throw "kaiwen-memory $($args -join ' ') failed (exit $LASTEXITCODE): $out" }
    if ($out) { return ($out | Out-String | ConvertFrom-Json) }
}
function Daemon { $rt = Get-Content (Join-Path $Vault 'runtime.json') | ConvertFrom-Json; Get-Process -Id $rt.pid }
function Mb($b) { [math]::Round($b / 1MB, 1) }
function Status { Km index status }
function WaitFor($what, [scriptblock]$cond, $seconds = 120) {
    $t = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $cond)) {
        if ($t.Elapsed.TotalSeconds -gt $seconds) { throw "timed out: $what $(ConvertTo-Json (Status) -Compress)" }
        Start-Sleep -Milliseconds 100
    }
    return $t.Elapsed.TotalSeconds
}
function SetIndexing([hashtable]$values) {
    $path = Join-Path $Vault 'config.json'
    $cfg = Get-Content $path -Raw | ConvertFrom-Json
    if (-not ($cfg.PSObject.Properties.Name -contains 'indexing')) {
        $cfg | Add-Member -NotePropertyName indexing -NotePropertyValue ([pscustomobject]@{})
    }
    foreach ($k in $values.Keys) {
        if ($cfg.indexing.PSObject.Properties.Name -contains $k) { $cfg.indexing.$k = $values[$k] }
        else { $cfg.indexing | Add-Member -NotePropertyName $k -NotePropertyValue $values[$k] }
    }
    [IO.File]::WriteAllText($path, (ConvertTo-Json $cfg -Depth 10), (New-Object Text.UTF8Encoding $false))
}

# 1. a vault with indexing disabled (the default)
Km init | Out-Null
Km start | Out-Null
$ws = (Km workspace create 'synthetic-wp02').id
$st = Status
Step '1_disabled' @{ enabled = $st.enabled; state = $st.state }

# 3. synthetic Turkish / English memories
$texts = @(
    @('fener', 'Fener lambası fırtınadan önce yağ ile dolduruldu.'),
    @('lighthouse', 'The lighthouse lantern was refilled with oil before the storm.'),
    @('tide', 'High water at 06:10, low water at 12:25.'),
    @('çay', 'Çay demleme tarifi: su kaynayınca beş dakika bekle.'),
    @('compass', 'The compass on the bridge was recalibrated in spring.'),
    @('liman', 'Liman kaydı her vardiya sonunda imzalanır.')
)
foreach ($t in $texts) { Km remember --workspace $ws --title $t[0] --content $t[1] | Out-Null }

# create the space: the CLI loads the model ONCE to read its identity; its peak working set is the
# measured runtime requirement used below (sampled every 25 ms)
$psi = New-Object Diagnostics.ProcessStartInfo $Exe
$psi.Arguments = "index create-space --workspace $ws --package `"$Package`" --dir `"$Vault`" --json"
$psi.UseShellExecute = $false; $psi.RedirectStandardOutput = $true; $psi.CreateNoWindow = $true
$p = [Diagnostics.Process]::Start($psi)
$stdout = $p.StandardOutput.ReadToEndAsync()
$peak = 0
while (-not $p.WaitForExit(25)) { try { $p.Refresh(); $peak = [math]::Max($peak, $p.WorkingSet64) } catch {} }
$p.WaitForExit()
if ($p.ExitCode -ne 0) { throw "create-space failed: $($stdout.Result)" }
$space = ($stdout.Result | ConvertFrom-Json).space_id
$measuredMb = [math]::Ceiling($peak / 1MB)
$pkgMb = [math]::Ceiling(((Get-ChildItem $Package -Recurse -File | Measure-Object Length -Sum).Sum) / 1MB)
$spaces = Km index spaces --workspace $ws
Step '4_pending' @{ space = $space; pending = $spaces.items[0].pending; package_mb = $pkgMb; create_space_peak_ws_mb = $measuredMb }

# 5. enabled, runtime RAM not measured: the fit check refuses BEFORE any load
Km stop | Out-Null
SetIndexing @{ enabled = $true; model_package = $Package; space_id = $space; idle_unload_secs = 3; pressure_unload_secs = 60; poll_ms = 200; batch = 1; pause_ms = 300 }
Km start | Out-Null
WaitFor 'fallback' { (Status).state -eq 'lexical_fallback' } | Out-Null
$st = Status
$d = Daemon
Step '5_fit_before_load' @{ state = $st.state; reasons = $st.reasons; model = $st.model; loads = $st.loads; daemon_ws_mb = (Mb $d.WorkingSet64) }

# 6. the measured value: indexing runs; batch 1 and 300 ms pause bound the pace
Km stop | Out-Null
# the owner grants 2 GB (bounded by the measured free RAM minus 1 GB headroom)
SetIndexing @{ measured_runtime_ram_mb = $measuredMb; ram_budget_mb = 2048 }
Km start | Out-Null
$base = Mb (Daemon).WorkingSet64
$secs = WaitFor 'indexed' { (Status).stored -ge $texts.Count }
$d = Daemon; $d.Refresh()
$st = Status
Step '6_indexed' @{ seconds = [math]::Round($secs, 2); stored = $st.stored; batches = $st.batches; loads = $st.loads; model = $st.model; space_id = $st.space_id; daemon_ws_before_load_mb = $base; daemon_ws_after_mb = (Mb $d.WorkingSet64); daemon_peak_ws_mb = (Mb $d.PeakWorkingSet64); min_paced_seconds = 0.3 * ($texts.Count - 1) }

# 9. idle unload after 3 s, then reload for new work
WaitFor 'idle unload' { (Status).model -eq 'not_loaded' } | Out-Null
$d.Refresh()
$st = Status
Step '9_idle_unload' @{ model = $st.model; unloads = $st.unloads; daemon_ws_after_unload_mb = (Mb $d.WorkingSet64) }
Km remember --workspace $ws --title 'yeni' --content 'Yeni not: fener bakımı tamamlandı.' | Out-Null
WaitFor 'reload' { (Status).stored -ge ($texts.Count + 1) } | Out-Null
$st = Status
Step '9_reload' @{ stored = $st.stored; loads = $st.loads }

# 7. pause and resume
Km index pause | Out-Null
WaitFor 'paused' { (Status).state -eq 'paused' } | Out-Null
Km remember --workspace $ws --title 'paused' --content 'Written while indexing is paused.' | Out-Null
Start-Sleep -Seconds 2
$during = (Status).stored
Km index resume | Out-Null
WaitFor 'resumed' { (Status).stored -ge ($texts.Count + 2) } | Out-Null
Step '7_pause_resume' @{ stored_while_paused = $during; stored_after_resume = (Status).stored }

# 12. a restricted agent cannot read or control the worker
$tokenFile = Join-Path $Root 'agent.token'
$agent = Km principal create 'agent-a' --kind agent --token-out $tokenFile
Km grant --workspace $ws --principal $agent.principal_id --read --write | Out-Null
$token = (Get-Content $tokenFile -Raw).Trim()
$addr = (Get-Content (Join-Path $Vault 'runtime.json') | ConvertFrom-Json).address
$codes = @{}
foreach ($r in @(@('GET', '/v1/admin/indexing'), @('POST', '/v1/admin/indexing/pause'), @('GET', "/v1/workspaces/$ws/index/spaces"))) {
    try { Invoke-WebRequest -UseBasicParsing -Method $r[0] -Uri "http://$addr$($r[1])" -Headers @{ Authorization = "Bearer $token" } | Out-Null; $codes[$r[1]] = 200 }
    catch { $codes[$r[1]] = [int]$_.Exception.Response.StatusCode }
}
Step '12_agent_denied' @{ codes = $codes; state_after = (Status).state }

# 10, 11. graceful shutdown, restart, same space
$before = (Km index spaces --workspace $ws).items[0]
Km stop | Out-Null
Km start | Out-Null
$st = Status
$after = (Km index spaces --workspace $ws).items[0]
Step '10_restart' @{ space_before = $before.space_id; space_after = $after.space_id; status_space = $st.space_id; indexed = $after.indexed; pending = $after.pending; dead = $after.dead }

# 13. the model is unavailable: the daemon serves lexically
Km stop | Out-Null
SetIndexing @{ model_package = (Join-Path $Root 'no-such-package') }
Km start | Out-Null
$st = Status
$recall = Km recall fener --workspace $ws
Step '13_unavailable' @{ state = $st.state; reasons = $st.reasons; recall_hits = @($recall.items).Count }
Km stop | Out-Null

$log | ConvertTo-Json -Depth 8 | Set-Content -Encoding utf8 (Join-Path $Root 'summary.json')
Write-Host "summary: $(Join-Path $Root 'summary.json')"
