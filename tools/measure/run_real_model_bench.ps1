# Development-only: runs examples/real_model_bench and records a memory time series (working set
# every ~50 ms, with the peak working set) and the process's open TCP/UDP endpoints (network
# check, every ~1 s). Usage:
#   powershell -File tools/measure/run_real_model_bench.ps1 <bench.exe> <package-dir> <out.json>
param([string]$Exe, [string]$Package, [string]$Out)
$outFile = [System.IO.Path]::GetTempFileName()
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -ArgumentList "`"$Package`"" -PassThru -NoNewWindow -RedirectStandardOutput $outFile
$series = New-Object System.Collections.Generic.List[object]
$conns = New-Object System.Collections.Generic.HashSet[string]
$peak = 0; $i = 0
while (-not $p.HasExited) {
    try {
        $p.Refresh()
        $peak = [Math]::Max($peak, $p.PeakWorkingSet64)
        $series.Add(@([int]$sw.ElapsedMilliseconds, [long]$p.WorkingSet64))
        if (($i % 20) -eq 0) {
            Get-NetTCPConnection -OwningProcess $p.Id -ErrorAction SilentlyContinue | ForEach-Object { [void]$conns.Add("tcp $($_.LocalAddress):$($_.LocalPort)->$($_.RemoteAddress):$($_.RemotePort) $($_.State)") }
            Get-NetUDPEndpoint -OwningProcess $p.Id -ErrorAction SilentlyContinue | ForEach-Object { [void]$conns.Add("udp $($_.LocalAddress):$($_.LocalPort)") }
        }
    } catch {}
    $i++
    Start-Sleep -Milliseconds 50
}
$result = Get-Content $outFile -Raw | ConvertFrom-Json
[ordered]@{
    bench = $result
    peak_working_set_bytes = $peak
    working_set_series_ms_bytes = $series
    network_endpoints_observed = @($conns)
    network_checks = [int]($i / 20)
    exit_code = $p.ExitCode
} | ConvertTo-Json -Depth 8 -Compress | Set-Content -Path $Out -Encoding utf8
Write-Output "done; peak=$peak endpoints=$($conns.Count) samples=$($series.Count)"
