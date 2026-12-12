//! M5-G: what this machine can honestly report with the standard library alone. No new
//! dependency, no `unsafe`, no child process, no network. A value this module cannot read is
//! `None` (unknown), which the resource manager treats as unavailable, never as "enough".
//!
//! Sources: CPU threads from `std::thread::available_parallelism` (every platform); available RAM
//! and load from `/proc/meminfo` and `/proc/loadavg` (Linux only). Free disk space, GPU memory,
//! battery state and SIMD support are not available through the standard library and stay unknown
//! until a reviewed platform integration or dependency is approved.

use memory_core::resources::Probes;

/// `MemAvailable` of a `/proc/meminfo` text, in MB.
pub fn parse_meminfo_available_mb(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let mut parts = line.split_whitespace().skip(1);
    let value: u64 = parts.next()?.parse().ok()?;
    match parts.next() {
        Some("kB") | None => Some(value / 1024),
        _ => None,
    }
}

/// The 1-minute load average of a `/proc/loadavg` text as a percentage of the logical CPUs.
pub fn parse_loadavg_percent(text: &str, threads: u32) -> Option<u32> {
    if threads == 0 {
        return None;
    }
    let load: f64 = text.split_whitespace().next()?.parse().ok()?;
    if !load.is_finite() || load < 0.0 {
        return None;
    }
    Some(((load / f64::from(threads)) * 100.0).round().min(100_000.0) as u32)
}

/// Probe the machine now. Point-in-time: never cache it as a decision.
pub fn read() -> Probes {
    let threads = std::thread::available_parallelism()
        .ok()
        .and_then(|n| u32::try_from(n.get()).ok());
    let ram = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| parse_meminfo_available_mb(&t));
    let load = threads.and_then(|n| {
        std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|t| parse_loadavg_percent(&t, n))
    });
    Probes {
        cpu_threads: threads,
        ram_available_mb: ram,
        load_percent: load,
        ..Probes::default()
    }
}

/// The indexing governor of this machine: asks the probes at EVERY batch (a pace decision is never
/// cached) and applies [`memory_core::resources::schedule`]. A load it cannot read is unknown and
/// shrinks the work (`LOAD_UNKNOWN`), never speeds it up.
pub struct ResourceGovernor {
    settings: memory_core::resources::Settings,
    thresholds: memory_core::resources::Thresholds,
    probe: Box<dyn Fn() -> Probes + Send + Sync>,
}

impl ResourceGovernor {
    pub fn system(settings: memory_core::resources::Settings) -> Self {
        Self::with_probe(settings, Box::new(read))
    }

    pub fn with_probe(
        settings: memory_core::resources::Settings,
        probe: Box<dyn Fn() -> Probes + Send + Sync>,
    ) -> Self {
        Self {
            settings,
            thresholds: memory_core::resources::Thresholds::default(),
            probe,
        }
    }
}

impl memory_core::index::Governor for ResourceGovernor {
    fn pace(&self) -> memory_core::resources::Schedule {
        memory_core::resources::schedule(&(self.probe)(), &self.settings, &self.thresholds)
    }
}

// ------------------------------------------------------------ platform probes (WP-02)

/// Bounded, read-only platform measurements on top of [`read`] (WP-02). Where the standard library
/// is not enough, fixed read-only OS utilities are run with a fixed program path, fixed arguments,
/// no shell, no user text in the command line (paths travel in environment variables or as one
/// argument), a hard timeout and no network: PowerShell CIM queries on Windows, `df` (and `sysctl`,
/// `vm_stat`, `pmset` on macOS) on Unix. A value that cannot be measured stays `None`. Results are
/// cached for [`PROBE_TTL`]: a measurement is a few hundred milliseconds of a child process, and a
/// scheduler asks before every batch.
///
/// Meanings: `ram_available_mb` is the OS's free/available physical memory; `disk_free_mb` is the
/// SMALLEST free space of the given directories' volumes (vault, model package); `load_percent` is
/// the 1-minute load per logical CPU on Unix and the current processor utilisation
/// (`Win32_Processor.LoadPercentage`, or the `_Total` processor time of
/// `Win32_PerfFormattedData_PerfOS_Processor` where that is empty) on Windows; `on_battery` is set only where a battery is
/// reported. GPU, VRAM and SIMD stay unknown.
pub struct Prober {
    dirs: Vec<std::path::PathBuf>,
    cache: std::sync::Mutex<Option<(std::time::Instant, Probes)>>,
}

/// How long one measurement is reused.
pub const PROBE_TTL: std::time::Duration = std::time::Duration::from_secs(10);
/// The longest one OS utility may run before it is killed and its value counts as unknown.
pub const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

impl Prober {
    /// `vault` and `model`: directories whose volumes' free space is measured.
    pub fn new(vault: Option<std::path::PathBuf>, model: Option<std::path::PathBuf>) -> Self {
        Self {
            // relative directories are made absolute, so a volume root can be found
            dirs: vault
                .into_iter()
                .chain(model)
                .map(|d| std::path::absolute(&d).unwrap_or(d))
                .collect(),
            cache: std::sync::Mutex::new(None),
        }
    }

    pub fn read(&self) -> Probes {
        let mut c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, p)) = c.as_ref()
            && at.elapsed() < PROBE_TTL
        {
            return p.clone();
        }
        let p = measure(&self.dirs);
        *c = Some((std::time::Instant::now(), p.clone()));
        p
    }
}

/// Run `program` with `args` (no shell) and return its stdout if it ends successfully within
/// [`PROBE_TIMEOUT`]; otherwise kill it and return `None`.
fn run_bounded(
    program: &std::path::Path,
    args: &[&std::ffi::OsStr],
    envs: &[(&str, &std::ffi::OsStr)],
) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    if !program.is_file() {
        return None;
    }
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.by_ref().take(64 * 1024).read_to_string(&mut s);
        s
    });
    let until = std::time::Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                // a child stuck in the kernel may not die: wait a bounded time, then give it up
                // (its reader thread ends when the pipe closes) rather than block the caller
                let reap = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while std::time::Instant::now() < reap {
                    if let Ok(Some(_)) = child.try_wait() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                return None;
            }
        }
    };
    let text = reader.join().ok()?;
    status.filter(|s| s.success()).map(|_| text)
}

fn measure(dirs: &[std::path::PathBuf]) -> Probes {
    let mut p = read();
    #[cfg(windows)]
    windows_probe(&mut p, dirs);
    #[cfg(unix)]
    unix_probe(&mut p, dirs);
    p
}

/// One PowerShell CIM query. The directories are passed as environment variables, never in the
/// script text.
#[cfg(windows)]
const WINDOWS_SCRIPT: &str = r#"$ErrorActionPreference='Stop'
$os = Get-CimInstance -ClassName Win32_OperatingSystem
$cpu = @(Get-CimInstance -ClassName Win32_Processor | ForEach-Object { $_.LoadPercentage } | Where-Object { $_ -ne $null })
if ($cpu.Count -eq 0) {
  # optional: the performance-counter provider is not present on every machine
  try {
    $t = Get-CimInstance -ClassName Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'"
    if ($t) { $cpu = @([int]$t.PercentProcessorTime) }
  } catch { }
}
$bat = @(Get-CimInstance -ClassName Win32_Battery | ForEach-Object { [int]$_.BatteryStatus })
$disks = @()
foreach ($i in 0..3) {
  $p = [Environment]::GetEnvironmentVariable("KAIWEN_PROBE_DIR$i")
  # one directory that cannot be measured leaves the others (and RAM, load, power) intact
  if ($p) { try { $d = New-Object System.IO.DriveInfo ([System.IO.Path]::GetPathRoot($p)); $disks += [int64]($d.AvailableFreeSpace / 1MB) } catch { } }
}
[pscustomobject]@{ free_kb = [int64]$os.FreePhysicalMemory; cpu = $cpu; battery = $bat; disks_mb = $disks } | ConvertTo-Json -Compress"#;

#[cfg(windows)]
fn windows_probe(p: &mut Probes, dirs: &[std::path::PathBuf]) {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return;
    };
    let ps = std::path::Path::new(&root).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    let keys = [
        "KAIWEN_PROBE_DIR0",
        "KAIWEN_PROBE_DIR1",
        "KAIWEN_PROBE_DIR2",
        "KAIWEN_PROBE_DIR3",
    ];
    let envs: Vec<(&str, &std::ffi::OsStr)> = keys
        .iter()
        .zip(dirs.iter().take(4))
        .map(|(k, d)| (*k, d.as_os_str()))
        .collect();
    let args: Vec<&std::ffi::OsStr> = ["-NoProfile", "-NonInteractive", "-Command", WINDOWS_SCRIPT]
        .iter()
        .map(std::ffi::OsStr::new)
        .collect();
    if let Some(out) = run_bounded(&ps, &args, &envs) {
        apply_windows_json(p, &out, dirs.len());
    }
}

/// Fold the JSON of the Windows query into `p`. Anything missing or malformed stays unknown.
pub fn apply_windows_json(p: &mut Probes, text: &str, dirs: usize) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
        return;
    };
    if let Some(kb) = v["free_kb"].as_u64().filter(|k| *k > 0) {
        p.ram_available_mb = Some(kb / 1024);
    }
    // one value or a list (one per processor package): the mean
    let cpu: Vec<u64> = match &v["cpu"] {
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_u64()).collect(),
        x => x.as_u64().into_iter().collect(),
    };
    if !cpu.is_empty() && cpu.iter().all(|c| *c <= 100) {
        p.load_percent = Some((cpu.iter().sum::<u64>() / cpu.len() as u64) as u32);
    }
    // BatteryStatus: 1 discharging, 4 low, 5 critical = on battery; 2, 3, 6-9, 11 = on AC
    let bat: Vec<u64> = match &v["battery"] {
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_u64()).collect(),
        x => x.as_u64().into_iter().collect(),
    };
    if !bat.is_empty() {
        let on_battery = bat.iter().all(|b| matches!(b, 1 | 4 | 5));
        let on_ac = bat.iter().any(|b| matches!(b, 2 | 3 | 6 | 7 | 8 | 9 | 11));
        if on_battery != on_ac {
            p.on_battery = Some(on_battery);
        }
    }
    let disks: Vec<u64> = match &v["disks_mb"] {
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_u64()).collect(),
        x => x.as_u64().into_iter().collect(),
    };
    // every asked directory must be measured, or the smallest is not known
    if dirs > 0 && disks.len() == dirs {
        p.disk_free_mb = disks.into_iter().min();
    }
}

#[cfg(unix)]
fn unix_probe(p: &mut Probes, dirs: &[std::path::PathBuf]) {
    let first = |c: &[&str]| {
        c.iter()
            .map(std::path::Path::new)
            .find(|x| x.is_file())
            .map(std::path::Path::to_path_buf)
    };
    if let Some(df) = first(&["/bin/df", "/usr/bin/df"]) {
        let mut all = Vec::new();
        for d in dirs {
            let args = [std::ffi::OsStr::new("-Pk"), d.as_os_str()];
            match run_bounded(&df, &args, &[]).and_then(|t| parse_df_available_mb(&t)) {
                Some(mb) => all.push(mb),
                None => {
                    all.clear();
                    break;
                }
            }
        }
        if !dirs.is_empty() && all.len() == dirs.len() {
            p.disk_free_mb = all.into_iter().min();
        }
    }
    #[cfg(target_os = "linux")]
    {
        p.on_battery = linux_on_battery(std::path::Path::new("/sys/class/power_supply"));
    }
    #[cfg(target_os = "macos")]
    {
        let run = |prog: &str, args: &[&str]| {
            let a: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
            run_bounded(std::path::Path::new(prog), &a, &[])
        };
        if let Some(t) = run("/usr/bin/vm_stat", &[]) {
            p.ram_available_mb = parse_vm_stat_available_mb(&t);
        }
        if let (Some(t), Some(n)) = (
            run("/usr/sbin/sysctl", &["-n", "vm.loadavg"]),
            p.cpu_threads,
        ) {
            let inner = t.trim().trim_start_matches('{').trim_end_matches('}');
            p.load_percent = parse_loadavg_percent(inner, n);
        }
        if let Some(t) = run("/usr/bin/pmset", &["-g", "batt"]) {
            p.on_battery = parse_pmset_on_battery(&t);
        }
    }
}

/// Available kilobytes (4th column) of the data line of `df -Pk`, in MB.
pub fn parse_df_available_mb(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    let kb: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb / 1024)
}

/// Free + inactive + speculative pages of `vm_stat`, in MB.
pub fn parse_vm_stat_available_mb(text: &str) -> Option<u64> {
    let page: u64 = text
        .lines()
        .next()?
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| -> Option<u64> {
        let l = text.lines().find(|l| l.starts_with(name))?;
        l.split(':')
            .nth(1)?
            .trim()
            .trim_end_matches('.')
            .parse()
            .ok()
    };
    let n =
        pages("Pages free")? + pages("Pages inactive")? + pages("Pages speculative").unwrap_or(0);
    Some(n.checked_mul(page)? / (1024 * 1024))
}

/// `pmset -g batt`: which source power is drawn from.
pub fn parse_pmset_on_battery(text: &str) -> Option<bool> {
    let first = text.lines().next()?;
    if first.contains("'Battery Power'") {
        Some(true)
    } else if first.contains("'AC Power'") {
        Some(false)
    } else {
        None
    }
}

/// Linux power supplies: on battery only if a battery exists and no mains supply is online.
#[cfg(target_os = "linux")]
fn linux_on_battery(dir: &std::path::Path) -> Option<bool> {
    let mut battery = false;
    let mut mains_online = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let t = std::fs::read_to_string(e.path().join("type")).unwrap_or_default();
        match t.trim() {
            "Battery" => battery = true,
            "Mains" => {
                let on = std::fs::read_to_string(e.path().join("online")).unwrap_or_default();
                mains_online = Some(mains_online.unwrap_or(false) || on.trim() == "1");
            }
            _ => {}
        }
    }
    match (battery, mains_online) {
        (true, Some(on)) => Some(!on),
        (false, Some(true)) => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_and_loadavg_parse_and_reject_garbage() {
        let m = "MemTotal: 16000000 kB\nMemAvailable:    8388608 kB\n";
        assert_eq!(parse_meminfo_available_mb(m), Some(8192));
        assert_eq!(parse_meminfo_available_mb("MemTotal: 1 kB\n"), None);
        assert_eq!(parse_meminfo_available_mb("MemAvailable: x kB\n"), None);
        assert_eq!(parse_meminfo_available_mb("MemAvailable: 5 MB\n"), None);
        assert_eq!(
            parse_loadavg_percent("2.00 1.00 0.50 1/100 42", 4),
            Some(50)
        );
        assert_eq!(parse_loadavg_percent("nan 1 1", 4), None);
        assert_eq!(parse_loadavg_percent("-1 1 1", 4), None);
        assert_eq!(parse_loadavg_percent("1 1 1", 0), None);
        assert_eq!(parse_loadavg_percent("", 4), None);
    }

    #[test]
    fn the_governor_follows_the_probes_at_every_call_and_never_speeds_up() {
        use memory_core::index::Governor;
        use memory_core::resources::Pace;
        use std::sync::{Arc, Mutex};
        let load = Arc::new(Mutex::new(None::<u32>));
        let probe = {
            let load = load.clone();
            Box::new(move || Probes {
                load_percent: *load.lock().unwrap(),
                on_battery: Some(false),
                ..Probes::default()
            })
        };
        let g = ResourceGovernor::with_probe(Default::default(), probe);
        // an unknown load is never "enough": the work shrinks
        assert_eq!(g.pace().pace, Pace::Shrink);
        for (l, want) in [
            (10, Pace::Run),
            (75, Pace::Shrink),
            (95, Pace::Pause),
            (10, Pace::Run),
        ] {
            *load.lock().unwrap() = Some(l);
            assert_eq!(g.pace().pace, want, "load {l}");
        }
        // on battery without permission: paused whatever the load
        let g = ResourceGovernor::with_probe(
            Default::default(),
            Box::new(|| Probes {
                load_percent: Some(1),
                on_battery: Some(true),
                ..Probes::default()
            }),
        );
        assert_eq!(g.pace().pace, Pace::Pause);
    }

    #[test]
    fn platform_outputs_parse_and_garbage_stays_unknown() {
        let mut p = Probes::default();
        apply_windows_json(
            &mut p,
            r#"{"free_kb":8388608,"cpu":[30,50],"battery":[2],"disks_mb":[120000,90000]}"#,
            2,
        );
        assert_eq!(p.ram_available_mb, Some(8192));
        assert_eq!(p.load_percent, Some(40));
        assert_eq!(p.on_battery, Some(false));
        assert_eq!(p.disk_free_mb, Some(90000), "the smallest volume");
        let mut q = Probes::default();
        apply_windows_json(
            &mut q,
            r#"{"free_kb":0,"cpu":[300],"battery":[],"disks_mb":[5]}"#,
            2,
        );
        assert_eq!(
            q,
            Probes::default(),
            "zero RAM, impossible load, no battery and a missing disk stay unknown"
        );
        let mut r = Probes::default();
        apply_windows_json(&mut r, r#"{"cpu":7,"battery":1,"disks_mb":4096}"#, 1);
        assert_eq!(
            (r.load_percent, r.on_battery, r.disk_free_mb),
            (Some(7), Some(true), Some(4096))
        );
        let mut g = Probes::default();
        apply_windows_json(&mut g, "not json", 1);
        assert_eq!(g, Probes::default());
        let df = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 100 50 2097152 50% /\n";
        assert_eq!(parse_df_available_mb(df), Some(2048));
        assert_eq!(parse_df_available_mb("garbage"), None);
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 1000.\nPages active: 5.\nPages inactive: 1000.\nPages speculative: 48.\n";
        assert_eq!(parse_vm_stat_available_mb(vm), Some(32));
        assert_eq!(
            parse_pmset_on_battery("Now drawing from 'Battery Power'\n"),
            Some(true)
        );
        assert_eq!(
            parse_pmset_on_battery("Now drawing from 'AC Power'\n"),
            Some(false)
        );
        assert_eq!(parse_pmset_on_battery("??"), None);
    }

    #[test]
    fn relative_directories_are_measured_as_absolute_paths() {
        let p = Prober::new(Some(std::path::PathBuf::from("relative-vault")), None);
        assert!(p.dirs.iter().all(|d| d.is_absolute()), "{:?}", p.dirs);
    }

    #[test]
    fn a_platform_measurement_is_plausible_cached_and_never_invented() {
        let dir = std::env::temp_dir();
        let prober = Prober::new(Some(dir.clone()), None);
        let a = prober.read();
        assert!(a.cpu_threads.is_some_and(|n| n >= 1));
        for v in [a.ram_available_mb, a.disk_free_mb].into_iter().flatten() {
            assert!(v > 0);
        }
        assert!(a.load_percent.is_none_or(|l| l <= 100_000));
        // GPU, VRAM and SIMD are never claimed
        assert_eq!((a.gpu_vram_mb, a.simd, a.gpu_backend), (None, None, None));
        // within the TTL the same measurement is returned
        assert_eq!(prober.read(), a);
        // a directory that does not exist is not measured: unknown, not zero
        let gone = Prober::new(Some(dir.join("kaiwen-no-such-dir-1d9f")), None);
        let g = gone.read();
        #[cfg(unix)]
        assert_eq!(g.disk_free_mb, None);
        let _ = g;
    }

    #[test]
    fn unknown_stays_unknown() {
        let p = read();
        // the standard library cannot report these: they must stay unknown, not default to "enough"
        assert_eq!(p.disk_free_mb, None);
        assert_eq!(p.gpu_vram_mb, None);
        assert_eq!(p.on_battery, None);
        assert_eq!(p.simd, None);
        assert!(p.cpu_threads.is_some_and(|n| n >= 1));
    }
}
