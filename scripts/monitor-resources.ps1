# Samples machine load every few seconds into a CSV (CPU %, free RAM, disk busy %).
# Read-only; does not touch any process. Usage:
#   powershell -File scripts/monitor-resources.ps1 -Out load.csv -IntervalSec 5
param([string]$Out = "load.csv", [int]$IntervalSec = 5, [int]$MaxSamples = 100000)
"utc,cpu_pct,free_ram_gb,disk_busy_pct" | Out-File $Out -Encoding ascii
for ($i = 0; $i -lt $MaxSamples; $i++) {
    $cpu  = (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
    $ram  = [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB, 2)
    $disk = (Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk -Filter "Name='_Total'").PercentDiskTime
    "{0},{1},{2},{3}" -f (Get-Date).ToUniversalTime().ToString("o"), $cpu, $ram, $disk | Out-File $Out -Append -Encoding ascii
    Start-Sleep -Seconds $IntervalSec
}
