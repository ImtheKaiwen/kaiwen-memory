# Reproducible commands for benchmarks on an IDLE machine (no training/other heavy load).
# Verify idleness first (CPU < 5 %, no heavy disk use) with scripts/monitor-resources.ps1.
# Results from a loaded machine are CONTENTION measurements and must not be used to claim
# the isolated performance targets. synchronous=FULL is fixed in the code.
$ErrorActionPreference = "Stop"
$env:KAIWEN_GIT_SHA = (git rev-parse HEAD)
cargo build --release --locked
$bench = "target\release\bench.exe"
& $bench repeat   --reps 5 --out docs/reports/data    # concurrency matrix, 5 independent runs
& $bench coldread --reps 5 --out docs/reports/data    # cold-read outlier reproduction + traces
& $bench backup --records 10000  --out docs/reports/data
& $bench backup --records 100000 --out docs/reports/data
