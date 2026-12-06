//! Metric definitions of eval/GATES.md, checked on hand-computed cases.

use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const KS: [usize; 3] = [1, 3, 5];

fn hits(got: &[String], rel: &BTreeMap<String, u32>, k: usize) -> usize {
    got.iter().take(k).filter(|g| rel.contains_key(*g)).count()
}

pub fn precision_at(got: &[String], rel: &BTreeMap<String, u32>, k: usize) -> f64 {
    match got.len().min(k) {
        0 => 0.0,
        n => hits(got, rel, k) as f64 / n as f64,
    }
}

pub fn recall_at(got: &[String], rel: &BTreeMap<String, u32>, k: usize) -> f64 {
    hits(got, rel, k) as f64 / rel.len() as f64
}

pub fn reciprocal_rank(got: &[String], rel: &BTreeMap<String, u32>) -> f64 {
    got.iter()
        .position(|g| rel.contains_key(g))
        .map_or(0.0, |i| 1.0 / (i + 1) as f64)
}

pub fn ndcg_at(got: &[String], rel: &BTreeMap<String, u32>, k: usize) -> f64 {
    let gain = |grade: u32, i: usize| (f64::from(1u32 << grade) - 1.0) / ((i + 2) as f64).log2();
    let dcg: f64 = got
        .iter()
        .take(k)
        .enumerate()
        .map(|(i, g)| gain(rel.get(g).copied().unwrap_or(0), i))
        .sum();
    let mut ideal: Vec<u32> = rel.values().copied().collect();
    ideal.sort_unstable_by(|a, b| b.cmp(a));
    let best: f64 = ideal
        .iter()
        .take(k)
        .enumerate()
        .map(|(i, g)| gain(*g, i))
        .sum();
    if best == 0.0 { 0.0 } else { dcg / best }
}

/// Sums over one group of queries; `report` turns them into ratios.
#[derive(Default)]
pub struct Group {
    queries: usize,
    positive: usize,
    sums: BTreeMap<String, f64>,
    identifiers: (usize, usize),
    multi_topic: (usize, usize),
    abstention: (usize, usize),
    context: (usize, usize, usize),
    irrelevant: usize,
    violations: usize,
}

pub struct Outcome<'a> {
    pub cat: &'a str,
    pub rel: &'a BTreeMap<String, u32>,
    pub topics: &'a [Vec<String>],
    /// Eligible records returned, in order.
    pub got: &'a [String],
    /// Ineligible records returned.
    pub violations: usize,
}

impl Group {
    pub fn add(&mut self, o: &Outcome) {
        let relevant = o.got.iter().filter(|g| o.rel.contains_key(*g)).count();
        self.queries += 1;
        self.irrelevant += o.got.len() - relevant;
        self.violations += o.violations;
        if o.rel.is_empty() {
            self.abstention.0 += usize::from(o.got.is_empty());
            self.abstention.1 += 1;
            return;
        }
        self.positive += 1;
        let mut add = |name: String, v: f64| *self.sums.entry(name).or_default() += v;
        for k in KS {
            add(format!("precision@{k}"), precision_at(o.got, o.rel, k));
            add(format!("recall@{k}"), recall_at(o.got, o.rel, k));
        }
        add("mrr".into(), reciprocal_rank(o.got, o.rel));
        add("ndcg@5".into(), ndcg_at(o.got, o.rel, 5));
        self.context.0 += relevant;
        self.context.1 += o.got.len();
        self.context.2 += o.rel.len();
        if o.cat == "identifier" {
            let first = o.got.first().and_then(|g| o.rel.get(g)) == Some(&2);
            self.identifiers.0 += usize::from(first);
            self.identifiers.1 += 1;
        }
        if !o.topics.is_empty() {
            let all = o.topics.iter().all(|t| t.iter().any(|r| o.got.contains(r)));
            self.multi_topic.0 += usize::from(all);
            self.multi_topic.1 += 1;
        }
    }

    pub fn violations(&self) -> usize {
        self.violations
    }

    pub fn report(&self) -> Value {
        let round = |x: f64| (x * 1000.0).round() / 1000.0;
        let ratio = |a: usize, b: usize| (b > 0).then(|| round(a as f64 / b as f64));
        let mut out = json!({
            "queries": self.queries,
            "with_relevant": self.positive,
            "context_precision": ratio(self.context.0, self.context.1),
            "context_recall": ratio(self.context.0, self.context.2),
            "irrelevant_per_query": ratio(self.irrelevant, self.queries),
            "identifier_success": [self.identifiers.0, self.identifiers.1],
            "multi_topic_coverage": [self.multi_topic.0, self.multi_topic.1],
            "abstention": [self.abstention.0, self.abstention.1],
            "violations": self.violations,
        });
        for (name, sum) in &self.sums {
            out[name] = json!(round(sum / self.positive as f64));
        }
        out
    }
}

#[test]
fn metrics_match_hand_computed_values() {
    let rel: BTreeMap<String, u32> = [("a".to_string(), 2), ("b".to_string(), 1)].into();
    let got: Vec<String> = ["x", "b", "a"].map(String::from).to_vec();
    assert_eq!(precision_at(&got, &rel, 1), 0.0);
    assert_eq!(precision_at(&got, &rel, 5), 2.0 / 3.0);
    assert_eq!(recall_at(&got, &rel, 1), 0.0);
    assert_eq!(recall_at(&got, &rel, 3), 1.0);
    assert_eq!(reciprocal_rank(&got, &rel), 0.5);
    // dcg = 1/log2(3) + 3/log2(4); ideal = 3/log2(2) + 1/log2(3)
    let third = 1.0 / 3f64.log2();
    assert!((ndcg_at(&got, &rel, 5) - (third + 1.5) / (3.0 + third)).abs() < 1e-12);
    assert_eq!(precision_at(&[], &rel, 3), 0.0);
    assert_eq!(reciprocal_rank(&[], &rel), 0.0);

    let mut g = Group::default();
    let topics = vec![vec!["a".to_string()], vec!["c".to_string()]];
    g.add(&Outcome {
        cat: "identifier",
        rel: &rel,
        topics: &topics,
        got: &got,
        violations: 1,
    });
    let none = BTreeMap::new();
    g.add(&Outcome {
        cat: "no_answer",
        rel: &none,
        topics: &[],
        got: &[],
        violations: 0,
    });
    let r = g.report();
    assert_eq!(r["identifier_success"], json!([0, 1]));
    assert_eq!(r["multi_topic_coverage"], json!([0, 1]));
    assert_eq!(r["abstention"], json!([1, 1]));
    assert_eq!(r["violations"], 1);
    assert_eq!(r["context_precision"], 0.667);
    assert_eq!(r["irrelevant_per_query"], 0.5);
}
