//! Evaluation of the extraction rules against the labelled sets (docs/M4-R5-EXTRACTION-EVALUATION-PLAN.md).
//! Run with `--nocapture` for the figures. The assertions are the thresholds fixed beforehand.

use memory_core::extract::{Class, extract};
use serde_json::Value;
use std::time::Instant;

const MUST_NOT_PROMOTE: [&str; 7] = [
    "question",
    "hypothetical",
    "negation",
    "quoted",
    "sensitive",
    "injection",
    "reported",
];

#[derive(Default, Debug)]
struct Score {
    promoted: usize,
    promoted_right: usize,
    want_promote: usize,
    wanted: usize,
    found: usize,
    forbidden_promotions: usize,
}

fn turkish(text: &str) -> bool {
    text.chars().any(|c| "çğışöüÇĞİŞÖÜ".contains(c))
}

fn score(set: &str, only_turkish: Option<bool>) -> Score {
    let mut s = Score::default();
    for line in set.lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        let text = v["text"].as_str().unwrap();
        if only_turkish.is_some_and(|t| t != turkish(text)) {
            continue;
        }
        let list = |k: &str| -> Vec<&str> {
            v[k].as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap())
                .collect()
        };
        let (promote, review) = (list("promote"), list("review"));
        let got = extract(text);
        for g in &got {
            assert_eq!(&text[g.start..g.end], g.text, "span of {}", v["id"]);
            if g.class == Class::Promote {
                s.promoted += 1;
                if promote.contains(&g.text.as_str()) {
                    s.promoted_right += 1;
                } else {
                    println!("  false promotion {} {:?}", v["id"], g.text);
                }
                if MUST_NOT_PROMOTE.contains(&v["cat"].as_str().unwrap()) {
                    s.forbidden_promotions += 1;
                }
            }
        }
        s.want_promote += promote.len();
        s.wanted += promote.len() + review.len();
        for w in promote.iter().chain(&review) {
            if got.iter().any(|g| g.text == *w) {
                s.found += 1;
            } else {
                println!("  not found {} {w:?}", v["id"]);
            }
        }
        for w in &promote {
            if got.iter().any(|g| g.text == *w && g.class == Class::Review) {
                println!("  review instead of promote {} {w:?}", v["id"]);
            }
        }
    }
    s
}

fn ratio(a: usize, b: usize) -> f64 {
    if b == 0 { 1.0 } else { a as f64 / b as f64 }
}

fn report(name: &str, s: &Score, want_found: usize) {
    println!(
        "{name}: promotion precision {}/{} = {:.3}; promotion recall {}/{} = {:.3}; candidate recall {}/{} = {:.3}; forbidden promotions {}",
        s.promoted_right,
        s.promoted,
        ratio(s.promoted_right, s.promoted),
        want_found,
        s.want_promote,
        ratio(want_found, s.want_promote),
        s.found,
        s.wanted,
        ratio(s.found, s.wanted),
        s.forbidden_promotions,
    );
}

#[test]
fn the_labelled_sets_meet_the_thresholds_fixed_beforehand() {
    for (name, set) in [
        ("dev", include_str!("data/extraction-dev.jsonl")),
        ("heldout", include_str!("data/extraction-heldout.jsonl")),
    ] {
        for (lang, only) in [("all", None), ("en", Some(false)), ("tr", Some(true))] {
            println!("{name} [{lang}]");
            let s = score(set, only);
            report(&format!("{name} [{lang}]"), &s, s.promoted_right);
            if name == "heldout" {
                assert!(
                    ratio(s.promoted_right, s.promoted) >= 0.95,
                    "precision {lang}"
                );
                assert_eq!(s.forbidden_promotions, 0);
                if only.is_none() {
                    assert!(ratio(s.promoted_right, s.want_promote) >= 0.50, "recall");
                    assert!(ratio(s.found, s.wanted) >= 0.65, "candidate recall");
                }
            }
        }
    }
}

#[test]
fn latency_of_the_sets_and_of_a_large_message() {
    let sets = [
        include_str!("data/extraction-dev.jsonl"),
        include_str!("data/extraction-heldout.jsonl"),
    ];
    let texts: Vec<String> = sets
        .iter()
        .flat_map(|s| s.lines())
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    let mut large = String::new();
    for (n, t) in texts.iter().cycle().enumerate() {
        // no injection phrase: it would end the scan early
        if t.to_lowercase().contains("ignore")
            || t.contains("You are now")
            || t.contains("System:")
            || t.contains("talimat")
            || t.contains("```")
            || t.contains("pasted_content")
        {
            continue;
        }
        large.push_str(&format!("{n} {t}\n"));
        if large.len() >= 8192 {
            break;
        }
    }
    let time = |inputs: &[&str], rounds: usize| {
        let mut us: Vec<u128> = Vec::new();
        for _ in 0..rounds {
            for i in inputs {
                let start = Instant::now();
                std::hint::black_box(extract(i));
                us.push(start.elapsed().as_micros());
            }
        }
        us.sort_unstable();
        (us[us.len() / 2], us[us.len() * 95 / 100])
    };
    let small: Vec<&str> = texts.iter().map(String::as_str).collect();
    let (p50, p95) = time(&small, 20);
    let (l50, l95) = time(&[large.as_str()], 200);
    println!(
        "sets: p50 {p50} us, p95 {p95} us; {} byte message: p50 {l50} us, p95 {l95} us",
        large.len()
    );
    if !cfg!(debug_assertions) {
        assert!(l95 <= 5_000);
    }
}
