//! M5-G first slice: simulated-hardware tests of the deterministic resource manager (ADR-0037).
//! The machines below are synthetic; no threshold here is calibrated evidence.

use memory_core::resources::*;

fn machine(ram: u64, threads: u32, vram: Option<u64>) -> Probes {
    Probes {
        cpu_threads: Some(threads),
        simd: Some(true),
        ram_available_mb: Some(ram),
        disk_free_mb: Some(100_000),
        gpu_vram_mb: vram,
        cpu_backend: Some(true),
        gpu_backend: vram.map(|_| true),
        load_percent: Some(10),
        on_battery: Some(false),
    }
}

fn rec(p: &Probes) -> Recommendation {
    recommend(p, &Settings::default(), &Thresholds::default())
}

#[test]
fn the_same_probes_always_give_the_same_decision_and_reasons() {
    let p = machine(12_000, 12, None);
    let first = rec(&p);
    for _ in 0..50 {
        assert_eq!(rec(&p), first);
    }
    // and as the decision log would carry it
    let json = serde_json::to_string(&first).unwrap();
    assert_eq!(json, serde_json::to_string(&rec(&p)).unwrap());
}

#[test]
fn profiles_follow_the_machine_and_are_never_applied() {
    assert_eq!(rec(&machine(2_000, 4, None)).profile, Profile::Lite);
    assert_eq!(rec(&machine(6_000, 4, None)).profile, Profile::Balanced);
    assert_eq!(
        rec(&machine(12_000, 12, None)).profile,
        Profile::Performance
    );
    assert_eq!(
        rec(&machine(32_000, 16, Some(12_000))).profile,
        Profile::Ultra
    );
    // a GPU alone is not enough for Ultra without the RAM
    assert_eq!(
        rec(&machine(12_000, 12, Some(12_000))).profile,
        Profile::Performance
    );
}

#[test]
fn unknown_is_unavailable_never_enough() {
    let mut p = machine(32_000, 16, Some(12_000));
    p.ram_available_mb = None;
    let r = rec(&p);
    assert_eq!(r.profile, Profile::Lite);
    assert!(r.reasons.contains(&"RAM_UNKNOWN"));
    let mut p = machine(32_000, 16, None);
    p.cpu_backend = None;
    assert_eq!(rec(&p).profile, Profile::Lite);
    let mut p = machine(32_000, 16, None);
    p.disk_free_mb = None;
    let r = rec(&p);
    assert_eq!(r.profile, Profile::Lite);
    assert!(r.reasons.contains(&"DISK_UNKNOWN"));
    let mut p = machine(32_000, 16, None);
    p.disk_free_mb = Some(100);
    assert!(rec(&p).reasons.contains(&"DISK_HEADROOM_LOW"));
    assert_eq!(rec(&Probes::default()).profile, Profile::Lite);
}

#[test]
fn more_resources_never_lower_the_recommendation() {
    let mut last = Profile::Lite;
    for ram in (0..40_000).step_by(500) {
        let now = rec(&machine(ram, 16, Some(12_000))).profile;
        assert!(now >= last, "ram {ram}: {now:?} < {last:?}");
        last = now;
    }
    let mut last = Profile::Lite;
    for threads in 1..=32 {
        let now = rec(&machine(12_000, threads, None)).profile;
        assert!(now >= last);
        last = now;
    }
}

#[test]
fn a_hand_set_profile_is_honoured_and_the_shortfall_stays_visible() {
    let p = machine(2_000, 4, None);
    let s = Settings {
        profile: Some(Profile::Ultra),
        ..Default::default()
    };
    let r = recommend(&p, &s, &Thresholds::default());
    assert_eq!(r.profile, Profile::Ultra);
    assert!(r.reasons.contains(&"EXPLICIT_PROFILE"));
    assert!(r.reasons.contains(&"EXPLICIT_PROFILE_ABOVE_CAPABILITY"));
    // a lower explicit choice is also honoured
    let s = Settings {
        profile: Some(Profile::Lite),
        ..Default::default()
    };
    assert_eq!(
        recommend(
            &machine(32_000, 16, Some(12_000)),
            &s,
            &Thresholds::default()
        )
        .profile,
        Profile::Lite
    );
}

#[test]
fn budgets_respect_the_users_limits_and_keep_the_machine_usable() {
    let p = machine(16_000, 16, None);
    let r = rec(&p);
    assert_eq!(r.budgets.threads, 8, "half the threads by default");
    assert_eq!(r.budgets.ram_mb, 4_000);
    let s = Settings {
        max_threads: Some(2),
        max_ram_mb: Some(512),
        ..Default::default()
    };
    let r = recommend(&p, &s, &Thresholds::default());
    assert_eq!((r.budgets.threads, r.budgets.ram_mb), (2, 512));
    // zero or unknown threads still give one
    let r = rec(&Probes::default());
    assert_eq!((r.budgets.threads, r.budgets.ram_mb), (1, 0));
    let s = Settings {
        max_threads: Some(0),
        ..Default::default()
    };
    assert_eq!(recommend(&p, &s, &Thresholds::default()).budgets.threads, 1);
}

#[test]
fn a_granted_ram_budget_never_exceeds_what_is_measured_free() {
    let t = Thresholds::default();
    let grant = |g: u64| Settings {
        ram_budget_mb: Some(g),
        ..Default::default()
    };
    // 4 GB available, 1 GB headroom: a 2 GB grant is honoured, a 10 GB one is cut to 3 GB
    let p = machine(4_000, 8, None);
    assert_eq!(recommend(&p, &grant(2_000), &t).budgets.ram_mb, 2_000);
    assert_eq!(
        recommend(&p, &grant(10_000), &t).budgets.ram_mb,
        4_000 - 1_024
    );
    // unknown or tiny available RAM: nothing is granted, whatever the owner asked
    assert_eq!(
        recommend(&Probes::default(), &grant(2_000), &t)
            .budgets
            .ram_mb,
        0
    );
    assert_eq!(
        recommend(&machine(900, 8, None), &grant(2_000), &t)
            .budgets
            .ram_mb,
        0
    );
    // max_ram_mb still caps the grant
    let s = Settings {
        ram_budget_mb: Some(2_000),
        max_ram_mb: Some(1_500),
        ..Default::default()
    };
    assert_eq!(recommend(&p, &s, &t).budgets.ram_mb, 1_500);
}

#[test]
fn indexing_slows_or_pauses_and_never_speeds_up() {
    let t = Thresholds::default();
    let s = Settings::default();
    let mut p = machine(8_000, 8, None);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Run);
    p.load_percent = Some(75);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Shrink);
    p.load_percent = Some(95);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Pause);
    p.load_percent = None;
    let r = schedule(&p, &s, &t);
    assert_eq!(r.pace, Pace::Shrink, "unknown load is not idle");
    assert!(r.reasons.contains(&"LOAD_UNKNOWN"));
    // battery pauses unless allowed; the worst pace wins, every reason is kept
    p.load_percent = Some(75);
    p.on_battery = Some(true);
    let r = schedule(&p, &s, &t);
    assert_eq!(r.pace, Pace::Pause);
    assert_eq!(r.reasons, ["ON_BATTERY", "LOAD_ELEVATED"]);
    let allow = Settings {
        allow_on_battery: true,
        ..Default::default()
    };
    assert_eq!(schedule(&p, &allow, &t).pace, Pace::Shrink);
    // a platform that does not report battery state does not pause
    p.on_battery = None;
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Shrink);
}

#[test]
fn fallback_stays_in_the_same_space_or_goes_lexical_and_says_so() {
    let gpu = machine(16_000, 8, Some(12_000));
    // the GPU reproduces the space: no notice
    let f = fallback(true, Some(true), &gpu, 4_000, 1_000);
    assert_eq!((f.backend, f.visible_notice), (Backend::Preferred, false));
    // the GPU does not reproduce it, or it was never measured: CPU in the same space, with notice
    for measured in [Some(false), None] {
        let f = fallback(true, measured, &gpu, 4_000, 1_000);
        assert_eq!((f.backend, f.visible_notice), (Backend::CpuSameSpace, true));
        assert!(!f.reasons.is_empty());
    }
    let reason = |p: &Probes, m| fallback(true, m, p, 4_000, 1_000).reasons[0];
    assert_eq!(reason(&gpu, Some(false)), "GPU_DOES_NOT_REPRODUCE_SPACE");
    assert_eq!(reason(&gpu, None), "GPU_REPRODUCTION_NOT_MEASURED");
    assert_eq!(
        reason(&machine(16_000, 8, None), Some(true)),
        "GPU_UNAVAILABLE"
    );
    // a CPU-only choice is not a degradation
    let cpu = machine(16_000, 8, None);
    let f = fallback(false, None, &cpu, 4_000, 1_000);
    assert_eq!(
        (f.backend, f.visible_notice),
        (Backend::CpuSameSpace, false)
    );
    // not enough memory budget for the model: lexical with a notice, never a smaller model
    let f = fallback(false, None, &cpu, 500, 1_000);
    assert_eq!(
        (f.backend, f.visible_notice),
        (Backend::LexicalFallback, true)
    );
    assert!(f.reasons.contains(&"RAM_BUDGET_TOO_SMALL"));
    // no backend known at all
    let f = fallback(false, None, &Probes::default(), 10_000, 1_000);
    assert_eq!(
        (f.backend, f.visible_notice),
        (Backend::LexicalFallback, true)
    );
    assert!(f.reasons.contains(&"NO_CPU_BACKEND_KNOWN"));
}

#[test]
fn every_threshold_is_inclusive_at_its_exact_value() {
    let t = Thresholds::default();
    let at = |ram: u64, threads: u32, vram: Option<u64>| rec(&machine(ram, threads, vram)).profile;
    assert_eq!(at(t.balanced_min_ram_mb - 1, 16, None), Profile::Lite);
    assert_eq!(at(t.balanced_min_ram_mb, 16, None), Profile::Balanced);
    assert_eq!(
        at(t.performance_min_ram_mb - 1, 16, None),
        Profile::Balanced
    );
    assert_eq!(at(t.performance_min_ram_mb, 16, None), Profile::Performance);
    assert_eq!(
        at(
            t.performance_min_ram_mb,
            t.performance_min_threads - 1,
            None
        ),
        Profile::Balanced
    );
    assert_eq!(
        at(t.performance_min_ram_mb, t.performance_min_threads, None),
        Profile::Performance
    );
    assert_eq!(
        at(t.ultra_min_ram_mb, 16, Some(t.ultra_min_vram_mb - 1)),
        Profile::Performance
    );
    assert_eq!(
        at(t.ultra_min_ram_mb - 1, 16, Some(t.ultra_min_vram_mb)),
        Profile::Performance
    );
    assert_eq!(
        at(t.ultra_min_ram_mb, 16, Some(t.ultra_min_vram_mb)),
        Profile::Ultra
    );
    // disk headroom
    let mut p = machine(32_000, 16, None);
    p.disk_free_mb = Some(t.min_disk_headroom_mb - 1);
    assert_eq!(rec(&p).profile, Profile::Lite);
    p.disk_free_mb = Some(t.min_disk_headroom_mb);
    assert_eq!(rec(&p).profile, Profile::Performance);
    // load
    let mut p = machine(8_000, 8, None);
    let s = Settings::default();
    p.load_percent = Some(t.shrink_load_percent - 1);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Run);
    p.load_percent = Some(t.shrink_load_percent);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Shrink);
    p.load_percent = Some(t.pause_load_percent - 1);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Shrink);
    p.load_percent = Some(t.pause_load_percent);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Pause);
    // the worst pace wins whatever the order: heavy load first, then a lighter signal
    p.load_percent = Some(95);
    p.on_battery = Some(false);
    assert_eq!(schedule(&p, &s, &t).pace, Pace::Pause);
    // model memory equal to the budget fits
    let cpu = machine(16_000, 8, None);
    assert_eq!(
        fallback(false, None, &cpu, 1_000, 1_000).backend,
        Backend::CpuSameSpace
    );
    assert_eq!(
        fallback(false, None, &cpu, 999, 1_000).backend,
        Backend::LexicalFallback
    );
    // unknown threads are named
    let mut p = machine(16_000, 8, None);
    p.cpu_threads = None;
    assert!(rec(&p).reasons.contains(&"THREADS_UNKNOWN"));
    // an explicit profile does not hide the disk shortfall
    let mut p = machine(32_000, 16, None);
    p.disk_free_mb = Some(100);
    let s = Settings {
        profile: Some(Profile::Ultra),
        ..Default::default()
    };
    let r = recommend(&p, &s, &t);
    assert_eq!(r.profile, Profile::Ultra);
    assert!(r.reasons.contains(&"DISK_HEADROOM_LOW"));
}

#[test]
fn a_model_fits_only_when_its_size_and_measured_memory_are_known_and_within_budget() {
    use memory_core::resources::{Thresholds, model_fit, recommend};
    let t = Thresholds::default();
    let probes = Probes {
        cpu_threads: Some(8),
        ram_available_mb: Some(16_000),
        disk_free_mb: Some(50_000),
        cpu_backend: Some(true),
        ..Default::default()
    };
    let rec = recommend(&probes, &Settings::default(), &t);
    let ok = model_fit(&rec.budgets, &probes, Some(700), Some(1_200), &t);
    assert!(ok.fits, "{:?}", ok.reasons);
    // unmeasured memory and unknown package size are never "fits"
    assert!(!model_fit(&rec.budgets, &probes, Some(700), None, &t).fits);
    assert!(!model_fit(&rec.budgets, &probes, None, Some(1_200), &t).fits);
    // measured memory above the budget (a quarter of the available RAM)
    let big = model_fit(
        &rec.budgets,
        &probes,
        Some(700),
        Some(rec.budgets.ram_mb + 1),
        &t,
    );
    assert_eq!(big.reasons, vec!["MODEL_RAM_EXCEEDS_BUDGET"]);
    // package larger than the disk headroom
    let tight = Probes {
        disk_free_mb: Some(800),
        ..probes.clone()
    };
    assert!(
        model_fit(&rec.budgets, &tight, Some(700), Some(1_200), &t)
            .reasons
            .contains(&"MODEL_PACKAGE_EXCEEDS_DISK")
    );
    // unknown disk is not enough either
    let none = Probes {
        disk_free_mb: None,
        ..probes
    };
    assert!(
        model_fit(&rec.budgets, &none, Some(700), Some(1_200), &t)
            .reasons
            .contains(&"DISK_UNKNOWN")
    );
}
