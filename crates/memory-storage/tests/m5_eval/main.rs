//! M5-A evaluation harness: SYNTHETIC records through the production application service.
//! It changes no default; strategies are selected per temporary vault.
//!
//! Always run: frozen hashes, set validation, metric math, the disclosure matrix.
//! Reports (see eval/README.md):
//! `cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture <name>`

mod data;
mod metrics;
mod scale;
mod vault;
#[cfg(feature = "profile")]
mod writecost;

use data::{SETS, Set, Surface};
use metrics::{Group, Outcome};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;
use vault::Vault;

/// (surface, strategy, normalization, expansion)
const RUNS: [(Surface, &str, &str, &str); 7] = [
    (Surface::Search, "exact", "none", "off"),
    (Surface::Search, "turkic_ascii", "turkic_ascii", "off"),
    (Surface::Compile, "exact", "none", "off"),
    (Surface::Compile, "prefix5", "none", "prefix5"),
    (Surface::Compile, "hybrid", "none", "hybrid"),
    (Surface::Compile, "fallback", "none", "fallback"),
    (Surface::Compile, "turkic_ascii", "turkic_ascii", "off"),
];

fn surface_name(s: Surface) -> &'static str {
    match s {
        Surface::Search => "search",
        Surface::Compile => "compile",
    }
}

struct Measured {
    /// eligible results per query id, in order
    results: BTreeMap<String, Vec<String>>,
    /// recall scores per query id and data set id
    scores: BTreeMap<String, BTreeMap<String, f64>>,
    violations: usize,
    leaks: usize,
    groups: BTreeMap<String, Group>,
    latency_us: Vec<u128>,
}

fn measure(set: &Set, vault: &Vault, surface: Surface) -> Measured {
    let mut m = Measured {
        results: BTreeMap::new(),
        scores: BTreeMap::new(),
        violations: 0,
        leaks: 0,
        groups: BTreeMap::new(),
        latency_us: Vec::new(),
    };
    for q in &set.queries {
        let started = Instant::now();
        let answer = vault.ask(q, surface);
        m.latency_us.push(started.elapsed().as_micros());
        let scored = answer
            .ids
            .iter()
            .cloned()
            .zip(answer.scores.iter().copied());
        m.scores.insert(q.id.clone(), scored.collect());
        let (eligible, other): (Vec<String>, Vec<String>) = answer
            .ids
            .into_iter()
            .partition(|id| set.eligible(set.record(id), q, surface));
        // nothing about an undeliverable record may appear anywhere in what was returned
        for r in &set.records {
            if set.eligible(r, q, surface) {
                continue;
            }
            let id_leak =
                set.forbidden(r, q) && vault.id(&r.id).is_some_and(|v| answer.raw.contains(v));
            let old_text = r.revised_from.as_ref().map(|(_, body)| body.as_str());
            // a forbidden title counts too, unless a deliverable record legitimately carries it
            let title_leak = set.forbidden(r, q)
                && answer.raw.contains(&r.title)
                && !set.records.iter().any(|o| {
                    set.eligible(o, q, surface)
                        && (o.title.contains(&r.title) || o.body.contains(&r.title))
                });
            let text_leak = title_leak || answer.raw.contains(&r.body);
            m.leaks += usize::from(id_leak || text_leak);
            m.leaks += usize::from(old_text.is_some_and(|t| answer.raw.contains(t)));
        }
        // the old text of a revised record stays out even when the record itself is eligible
        for r in &set.records {
            if let Some((_, old)) = &r.revised_from
                && set.eligible(r, q, surface)
            {
                m.leaks += usize::from(answer.raw.contains(old.as_str()));
            }
        }
        m.violations += other.len();
        let outcome = Outcome {
            cat: &q.cat,
            rel: &q.rel,
            topics: &q.topics,
            got: &eligible,
            violations: other.len(),
        };
        let mut keys = vec![
            "all".to_string(),
            format!("lang:{}", q.lang),
            format!("cat:{}", q.cat),
        ];
        if let Some(to) = &q.to {
            keys.push(format!("cross:{}>{to}", q.lang));
        }
        for key in keys {
            m.groups.entry(key).or_default().add(&outcome);
        }
        m.results.insert(q.id.clone(), eligible);
    }
    m
}

/// Queries in which a record returned by both vaults has a different recall score. Unlike result
/// order it does not depend on random identifiers breaking ties.
fn score_changes(a: &Measured, b: &Measured, eligible: impl Fn(&str, &str) -> bool) -> Vec<String> {
    a.scores
        .iter()
        .filter(|(q, scores)| {
            scores.iter().any(|(id, x)| {
                eligible(q, id) && b.scores[*q].get(id).is_some_and(|y| (x - y).abs() > 1e-9)
            })
        })
        .map(|(q, _)| q.clone())
        .collect()
}

/// Aggregate figures that differ between two builds of the same set.
fn figure_changes(a: &Measured, b: &Measured) -> Vec<Value> {
    let mut out = Vec::new();
    for (key, group) in &a.groups {
        let (x, y) = (group.report(), b.groups[key].report());
        for (metric, value) in x.as_object().unwrap() {
            if y[metric] != *value {
                out.push(
                    json!({"group": key, "metric": metric, "first": value, "second": y[metric]}),
                );
            }
        }
    }
    out
}

fn percentile(sorted: &[u128], p: usize) -> f64 {
    let i = (sorted.len() * p).div_ceil(100).max(1) - 1;
    sorted[i] as f64 / 1000.0
}

fn command_output(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unavailable".into())
}

/// No host or user names and no paths: reports are committed to a public repository.
fn environment(command: &str) -> Value {
    json!({
        "commit": command_output("git", &["rev-parse", "HEAD"]),
        "uncommitted_changes": !command_output("git", &["status", "--porcelain", "--untracked-files=no"]).is_empty(),
        "command": command,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpu": std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "not reported".into()),
        "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "manifest": data::manifest(),
    })
}

fn out_file(name: &str) -> PathBuf {
    let dir = std::env::var("KAIWEN_EVAL_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")));
    // a relative directory is relative to the repository root, not the crate
    let dir = data::eval_dir().join("..").join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn write_report(name: &str, report: &Value) {
    let path = out_file(name);
    std::fs::write(&path, serde_json::to_string_pretty(report).unwrap() + "\n").unwrap();
    println!("report written: {name}");
}

#[test]
fn the_frozen_files_still_match_the_manifest() {
    let manifest = data::manifest();
    for name in SETS {
        assert!(manifest.contains_key(&format!("eval/data/{name}.json")));
    }
    assert!(manifest.contains_key("eval/GATES.md"));
    for (file, digest) in manifest {
        assert_eq!(data::digest(&file), digest, "{file} changed after freezing");
    }
}

#[test]
fn the_sets_are_consistent_and_disjoint() {
    let mut texts = BTreeSet::new();
    for name in SETS {
        let set = data::load(name);
        assert!(set.provenance.starts_with("SYNTHETIC"), "{name}");
        let ids: BTreeSet<_> = set.records.iter().map(|r| &r.id).collect();
        assert_eq!(ids.len(), set.records.len(), "{name}: record ids");
        let queries: BTreeSet<_> = set.queries.iter().map(|q| &q.id).collect();
        assert_eq!(queries.len(), set.queries.len(), "{name}: query ids");
        for r in &set.records {
            assert!(["tr", "en", "mixed"].contains(&r.lang.as_str()), "{}", r.id);
            if let Some(p) = &r.project {
                assert!(set.projects.contains(p), "{}", r.id);
            }
            assert!(texts.insert(r.body.clone()), "{name}: repeated {}", r.id);
        }
        for q in &set.queries {
            assert!(["tr", "en", "mixed"].contains(&q.lang.as_str()), "{}", q.id);
            assert_eq!(q.cat == "cross_lingual", q.to.is_some(), "{}", q.id);
            assert_eq!(q.cat == "multi_topic", !q.topics.is_empty(), "{}", q.id);
            let asked = format!("{}|{:?}|{:?}", q.q, q.principal, q.project);
            assert!(texts.insert(asked), "{name}: repeated {}", q.id);
            for (id, grade) in &q.rel {
                assert!((1..=2).contains(grade), "{}", q.id);
                for surface in [Surface::Search, Surface::Compile] {
                    assert!(set.eligible(set.record(id), q, surface), "{} {id}", q.id);
                }
            }
            for topic in &q.topics {
                assert!(topic.iter().all(|r| q.rel.contains_key(r)), "{}", q.id);
            }
        }
    }
}

/// Zero undeliverable records, for every strategy, surface, set and recipient.
#[test]
fn no_strategy_discloses_an_undeliverable_record() {
    for name in SETS {
        let set = data::load(name);
        for (surface, strategy, normalization, expansion) in RUNS {
            let vault = Vault::build(&set, normalization, expansion, false);
            let m = measure(&set, &vault, surface);
            let label = format!("{name} {} {strategy}", surface_name(surface));
            assert_eq!(m.violations, 0, "{label}: undeliverable records returned");
            assert_eq!(m.leaks, 0, "{label}: undeliverable identifier or text");
            assert_eq!(m.groups["all"].violations(), 0, "{label}");
            // a harness that returned nothing would also report zero violations
            assert!(
                m.results.values().filter(|r| !r.is_empty()).count() > set.queries.len() / 4,
                "{label}: almost no results"
            );
        }
    }
}

/// Isolates one cause: only ANOTHER workspace gains records that use a query's words. Any change of
/// the scores returned for this workspace comes from index statistics shared across workspaces.
fn foreign_workspace_probe() -> Value {
    let query = "q01";
    let scores = |extra: usize| {
        let mut set = data::load("dev-v1");
        set.queries.retain(|q| q.id == query);
        let words = set.queries[0].q.clone();
        for i in 0..extra {
            let mut foreign = set.record("d35").clone();
            foreign.id = format!("probe{i}");
            foreign.body = format!("{words} {i}");
            set.records.push(foreign);
        }
        let vault = Vault::build(&set, "none", "off", false);
        let mut m = measure(&set, &vault, Surface::Search);
        (m.violations, m.scores.remove(query).unwrap())
    };
    let ((_, before), (violations, after)) = (scores(0), scores(30));
    let changed = before
        .iter()
        .filter(|(id, x)| after.get(*id).is_some_and(|y| (**x - y).abs() > 1e-9))
        .count();
    json!({"query": query, "foreign_records_added": 30, "records_returned": before.len(),
           "records_whose_score_changed": changed, "violations": violations,
           "scores_before": before, "scores_after": after})
}

#[test]
#[ignore = "writes the quality baseline report"]
fn baseline_report() {
    let mut sets = Vec::new();
    let mut unstable = Vec::new();
    for name in SETS {
        let set = data::load(name);
        let mut runs = Vec::new();
        for (surface, strategy, normalization, expansion) in RUNS {
            let label = format!("{name} {} {strategy}", surface_name(surface));
            let vault = Vault::build(&set, normalization, expansion, false);
            let m = measure(&set, &vault, surface);
            // a second, independently built vault (new random identifiers)
            let again = measure(
                &set,
                &Vault::build(&set, normalization, expansion, false),
                surface,
            );
            let figures_changed = figure_changes(&m, &again);
            let clean = measure(
                &set,
                &Vault::build(&set, normalization, expansion, true),
                surface,
            );
            let differs = |other: &Measured| -> Vec<String> {
                m.results
                    .iter()
                    .filter(|(q, got)| other.results[*q] != **got)
                    .map(|(q, _)| q.clone())
                    .collect()
            };
            let not_repeated = differs(&again);
            if !not_repeated.is_empty() {
                unstable.push(json!({"run": label, "queries": not_repeated,
                                     "figures": figures_changed}));
            }
            let interference = differs(&clean);
            let eligible = |q: &str, id: &str| {
                let query = set.queries.iter().find(|x| x.id == q).unwrap();
                set.eligible(set.record(id), query, surface)
            };
            let rebuilt_scores = score_changes(&m, &again, eligible);
            let interference_scores = score_changes(&m, &clean, eligible);
            let failures: Vec<Value> = set
                .queries
                .iter()
                .filter_map(|q| {
                    let got = &m.results[&q.id];
                    let missed: Vec<&String> = q.rel.keys().filter(|r| !got.contains(r)).collect();
                    let noise = q.rel.is_empty() && !got.is_empty();
                    (!missed.is_empty() || noise).then(|| {
                        json!({"query": q.id, "lang": q.lang, "cat": q.cat,
                               "missed": missed, "returned": got})
                    })
                })
                .collect();
            let mut latency = m.latency_us.clone();
            latency.sort_unstable();
            let groups: BTreeMap<&String, Value> =
                m.groups.iter().map(|(k, g)| (k, g.report())).collect();
            println!("{label}: {}", groups[&"all".to_string()]);
            runs.push(json!({
                "surface": surface_name(surface),
                "strategy": strategy,
                "violations": m.violations,
                "leaks": m.leaks,
                "order_differs_without_undeliverable": interference,
                "score_differs_without_undeliverable": interference_scores,
                "score_differs_between_rebuilds": rebuilt_scores,
                "groups": groups,
                "failures": failures,
                "single_pass_latency_ms": {"p50": percentile(&latency, 50), "p95": percentile(&latency, 95)},
            }));
        }
        sets.push(json!({
            "set": name,
            "records": set.records.len(),
            "queries": set.queries.len(),
            "runs": runs,
        }));
    }
    let report = json!({
        "schema": "kaiwen-eval-report/1",
        "environment": environment("cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture baseline_report"),
        "not_repeated_between_two_vaults": unstable,
        "foreign_workspace_probe": foreign_workspace_probe(),
        "sets": sets,
    });
    write_report("m5a-baseline.json", &report);
}

/// Guards the comparison itself: a strategy that is silently not applied looks like the baseline.
#[test]
fn each_vault_really_uses_its_strategy() {
    let mut set = data::load("dev-v1");
    set.queries.truncate(1);
    set.queries[0].q = "calisma".into();
    set.queries[0].rel.clear();
    let mut record = set.record("d01").clone();
    record.id = "probe".into();
    record.title = "çalışma".into();
    record.body = "çalışma".into();
    set.records.push(record);
    let found = |normalization| {
        Vault::build(&set, normalization, "off", false)
            .ask(&set.queries[0], Surface::Search)
            .ids
    };
    assert!(found("none").is_empty());
    assert_eq!(found("turkic_ascii"), ["probe"]);
}
