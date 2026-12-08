//! The scoring code as it was before M5-E item 3, unchanged except for the removed timers: the
//! oracle of the differential tests.

use super::{B, K1, Tokenizer, WEIGHTS};
use crate::migrate::db_err;
use memory_core::StoreError;
use memory_core::search::Clause;
use rusqlite::Connection;
use std::collections::HashMap;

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
pub(super) fn score(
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
    let average = { eligible.values().sum::<i64>() as f64 / rows };
    for clause in clauses {
        let tokens = { tokenizer.tokens(&clause.text)? };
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
