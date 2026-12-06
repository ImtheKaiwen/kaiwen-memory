//! BM25 over a caller-supplied set of eligible documents (ADR-0041), computed from the term
//! positions of an FTS5 table through `fts5vocab`. It reproduces FTS5's `bm25()`: when every row
//! is eligible the scores are equal, and rows outside the set influence nothing.

use crate::migrate::db_err;
use memory_core::StoreError;
use memory_core::search::Clause;
use rusqlite::Connection;
use std::collections::HashMap;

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
        if !eligible.contains_key(&doc) {
            continue;
        }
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
    let average = eligible.values().sum::<i64>() as f64 / rows;
    for clause in clauses {
        let tokens = tokenizer.tokens(&clause.text)?;
        if tokens.is_empty() {
            continue;
        }
        let found = phrase_frequencies(c, vocab, &tokens, clause.prefix, eligible)?;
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
