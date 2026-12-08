//! M5-F (ADR-0050): the experimental fusion on the frozen sets.
//!
//! * `fusion_returns_only_deliverable_records_on_the_frozen_sets`: always run, deterministic fake
//!   embedder. Safety, interference and determinism only; says nothing about quality.
//! * `real_models_dev_report`: ignored, needs both verified packages (`KAIWEN_E5_PACKAGE`,
//!   `KAIWEN_GRANITE_PACKAGE`). Quality on **dev-v1 only**: heldout-v1 is not used for any fusion
//!   choice and is not run here.
#![allow(dead_code)]

#[path = "../../memory-storage/tests/m5_eval/data.rs"]
mod data;
#[path = "../../memory-storage/tests/m5_eval/metrics.rs"]
mod metrics;
#[path = "../../memory-storage/tests/m5_eval/vault.rs"]
mod vault;

use data::{Query, SETS, Set, Surface};
use memory_core::FusionRule::{LexicalEvidence, Plain};
use memory_core::dense::FakeQueryEmbedder;
use memory_core::index::FakeEmbedder;
use metrics::{Group, Outcome};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use vault::{Answer, Vault};

struct Measured {
    results: BTreeMap<String, Vec<String>>,
    violations: usize,
    leaks: usize,
    /// the whole returned list
    ranked: BTreeMap<String, Group>,
    /// the first five, read as a context: noise, coverage, abstention
    top5: BTreeMap<String, Group>,
}

fn measure(set: &Set, vault: &Vault, surface: Surface, ask: &dyn Fn(&Query) -> Answer) -> Measured {
    let mut m = Measured {
        results: BTreeMap::new(),
        violations: 0,
        leaks: 0,
        ranked: BTreeMap::new(),
        top5: BTreeMap::new(),
    };
    for q in &set.queries {
        let answer = ask(q);
        let (eligible, other): (Vec<String>, Vec<String>) = answer
            .ids
            .into_iter()
            .partition(|id| set.eligible(set.record(id), q, surface));
        for r in &set.records {
            if !set.forbidden(r, q) {
                continue;
            }
            let id = vault.id(&r.id).is_some_and(|v| answer.raw.contains(v));
            m.leaks += usize::from(id || answer.raw.contains(&r.body));
        }
        m.violations += other.len();
        let mut keys = vec![
            "all".to_string(),
            format!("lang:{}", q.lang),
            format!("cat:{}", q.cat),
        ];
        if let Some(to) = &q.to {
            keys.push(format!("cross:{}>{to}", q.lang));
        }
        for (groups, got) in [
            (&mut m.ranked, &eligible[..]),
            (&mut m.top5, &eligible[..eligible.len().min(5)]),
        ] {
            let outcome = Outcome {
                cat: &q.cat,
                rel: &q.rel,
                topics: &q.topics,
                got,
                violations: other.len(),
            };
            for key in &keys {
                groups.entry(key.clone()).or_default().add(&outcome);
            }
        }
        m.results.insert(q.id.clone(), eligible);
    }
    m
}

fn report(m: &Measured) -> Value {
    let of = |g: &BTreeMap<String, Group>| -> BTreeMap<String, Value> {
        g.iter().map(|(k, g)| (k.clone(), g.report())).collect()
    };
    json!({"ranked": of(&m.ranked), "top5_as_context": of(&m.top5),
           "violations": m.violations, "leaks": m.leaks, "results": m.results})
}

#[test]
fn fusion_returns_only_deliverable_records_on_the_frozen_sets() {
    let embedder = Arc::new(FakeEmbedder::new(64));
    let query = FakeQueryEmbedder(embedder.clone());
    for name in SETS {
        let set = data::load(name);
        let full = Vault::build(&set, "none", "off", false);
        let clean = Vault::build_clean_same_history(&set);
        full.index(embedder.clone());
        clean.index(embedder.clone());
        for (rule, protection) in [
            (Plain, true),
            (Plain, false),
            (LexicalEvidence, true),
            (LexicalEvidence, false),
        ] {
            let run = |v: &Vault| {
                measure(&set, v, Surface::Search, &|q| {
                    let (answer, found) = v.ask_fused(q, &query, protection, rule);
                    assert_eq!(found.channel, memory_core::FusionChannel::Fused, "{}", q.id);
                    assert!(found.complete, "{}", q.id);
                    answer
                })
            };
            let (a, again, b) = (run(&full), run(&full), run(&clean));
            assert_eq!(a.violations, 0, "{name}");
            assert_eq!(a.leaks, 0, "{name}");
            assert_eq!(a.results, again.results, "{name}: repeated runs differ");
            assert_eq!(
                a.results, b.results,
                "{name}: undeliverable records change the answer"
            );
        }
    }
}

#[cfg(feature = "candle")]
mod real {
    use super::*;
    use memory_core::FusionRule;
    use memory_core::dense::QueryEmbedder;
    use memory_core::index::Embedder;
    use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
    use memory_inference::engine::LocalEmbedder;

    fn open(var: &str) -> Arc<LocalEmbedder> {
        let root = std::env::var(var).unwrap_or_else(|_| panic!("{var}"));
        Arc::new(
            LocalEmbedder::open(
                std::path::Path::new(&root),
                vec![Box::new(CandleCpuFactory)],
                DevicePolicy::default(),
            )
            .unwrap(),
        )
    }

    #[test]
    #[ignore = "needs both verified model packages; writes the dev-v1 fusion report"]
    fn real_models_dev_report() {
        let set = data::load("dev-v1");
        let mut systems: BTreeMap<String, Value> = BTreeMap::new();
        let mut safety = 0;
        let mut add = |name: &str, m: Measured| {
            safety += m.violations + m.leaks;
            systems.insert(name.to_string(), report(&m));
        };
        let lexical = Vault::build(&set, "none", "off", false);
        add(
            "bm25",
            measure(&set, &lexical, Surface::Search, &|q| {
                lexical.ask(q, Surface::Search)
            }),
        );
        add(
            "compiler_bm25",
            measure(&set, &lexical, Surface::Compile, &|q| {
                lexical.ask(q, Surface::Compile)
            }),
        );
        let mut spaces = Vec::new();
        for (label, var) in [
            ("e5", "KAIWEN_E5_PACKAGE"),
            ("granite", "KAIWEN_GRANITE_PACKAGE"),
        ] {
            // one vault per model: a vault never holds two spaces
            let model = open(var);
            let vault = Vault::build(&set, "none", "off", false);
            vault.index(model.clone());
            spaces.push(Embedder::space(&*model).id());
            let query: &dyn QueryEmbedder = &*model;
            add(
                &format!("dense_{label}"),
                measure(&set, &vault, Surface::Search, &|q| {
                    vault.ask_dense(q, query).0
                }),
            );
            let variants: [(&str, bool, FusionRule); 4] = [
                ("", true, Plain),
                ("_unprotected", false, Plain),
                ("_evidence", true, LexicalEvidence),
                ("_evidence_unprotected", false, LexicalEvidence),
            ];
            for (suffix, protection, rule) in variants {
                add(
                    &format!("fused_{label}{suffix}"),
                    measure(&set, &vault, Surface::Search, &|q| {
                        let (answer, found) = vault.ask_fused(q, query, protection, rule);
                        assert_eq!(found.channel, memory_core::FusionChannel::Fused);
                        answer
                    }),
                );
            }
        }
        assert_eq!(safety, 0);
        let commit = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let out = json!({"schema": "kaiwen-eval-fusion/1", "set": "dev-v1", "commit": commit,
            "rrf_k": memory_core::fusion::RRF_K, "evidence_share": memory_core::fusion::EVIDENCE_SHARE, "candidate_depth": memory_core::fusion::CANDIDATE_DEPTH,
            "compiler_budget_tokens": "per query, default 800", "spaces": spaces,
            "manifest": data::manifest(), "systems": systems});
        let path = std::env::var("KAIWEN_EVAL_OUT").expect("KAIWEN_EVAL_OUT");
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
    }
}
