//! Retrieval strategies A-D, Reciprocal Rank Fusion, corpus loading and evaluation metrics.

use crate::db::{Db, Edge, Mem, R, WalkOpts};
use crate::vector::{ExactIndex, hash_vector};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Current,
    Historical,
}

/// A: BM25 baseline. B: BM25 + metadata/status filters. C: B + bounded graph expansion.
/// D: hybrid (BM25 + graph + exact synthetic vector) fused with RRF, plus explicit
/// dependency/validity constraints and dependency-closure support records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    A,
    B,
    C,
    D,
    /// Ablation: B plus the explicit dependency-validity constraint (no graph, no vectors).
    BV,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: String,
    /// Added by dependency closure (a required support), not by ranking.
    pub support: bool,
}

pub const RRF_K: f64 = 60.0;
/// Minimum cosine similarity for a vector candidate to enter fusion. Without a threshold an
/// exact nearest-neighbour search always returns k items, even for queries with no answer.
pub const VEC_MIN_COS: f32 = 0.25;

/// Reciprocal Rank Fusion (Cormack, Clarke, Buettcher; SIGIR 2009): score = sum 1/(k + rank).
/// Deterministic: ties broken by id.
pub fn rrf(lists: &[Vec<String>], k: f64, limit: usize) -> Vec<(String, f64)> {
    let mut score: HashMap<&str, f64> = HashMap::new();
    for l in lists {
        for (i, id) in l.iter().enumerate() {
            *score.entry(id.as_str()).or_insert(0.0) += 1.0 / (k + (i + 1) as f64);
        }
    }
    let mut out: Vec<(String, f64)> = score.into_iter().map(|(i, s)| (i.to_string(), s)).collect();
    out.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    out.truncate(limit);
    out
}

pub struct Engine<'a> {
    pub db: &'a Db,
    vecs: HashMap<String, ExactIndex>,
}

const GRAPH_KINDS: [&str; 3] = ["related_to", "depends_on", "supports"];

impl<'a> Engine<'a> {
    pub fn new(db: &'a Db) -> Self {
        Self {
            db,
            vecs: HashMap::new(),
        }
    }

    /// Load the exact in-memory vector index of one workspace from the SQLite BLOBs.
    pub fn build_vectors(&mut self, ws: &str) -> R<()> {
        let mut ix = ExactIndex::new();
        for (id, v) in self.db.vectors_of(ws)? {
            ix.push(id, &v);
        }
        self.vecs.insert(ws.to_string(), ix);
        Ok(())
    }

    pub fn vector_bytes(&self) -> usize {
        self.vecs.values().map(ExactIndex::bytes).sum()
    }

    fn passes(&self, ws: &str, id: &str, mode: Mode) -> R<bool> {
        Ok(match mode {
            Mode::Historical => true,
            Mode::Current => self.db.get(ws, id)?.is_some_and(|m| m.status == "current"),
        })
    }

    pub fn search(
        &self,
        ws: &str,
        text: &str,
        mode: Mode,
        k: usize,
        strat: Strategy,
    ) -> R<Vec<Hit>> {
        let plain = |ids: Vec<String>| {
            ids.into_iter()
                .map(|id| Hit { id, support: false })
                .collect::<Vec<_>>()
        };
        match strat {
            Strategy::A => Ok(plain(
                self.db
                    .bm25(ws, text, k, false)?
                    .into_iter()
                    .map(|x| x.0)
                    .collect(),
            )),
            Strategy::B => {
                let only_current = mode == Mode::Current;
                Ok(plain(
                    self.db
                        .bm25(ws, text, k, only_current)?
                        .into_iter()
                        .map(|x| x.0)
                        .collect(),
                ))
            }
            Strategy::C => {
                let only_current = mode == Mode::Current;
                let base: Vec<String> = self
                    .db
                    .bm25(ws, text, k, only_current)?
                    .into_iter()
                    .map(|x| x.0)
                    .collect();
                let seeds: Vec<String> = base.iter().take(3).cloned().collect();
                let walk = self.db.bfs(
                    ws,
                    &seeds,
                    &WalkOpts {
                        kinds: &GRAPH_KINDS,
                        outgoing: true,
                        incoming: true,
                        max_depth: 2,
                        max_nodes: 20,
                    },
                )?;
                let mut score: HashMap<String, f64> = HashMap::new();
                for (i, id) in base.iter().enumerate() {
                    *score.entry(id.clone()).or_insert(0.0) += 1.0 / (1.0 + i as f64);
                }
                for (id, _depth, s) in walk {
                    if self.passes(ws, &id, mode)? {
                        *score.entry(id).or_insert(0.0) += 0.5 * s;
                    }
                }
                let mut all: Vec<(String, f64)> = score.into_iter().collect();
                all.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.0.cmp(&b.0))
                });
                all.truncate(k);
                Ok(plain(all.into_iter().map(|x| x.0).collect()))
            }
            Strategy::D => self.hybrid(ws, text, mode, k),
            Strategy::BV => {
                let only_current = mode == Mode::Current;
                let mut out = Vec::new();
                for (id, _) in self.db.bm25(ws, text, 50, only_current)? {
                    if mode == Mode::Current && self.db.is_valid(ws, &id)? != Some(true) {
                        continue;
                    }
                    out.push(Hit { id, support: false });
                    if out.len() == k {
                        break;
                    }
                }
                Ok(out)
            }
        }
    }

    fn hybrid(&self, ws: &str, text: &str, mode: Mode, k: usize) -> R<Vec<Hit>> {
        let only_current = mode == Mode::Current;
        let lexical: Vec<String> = self
            .db
            .bm25(ws, text, 50, only_current)?
            .into_iter()
            .map(|x| x.0)
            .collect();
        let seeds: Vec<String> = lexical.iter().take(5).cloned().collect();
        let mut graph: Vec<String> = Vec::new();
        for (id, _d, _s) in self.db.bfs(
            ws,
            &seeds,
            &WalkOpts {
                kinds: &GRAPH_KINDS,
                outgoing: true,
                incoming: true,
                max_depth: 2,
                max_nodes: 30,
            },
        )? {
            if self.passes(ws, &id, mode)? {
                graph.push(id);
            }
        }
        let mut vector: Vec<String> = Vec::new();
        if let Some(ix) = self.vecs.get(ws) {
            for (id, sim) in ix.search(&hash_vector(text), 50) {
                if sim >= VEC_MIN_COS && self.passes(ws, &id, mode)? {
                    vector.push(id);
                }
            }
        }
        let fused = rrf(&[lexical, graph, vector], RRF_K, 200);
        // explicit dependency/validity constraint (current mode only)
        let mut main: Vec<String> = Vec::new();
        for (id, _) in fused {
            if mode == Mode::Current && self.db.is_valid(ws, &id)? != Some(true) {
                continue;
            }
            main.push(id);
            if main.len() == k {
                break;
            }
        }
        let mut hits: Vec<Hit> = main
            .iter()
            .map(|id| Hit {
                id: id.clone(),
                support: false,
            })
            .collect();
        // dependency closure: required (valid, current) supports of every selected claim
        let mut have: HashSet<String> = main.iter().cloned().collect();
        for id in &main {
            for (s, _d, _w) in self.db.bfs(
                ws,
                std::slice::from_ref(id),
                &WalkOpts {
                    kinds: &["depends_on"],
                    outgoing: true,
                    incoming: false,
                    max_depth: 4,
                    max_nodes: 20,
                },
            )? {
                if self.passes(ws, &s, Mode::Current)? && have.insert(s.clone()) {
                    hits.push(Hit {
                        id: s,
                        support: true,
                    });
                }
            }
        }
        Ok(hits)
    }
}

// ---------------------------------------------------------------------------------- corpus

#[derive(Clone, Debug)]
pub struct Query {
    pub id: String,
    pub ws: String,
    pub text: String,
    pub mode: Mode,
    pub cat: String,
    pub relevant: Vec<String>,
    pub support: Vec<String>,
}

pub struct Corpus {
    pub mems: Vec<Mem>,
    pub edges: Vec<Edge>,
    pub queries: Vec<Query>,
    pub truth_stale: HashSet<String>,
    ws_of: HashMap<String, String>,
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}
fn strs(v: &Value, k: &str) -> Vec<String> {
    v[k].as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

impl Corpus {
    pub fn from_json(text: &str) -> Corpus {
        let v: Value = serde_json::from_str(text).expect("corpus json");
        let mems: Vec<Mem> = v["memories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| Mem {
                ws: s(m, "ws"),
                id: s(m, "id"),
                kind: s(m, "kind"),
                status: s(m, "status"),
                rev: m["rev"].as_i64().unwrap_or(1),
                title: s(m, "title"),
                body: s(m, "body"),
            })
            .collect();
        let edges = v["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| Edge {
                ws: s(e, "ws"),
                src: s(e, "src"),
                dst: s(e, "dst"),
                kind: s(e, "kind"),
                weight: e["weight"].as_f64().unwrap_or(1.0),
                bound_rev: e["bound_rev"].as_i64().unwrap_or(1),
            })
            .collect();
        let queries = v["queries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| Query {
                id: s(q, "id"),
                ws: s(q, "ws"),
                text: s(q, "text"),
                mode: if s(q, "mode") == "historical" {
                    Mode::Historical
                } else {
                    Mode::Current
                },
                cat: s(q, "cat"),
                relevant: strs(q, "relevant"),
                support: strs(q, "support"),
            })
            .collect();
        let truth_stale = strs(&v, "truth_stale").into_iter().collect();
        let ws_of = mems.iter().map(|m| (m.id.clone(), m.ws.clone())).collect();
        Corpus {
            mems,
            edges,
            queries,
            truth_stale,
            ws_of,
        }
    }

    pub fn load_into(&self, db: &Db) -> R<()> {
        for m in &self.mems {
            db.upsert(m)?;
        }
        for e in &self.edges {
            db.add_edge(e)?;
        }
        Ok(())
    }

    pub fn workspace_of(&self, id: &str) -> Option<&str> {
        self.ws_of.get(id).map(String::as_str)
    }

    pub fn workspaces(&self) -> Vec<String> {
        let mut w: Vec<String> = self
            .mems
            .iter()
            .map(|m| m.ws.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        w.sort();
        w
    }
}

// ---------------------------------------------------------------------------------- metrics

#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub queries: usize,
    pub recall5: f64,
    pub recall10: f64,
    pub precision5: f64,
    pub mrr: f64,
    /// Stale (superseded or dependency-invalid) share of returned results, current-mode queries.
    pub stale_rate: f64,
    /// Share of required supporting records present in the returned list.
    pub dep_coverage: f64,
    /// Returned hits that belong to a different workspace than the query (must be 0).
    pub isolation_violations: usize,
    /// Queries that have NO relevant record (negative/isolation) but still returned results.
    pub empty_queries_returning_results: usize,
}

pub fn evaluate(
    engine: &Engine,
    corpus: &Corpus,
    strat: Strategy,
    filter: impl Fn(&Query) -> bool,
) -> R<Metrics> {
    let (mut n, mut nrel, mut r5, mut r10, mut mrr, mut p5) = (0usize, 0usize, 0.0, 0.0, 0.0, 0.0);
    let (mut stale, mut hits_total) = (0usize, 0usize);
    let (mut cov, mut ncov) = (0.0, 0usize);
    let (mut viol, mut empty_bad) = (0usize, 0usize);
    for q in corpus.queries.iter().filter(|q| filter(q)) {
        n += 1;
        let hits = engine.search(&q.ws, &q.text, q.mode, 10, strat)?;
        let main: Vec<&Hit> = hits.iter().filter(|h| !h.support).collect();
        for h in &hits {
            if corpus.workspace_of(&h.id).is_some_and(|w| w != q.ws) {
                viol += 1;
            }
        }
        if q.relevant.is_empty() {
            if !main.is_empty() {
                empty_bad += 1;
            }
        } else {
            nrel += 1;
            let rel: HashSet<&str> = q.relevant.iter().map(String::as_str).collect();
            let found = |k: usize| {
                main.iter()
                    .take(k)
                    .filter(|h| rel.contains(h.id.as_str()))
                    .count() as f64
                    / rel.len() as f64
            };
            r5 += found(5);
            r10 += found(10);
            let top5 = main.iter().take(5);
            let n5 = main.len().min(5);
            if n5 > 0 {
                p5 += top5.filter(|h| rel.contains(h.id.as_str())).count() as f64 / n5 as f64;
            }
            if let Some(pos) = main.iter().position(|h| rel.contains(h.id.as_str())) {
                mrr += 1.0 / (pos + 1) as f64;
            }
        }
        if q.mode == Mode::Current {
            for h in main.iter().take(10) {
                hits_total += 1;
                if corpus.truth_stale.contains(&h.id) {
                    stale += 1;
                }
            }
        }
        if !q.support.is_empty() {
            ncov += 1;
            let got: HashSet<&str> = hits.iter().map(|h| h.id.as_str()).collect();
            cov += q
                .support
                .iter()
                .filter(|s| got.contains(s.as_str()))
                .count() as f64
                / q.support.len() as f64;
        }
    }
    let div = |a: f64, b: usize| if b == 0 { 0.0 } else { a / b as f64 };
    Ok(Metrics {
        queries: n,
        recall5: div(r5, nrel),
        recall10: div(r10, nrel),
        precision5: div(p5, nrel),
        mrr: div(mrr, nrel),
        stale_rate: div(stale as f64, hits_total),
        dep_coverage: div(cov, ncov),
        isolation_violations: viol,
        empty_queries_returning_results: empty_bad,
    })
}
