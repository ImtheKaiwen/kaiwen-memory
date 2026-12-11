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
