//! Turkish retrieval strategies, measured AFTER ranking and context compilation (800 tokens),
//! through the production service on temporary SYNTHETIC vaults, plus the guarantees every
//! strategy must keep. The table: `cargo test --release -p memory-storage --test retrieval_eval
//! -- --ignored --nocapture`.

use memory_core::context::{Profile, estimate_tokens};
use memory_core::event::Privacy;
use memory_core::model::*;
use memory_core::{CompileInput, Compiled, Limits, MemoryPatch, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;
use tempfile::TempDir;

const STRATEGIES: [(&str, &str, &str); 5] = [
    ("exact (baseline, default)", "none", "off"),
    ("prefix5", "none", "prefix5"),
    ("hybrid", "none", "hybrid"),
    ("fallback", "none", "fallback"),
    ("turkic_ascii normalisation", "turkic_ascii", "off"),
];

struct Fx {
    _dir: TempDir,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    ws: String,
    /// vault id -> data set id
    names: BTreeMap<String, String>,
}

fn fx(normalization: &str, expansion: &str) -> Fx {
    let mut cfg = VaultConfig::default();
    cfg.search.normalization = normalization.into();
    cfg.search.expansion = expansion.into();
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(store, Limits::default(), cfg.search_config().unwrap());
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    Fx {
        _dir: dir,
        svc,
        owner,
        ws,
        names: BTreeMap::new(),
    }
}

impl Fx {
    fn add(&mut self, ws: &str, name: &str, title: &str, content: &str) -> String {
        let new = NewMemory {
            title: title.into(),
            content: content.into(),
            ..Default::default()
        };
        let id = self
            .svc
            .create_memory(&self.owner, ws, new, None)
            .unwrap()
            .value
            .id;
        self.names.insert(id.clone(), name.into());
        id
    }
    fn compile(&self, p: &Principal, query: &str) -> Compiled {
        let session = self.svc.create_session(p, &self.ws, None, "eval").unwrap();
        let input = CompileInput {
            session_id: session.id,
            query: Some(query.into()),
            project_id: None,
            profile: Profile::Task,
            budget_tokens: Some(800),
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        self.svc.compile_context(p, &self.ws, input).unwrap()
    }
    fn selected(&self, c: &Compiled) -> Vec<String> {
        c.receipt
            .items
            .iter()
            .map(|i| self.names[&i.memory_id].clone())
            .collect()
    }
    fn ask(&self, query: &str) -> Vec<String> {
        self.selected(&self.compile(&self.owner, query))
    }
}

struct Set {
    name: &'static str,
    memories: Vec<(String, String, String)>,
    queries: Vec<(String, String, Vec<String>)>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap().to_string()
}

fn load(name: &'static str, json: &str) -> Set {
    let v: Value = serde_json::from_str(json).unwrap();
    // the M0-B corpus has two workspaces and statuses; only current records of the main one
    let main = |x: &&Value| x["ws"].is_null() || x["ws"] == "wsaa";
    let memories: Vec<_> = v["memories"]
        .as_array()
        .unwrap()
        .iter()
        .filter(main)
        .filter(|m| m["status"].is_null() || m["status"] == "current")
        .map(|m| (text(&m["id"]), text(&m["title"]), text(&m["body"])))
        .collect();
    let queries = v["queries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(main)
        .filter(|q| q["mode"].is_null() || q["mode"] == "current")
        .map(|q| {
            let relevant = q["relevant"]
                .as_array()
                .unwrap()
                .iter()
                .map(text)
                .filter(|r| memories.iter().any(|m| &m.0 == r))
                .collect();
            (text(&q["cat"]), text(&q["text"]), relevant)
        })
        .collect();
    Set {
        name,
        memories,
        queries,
    }
}

/// The same records and queries with long neutral bodies, so the budget has to choose.
fn padded(mut set: Set) -> Set {
    set.name = "held-out, long records (budget pressure)";
    for m in &mut set.memories {
        m.2.push_str(&" Ek not: bu paragraf yalnızca uzunluk içindir.".repeat(12));
    }
    set
}

fn sets() -> Vec<Set> {
    vec![
        padded(load("", include_str!("data/retrieval_heldout_tr.json"))),
        load(
            "M0-B (development)",
            include_str!("../../../spikes/retrieval-validation/corpus/corpus.json"),
        ),
        load(
            "held-out Turkish",
            include_str!("data/retrieval_heldout_tr.json"),
        ),
    ]
}

#[derive(Default)]
struct Score {
    tp: usize,
    fp: usize,
    relevant: usize,
    p_at_3: f64,
    r_at_3: f64,
    positive_queries: usize,
    multi: usize,
    multi_covered: usize,
    identifiers: usize,
    identifiers_first: usize,
    lost_to_budget: usize,
    irrelevant_tokens: usize,
    context_tokens: usize,
    duplicates: usize,
    latency_us: Vec<u128>,
    by_category: BTreeMap<String, (usize, usize, usize)>,
}

fn measure(set: &Set, normalization: &str, expansion: &str) -> Score {
    let mut f = fx(normalization, expansion);
    let ws = f.ws.clone();
    for (name, title, body) in &set.memories {
        f.add(&ws, name, title, body);
    }
    let ids: BTreeMap<&String, &String> = f.names.iter().map(|(id, n)| (n, id)).collect();
    let mut s = Score::default();
    for (cat, query, want) in &set.queries {
        let started = Instant::now();
        let c = f.compile(&f.owner, query);
        s.latency_us.push(started.elapsed().as_micros());
        let got = f.selected(&c);
        let hits = got.iter().filter(|g| want.contains(g)).count();
        s.tp += hits;
        s.fp += got.len() - hits;
        s.relevant += want.len();
        let category = s.by_category.entry(cat.clone()).or_default();
        category.0 += hits;
        category.1 += want.len();
        category.2 += got.len() - hits;
        if !want.is_empty() {
            let top = got.iter().take(3).filter(|g| want.contains(g)).count();
            s.positive_queries += 1;
            s.p_at_3 += top as f64 / got.len().clamp(1, 3) as f64;
            s.r_at_3 += top as f64 / want.len() as f64;
        }
        if want.len() > 1 {
            s.multi += 1;
            s.multi_covered += usize::from(hits == want.len());
        }
        if cat == "identifier" && !want.is_empty() {
            s.identifiers += 1;
            s.identifiers_first += usize::from(got.first().is_some_and(|g| want.contains(g)));
        }
        s.lost_to_budget += c
            .receipt
            .exclusions
            .iter()
            .filter(|e| e.reason == "budget" && want.iter().any(|w| ids[w] == &e.memory_id))
            .count();
        for item in &c.receipt.items {
            if !want.contains(&f.names[&item.memory_id]) {
                let line = c.text.lines().find(|l| l.contains(&item.memory_id));
                s.irrelevant_tokens += line.map_or(0, |l| estimate_tokens(l.len()));
            }
        }
        s.context_tokens += estimate_tokens(c.text.len());
        let unique: std::collections::BTreeSet<_> = got.iter().collect();
        s.duplicates += got.len() - unique.len();
    }
    s
}

#[test]
#[ignore = "prints the comparison table"]
fn comparison_table() {
    for set in sets() {
        println!(
            "\n### {}: {} records, {} queries",
            set.name,
            set.memories.len(),
            set.queries.len()
        );
        println!(
            "| strategy | precision | recall | false positives | P@3 | R@3 | multi-topic | identifiers first | relevant lost to budget | irrelevant tokens/query | context tokens/query | duplicates | latency p50/p95 ms |"
        );
        println!("|{}", "---|".repeat(13));
        let mut categories = Vec::new();
        for (label, normalization, expansion) in STRATEGIES {
            let mut s = measure(&set, normalization, expansion);
            s.latency_us.sort_unstable();
            let n = s.latency_us.len();
            let q = set.queries.len();
            let positive = s.positive_queries as f64;
            println!(
                "| {label} | {:.2} | {:.2} | {} | {:.2} | {:.2} | {}/{} | {}/{} | {} | {} | {} | {} | {:.1}/{:.1} |",
                s.tp as f64 / (s.tp + s.fp).max(1) as f64,
                s.tp as f64 / s.relevant as f64,
                s.fp,
                s.p_at_3 / positive,
                s.r_at_3 / positive,
                s.multi_covered,
                s.multi,
                s.identifiers_first,
                s.identifiers,
                s.lost_to_budget,
                s.irrelevant_tokens / q,
                s.context_tokens / q,
                s.duplicates,
                s.latency_us[n / 2] as f64 / 1000.0,
                s.latency_us[n * 95 / 100] as f64 / 1000.0,
            );
            categories.push((label, s.by_category));
        }
        println!("\nPer category, found/relevant (+false positives):");
        for (label, by) in categories {
            let cells: Vec<String> = by
                .iter()
                .map(|(c, (h, r, fp))| format!("{c} {h}/{r} (+{fp})"))
                .collect();
            println!("- {label}: {}", cells.join(", "));
        }
    }
}

/// The live miss: A and B are the synthetic records and the prompt of the retest.
#[test]
fn the_conversation_c_miss_is_reproduced_and_each_expansion_finds_the_record() {
    for (label, normalization, expansion) in STRATEGIES {
        let mut f = fx(normalization, expansion);
        let ws = f.ws.clone();
        f.add(&ws, "A", "Lantern: retry queue — HERON-1492 halka tampon kararları", "Lantern servisinin yeniden deneme kuyruğu HERON-1492 adlı bir halka tampon. Kapasite: 128 slot. Taşma politikası: dolunca en eski girdi silinir. Taşma testinin adı: TERN-2433.");
        f.add(&ws, "B", "Lantern: ölü mektup arşivi — OSPREY-5127", "Lantern servisinde işlenemeyen ölü mektuplar OSPREY-5127 adlı arşivde yedi gün saklanacak. Her gece 03:00'te çalışan bir temizleme işi olacak.");
        let got = f.ask("Lantern'da ölü mektuplar nasıl siliniyor ve kuyruk kapasitesi kaç?");
        assert!(got.contains(&"B".to_string()), "{label}: {got:?}");
        let expanded = expansion != "off";
        assert_eq!(got.contains(&"A".to_string()), expanded, "{label}: {got:?}");
        assert_eq!(f.ask("TERN-2433"), ["A"], "{label}");
    }
}

#[test]
fn every_strategy_keeps_isolation_sharing_revisions_dependencies_and_budget() {
    for (label, normalization, expansion) in STRATEGIES {
        let mut f = fx(normalization, expansion);
        let ws = f.ws.clone();
        let other = f.svc.create_workspace(&f.owner, "other").unwrap().id;
        let project = f.svc.create_project(&f.owner, &ws, "p").unwrap().id;
        f.add(&other, "foreign", "kuyruk", "kuyruk başka alanda");
        let scoped = NewMemory {
            title: "kuyruk projesi".into(),
            content: "kuyruk yalnız projede".into(),
            project_id: Some(project),
            ..Default::default()
        };
        let scoped = f.svc.create_memory(&f.owner, &ws, scoped, None).unwrap();
        f.names.insert(scoped.value.id, "scoped".into());
        let withheld = f.add(&ws, "withheld", "gizli", "kuyruk gizli ayrıntı");
        let shared = f.add(&ws, "shared", "açık", "kuyruğu paylaşılan ayrıntı");
        let revised = f.add(&ws, "revised", "sürüm", "kuyruk eski metin");
        let patch = MemoryPatch {
            expected_revision: 1,
            content: Some("bambaşka yeni metin".into()),
            ..Default::default()
        };
        f.svc
            .update_memory(&f.owner, &ws, &revised, patch, None)
            .unwrap();

        // the superseded revision text and other scopes never match
        let got = f.ask("kuyruk");
        for hidden in ["foreign", "scoped", "revised"] {
            assert!(!got.iter().any(|g| g == hidden), "{label}: {got:?}");
        }
        assert!(got.contains(&"withheld".to_string()), "{label}: {got:?}");

        // an agent that may receive only the shared record: the withheld exact match must
        // neither appear nor change what the fallback does
        let agent = f
            .svc
            .create_principal(&f.owner, "agent", PrincipalKind::Agent, false)
            .unwrap();
        let grant = Grant {
            read: true,
            write: true,
            verify: false,
            admin: false,
        };
        f.svc
            .set_grant(&f.owner, &ws, &agent.principal.id, grant)
            .unwrap();
        f.svc.set_provider(&f.owner, &ws, "x", "external").unwrap();
        f.svc
            .set_binding(&f.owner, &ws, &agent.principal.id, "x")
            .unwrap();
        f.svc
            .set_sharing(&f.owner, &ws, &shared, Privacy::Shareable)
            .unwrap();
        let agent = f.svc.authenticate(&agent.token).unwrap();
        let c = f.compile(&agent, "kuyruk");
        assert!(!format!("{:?}{}", c.receipt, c.text).contains(&withheld));
        let expected: &[&str] = if expansion == "off" { &[] } else { &["shared"] };
        assert_eq!(f.selected(&c), expected, "{label}");

        // budget is hard
        for i in 0..40 {
            f.add(
                &ws,
                &format!("n{i}"),
                &format!("kuyruk notu {i}"),
                &"ayrıntı ".repeat(60),
            );
        }
        let c = f.compile(&f.owner, "kuyruk");
        assert!(estimate_tokens(c.text.len()) <= 800, "{label}");
    }
}

#[test]
fn a_prefix_only_match_ranks_below_exact_ones_and_invalidated_dependents_stay_out() {
    for expansion in ["prefix5", "hybrid", "fallback"] {
        let mut f = fx("none", expansion);
        let ws = f.ws.clone();
        let base = f.add(&ws, "base", "temel", "temel ayar");
        let dependent = f.add(&ws, "dependent", "bağımlı", "kuyruğu bağımlı kayıt");
        let relation = memory_core::RelationInput {
            kind: memory_core::validity::RelationKind::DependsOn,
            src: dependent.clone(),
            dst: base.clone(),
            track: memory_core::Track::Revision,
        };
        f.svc.add_relation(&f.owner, &ws, relation, None).unwrap();
        assert!(f.ask("kuyruk").contains(&"dependent".to_string()));
        let mut patch = MemoryPatch {
            expected_revision: 1,
            content: Some("temel ayar değişti".into()),
            ..Default::default()
        };
        let proposal = memory_core::Proposal::Update(patch.clone());
        let impact = f.svc.impact(&f.owner, &ws, &base, proposal).unwrap();
        patch.impact_token = Some(impact.state_token);
        f.svc
            .update_memory(&f.owner, &ws, &base, patch, None)
            .unwrap();
        assert!(
            !f.ask("kuyruk").contains(&"dependent".to_string()),
            "{expansion}"
        );
    }
    let mut f = fx("none", "hybrid");
    let ws = f.ws.clone();
    f.add(&ws, "prefix", "a", "kuyruğu kuyruğu kuyruğu");
    f.add(
        &ws,
        "exact",
        "b",
        "bir kez kuyruk geçen oldukça uzun bir açıklama metni",
    );
    assert_eq!(f.ask("kuyruk"), ["exact", "prefix"]);
}
