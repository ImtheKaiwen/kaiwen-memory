//! M5-A1 research prototype for ADR-0041. NOT production code and not used by the product.
//!
//! 1. `candidate_displacement` (always run): documents through the service that records a caller
//!    may not receive can push an eligible record out of compilation's candidate list.
//! 2. `options` (ignored): the isolation options over a synthetic corpus in plain SQLite:
//!    `cargo test --release -p memory-storage --test m5a1_isolation_prototype -- --ignored --nocapture`
//!    (`KAIWEN_M5A1_SIZES=1000,10000,100000`).

use memory_core::context::Profile;
use memory_core::{CompileInput, Limits, MemoryService, NewMemory};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use tempfile::TempDir;

// ------------------------------------------------------------------ 1. candidate displacement

/// Current behaviour, recorded so that the fix has a failing expectation to flip.
#[test]
fn candidate_displacement() {
    let compiled = |others: usize| {
        let cfg = VaultConfig::default();
        let dir = TempDir::new().unwrap();
        let init = init_vault(dir.path(), &InitOptions::default()).unwrap();
        let store =
            Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
        let svc = MemoryService::new(store, Limits::default(), cfg.search_config().unwrap());
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
        let project = svc.create_project(&owner, &ws, "elsewhere").unwrap().id;
        let add = |title: &str, content: String, project_id: Option<String>| {
            let new = NewMemory {
                title: title.into(),
                content,
                project_id,
                ..Default::default()
            };
            svc.create_memory(&owner, &ws, new, None).unwrap().value.id
        };
        let wanted = add(
            "note",
            "the lantern is stored in the long cupboard beside many other unrelated things".into(),
            None,
        );
        for i in 0..others {
            add(
                "lantern",
                format!("lantern lantern {i}"),
                Some(project.clone()),
            );
        }
        let session = svc.create_session(&owner, &ws, None, "eval").unwrap().id;
        let input = CompileInput {
            session_id: session,
            query: Some("lantern".into()),
            project_id: None,
            profile: Profile::Task,
            budget_tokens: Some(800),
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        };
        let c = svc.compile_context(&owner, &ws, input).unwrap();
        c.receipt.items.iter().any(|i| i.memory_id == wanted)
    };
    assert!(compiled(5));
    // 30 is the candidate limit of the task profile; the records of the other project are never
    // delivered, yet they take every candidate slot
    assert!(!compiled(40));
}

// ------------------------------------------------------------------ 2. options

const K1: f64 = 1.2;
const B: f64 = 0.75;
const TITLE_WEIGHT: f64 = 4.0;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

struct Doc {
    rid: i64,
    ws: i64,
    /// 0 = workspace level, 1 and 2 = projects
    project: i64,
    /// 0 local_only, 1 trusted_agents, 2 shareable
    label: i64,
    current: i64,
    title: Vec<String>,
    body: Vec<String>,
}

fn word(rng: &mut Rng) -> String {
    // a few very common words, a long tail
    match rng.below(10) {
        0..=3 => format!("c{}", rng.below(30)),
        4..=7 => format!("m{}", rng.below(600)),
        _ => format!("r{}", rng.below(20_000)),
    }
}

fn corpus(n: usize) -> Vec<Doc> {
    let mut rng = Rng(41);
    (1..=n as i64)
        .map(|rid| {
            let ws = i64::from(rng.below(4) == 0); // 3/4 in workspace 0
            let project = [0, 0, 1, 1, 2][rng.below(5)];
            let label = [0, 1, 2, 2][rng.below(4)];
            let current = i64::from(rng.below(10) != 0);
            let title = (0..3 + rng.below(4)).map(|_| word(&mut rng)).collect();
            let body = (0..20 + rng.below(60)).map(|_| word(&mut rng)).collect();
            Doc {
                rid,
                ws,
                project,
                label,
                current,
                title,
                body,
            }
        })
        .collect()
}

/// What one caller may receive: workspace 0, current, workspace level or project 1, labels from
/// `min_label` up (0 owner, 2 external).
#[derive(Clone, Copy)]
struct Scope {
    min_label: i64,
}

impl Scope {
    fn admits(&self, d: &Doc) -> bool {
        d.ws == 0 && d.current == 1 && d.project != 2 && d.label >= self.min_label
    }
    fn sql(&self) -> String {
        format!(
            "d.ws = 0 AND d.current = 1 AND d.project IN (0, 1) AND d.label >= {}",
            self.min_label
        )
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layout {
    /// today: one FTS5 table for everything
    Shared,
    /// one FTS5 table per workspace
    Partitioned,
    /// shared FTS5 table; term frequencies read through fts5vocab, statistics over eligible rows
    Vocab,
    /// own postings table, statistics over eligible rows
    Postings,
    /// own postings plus maintained per-cell statistics
    Maintained,
}

fn open(path: &Path) -> Connection {
    let c = Connection::open(path).unwrap();
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;")
        .unwrap();
    c
}

fn create(c: &Connection, layout: Layout) {
    c.execute_batch(
        "CREATE TABLE docs(rid INTEGER PRIMARY KEY, ws INTEGER, project INTEGER, label INTEGER,
                           current INTEGER, len INTEGER, title TEXT, body TEXT);
         CREATE INDEX docs_scope ON docs(ws, current, project, label, len);",
    )
    .unwrap();
    let fts = |name: &str| {
        c.execute_batch(&format!(
            "CREATE VIRTUAL TABLE {name} USING fts5(scope, title, body, tokenize='unicode61')"
        ))
        .unwrap();
    };
    match layout {
        Layout::Shared => fts("f"),
        Layout::Partitioned => {
            fts("f0");
            fts("f1");
        }
        Layout::Vocab => {
            fts("f");
            c.execute_batch("CREATE VIRTUAL TABLE v USING fts5vocab(f, instance)")
                .unwrap();
        }
        Layout::Postings | Layout::Maintained => {
            c.execute_batch(
                "CREATE TABLE p(term TEXT, rid INTEGER, tft INTEGER, tfb INTEGER,
                                PRIMARY KEY(term, rid)) WITHOUT ROWID;
                 CREATE INDEX p_rid ON p(rid);",
            )
            .unwrap();
            if layout == Layout::Maintained {
                c.execute_batch(
                    "CREATE TABLE df(ws, term, current, project, label, n INTEGER,
                                     PRIMARY KEY(ws, term, current, project, label)) WITHOUT ROWID;
                     CREATE TABLE cells(ws, current, project, label, n INTEGER, len INTEGER,
                                        PRIMARY KEY(ws, current, project, label)) WITHOUT ROWID;",
                )
                .unwrap();
            }
        }
    }
}

fn frequencies(d: &Doc) -> BTreeMap<&str, (i64, i64)> {
    let mut tf: BTreeMap<&str, (i64, i64)> = BTreeMap::new();
    for t in &d.title {
        tf.entry(t).or_default().0 += 1;
    }
    for t in &d.body {
        tf.entry(t).or_default().1 += 1;
    }
    tf
}

fn insert(c: &Connection, layout: Layout, d: &Doc) {
    // + 1 for the scope column, which FTS5 counts in the document length
    let len = (d.title.len() + d.body.len() + 1) as i64;
    let (title, body) = (d.title.join(" "), d.body.join(" "));
    c.prepare_cached("INSERT INTO docs VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")
        .unwrap()
        .execute(params![
            d.rid, d.ws, d.project, d.label, d.current, len, title, body
        ])
        .unwrap();
    let table = match layout {
        Layout::Shared | Layout::Vocab => Some("f".to_string()),
        Layout::Partitioned => Some(format!("f{}", d.ws)),
        _ => None,
    };
    if let Some(table) = table {
        c.prepare_cached(&format!(
            "INSERT INTO {table}(rowid, scope, title, body) VALUES (?1,?2,?3,?4)"
        ))
        .unwrap()
        .execute(params![d.rid, format!("ws{}", d.ws), title, body])
        .unwrap();
        return;
    }
    for (term, (tft, tfb)) in frequencies(d) {
        c.prepare_cached("INSERT INTO p VALUES (?1,?2,?3,?4)")
            .unwrap()
            .execute(params![term, d.rid, tft, tfb])
            .unwrap();
        if layout == Layout::Maintained {
            c.prepare_cached(
                "INSERT INTO df VALUES (?1,?2,?3,?4,?5,1)
                 ON CONFLICT DO UPDATE SET n = n + 1",
            )
            .unwrap()
            .execute(params![d.ws, term, d.current, d.project, d.label])
            .unwrap();
        }
    }
    if layout == Layout::Maintained {
        c.prepare_cached(
            "INSERT INTO cells VALUES (?1,?2,?3,?4,1,?5)
             ON CONFLICT DO UPDATE SET n = n + 1, len = len + ?5",
        )
        .unwrap()
        .execute(params![d.ws, d.current, d.project, d.label, len])
        .unwrap();
    }
}

fn purge(c: &Connection, layout: Layout, d: &Doc, all: &[Doc]) {
    let tx = c.unchecked_transaction().unwrap();
    tx.execute("DELETE FROM docs WHERE rid = ?1", [d.rid])
        .unwrap();
    match layout {
        // as redaction does today: drop and rebuild, so no old term stays in a segment
        Layout::Shared | Layout::Vocab | Layout::Partitioned => {
            let tables: &[&str] = if layout == Layout::Partitioned {
                if d.ws == 0 { &["f0"] } else { &["f1"] }
            } else {
                &["f"]
            };
            for table in tables {
                if layout == Layout::Vocab {
                    tx.execute_batch("DROP TABLE v").unwrap();
                }
                tx.execute_batch(&format!(
                    "DROP TABLE {table};
                     CREATE VIRTUAL TABLE {table} USING fts5(scope, title, body, tokenize='unicode61')"
                ))
                .unwrap();
                let mut st = tx
                    .prepare(&format!(
                        "INSERT INTO {table}(rowid, scope, title, body) VALUES (?1,?2,?3,?4)"
                    ))
                    .unwrap();
                for x in all
                    .iter()
                    .filter(|x| x.rid != d.rid && (layout != Layout::Partitioned || x.ws == d.ws))
                {
                    st.execute(params![
                        x.rid,
                        format!("ws{}", x.ws),
                        x.title.join(" "),
                        x.body.join(" ")
                    ])
                    .unwrap();
                }
                if layout == Layout::Vocab {
                    tx.execute_batch("CREATE VIRTUAL TABLE v USING fts5vocab(f, instance)")
                        .unwrap();
                }
            }
        }
        Layout::Postings | Layout::Maintained => {
            tx.execute("DELETE FROM p WHERE rid = ?1", [d.rid]).unwrap();
            if layout == Layout::Maintained {
                for term in frequencies(d).keys() {
                    tx.prepare_cached(
                        "UPDATE df SET n = n - 1 WHERE ws=?1 AND term=?2 AND current=?3 AND project=?4 AND label=?5",
                    )
                    .unwrap()
                    .execute(params![d.ws, term, d.current, d.project, d.label])
                    .unwrap();
                    tx.prepare_cached("DELETE FROM df WHERE ws=?1 AND term=?2 AND n = 0")
                        .unwrap()
                        .execute(params![d.ws, term])
                        .unwrap();
                }
                tx.execute(
                    "UPDATE cells SET n = n - 1, len = len - ?5 WHERE ws=?1 AND current=?2 AND project=?3 AND label=?4",
                    params![d.ws, d.current, d.project, d.label, (d.title.len() + d.body.len() + 1) as i64],
                )
                .unwrap();
            }
        }
    }
    tx.commit().unwrap();
}

fn idf(n: f64, df: f64) -> f64 {
    let v = ((n - df + 0.5) / (df + 0.5)).ln();
    if v <= 0.0 { 1e-6 } else { v }
}

fn top(mut scores: Vec<(i64, f64)>) -> Vec<(i64, f64)> {
    scores.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    scores.truncate(30);
    scores
}

/// Top 30 eligible records for an OR of single-token terms.
fn query(c: &Connection, layout: Layout, scope: Scope, terms: &[String]) -> Vec<(i64, f64)> {
    let filter = scope.sql();
    if matches!(layout, Layout::Shared | Layout::Partitioned) {
        let table = if layout == Layout::Shared { "f" } else { "f0" };
        let quoted: Vec<String> = terms.iter().map(|t| format!("\"{t}\"")).collect();
        let fts = format!("scope:\"ws0\" AND ({})", quoted.join(" OR "));
        let mut st = c
            .prepare_cached(&format!(
                "SELECT d.rid, -bm25({table}, 0.0, 4.0, 1.0) FROM {table} JOIN docs d ON d.rid = {table}.rowid
                 WHERE {table} MATCH ?1 AND {filter} ORDER BY 2 DESC, d.rid LIMIT 30"
            ))
            .unwrap();
        return st
            .query_map([fts], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
    }
    // corpus statistics of exactly what this caller may receive
    let (n, total): (f64, f64) = if layout == Layout::Maintained {
        c.prepare_cached(&format!(
            "SELECT coalesce(sum(d.n),0), coalesce(sum(d.len),0) FROM cells d WHERE {filter}"
        ))
        .unwrap()
        .query_row([], |r| {
            Ok((r.get::<_, i64>(0)? as f64, r.get::<_, i64>(1)? as f64))
        })
        .unwrap()
    } else {
        c.prepare_cached(&format!(
            "SELECT count(*), coalesce(sum(d.len),0) FROM docs d WHERE {filter}"
        ))
        .unwrap()
        .query_row([], |r| {
            Ok((r.get::<_, i64>(0)? as f64, r.get::<_, i64>(1)? as f64))
        })
        .unwrap()
    };
    let avg = total / n.max(1.0);
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for term in terms {
        // (rid, weighted frequency, length) of eligible records holding the term
        let sql = if layout == Layout::Vocab {
            format!(
                "SELECT d.rid, sum(CASE v.col WHEN 'title' THEN {TITLE_WEIGHT} WHEN 'body' THEN 1.0 ELSE 0 END), d.len
                 FROM v CROSS JOIN docs d ON d.rid = v.doc WHERE v.term = ?1 AND {filter} GROUP BY d.rid"
            )
        } else {
            format!(
                "SELECT d.rid, {TITLE_WEIGHT} * p.tft + p.tfb, d.len FROM p CROSS JOIN docs d ON d.rid = p.rid
                 WHERE p.term = ?1 AND {filter}"
            )
        };
        let mut st = c.prepare_cached(&sql).unwrap();
        let hits: Vec<(i64, f64, f64)> = st
            .query_map([term], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as f64))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let df = if layout == Layout::Maintained {
            c.prepare_cached(&format!(
                "SELECT coalesce(sum(d.n),0) FROM df d WHERE d.term = ?1 AND {filter}"
            ))
            .unwrap()
            .query_row([term], |r| r.get::<_, i64>(0))
            .unwrap() as f64
        } else {
            hits.len() as f64
        };
        let weight = idf(n, df);
        for (rid, f, len) in hits {
            *scores.entry(rid).or_default() +=
                weight * (f * (K1 + 1.0)) / (f + K1 * (1.0 - B + B * len / avg));
        }
    }
    top(scores.into_iter().collect())
}

fn same(a: &[(i64, f64)], b: &[(i64, f64)]) -> bool {
    // by score: records with equal scores may be listed in either order
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.1 - y.1).abs() < 1e-9)
}

fn build(path: &Path, layout: Layout, docs: &[&Doc]) -> Connection {
    let c = open(path);
    create(&c, layout);
    let tx = c.unchecked_transaction().unwrap();
    for d in docs {
        insert(&tx, layout, d);
    }
    tx.commit().unwrap();
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    c
}

fn percentile(mut v: Vec<f64>, p: usize) -> f64 {
    v.sort_by(f64::total_cmp);
    v[(v.len() * p).div_ceil(100) - 1]
}

#[test]
#[ignore = "measures the ADR-0041 options"]
fn options() {
    let sizes = std::env::var("KAIWEN_M5A1_SIZES").unwrap_or_else(|_| "1000,10000".into());
    for n in sizes.split(',').map(|s| s.parse::<usize>().unwrap()) {
        let docs = corpus(n);
        let mut rng = Rng(7);
        let queries: Vec<Vec<String>> = (0..60)
            .map(|i| (0..[1, 3, 12][i % 3]).map(|_| word(&mut rng)).collect())
            .collect();
        let refs: Vec<&Doc> = docs.iter().collect();
        println!("\n## {n} records");
        println!(
            "| option | db MB | insert ms p50/p95 | owner query ms p50/p95 | external query ms p50/p95 | queries differing from an eligible-only index (owner, external) | parity with FTS5 | purge one record ms |"
        );
        println!("|{}", "---|".repeat(8));
        for layout in [
            Layout::Shared,
            Layout::Partitioned,
            Layout::Vocab,
            Layout::Postings,
            Layout::Maintained,
        ] {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("a.db");
            let c = build(&path, layout, &refs);
            let size = std::fs::metadata(&path).unwrap().len() as f64 / 1e6;
            let mut latency = Vec::new();
            let mut differing = Vec::new();
            for (i, min_label) in [0, 2].into_iter().enumerate() {
                let scope = Scope { min_label };
                for q in &queries {
                    query(&c, layout, scope, q);
                }
                let mut ms = Vec::new();
                for _ in 0..3 {
                    for q in &queries {
                        let started = Instant::now();
                        query(&c, layout, scope, q);
                        ms.push(started.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                latency.push((percentile(ms.clone(), 50), percentile(ms, 95)));
                // the same option over only what this caller may receive
                let eligible: Vec<&Doc> = docs.iter().filter(|d| scope.admits(d)).collect();
                let only = build(&dir.path().join(format!("e{i}.db")), layout, &eligible);
                differing.push(
                    queries
                        .iter()
                        .filter(|q| {
                            !same(
                                &query(&c, layout, scope, q),
                                &query(&only, layout, scope, q),
                            )
                        })
                        .count(),
                );
            }
            // with everything eligible, an own formula must reproduce FTS5's bm25
            let parity = {
                let eligible: Vec<&Doc> = docs
                    .iter()
                    .filter(|d| Scope { min_label: 0 }.admits(d))
                    .collect();
                let reference = build(&dir.path().join("r.db"), Layout::Shared, &eligible);
                let mine = build(&dir.path().join("m.db"), layout, &eligible);
                let scope = Scope { min_label: 0 };
                queries
                    .iter()
                    .filter(|q| {
                        // terms repeated in a query are scored once per occurrence in both
                        same(
                            &query(&reference, Layout::Shared, scope, q),
                            &query(&mine, layout, scope, q),
                        )
                    })
                    .count()
            };
            // one record per transaction, as the service commits
            let extra = corpus(n + 200).split_off(n);
            let inserts: Vec<f64> = extra
                .iter()
                .map(|d| {
                    let started = Instant::now();
                    let tx = c.unchecked_transaction().unwrap();
                    insert(&tx, layout, d);
                    tx.commit().unwrap();
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            let victim = docs.iter().find(|d| d.ws == 0).unwrap();
            let started = Instant::now();
            purge(&c, layout, victim, &docs);
            let purged = started.elapsed().as_secs_f64() * 1000.0;
            println!(
                "| {layout:?} | {size:.1} | {:.2} / {:.2} | {:.2} / {:.2} | {:.2} / {:.2} | {}, {} of {} | {parity}/{} | {purged:.0} |",
                percentile(inserts.clone(), 50),
                percentile(inserts, 95),
                latency[0].0,
                latency[0].1,
                latency[1].0,
                latency[1].1,
                differing[0],
                differing[1],
                queries.len(),
                queries.len(),
            );
        }
    }
}
