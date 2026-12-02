//! Retrieval spike database: records, FTS5 index, adjacency-list graph, synthetic vectors,
//! and a minimal dependency-invalidation engine. Experimental; not the production schema.

use crate::text::{Norm, QMode, Tok, build_fts_query, normalize};
use crate::vector::{from_blob, hash_vector, to_blob};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

/// One FTS5 tokenizer / normalisation / query configuration under comparison.
#[derive(Clone, Copy, Debug)]
pub struct Variant {
    pub name: &'static str,
    pub tokenize: &'static str,
    pub norm: Norm,
    pub qmode: QMode,
    pub tok: Tok,
}

pub const VARIANTS: [Variant; 9] = [
    Variant {
        name: "V1 unicode61 (SQLite default)",
        tokenize: "unicode61",
        norm: Norm::None,
        qmode: QMode::Exact,
        tok: Tok::Word,
    },
    Variant {
        name: "V2 unicode61 remove_diacritics 2",
        tokenize: "unicode61 remove_diacritics 2",
        norm: Norm::None,
        qmode: QMode::Exact,
        tok: Tok::Word,
    },
    Variant {
        name: "V3 porter unicode61 (English stemmer)",
        tokenize: "porter unicode61",
        norm: Norm::None,
        qmode: QMode::Exact,
        tok: Tok::Word,
    },
    Variant {
        name: "V4 trigram",
        tokenize: "trigram",
        norm: Norm::None,
        qmode: QMode::Exact,
        tok: Tok::Trigram,
    },
    Variant {
        name: "V5 unicode61 + Turkic case mapping",
        tokenize: "unicode61 remove_diacritics 0",
        norm: Norm::Turkic,
        qmode: QMode::Exact,
        tok: Tok::Word,
    },
    Variant {
        name: "V6 unicode61 + Turkic ASCII-fold",
        tokenize: "unicode61 remove_diacritics 0",
        norm: Norm::TurkicAscii,
        qmode: QMode::Exact,
        tok: Tok::Word,
    },
    Variant {
        name: "V7 = V6 + prefix-5 queries",
        tokenize: "unicode61 remove_diacritics 0",
        norm: Norm::TurkicAscii,
        qmode: QMode::Prefix(5),
        tok: Tok::Word,
    },
    Variant {
        name: "V8 trigram + Turkic ASCII-fold",
        tokenize: "trigram",
        norm: Norm::TurkicAscii,
        qmode: QMode::Exact,
        tok: Tok::Trigram,
    },
    Variant {
        name: "V9 = V5 + prefix-5 queries",
        tokenize: "unicode61 remove_diacritics 0",
        norm: Norm::Turkic,
        qmode: QMode::Prefix(5),
        tok: Tok::Word,
    },
];

#[derive(Clone, Debug, PartialEq)]
pub struct Mem {
    pub ws: String,
    pub id: String,
    pub kind: String,
    pub status: String,
    pub rev: i64,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub ws: String,
    pub src: String,
    pub dst: String,
    pub kind: String,
    pub weight: f64,
    pub bound_rev: i64,
}

pub struct Db {
    pub conn: Connection,
    pub variant: Variant,
}

fn schema(tokenize: &str) -> String {
    format!(
        "CREATE TABLE mem (
            rid INTEGER PRIMARY KEY,
            workspace TEXT NOT NULL, id TEXT NOT NULL, kind TEXT NOT NULL, status TEXT NOT NULL,
            rev INTEGER NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL, updated_seq INTEGER NOT NULL,
            UNIQUE (workspace, id)
        );
        CREATE INDEX idx_mem_scope ON mem(workspace, status, updated_seq);
        CREATE TABLE edges (
            workspace TEXT NOT NULL, src TEXT NOT NULL, dst TEXT NOT NULL, kind TEXT NOT NULL,
            weight REAL NOT NULL, bound_rev INTEGER NOT NULL,
            PRIMARY KEY (workspace, src, dst, kind)
        ) WITHOUT ROWID;
        -- covering: without it the planner (no ANALYZE statistics) preferred a workspace-prefix scan of the primary key
        CREATE INDEX idx_edges_in ON edges(workspace, dst, kind, src, weight, bound_rev);
        CREATE TABLE vec (rid INTEGER PRIMARY KEY, v BLOB NOT NULL);
        CREATE TABLE meta (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID;
        CREATE VIRTUAL TABLE fts USING fts5(scope, title, body, tokenize = '{tokenize}');"
    )
}

pub type R<T> = Result<T, rusqlite::Error>;

impl Db {
    pub fn open_memory(variant: Variant) -> R<Self> {
        Self::init(Connection::open_in_memory()?, variant)
    }

    /// File database (benchmarks use the OS temp dir, never a synchronised folder).
    pub fn open_file(path: &Path, variant: Variant) -> R<Self> {
        let _ = std::fs::remove_file(path);
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        Self::init(conn, variant)
    }

    fn init(conn: Connection, variant: Variant) -> R<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(&schema(variant.tokenize))?;
        Ok(Self { conn, variant })
    }

    fn next_seq(&self) -> R<i64> {
        self.conn.execute(
            "INSERT INTO meta(k, v) VALUES ('seq', 1) ON CONFLICT(k) DO UPDATE SET v = v + 1",
            [],
        )?;
        self.conn
            .query_row("SELECT v FROM meta WHERE k = 'seq'", [], |r| r.get(0))
    }

    fn fts_texts(&self, m: &Mem) -> (String, String, String) {
        let n = self.variant.norm;
        (m.ws.clone(), normalize(&m.title, n), normalize(&m.body, n))
    }

    /// Insert or update a record, keeping FTS, vector and revision in step.
    pub fn upsert(&self, m: &Mem) -> R<()> {
        let seq = self.next_seq()?;
        let rid: Option<i64> = self
            .conn
            .prepare_cached("SELECT rid FROM mem WHERE workspace = ?1 AND id = ?2")?
            .query_row(params![m.ws, m.id], |r| r.get(0))
            .optional()?;
        let rid = match rid {
            Some(rid) => {
                self.conn
                    .prepare_cached("UPDATE mem SET kind=?2, status=?3, rev=?4, title=?5, body=?6, updated_seq=?7 WHERE rid=?1")?
                    .execute(params![rid, m.kind, m.status, m.rev, m.title, m.body, seq])?;
                self.conn
                    .prepare_cached("DELETE FROM fts WHERE rowid = ?1")?
                    .execute([rid])?;
                rid
            }
            None => {
                self.conn
                    .prepare_cached("INSERT INTO mem(workspace, id, kind, status, rev, title, body, updated_seq) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")?
                    .execute(params![m.ws, m.id, m.kind, m.status, m.rev, m.title, m.body, seq])?;
                self.conn.last_insert_rowid()
            }
        };
        let (scope, title, body) = self.fts_texts(m);
        self.conn
            .prepare_cached("INSERT INTO fts(rowid, scope, title, body) VALUES (?1,?2,?3,?4)")?
            .execute(params![rid, scope, title, body])?;
        let v = hash_vector(&format!("{} {}", m.title, m.body));
        self.conn
            .prepare_cached("INSERT OR REPLACE INTO vec(rid, v) VALUES (?1, ?2)")?
            .execute(params![rid, to_blob(&v)])?;
        Ok(())
    }

    pub fn add_edge(&self, e: &Edge) -> R<()> {
        self.conn
            .prepare_cached("INSERT OR REPLACE INTO edges(workspace, src, dst, kind, weight, bound_rev) VALUES (?1,?2,?3,?4,?5,?6)")?
            .execute(params![e.ws, e.src, e.dst, e.kind, e.weight, e.bound_rev])?;
        Ok(())
    }

    /// Exact lookup by (workspace, id): one primary-key probe through the unique index.
    pub fn get(&self, ws: &str, id: &str) -> R<Option<Mem>> {
        self.conn
            .prepare_cached("SELECT workspace, id, kind, status, rev, title, body FROM mem WHERE workspace = ?1 AND id = ?2")?
            .query_row(params![ws, id], |r| {
                Ok(Mem { ws: r.get(0)?, id: r.get(1)?, kind: r.get(2)?, status: r.get(3)?, rev: r.get(4)?, title: r.get(5)?, body: r.get(6)? })
            })
            .optional()
    }

    /// Metadata listing: newest records of a workspace with a status (composite index).
    pub fn list(&self, ws: &str, status: &str, limit: usize) -> R<Vec<String>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id FROM mem WHERE workspace = ?1 AND status = ?2 ORDER BY updated_seq DESC LIMIT ?3",
        )?;
        let rows = st.query_map(params![ws, status, limit as i64], |r| r.get(0))?;
        rows.collect()
    }

    /// FTS5 + BM25 (title weighted 4x). Lower bm25 = better; returned best-first.
    /// `only_current` applies the status filter in SQL, after the index match.
    pub fn bm25(
        &self,
        ws: &str,
        text: &str,
        k: usize,
        only_current: bool,
    ) -> R<Vec<(String, f64)>> {
        let v = self.variant;
        let Some(q) = build_fts_query(text, v.norm, v.qmode, v.tok, ws) else {
            return Ok(Vec::new());
        };
        let sql = if only_current {
            "SELECT m.id, bm25(fts, 0.0, 4.0, 1.0) AS s FROM fts JOIN mem m ON m.rid = fts.rowid
             WHERE fts MATCH ?1 AND m.workspace = ?2 AND m.status = 'current' ORDER BY s, m.id LIMIT ?3"
        } else {
            "SELECT m.id, bm25(fts, 0.0, 4.0, 1.0) AS s FROM fts JOIN mem m ON m.rid = fts.rowid
             WHERE fts MATCH ?1 AND m.workspace = ?2 ORDER BY s, m.id LIMIT ?3"
        };
        let mut st = self.conn.prepare_cached(sql)?;
        let rows = st.query_map(params![q, ws, k as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
        })?;
        rows.collect()
    }

    pub fn vectors_of(&self, ws: &str) -> R<Vec<(String, Vec<f32>)>> {
        let mut st = self.conn.prepare("SELECT m.id, v.v FROM mem m JOIN vec v ON v.rid = m.rid WHERE m.workspace = ?1 ORDER BY m.id")?;
        let rows = st.query_map([ws], |r| {
            Ok((r.get::<_, String>(0)?, from_blob(&r.get::<_, Vec<u8>>(1)?)))
        })?;
        rows.collect()
    }

    // ------------------------------------------------------------------ graph

    /// One-hop neighbours of `id` over the given edge kinds. `outgoing`: edges where id is src.
    pub fn neighbors(
        &self,
        ws: &str,
        id: &str,
        kinds: &[&str],
        outgoing: bool,
        incoming: bool,
    ) -> R<Vec<(String, String, f64)>> {
        let mut out = Vec::new();
        if outgoing {
            let mut st = self.conn.prepare_cached(
                "SELECT dst, kind, weight FROM edges WHERE workspace = ?1 AND src = ?2",
            )?;
            for r in st.query_map(params![ws, id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })? {
                let r = r?;
                if kinds.contains(&r.1.as_str()) {
                    out.push(r);
                }
            }
        }
        if incoming {
            let mut st = self.conn.prepare_cached(
                "SELECT src, kind, weight FROM edges WHERE workspace = ?1 AND dst = ?2",
            )?;
            for r in st.query_map(params![ws, id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })? {
                let r = r?;
                if kinds.contains(&r.1.as_str()) {
                    out.push(r);
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        Ok(out)
    }

    /// Bounded weighted BFS from `seeds`: stops at `max_depth` and `max_nodes` visited nodes,
    /// never revisits a node (cycle safe). Score decays with depth: weight * 0.5^(depth-1).
    /// Returns reached nodes (excluding seeds), best score first, deterministic.
    pub fn bfs(&self, ws: &str, seeds: &[String], o: &WalkOpts) -> R<Vec<(String, usize, f64)>> {
        let (kinds, outgoing, incoming, max_depth, max_nodes) =
            (o.kinds, o.outgoing, o.incoming, o.max_depth, o.max_nodes);
        let mut seen: HashSet<String> = seeds.iter().cloned().collect();
        let mut q: VecDeque<(String, usize, f64)> =
            seeds.iter().map(|s| (s.clone(), 0, 1.0)).collect();
        let mut out: Vec<(String, usize, f64)> = Vec::new();
        while let Some((id, depth, score)) = q.pop_front() {
            if depth >= max_depth {
                continue;
            }
            for (n, _kind, w) in self.neighbors(ws, &id, kinds, outgoing, incoming)? {
                if seen.len() >= max_nodes + seeds.len() {
                    break;
                }
                if seen.insert(n.clone()) {
                    let s = score * w * if depth == 0 { 1.0 } else { 0.5 };
                    out.push((n.clone(), depth + 1, s));
                    q.push_back((n, depth + 1, s));
                }
            }
        }
        out.sort_by(|a, b| {
            b.2.partial_cmp(&a.2)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        Ok(out)
    }

    /// The same forward traversal as a recursive CTE. `UNION` (not `UNION ALL`) removes
    /// duplicate (id, depth) rows so cycles cannot recurse forever; the depth bound caps the rest.
    pub fn cte_walk(
        &self,
        ws: &str,
        seed: &str,
        kind: &str,
        max_depth: usize,
        max_nodes: usize,
    ) -> R<Vec<(String, usize)>> {
        let mut st = self.conn.prepare_cached(
            "WITH RECURSIVE walk(id, depth) AS (
                 SELECT ?2, 0
                 UNION
                 SELECT e.dst, w.depth + 1 FROM walk w
                   JOIN edges e ON e.workspace = ?1 AND e.src = w.id AND e.kind = ?3
                  WHERE w.depth < ?4
             )
             SELECT id, MIN(depth) FROM walk WHERE id != ?2 GROUP BY id ORDER BY MIN(depth), id LIMIT ?5",
        )?;
        let rows = st.query_map(
            params![ws, seed, kind, max_depth as i64, max_nodes as i64],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)),
        )?;
        rows.collect()
    }

    // ------------------------------------------------------------------ validity

    /// Query-time dependency validity: a record is VALID iff none of its (transitive, cycle
    /// safe, depth-bounded) `depends_on` supports is not current or has moved past the revision
    /// the dependency was bound to. Returns `None` if the record does not exist.
    pub fn is_valid(&self, ws: &str, id: &str) -> R<Option<bool>> {
        let Some(m) = self.get(ws, id)? else {
            return Ok(None);
        };
        if m.status != "current" {
            return Ok(Some(false));
        }
        let mut seen: HashSet<String> = HashSet::from([id.to_string()]);
        let mut stack = vec![(id.to_string(), 0usize)];
        while let Some((cur, depth)) = stack.pop() {
            if depth >= 8 {
                continue;
            }
            let mut st = self.conn.prepare_cached("SELECT dst, bound_rev FROM edges WHERE workspace = ?1 AND src = ?2 AND kind = 'depends_on'")?;
            let deps: Vec<(String, i64)> = st
                .query_map(params![ws, cur], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<R<_>>()?;
            for (dst, bound) in deps {
                match self.get(ws, &dst)? {
                    None => return Ok(Some(false)),
                    Some(s) => {
                        if s.status != "current" || s.rev > bound {
                            return Ok(Some(false));
                        }
                        if seen.insert(dst.clone()) {
                            stack.push((dst, depth + 1));
                        }
                    }
                }
            }
        }
        Ok(Some(true))
    }

    // ------------------------------------------------------------------ write-time invalidation

    /// Mark `old` superseded by `new` (adds the `supersedes` edge) and invalidate dependents.
    pub fn supersede(&self, ws: &str, old: &str, new: &str, budget: usize) -> R<Invalidation> {
        self.conn.execute(
            "UPDATE mem SET status = 'superseded' WHERE workspace = ?1 AND id = ?2",
            params![ws, old],
        )?;
        self.add_edge(&Edge {
            ws: ws.into(),
            src: new.into(),
            dst: old.into(),
            kind: "supersedes".into(),
            weight: 1.0,
            bound_rev: 0,
        })?;
        self.invalidate_dependents(ws, old, budget)
    }

    /// New revision of a record: body changes, rev increments, dependents bound to older revisions
    /// are marked `needs_review` (transitively, with a visited set and a work budget).
    pub fn revise(&self, ws: &str, id: &str, new_body: &str, budget: usize) -> R<Invalidation> {
        let mut m = self
            .get(ws, id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        m.rev += 1;
        m.body = new_body.to_string();
        self.upsert(&m)?;
        self.invalidate_dependents(ws, id, budget)
    }

    /// Reverse traversal over `depends_on`: direct dependents bound to an older revision (or to a
    /// superseded record) become `needs_review`; their dependents follow regardless of binding.
    /// If more than `budget` records would be touched the traversal stops and reports `dirty`.
    pub fn invalidate_dependents(&self, ws: &str, changed: &str, budget: usize) -> R<Invalidation> {
        let changed_rev = self.get(ws, changed)?.map_or(0, |m| m.rev);
        let changed_status = self.get(ws, changed)?.map(|m| m.status).unwrap_or_default();
        let mut seen: HashSet<String> = HashSet::from([changed.to_string()]);
        let mut queue: VecDeque<(String, bool)> = VecDeque::from([(changed.to_string(), true)]);
        let mut marked = Vec::new();
        let mut dirty = false;
        while let Some((cur, direct)) = queue.pop_front() {
            let mut st = self.conn.prepare_cached("SELECT src, bound_rev FROM edges WHERE workspace = ?1 AND dst = ?2 AND kind = 'depends_on'")?;
            let deps: Vec<(String, i64)> = st
                .query_map(params![ws, cur], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<R<_>>()?;
            for (src, bound) in deps {
                let affected = !direct || bound < changed_rev || changed_status == "superseded";
                if !affected || !seen.insert(src.clone()) {
                    continue;
                }
                if marked.len() >= budget {
                    dirty = true;
                    break;
                }
                self.conn.execute("UPDATE mem SET status = 'needs_review' WHERE workspace = ?1 AND id = ?2 AND status = 'current'", params![ws, src])?;
                marked.push(src.clone());
                queue.push_back((src, false));
            }
            if dirty {
                break;
            }
        }
        marked.sort();
        Ok(Invalidation { marked, dirty })
    }

    /// Revalidation is explicit: it re-binds every `depends_on` edge of `id` to the supports'
    /// CURRENT revisions and returns the record to `current`. Refuses if a support is not current.
    pub fn revalidate(&self, ws: &str, id: &str) -> R<bool> {
        let mut st = self.conn.prepare(
            "SELECT dst FROM edges WHERE workspace = ?1 AND src = ?2 AND kind = 'depends_on'",
        )?;
        let supports: Vec<String> = st
            .query_map(params![ws, id], |r| r.get(0))?
            .collect::<R<_>>()?;
        let mut revs: HashMap<String, i64> = HashMap::new();
        for s in &supports {
            match self.get(ws, s)? {
                Some(m) if m.status == "current" => {
                    revs.insert(s.clone(), m.rev);
                }
                _ => return Ok(false),
            }
        }
        for (s, rev) in revs {
            self.conn.execute("UPDATE edges SET bound_rev = ?4 WHERE workspace = ?1 AND src = ?2 AND dst = ?3 AND kind = 'depends_on'", params![ws, id, s, rev])?;
        }
        self.conn.execute(
            "UPDATE mem SET status = 'current' WHERE workspace = ?1 AND id = ?2",
            params![ws, id],
        )?;
        Ok(true)
    }

    pub fn explain(&self, sql: &str, p: impl rusqlite::Params) -> R<String> {
        let mut st = self.conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let rows = st.query_map(p, |r| r.get::<_, String>(3))?;
        Ok(rows.collect::<R<Vec<_>>>()?.join(" | "))
    }
}

/// Bounds and direction of a graph walk.
#[derive(Clone, Copy, Debug)]
pub struct WalkOpts<'a> {
    pub kinds: &'a [&'a str],
    pub outgoing: bool,
    pub incoming: bool,
    pub max_depth: usize,
    pub max_nodes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalidation {
    pub marked: Vec<String>,
    /// The work budget was exhausted: a production engine would set a dirty-scope barrier.
    pub dirty: bool,
}
