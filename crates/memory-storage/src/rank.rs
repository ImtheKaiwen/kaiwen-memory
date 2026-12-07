//! BM25 over a caller-supplied set of eligible documents (ADR-0041), computed from the term
//! positions of an FTS5 table through `fts5vocab`. It reproduces FTS5's `bm25()`: when every row
//! is eligible the scores are equal, and rows outside the set influence nothing.

use crate::migrate::db_err;
use crate::prof::{count, end, span};
use memory_core::StoreError;
use memory_core::search::{Clause, Eligibility, Normalization, ProjectScope};
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};
use std::collections::{HashMap, HashSet};

const K1: f64 = 1.2;
const B: f64 = 0.75;
/// Column weights of `(scope, title, body)`, as passed to `bm25()` before.
const WEIGHTS: [f64; 3] = [0.0, 4.0, 1.0];

/// Splits query text exactly as the index tokenizer splits stored text, by asking FTS5 itself in
/// a private in-memory database.
pub struct Tokenizer {
    c: Connection,
}

impl Tokenizer {
    /// `tokenize` is the FTS5 tokenizer specification of the index.
    pub fn new(tokenize: &str) -> Result<Self, StoreError> {
        let c = Connection::open_in_memory().map_err(db_err)?;
        c.execute_batch(&format!(
            "CREATE VIRTUAL TABLE t USING fts5(x, tokenize = '{tokenize}');
             CREATE VIRTUAL TABLE v USING fts5vocab(t, instance);"
        ))
        .map_err(db_err)?;
        Ok(Self { c })
    }

    pub fn tokens(&self, text: &str) -> Result<Vec<String>, StoreError> {
        self.c.execute("DELETE FROM t", []).map_err(db_err)?;
        self.c
            .execute("INSERT INTO t(x) VALUES (?1)", [text])
            .map_err(db_err)?;
        let mut st = self
            .c
            .prepare_cached("SELECT term FROM v ORDER BY \"offset\"")
            .map_err(db_err)?;
        st.query_map([], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }
}

/// Total token count of one row from its FTS5 `%_docsize` blob (one SQLite varint per column).
pub fn docsize_total(blob: &[u8]) -> i64 {
    let (mut total, mut value) = (0i64, 0i64);
    for byte in blob {
        value = (value << 7) | i64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            total += value;
            value = 0;
        }
    }
    total
}

/// `(row, column, position)` of every occurrence of a term (or of every term with a prefix).
type Occurrences = Vec<(i64, u8, i64)>;

fn occurrences(
    c: &Connection,
    vocab: &str,
    term: &str,
    prefix: bool,
    eligible: &HashMap<i64, i64>,
) -> Result<Occurrences, StoreError> {
    let condition = if prefix {
        // every string starting with `term` sorts inside this range
        "term >= ?1 AND term <= ?1 || char(1114111)"
    } else {
        "term = ?1"
    };
    let _g1 = span!("occ_scan_filter");
    let mut st = c
        .prepare_cached(&format!(
            "SELECT doc, CASE col WHEN 'title' THEN 1 WHEN 'body' THEN 2 ELSE 0 END, \"offset\"
             FROM {vocab} WHERE {condition}"
        ))
        .map_err(db_err)?;
    let mut rows = st.query([term]).map_err(db_err)?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(db_err)? {
        let doc: i64 = r.get(0).map_err(db_err)?;
        count!("occ_scan_filter", 1);
        if !eligible.contains_key(&doc) {
            continue;
        }
        count!("occ_kept", 1);
        let col: u8 = r.get(1).map_err(db_err)?;
        let at: i64 = r.get(2).map_err(db_err)?;
        out.push((doc, col, at));
    }
    Ok(out)
}

/// Weighted frequency of one phrase per eligible row that contains it.
fn phrase_frequencies(
    c: &Connection,
    vocab: &str,
    tokens: &[String],
    prefix_last: bool,
    eligible: &HashMap<i64, i64>,
) -> Result<HashMap<i64, f64>, StoreError> {
    let mut starts: Option<Vec<(i64, u8, i64)>> = None;
    for (i, token) in tokens.iter().enumerate() {
        let prefix = prefix_last && i + 1 == tokens.len();
        let found = occurrences(c, vocab, token, prefix, eligible)?;
        let _g2 = span!("phrase_shift_sort_intersect");
        // positions where the phrase would start
        let mut shifted: Vec<(i64, u8, i64)> = found
            .into_iter()
            .map(|(d, col, at)| (d, col, at - i as i64))
            .collect();
        shifted.sort_unstable();
        starts = Some(match starts {
            None => shifted,
            Some(have) => have
                .into_iter()
                .filter(|x| shifted.binary_search(x).is_ok())
                .collect(),
        });
    }
    let _g3 = span!("phrase_aggregate");
    let mut out: HashMap<i64, f64> = HashMap::new();
    for (doc, col, _) in starts.unwrap_or_default() {
        *out.entry(doc).or_default() += WEIGHTS[col as usize];
    }
    Ok(out)
}

/// Scores of the eligible rows that match any clause (higher is better). `eligible` maps row to
/// token count; it is the whole corpus as far as statistics are concerned.
pub fn score(
    c: &Connection,
    vocab: &str,
    tokenizer: &Tokenizer,
    clauses: &[Clause],
    eligible: &HashMap<i64, i64>,
) -> Result<HashMap<i64, f64>, StoreError> {
    let mut scores: HashMap<i64, f64> = HashMap::new();
    if eligible.is_empty() {
        return Ok(scores);
    }
    let rows = eligible.len() as f64;
    let average = {
        let _g4 = span!("stats_average");
        eligible.values().sum::<i64>() as f64 / rows
    };
    for clause in clauses {
        count!("clauses", 1);
        let tokens = {
            let _g5 = span!("tokenize");
            tokenizer.tokens(&clause.text)?
        };
        if tokens.is_empty() {
            continue;
        }
        let found = phrase_frequencies(c, vocab, &tokens, clause.prefix, eligible)?;
        let _g6 = span!("bm25");
        count!("phrase_docs", found.len());
        let hits = found.len() as f64;
        let mut idf = ((rows - hits + 0.5) / (hits + 0.5)).ln();
        if idf <= 0.0 {
            idf = 1e-6;
        }
        for (doc, frequency) in found {
            let length = eligible[&doc] as f64;
            *scores.entry(doc).or_default() += idf
                * ((frequency * (K1 + 1.0)) / (frequency + K1 * (1.0 - B + B * length / average)));
        }
    }
    Ok(scores)
}

// ------------------------------------------------------------------ the vault's records

/// SQL condition over `current_state s` for what the destination may be told about: active, in
/// scope and permitted. Uses positional `?` parameters in order.
pub(crate) fn permitted_sql(ws: &str, e: &Eligibility) -> (String, Vec<Value>) {
    let mut sql = "s.workspace_id = ? AND s.status = 'active' AND s.privacy >= ?".to_string();
    let mut args = vec![
        Value::from(ws.to_string()),
        Value::from(i64::from(e.min_privacy)),
    ];
    match &e.project {
        ProjectScope::All => {}
        ProjectScope::Only(p) => {
            sql.push_str(" AND s.project_id = ?");
            args.push(p.clone().into());
        }
        ProjectScope::Shared(Some(p)) => {
            sql.push_str(" AND (s.project_id IS NULL OR s.project_id = ?)");
            args.push(p.clone().into());
        }
        ProjectScope::Shared(None) => sql.push_str(" AND s.project_id IS NULL"),
    }
    (sql, args)
}

/// Records that rest, directly or not, on a record that may not be delivered with them.
fn unsupported(c: &Connection, ws: &str, e: &Eligibility) -> Result<HashSet<String>, StoreError> {
    // a support must be current, in scope and permitted
    let (permitted, mut args) = permitted_sql(ws, e);
    let live = "r.removed_commit_seq IS NULL AND r.kind IN ('depends_on', 'derived_from')";
    let sql = format!(
        "WITH RECURSIVE bad(id) AS (
             SELECT r.src_memory_id FROM relations r
             WHERE r.workspace_id = ? AND {live} AND NOT EXISTS (
                 SELECT 1 FROM current_state s
                 WHERE s.memory_id = r.dst_memory_id AND s.validity = 'current' AND {permitted})
             UNION
             SELECT r.src_memory_id FROM relations r JOIN bad b ON r.dst_memory_id = b.id
             WHERE r.workspace_id = ? AND {live})
         SELECT id FROM bad"
    );
    args.insert(0, Value::from(ws.to_string()));
    args.push(Value::from(ws.to_string()));
    let mut st = c.prepare_cached(&sql).map_err(db_err)?;
    st.query_map(params_from_iter(args.iter()), |r| r.get(0))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
}

/// Rows that may be ranked, with their token counts.
pub(crate) fn eligible_rows(
    c: &Connection,
    ws: &str,
    e: &Eligibility,
) -> Result<HashMap<i64, i64>, StoreError> {
    let (mut sql, mut args) = permitted_sql(ws, e);
    if let Some(v) = e.validity {
        sql.push_str(" AND s.validity = ?");
        args.push(v.to_string().into());
    }
    let mut st = c
        .prepare_cached(&format!(
            "SELECT s.rid, s.fts_tokens FROM current_state s \
             WHERE {sql} AND s.fts_tokens IS NOT NULL"
        ))
        .map_err(db_err)?;
    let mut rows: HashMap<i64, i64> = st
        .query_map(params_from_iter(args.iter()), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    if e.deliverable_supports {
        let mut rid = c
            .prepare_cached(
                "SELECT rid FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2",
            )
            .map_err(db_err)?;
        for id in unsupported(c, ws, e)? {
            let found: i64 = rid
                .query_row(params![ws, id], |r| r.get(0))
                .map_err(db_err)?;
            rows.remove(&found);
        }
    }
    Ok(rows)
}

/// Compact metadata of one eligible record (see `eligible_compact`).
pub(crate) struct EligibleMeta {
    pub rid: i64,
    pub rev: i64,
    pub commit: i64,
    pub hash: u64,
}

/// The same eligible records as [`eligible_rows`] (same predicate, same dependency rule), read
/// through the covering index `idx_current_compact` together with the revision, commit and an
/// identifier hash, so that no second pass over the wide rows is needed.
pub(crate) fn eligible_compact(
    c: &Connection,
    ws: &str,
    e: &Eligibility,
) -> Result<Vec<EligibleMeta>, StoreError> {
    let (mut sql, mut args) = permitted_sql(ws, e);
    if let Some(v) = e.validity {
        sql.push_str(" AND s.validity = ?");
        args.push(v.to_string().into());
    }
    let mut st = c
        .prepare_cached(&format!(
            "SELECT s.rid, s.rev, s.commit_seq, s.memory_id FROM current_state s INDEXED BY idx_current_compact              WHERE {sql} AND s.fts_tokens IS NOT NULL"
        ))
        .map_err(db_err)?;
    let mut q = st.query(params_from_iter(args.iter())).map_err(db_err)?;
    let mut out = Vec::new();
    while let Some(r) = q.next().map_err(db_err)? {
        let id = r
            .get_ref(3)
            .map_err(db_err)?
            .as_str()
            .map_err(|_| StoreError::Internal("corrupt identifier".into()))?;
        out.push(EligibleMeta {
            rid: r.get(0).map_err(db_err)?,
            rev: r.get(1).map_err(db_err)?,
            commit: r.get(2).map_err(db_err)?,
            hash: crate::segment::id_hash(id.as_bytes()),
        });
    }
    if e.deliverable_supports {
        let mut rid = c
            .prepare_cached(
                "SELECT rid FROM current_state WHERE workspace_id = ?1 AND memory_id = ?2",
            )
            .map_err(db_err)?;
        let mut removed = HashSet::new();
        for id in unsupported(c, ws, e)? {
            removed.insert(
                rid.query_row(params![ws, id], |r| r.get::<_, i64>(0))
                    .map_err(db_err)?,
            );
        }
        out.retain(|m| !removed.contains(&m.rid));
    }
    Ok(out)
}

pub(crate) struct Ranked {
    pub memory_id: String,
    pub score: f64,
}

/// Ranking over one set of rows of one read snapshot.
pub(crate) struct Ranker<'a> {
    c: &'a Connection,
    tokenizer: Tokenizer,
    rows: HashMap<i64, i64>,
}

impl<'a> Ranker<'a> {
    /// The eligible records.
    pub fn new(c: &'a Connection, ws: &str, e: &Eligibility) -> Result<Self, StoreError> {
        Self::new_with(c, ws, e, None)
    }

    /// As [`Ranker::new`]; with `elig`, a snapshot of exactly the generation read in this
    /// connection's transaction decides eligibility, else SQLite does (the reference).
    pub(crate) fn new_with(
        c: &'a Connection,
        ws: &str,
        e: &Eligibility,
        elig: Option<&std::sync::Arc<crate::eligibility::EligCache>>,
    ) -> Result<Self, StoreError> {
        let setup = {
            let _g7 = span!("ranker_setup");
            let name = crate::vault::meta_get(c, "fts_normalization")?.unwrap_or_default();
            let normalization = Normalization::parse(&name)
                .ok_or_else(|| StoreError::Internal("unknown index normalisation".into()))?;
            Tokenizer::new(normalization.fts_tokenizer())?
        };
        let _g8 = span!("eligible_rows");
        Ok(Self {
            c,
            tokenizer: setup,
            rows: match elig {
                Some(cache) => match crate::eligibility::generation(c, ws) {
                    Some(g) => match cache.get(ws, g) {
                        Some(snap) => snap.rows(e),
                        None => {
                            cache.request_build(ws, g);
                            eligible_rows(c, ws, e)?
                        }
                    },
                    None => eligible_rows(c, ws, e)?,
                },
                None => eligible_rows(c, ws, e)?,
            },
        })
    }

    pub fn contains(&self, rid: i64) -> bool {
        self.rows.contains_key(&rid)
    }

    /// The permitted, in-scope records that are NOT eligible: reported, never delivered.
    pub fn withheld(mut self, ws: &str, e: &Eligibility) -> Result<Self, StoreError> {
        let mut rows = eligible_rows(
            self.c,
            ws,
            &Eligibility {
                validity: None,
                deliverable_supports: false,
                ..e.clone()
            },
        )?;
        rows.retain(|rid, _| !self.rows.contains_key(rid));
        self.rows = rows;
        Ok(self)
    }

    /// The best `limit` rows: higher score first; equal scores newer commit first, then id.
    pub fn rank(&self, clauses: &[Clause], limit: usize) -> Result<Vec<Ranked>, StoreError> {
        if limit == 0 || clauses.is_empty() {
            return Ok(Vec::new());
        }
        let scores = score(self.c, "memory_terms", &self.tokenizer, clauses, &self.rows)?;
        let g_topk = span!("topk_sort");
        count!("scored_docs", scores.len());
        let mut scored: Vec<(i64, f64)> = scores.into_iter().collect();
        if scored.is_empty() {
            return Ok(Vec::new());
        }
        scored.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        // everything tied with the last place competes for it
        let cut = scored[limit.min(scored.len()) - 1].1;
        end!(g_topk);
        let _g10 = span!("key_lookup_final_sort");
        let mut key = self
            .c
            .prepare_cached("SELECT commit_seq, memory_id FROM current_state WHERE rid = ?1")
            .map_err(db_err)?;
        let mut out: Vec<(i64, Ranked)> = Vec::new();
        for (rid, score) in scored.into_iter().take_while(|x| x.1 >= cut) {
            let (seq, memory_id): (i64, String) = key
                .query_row([rid], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(db_err)?;
            out.push((seq, Ranked { memory_id, score }));
        }
        out.sort_by(|a, b| {
            b.1.score
                .total_cmp(&a.1.score)
                .then_with(|| b.0.cmp(&a.0))
                .then_with(|| a.1.memory_id.cmp(&b.1.memory_id))
        });
        Ok(out.into_iter().take(limit).map(|x| x.1).collect())
    }
}

/// Record the token count of one indexed row, in the transaction that indexed it. A redacted
/// row (title and content are the marker) is never ranked.
pub(crate) fn record_length(c: &Connection, rid: i64) -> Result<(), StoreError> {
    let blob: Vec<u8> = c
        .query_row(
            "SELECT sz FROM memory_fts_docsize WHERE id = ?1",
            [rid],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    c.execute(
        "UPDATE current_state SET fts_tokens =
             CASE WHEN title = ?3 AND content = ?3 THEN NULL ELSE ?2 END
         WHERE rid = ?1",
        params![rid, docsize_total(&blob), crate::redact::MARKER],
    )
    .map_err(db_err)?;
    Ok(())
}

/// Token counts for rows indexed before migration 9.
pub(crate) fn backfill_lengths(c: &Connection) -> Result<(), StoreError> {
    let indexed: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'memory_fts_docsize')",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if !indexed {
        return Ok(());
    }
    let rids: Vec<i64> = c
        .prepare("SELECT s.rid FROM current_state s JOIN memory_fts_docsize d ON d.id = s.rid")
        .map_err(db_err)?
        .query_map([], |r| r.get(0))
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    for rid in rids {
        record_length(c, rid)?;
    }
    Ok(())
}
