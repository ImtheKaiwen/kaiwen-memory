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

/// The eligible rows with their token counts, addressed by a slot. Row handles are small and
/// close together, so a slot is normally `rid - base` in a plain array; a widely scattered set
/// falls back to a map, so memory follows the number of eligible rows either way.
pub(crate) struct Docs {
    base: i64,
    /// Token count per slot; `ABSENT` where the slot holds no eligible row.
    len: Vec<u32>,
    /// Only for a scattered set: row to slot, and slot to row.
    sparse: Option<(HashMap<i64, u32>, Vec<i64>)>,
    count: usize,
    total: i64,
}

const ABSENT: u32 = u32::MAX;

impl Docs {
    pub(crate) fn new(rows: &HashMap<i64, i64>) -> Self {
        let count = rows.len();
        let total = rows.values().sum();
        let tokens = |n: i64| u32::try_from(n).unwrap_or(ABSENT - 1).min(ABSENT - 1);
        let base = rows.keys().copied().min().unwrap_or(0);
        let top = rows.keys().copied().max().unwrap_or(-1);
        let span =
            usize::try_from(top.saturating_sub(base).saturating_add(1)).unwrap_or(usize::MAX);
        if span <= count.saturating_mul(8).saturating_add(4096) {
            let mut len = vec![ABSENT; span];
            for (&rid, &n) in rows {
                len[(rid - base) as usize] = tokens(n);
            }
            return Docs {
                base,
                len,
                sparse: None,
                count,
                total,
            };
        }
        let (mut map, mut rids, mut len) = (HashMap::new(), Vec::new(), Vec::new());
        for (&rid, &n) in rows {
            map.insert(rid, rids.len() as u32);
            rids.push(rid);
            len.push(tokens(n));
        }
        Docs {
            base,
            len,
            sparse: Some((map, rids)),
            count,
            total,
        }
    }

    #[inline]
    fn slot(&self, rid: i64) -> Option<usize> {
        match &self.sparse {
            None => {
                let i = usize::try_from(rid.wrapping_sub(self.base)).ok()?;
                (*self.len.get(i)? != ABSENT).then_some(i)
            }
            Some((map, _)) => map.get(&rid).map(|&i| i as usize),
        }
    }

    fn rid(&self, slot: usize) -> i64 {
        match &self.sparse {
            None => self.base + slot as i64,
            Some((_, rids)) => rids[slot],
        }
    }
}

/// A value per slot, with the slots that have one. `UNSET` is below every real value (weights
/// and scores are not negative), so "matched with value zero" stays distinct from "not matched".
struct PerDoc {
    value: Vec<f64>,
    touched: Vec<u32>,
}

const UNSET: f64 = -1.0;

impl PerDoc {
    fn new(slots: usize) -> Self {
        PerDoc {
            value: vec![UNSET; slots],
            touched: Vec::new(),
        }
    }

    #[inline]
    fn add(&mut self, slot: usize, x: f64) {
        let v = &mut self.value[slot];
        if *v < 0.0 {
            *v = 0.0;
            self.touched.push(slot as u32);
        }
        *v += x;
    }

    fn clear(&mut self) {
        for &slot in &self.touched {
            self.value[slot as usize] = UNSET;
        }
        self.touched.clear();
    }
}

/// `f(slot, column, position)` for every occurrence of a term (or of every term with a prefix)
/// in an eligible row. Column and position are decoded only for those.
fn occurrences(
    c: &Connection,
    vocab: &str,
    term: &str,
    prefix: bool,
    eligible: &Docs,
    mut f: impl FnMut(usize, u8, &rusqlite::Row) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    let condition = if prefix {
        // every string starting with `term` sorts inside this range
        "term >= ?1 AND term <= ?1 || char(1114111)"
    } else {
        "term = ?1"
    };
    let _g1 = span!("occ_scan_filter");
    let mut st = c
        .prepare_cached(&format!(
            "SELECT doc, col, \"offset\" FROM {vocab} WHERE {condition}"
        ))
        .map_err(db_err)?;
    let mut rows = st.query([term]).map_err(db_err)?;
    while let Some(r) = rows.next().map_err(db_err)? {
        let doc: i64 = r.get(0).map_err(db_err)?;
        count!("occ_scan_filter", 1);
        let Some(slot) = eligible.slot(doc) else {
            continue;
        };
        count!("occ_kept", 1);
        let col = match r.get_ref(1).map_err(db_err)? {
            rusqlite::types::ValueRef::Text(b"title") => 1,
            rusqlite::types::ValueRef::Text(b"body") => 2,
            _ => 0,
        };
        f(slot, col, r)?;
    }
    Ok(())
}

/// Weighted frequency of one phrase per eligible row that contains it, into `out`.
fn phrase_frequencies(
    c: &Connection,
    vocab: &str,
    tokens: &[String],
    prefix_last: bool,
    eligible: &Docs,
    out: &mut PerDoc,
) -> Result<(), StoreError> {
    // one token: nothing to align, so occurrences are summed as they are read
    if let [token] = tokens {
        return occurrences(c, vocab, token, prefix_last, eligible, |slot, col, _| {
            out.add(slot, WEIGHTS[col as usize]);
            Ok(())
        });
    }
    let mut starts: Option<Vec<(usize, u8, i64)>> = None;
    for (i, token) in tokens.iter().enumerate() {
        let prefix = prefix_last && i + 1 == tokens.len();
        // positions where the phrase would start
        let mut shifted = Vec::new();
        occurrences(c, vocab, token, prefix, eligible, |slot, col, r| {
            let at: i64 = r.get(2).map_err(db_err)?;
            shifted.push((slot, col, at - i as i64));
            Ok(())
        })?;
        let _g2 = span!("phrase_shift_sort_intersect");
        starts = Some(match starts {
            None => {
                shifted.sort_unstable();
                shifted
            }
            Some(mut have) => {
                shifted.sort_unstable();
                have.retain(|x| shifted.binary_search(x).is_ok());
                have
            }
        });
        if starts.as_ref().is_some_and(Vec::is_empty) {
            break;
        }
    }
    let _g3 = span!("phrase_aggregate");
    for (slot, col, _) in starts.unwrap_or_default() {
        out.add(slot, WEIGHTS[col as usize]);
    }
    Ok(())
}

/// M5-F, rule `evidence-1` (docs/M5-F2-EVIDENCE-RULE.md): for every eligible row that matches a
/// clause, the share of the query's total IDF carried by the clauses it matches. Counts and
/// document frequencies are those of the eligible rows only.
fn idf_shares(
    c: &Connection,
    vocab: &str,
    tokenizer: &Tokenizer,
    clauses: &[Clause],
    eligible: &Docs,
) -> Result<HashMap<i64, f64>, StoreError> {
    if eligible.count == 0 {
        return Ok(HashMap::new());
    }
    let rows = eligible.count as f64;
    let mut matched = PerDoc::new(eligible.len.len());
    let mut found = PerDoc::new(eligible.len.len());
    let mut seen = HashSet::new();
    let mut total = 0.0;
    for clause in clauses {
        let tokens = tokenizer.tokens(&clause.text)?;
        if tokens.is_empty() || !seen.insert((tokens.clone(), clause.prefix)) {
            continue;
        }
        phrase_frequencies(c, vocab, &tokens, clause.prefix, eligible, &mut found)?;
        let hits = found.touched.len() as f64;
        let idf = ((rows - hits + 0.5) / (hits + 0.5)).ln().max(1e-6);
        total += idf;
        for &slot in &found.touched {
            matched.add(slot as usize, idf);
        }
        found.clear();
    }
    Ok(matched
        .touched
        .iter()
        .map(|&slot| {
            let share = matched.value[slot as usize] / total;
            (eligible.rid(slot as usize), share)
        })
        .collect())
}

/// `(row, score)` of the eligible rows that match any clause, in no particular order.
fn score_docs(
    c: &Connection,
    vocab: &str,
    tokenizer: &Tokenizer,
    clauses: &[Clause],
    eligible: &Docs,
) -> Result<Vec<(i64, f64)>, StoreError> {
    if eligible.count == 0 {
        return Ok(Vec::new());
    }
    let rows = eligible.count as f64;
    let average = eligible.total as f64 / rows;
    let mut scores = PerDoc::new(eligible.len.len());
    let mut found = PerDoc::new(eligible.len.len());
    for clause in clauses {
        count!("clauses", 1);
        let tokens = {
            let _g5 = span!("tokenize");
            tokenizer.tokens(&clause.text)?
        };
        if tokens.is_empty() {
            continue;
        }
        phrase_frequencies(c, vocab, &tokens, clause.prefix, eligible, &mut found)?;
        let _g6 = span!("bm25");
        count!("phrase_docs", found.touched.len());
        let hits = found.touched.len() as f64;
        let mut idf = ((rows - hits + 0.5) / (hits + 0.5)).ln();
        if idf <= 0.0 {
            idf = 1e-6;
        }
        for &slot in &found.touched {
            let slot = slot as usize;
            let frequency = found.value[slot];
            let length = f64::from(eligible.len[slot]);
            scores.add(
                slot,
                idf * ((frequency * (K1 + 1.0))
                    / (frequency + K1 * (1.0 - B + B * length / average))),
            );
        }
        found.clear();
    }
    Ok(scores
        .touched
        .iter()
        .map(|&slot| (eligible.rid(slot as usize), scores.value[slot as usize]))
        .collect())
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
    let docs = Docs::new(eligible);
    Ok(score_docs(c, vocab, tokenizer, clauses, &docs)?
        .into_iter()
        .collect())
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
    pub rid: i64,
    pub memory_id: String,
    pub score: f64,
}

/// Ranking over one set of rows of one read snapshot.
pub(crate) struct Ranker<'a> {
    c: &'a Connection,
    tokenizer: Tokenizer,
    rows: Docs,
    /// The eligibility snapshot that decided `rows`, if one did: every later question of this
    /// ranker is answered by the same one.
    held: Option<std::sync::Arc<crate::eligibility::Snapshot>>,
}

impl<'a> Ranker<'a> {
    /// The eligible records. With `elig`, a snapshot of exactly the generation read in this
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
        let held = elig.and_then(|cache| {
            let g = crate::eligibility::generation(c, ws)?;
            let found = cache.get(ws, g);
            if found.is_none() {
                cache.request_build(ws, g);
            }
            found
        });
        let rows = match &held {
            Some(snap) => snap.rows(e),
            None => eligible_rows(c, ws, e)?,
        };
        Ok(Self {
            c,
            tokenizer: setup,
            rows: Docs::new(&rows),
            held,
        })
    }

    pub fn contains(&self, rid: i64) -> bool {
        self.rows.slot(rid).is_some()
    }

    /// The permitted, in-scope records that are NOT eligible: reported, never delivered.
    pub fn withheld(mut self, ws: &str, e: &Eligibility) -> Result<Self, StoreError> {
        let relaxed = Eligibility {
            validity: None,
            deliverable_supports: false,
            ..e.clone()
        };
        let mut rows = match &self.held {
            Some(snap) => snap.rows(&relaxed),
            None => eligible_rows(self.c, ws, &relaxed)?,
        };
        rows.retain(|rid, _| !self.contains(*rid));
        self.rows = Docs::new(&rows);
        Ok(self)
    }

    /// The IDF share of every eligible row matching a clause (see `idf_shares`).
    pub(crate) fn shares(&self, clauses: &[Clause]) -> Result<HashMap<i64, f64>, StoreError> {
        idf_shares(self.c, "memory_terms", &self.tokenizer, clauses, &self.rows)
    }

    /// The best `limit` rows: higher score first; equal scores newer commit first, then id.
    pub fn rank(&self, clauses: &[Clause], limit: usize) -> Result<Vec<Ranked>, StoreError> {
        if limit == 0 || clauses.is_empty() {
            return Ok(Vec::new());
        }
        let mut scored = score_docs(self.c, "memory_terms", &self.tokenizer, clauses, &self.rows)?;
        let g_topk = span!("topk_sort");
        count!("scored_docs", scored.len());
        if scored.is_empty() {
            return Ok(Vec::new());
        }
        // everything tied with the last place competes for it
        if scored.len() > limit {
            let cut = scored
                .select_nth_unstable_by(limit - 1, |a, b| b.1.total_cmp(&a.1))
                .1
                .1;
            scored.retain(|x| x.1 >= cut);
        }
        end!(g_topk);
        let _g10 = span!("key_lookup_final_sort");
        let mut key = self
            .c
            .prepare_cached("SELECT commit_seq, memory_id FROM current_state WHERE rid = ?1")
            .map_err(db_err)?;
        let mut out: Vec<(i64, Ranked)> = Vec::new();
        for (rid, score) in scored {
            let (seq, memory_id): (i64, String) = key
                .query_row([rid], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(db_err)?;
            out.push((
                seq,
                Ranked {
                    rid,
                    memory_id,
                    score,
                },
            ));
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

#[cfg(test)]
#[path = "rank_oracle.rs"]
mod oracle;

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random numbers.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    /// Scores are bit-identical to the previous implementation for every clause shape, for dense
    /// and scattered row handles and for every share of eligible rows.
    #[test]
    fn scores_equal_the_previous_implementation_bit_for_bit() {
        let words = [
            "lantern", "lamp", "harbour", "harbor", "gate", "gateway", "x1", "queue", "ışık",
        ];
        let tokenize = Normalization::None.fts_tokenizer();
        let tokenizer = Tokenizer::new(tokenize).unwrap();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut compared = 0;
        for round in 0..30 {
            let c = Connection::open_in_memory().unwrap();
            c.execute_batch(&format!(
                "CREATE VIRTUAL TABLE t USING fts5(scope, title, body, tokenize = '{tokenize}');
                 CREATE VIRTUAL TABLE v USING fts5vocab(t, instance);"
            ))
            .unwrap();
            // every third round the handles are far apart, which takes the map path
            let stride = if round % 3 == 2 { 100_000 } else { 1 };
            let mut all = HashMap::new();
            for i in 0..60i64 {
                let text = |rng: &mut Rng, n: usize| {
                    (0..n)
                        .map(|_| words[rng.next(words.len())])
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                let scope = text(&mut rng, 1);
                let (a, b) = (1 + rng.next(4), 1 + rng.next(30));
                let (title, body) = (text(&mut rng, a), text(&mut rng, b));
                let rid = 7 + i * stride;
                c.execute(
                    "INSERT INTO t(rowid, scope, title, body) VALUES (?1, ?2, ?3, ?4)",
                    params![rid, scope, title, body],
                )
                .unwrap();
                all.insert(rid, (1 + a + b) as i64);
            }
            for share in [0, 1, 4, 7, 8] {
                let eligible: HashMap<i64, i64> = all
                    .iter()
                    .filter(|_| rng.next(8) < share)
                    .map(|(k, v)| (*k, *v))
                    .collect();
                for _ in 0..8 {
                    let clauses: Vec<Clause> = (0..1 + rng.next(4))
                        .map(|_| {
                            let mut text: Vec<&str> = (0..1 + rng.next(3))
                                .map(|_| words[rng.next(words.len())])
                                .collect();
                            let prefix = rng.next(2) == 0;
                            if prefix {
                                let last = text.pop().unwrap();
                                let cut = last.char_indices().nth(3).map_or(last.len(), |x| x.0);
                                text.push(&last[..cut]);
                            }
                            Clause {
                                text: text.join(" "),
                                prefix,
                            }
                        })
                        .collect();
                    let new = score(&c, "v", &tokenizer, &clauses, &eligible).unwrap();
                    let old = oracle::score(&c, "v", &tokenizer, &clauses, &eligible).unwrap();
                    let bits = |m: &HashMap<i64, f64>| {
                        let mut v: Vec<(i64, u64)> =
                            m.iter().map(|(k, x)| (*k, x.to_bits())).collect();
                        v.sort_unstable();
                        v
                    };
                    assert_eq!(bits(&new), bits(&old), "{clauses:?}");
                    compared += new.len();
                }
            }
        }
        assert!(compared > 5_000, "{compared}");
    }
}
