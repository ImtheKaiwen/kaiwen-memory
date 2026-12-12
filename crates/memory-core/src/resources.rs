//! M5-G first slice (ADR-0037, proposed): the deterministic part of the adaptive resource
//! manager. Pure functions over **given** probe results and settings: no I/O, no clock, no
//! randomness, no global state. The same inputs give the same decision and the same reasons.
//!
//! What this module can never do, by construction: it has no way to download anything, to apply
//! a profile, or to change the model, dimension or precision of an embedding space. A
//! [`Recommendation`] is advice; a [`Fallback`] only chooses between the SAME space on another
//! backend and plain lexical retrieval, and says so.
//!
//! Every number in [`Thresholds::default`] is a **provisional, uncalibrated** placeholder that has
//! not been benchmarked on any machine; calibrating them is an open maintainer decision.
//! Unknown (`None`) probe values are treated as unavailable, never as "enough".
//!
//! A [`Recommendation`] is a **point-in-time advisory** computed from the CURRENT available RAM and
//! disk, so it can drop when the machine is busy. A caller must never re-apply it automatically
//! (that would change the model under pressure); only the user applies a profile. `fallback` is the
//! only pressure response, and it never leaves the chosen space. Budgets are derived from the
//! available RAM (a quarter), so a model that needs more than that is served lexically
//! (`RAM_BUDGET_TOO_SMALL`) even on the profile that RAM qualified; the thresholds do not yet
//! account for model sizes. A machine whose only known backend is a GPU is recommended Lite: a
//! CPU backend for the chosen space is required (`NO_CPU_BACKEND_KNOWN`).

use serde::{Deserialize, Serialize};

/// Hardware profile: configuration, not a paid tier. Ordered by capability requirement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Lite,
    Balanced,
    Performance,
    Ultra,
}

/// Facts about the machine, as measured by someone else. `None` = unknown = unavailable.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Probes {
    pub cpu_threads: Option<u32>,
    pub simd: Option<bool>,
    pub ram_available_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    pub gpu_vram_mb: Option<u64>,
    /// An inference backend for the CHOSEN space exists on the CPU / on a GPU.
    pub cpu_backend: Option<bool>,
    pub gpu_backend: Option<bool>,
    /// 1-minute-style load per logical CPU, in percent (100 = every thread busy).
    pub load_percent: Option<u32>,
    /// `Some(true)` on battery, `None` where the platform does not report it.
    pub on_battery: Option<bool>,
}

/// What the user chose and may override by hand. Every field is optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// An explicit profile: always honoured. A shortfall is only REPORTED as a reason
    /// (`EXPLICIT_PROFILE_ABOVE_CAPABILITY`, plus any capability reason such as disk or RAM); the
    /// caller must still ask [`fallback`] whether the channel can run. The disk guard does not
    /// lower an explicit profile.
    pub profile: Option<Profile>,
    pub max_threads: Option<u32>,
    pub max_ram_mb: Option<u64>,
    /// A RAM budget the owner grants (WP-02). Without it the budget is a quarter of the available
    /// RAM. With it, the budget is this value but never more than the MEASURED available RAM minus
    /// `Thresholds::min_ram_headroom_mb` (unknown available RAM gives 0, never "enough"), and
    /// `max_ram_mb` still caps it.
    #[serde(default)]
    pub ram_budget_mb: Option<u64>,
    pub allow_on_battery: bool,
}

/// Provisional placeholders (see the module note). Never carried over as evidence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    pub balanced_min_ram_mb: u64,
    pub performance_min_ram_mb: u64,
    pub ultra_min_ram_mb: u64,
    pub performance_min_threads: u32,
    pub ultra_min_vram_mb: u64,
    pub min_disk_headroom_mb: u64,
    /// RAM always left to the rest of the machine when the owner grants a budget.
    #[serde(default = "default_ram_headroom")]
    pub min_ram_headroom_mb: u64,
    /// Above this load indexing shrinks; above `pause_load_percent` it pauses.
    pub shrink_load_percent: u32,
    pub pause_load_percent: u32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            balanced_min_ram_mb: 4_096,
            performance_min_ram_mb: 8_192,
            ultra_min_ram_mb: 16_384,
            performance_min_threads: 8,
            ultra_min_vram_mb: 8_192,
            min_disk_headroom_mb: 2_048,
            min_ram_headroom_mb: default_ram_headroom(),
            shrink_load_percent: 60,
            pause_load_percent: 90,
        }
    }
}

fn default_ram_headroom() -> u64 {
    1_024
}

/// Why a decision came out as it did; stable machine-readable codes.
pub type Reasons = Vec<&'static str>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Budgets {
    pub threads: u32,
    pub ram_mb: u64,
    pub batch_size: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recommendation {
    pub profile: Profile,
    pub budgets: Budgets,
    pub reasons: Reasons,
    /// Always false: a recommendation is never applied by this module.
    pub applied: bool,
}

/// The highest profile the probes support, and the budgets that fit. Never applies itself.
pub fn recommend(p: &Probes, s: &Settings, t: &Thresholds) -> Recommendation {
    let mut reasons: Reasons = Vec::new();
    let ram = p.ram_available_mb;
    let threads = p.cpu_threads;
    let cpu_ok = p.cpu_backend == Some(true);
    let have = |v: Option<u64>, min: u64| v.is_some_and(|v| v >= min);
    let mut profile = Profile::Lite;
    if !cpu_ok {
        reasons.push("NO_CPU_BACKEND_KNOWN");
    } else if !have(ram, t.balanced_min_ram_mb) {
        reasons.push(if ram.is_none() {
            "RAM_UNKNOWN"
        } else {
            "RAM_BELOW_BALANCED"
        });
    } else {
        profile = Profile::Balanced;
        let strong = have(ram, t.performance_min_ram_mb)
            && threads.is_some_and(|n| n >= t.performance_min_threads);
        if strong {
            profile = Profile::Performance;
            if p.gpu_backend == Some(true)
                && have(p.gpu_vram_mb, t.ultra_min_vram_mb)
                && have(ram, t.ultra_min_ram_mb)
            {
                profile = Profile::Ultra;
            }
        } else {
            reasons.push(if threads.is_none() {
                "THREADS_UNKNOWN"
            } else {
                "BELOW_PERFORMANCE"
            });
        }
    }
    if have(p.disk_free_mb, t.min_disk_headroom_mb) {
        // enough headroom for derived data
    } else if profile > Profile::Lite {
        profile = Profile::Lite;
        reasons.push(if p.disk_free_mb.is_none() {
            "DISK_UNKNOWN"
        } else {
            "DISK_HEADROOM_LOW"
        });
    }
    if let Some(wish) = s.profile {
        // a hand-set profile is the user's choice; the capability reasons above stay visible
        if wish > profile {
            reasons.push("EXPLICIT_PROFILE_ABOVE_CAPABILITY");
        }
        profile = wish;
        reasons.push("EXPLICIT_PROFILE");
    }
    let budget_threads = threads
        .unwrap_or(1)
        .max(1)
        .div_ceil(2)
        .min(s.max_threads.unwrap_or(u32::MAX))
        .max(1);
    let budget_ram = match s.ram_budget_mb {
        None => ram.unwrap_or(0) / 4,
        Some(granted) => granted.min(ram.unwrap_or(0).saturating_sub(t.min_ram_headroom_mb)),
    }
    .min(s.max_ram_mb.unwrap_or(u64::MAX));
    let batch = match profile {
        Profile::Lite => 8,
        Profile::Balanced => 16,
        Profile::Performance => 32,
        Profile::Ultra => 64,
    };
    Recommendation {
        profile,
        budgets: Budgets {
            threads: budget_threads,
            ram_mb: budget_ram,
            batch_size: batch,
        },
        reasons,
        applied: false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Run,
    Shrink,
    Pause,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Schedule {
    pub pace: Pace,
    pub reasons: Reasons,
}

/// Indexing pace under the current load and power state. Low priority is the baseline: this only
/// ever slows or pauses, it never speeds up beyond the budgets.
pub fn schedule(p: &Probes, s: &Settings, t: &Thresholds) -> Schedule {
    let mut reasons: Reasons = Vec::new();
    let mut pace = Pace::Run;
    let mut worse = |to: Pace, why: &'static str, pace: &mut Pace| {
        if to > *pace {
            *pace = to;
        }
        reasons.push(why);
    };
    if p.on_battery == Some(true) && !s.allow_on_battery {
        worse(Pace::Pause, "ON_BATTERY", &mut pace);
    }
    match p.load_percent {
        Some(l) if l >= t.pause_load_percent => worse(Pace::Pause, "LOAD_HIGH", &mut pace),
        Some(l) if l >= t.shrink_load_percent => worse(Pace::Shrink, "LOAD_ELEVATED", &mut pace),
        Some(_) => {}
        None => worse(Pace::Shrink, "LOAD_UNKNOWN", &mut pace),
    }
    Schedule { pace, reasons }
}

/// How a query-time or index-time channel is served right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    /// The preferred backend reproduces the space.
    Preferred,
    /// The same space on the CPU backend.
    CpuSameSpace,
    /// The dense channel does not run; the answer is lexical and the caller must say so.
    LexicalFallback,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fallback {
    pub backend: Backend,
    /// True whenever the answer is not what the preferred setup would have given.
    pub visible_notice: bool,
    pub reasons: Reasons,
}

/// GPU to CPU **in the same space**, otherwise lexical, always with a notice. Pressure (memory,
/// load) can only make the channel unavailable; it never selects another model, dimension or
/// precision: there is no input or output here that could.
///
/// `gpu_reproduces_space` is the measured outcome of the space's tolerance check
/// (`None` = not measured = does not reproduce).
pub fn fallback(
    prefer_gpu: bool,
    gpu_reproduces_space: Option<bool>,
    p: &Probes,
    ram_budget_mb: u64,
    model_ram_mb: u64,
) -> Fallback {
    let mut reasons: Reasons = Vec::new();
    let gpu_ok = prefer_gpu && p.gpu_backend == Some(true) && gpu_reproduces_space == Some(true);
    if prefer_gpu && !gpu_ok {
        reasons.push(if p.gpu_backend != Some(true) {
            "GPU_UNAVAILABLE"
        } else if gpu_reproduces_space == Some(false) {
            "GPU_DOES_NOT_REPRODUCE_SPACE"
        } else {
            "GPU_REPRODUCTION_NOT_MEASURED"
        });
    }
    if gpu_ok {
        return Fallback {
            backend: Backend::Preferred,
            visible_notice: false,
            reasons,
        };
    }
    if p.cpu_backend == Some(true) && ram_budget_mb >= model_ram_mb {
        return Fallback {
            backend: Backend::CpuSameSpace,
            visible_notice: prefer_gpu,
            reasons,
        };
    }
    reasons.push(if p.cpu_backend == Some(true) {
        "RAM_BUDGET_TOO_SMALL"
    } else {
        "NO_CPU_BACKEND_KNOWN"
    });
    Fallback {
        backend: Backend::LexicalFallback,
        visible_notice: true,
        reasons,
    }
}

/// Whether a chosen model fits the budgets: its package on disk and its MEASURED runtime memory.
/// `None` means not measured, which is never read as "fits". Advice only; it selects nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelFit {
    pub fits: bool,
    pub reasons: Reasons,
}

pub fn model_fit(
    budgets: &Budgets,
    p: &Probes,
    package_mb: Option<u64>,
    runtime_ram_mb: Option<u64>,
    t: &Thresholds,
) -> ModelFit {
    let mut reasons: Reasons = Vec::new();
    match runtime_ram_mb {
        None => reasons.push("MODEL_RAM_NOT_MEASURED"),
        Some(r) if r > budgets.ram_mb => reasons.push("MODEL_RAM_EXCEEDS_BUDGET"),
        _ => {}
    }
    match (package_mb, p.disk_free_mb) {
        (None, _) => reasons.push("MODEL_PACKAGE_SIZE_UNKNOWN"),
        (_, None) => reasons.push("DISK_UNKNOWN"),
        (Some(pkg), Some(free)) if free < pkg.saturating_add(t.min_disk_headroom_mb) => {
            reasons.push("MODEL_PACKAGE_EXCEEDS_DISK")
        }
        _ => {}
    }
    ModelFit {
        fits: reasons.is_empty(),
        reasons,
    }
}
