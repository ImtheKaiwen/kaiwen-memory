//! M5-F (ADR-0050), experimental: fusion of the lexical and the dense ranking. Pure and
//! deterministic. Authorization is not here: both rankings must already contain only records the
//! request may receive, read from one snapshot.
//!
//! Only ranks are used. BM25 and cosine scores are never added, scaled or compared.

use std::collections::{BTreeMap, BTreeSet};

/// The reference constant of Reciprocal Rank Fusion. Not tuned.
pub const RRF_K: f64 = 60.0;
/// How many of the best records each channel contributes, independent of the page asked for.
pub const CANDIDATE_DEPTH: usize = 50;
/// Rule `evidence-1`: a lexical hit counts when it matches at least this share of the query's
/// IDF. Fixed before measurement (docs/M5-F2-EVIDENCE-RULE.md); not tuned.
pub const EVIDENCE_SHARE: f64 = 0.5;

/// One entry of a channel's ranking, best first. A memory appears at most once per channel.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub memory_id: &'a str,
    pub rev: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fused {
    pub memory_id: String,
    /// `sum 1 / (k + rank)` over the channels that returned the memory (rank starts at 1).
    pub score: f64,
    pub lexical_rank: Option<usize>,
    pub dense_rank: Option<usize>,
    /// The lexical rank contributed to the score (always, in plain RRF, when there is one).
    pub lexical_counted: bool,
    /// Placed first by the identifier rule.
    pub protected: bool,
}

/// The two rankings do not describe the same state, or one lists a memory twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inconsistent;

/// Reciprocal Rank Fusion. `protected` memories (see [`identifiers`]) come first in lexical
/// order; the rest by score, then better lexical rank, then better dense rank. Ranks are unique
/// within a channel, so the order is total and does not depend on identifiers.
pub fn rrf(
    lexical: &[Entry<'_>],
    dense: &[Entry<'_>],
    protected: &BTreeSet<String>,
    k: f64,
) -> Result<Vec<Fused>, Inconsistent> {
    fuse(lexical, dense, None, protected, k)
}

/// [`rrf`] in which a lexical rank counts only if `evidence` says so for that position, or the
/// memory is protected. Ranks are not renumbered. A memory with no counted lexical rank and no
/// dense rank is dropped.
pub fn evidence_rrf(
    lexical: &[Entry<'_>],
    dense: &[Entry<'_>],
    evidence: &[bool],
    protected: &BTreeSet<String>,
    k: f64,
) -> Result<Vec<Fused>, Inconsistent> {
    if evidence.len() != lexical.len() {
        return Err(Inconsistent);
    }
    fuse(lexical, dense, Some(evidence), protected, k)
}

fn fuse(
    lexical: &[Entry<'_>],
    dense: &[Entry<'_>],
    evidence: Option<&[bool]>,
    protected: &BTreeSet<String>,
    k: f64,
) -> Result<Vec<Fused>, Inconsistent> {
    let mut all: BTreeMap<&str, (u64, Option<usize>, Option<usize>)> = BTreeMap::new();
    for (channel, entries) in [lexical, dense].into_iter().enumerate() {
        for (i, e) in entries.iter().enumerate() {
            let slot = all.entry(e.memory_id).or_insert((e.rev, None, None));
            let rank = if channel == 0 {
                &mut slot.1
            } else {
                &mut slot.2
            };
            if slot.0 != e.rev || rank.is_some() {
                return Err(Inconsistent);
            }
            *rank = Some(i + 1);
        }
    }
    let term = |r: Option<usize>| r.map_or(0.0, |r| 1.0 / (k + r as f64));
    let mut out: Vec<Fused> = all
        .into_iter()
        .filter_map(|(id, (_, l, d))| {
            // the rule protects exact lexical matches only
            let protected = l.is_some() && protected.contains(id);
            let counted = l.is_some_and(|r| protected || evidence.is_none_or(|e| e[r - 1]));
            (counted || d.is_some()).then(|| Fused {
                memory_id: id.to_string(),
                score: term(l.filter(|_| counted)) + term(d),
                lexical_rank: l,
                dense_rank: d,
                lexical_counted: counted,
                protected,
            })
        })
        .collect();
    let rank = |r: Option<usize>| r.unwrap_or(usize::MAX);
    let counted = |f: &Fused| rank(f.lexical_rank.filter(|_| f.lexical_counted));
    out.sort_by(|a, b| {
        b.protected
            .cmp(&a.protected)
            .then_with(|| match (a.protected, b.protected) {
                (true, true) => rank(a.lexical_rank).cmp(&rank(b.lexical_rank)),
                _ => b.score.total_cmp(&a.score),
            })
            .then_with(|| counted(a).cmp(&counted(b)))
            .then_with(|| rank(a.dense_rank).cmp(&rank(b.dense_rank)))
    });
    Ok(out)
}

/// The identifier-like words of a query: error codes, paths, file names, versions, ticket and
/// record numbers. A word counts when it has a digit, `_`, `/`, `::`, an inner `.`, or an inner
/// `-` together with a capital letter. A suffix after an apostrophe is dropped.
pub fn identifiers(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let word = word.split(['\'', '\u{2019}']).next().unwrap_or_default();
        let w = word.trim_matches(|c: char| !c.is_alphanumeric());
        if w.chars().count() < 2 {
            continue;
        }
        let digits_only = w.chars().all(|c| c.is_ascii_digit());
        let digit = w.chars().any(|c| c.is_ascii_digit()) && !(digits_only && w.len() < 3);
        // after trimming, every `.` and `-` left in the word is an inner one
        let shaped = w.contains(['_', '/', '.'])
            || w.contains("::")
            || (w.contains('-') && w.chars().any(char::is_uppercase));
        if (digit || shaped) && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// Whether `text` contains `identifier` as a whole: case-insensitive, and not glued to a letter
/// or digit on either side (`E42` is not found in `E421`).
pub fn contains_identifier(text: &str, identifier: &str) -> bool {
    let (text, needle) = (text.to_lowercase(), identifier.to_lowercase());
    if needle.is_empty() {
        return false;
    }
    text.match_indices(&needle).any(|(at, m)| {
        let before = text[..at].chars().next_back();
        let after = text[at + m.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The identifier rule of `evidence-1`. `hits` are the lexical candidates, best first, as
/// `(memory id, title, content)`. Candidates containing ALL of `wanted` are protected; if there is
/// none, the best candidate for each identifier is. One identifier of several is not enough to
/// stand beside a full match.
pub fn protect_all_or_best(hits: &[(&str, &str, &str)], wanted: &[String]) -> BTreeSet<String> {
    let has = |h: &(&str, &str, &str), w: &String| {
        contains_identifier(h.1, w) || contains_identifier(h.2, w)
    };
    if wanted.is_empty() {
        return BTreeSet::new();
    }
    let full: BTreeSet<String> = hits
        .iter()
        .filter(|h| wanted.iter().all(|w| has(h, w)))
        .map(|h| h.0.to_string())
        .collect();
    if !full.is_empty() {
        return full;
    }
    wanted
        .iter()
        .filter_map(|w| hits.iter().find(|h| has(h, w)))
        .map(|h| h.0.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list<'a>(ids: &[&'a str]) -> Vec<Entry<'a>> {
        ids.iter()
            .map(|id| Entry {
                memory_id: id,
                rev: 1,
            })
            .collect()
    }

    fn order(v: &[Fused]) -> Vec<&str> {
        v.iter().map(|f| f.memory_id.as_str()).collect()
    }

    #[test]
    fn rrf_adds_reciprocal_ranks_and_breaks_ties_by_lexical_rank() {
        let none = BTreeSet::new();
        let got = rrf(&list(&["a", "b", "c"]), &list(&["c", "d"]), &none, RRF_K).unwrap();
        // c: 1/63 + 1/61; a: 1/61; b and d: 1/62, the lexical one first
        assert_eq!(order(&got), ["c", "a", "b", "d"]);
        assert!((got[0].score - (1.0 / 63.0 + 1.0 / 61.0)).abs() < 1e-15);
        assert_eq!((got[0].lexical_rank, got[0].dense_rank), (Some(3), Some(1)));
        assert_eq!(got[2].score, got[3].score);
        // mirrored ranks tie exactly
        let got = rrf(&list(&["x", "y"]), &list(&["y", "x"]), &none, RRF_K).unwrap();
        assert_eq!(got[0].score, got[1].score);
        assert_eq!(order(&got), ["x", "y"]);
    }

    #[test]
    fn protection_applies_to_lexical_matches_only() {
        let p: BTreeSet<String> = ["c".to_string(), "d".to_string()].into();
        let got = rrf(&list(&["a", "b", "c"]), &list(&["d", "a"]), &p, RRF_K).unwrap();
        assert_eq!(order(&got), ["c", "a", "d", "b"]);
        assert!(got[0].protected && !got.iter().any(|f| f.memory_id == "d" && f.protected));
    }

    #[test]
    fn a_lexical_rank_without_evidence_gives_no_term() {
        let none = BTreeSet::new();
        let (l, d) = (
            list(&["common", "rare", "only_lex"]),
            list(&["found", "common"]),
        );
        let plain = rrf(&l, &d, &none, RRF_K).unwrap();
        assert_eq!(order(&plain), ["common", "found", "rare", "only_lex"]);
        let got = evidence_rrf(&l, &d, &[false, true, false], &none, RRF_K).unwrap();
        // `common` keeps its dense term only; `only_lex` has nothing left; ranks are not moved
        assert_eq!(order(&got), ["found", "rare", "common"]);
        assert_eq!(got[2].lexical_rank, Some(1));
        assert!(!got[2].lexical_counted);
        assert_eq!(got[1].score, 1.0 / 62.0);
        assert_eq!(got[2].score, 1.0 / 62.0);
        // protection counts the rank whatever the evidence says
        let p: BTreeSet<String> = ["only_lex".to_string()].into();
        let got = evidence_rrf(&l, &d, &[false, false, false], &p, RRF_K).unwrap();
        assert_eq!(order(&got), ["only_lex", "found", "common"]);
        assert!(evidence_rrf(&l, &d, &[true], &none, RRF_K).is_err());
        // all evidence is plain RRF
        assert_eq!(
            evidence_rrf(&l, &d, &[true; 3], &none, RRF_K).unwrap(),
            plain
        );
    }

    #[test]
    fn one_identifier_of_several_does_not_join_a_full_match() {
        let wanted = vec!["E42".to_string(), "v2.1".to_string()];
        let one = ("a", "E42", "");
        let other = ("b", "", "fixed in v2.1");
        let both = ("c", "E42", "since v2.1");
        let again = ("d", "", "E42 again");
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        assert_eq!(
            protect_all_or_best(&[one, other, both], &wanted),
            set(&["c"])
        );
        assert_eq!(
            protect_all_or_best(&[one, again, other], &wanted),
            set(&["a", "b"])
        );
        // one identifier: every candidate containing it
        assert_eq!(
            protect_all_or_best(&[one, other, again], &wanted[..1]),
            set(&["a", "d"])
        );
        assert!(protect_all_or_best(&[one], &[]).is_empty());
    }

    #[test]
    fn different_revisions_or_duplicates_are_refused() {
        let none = BTreeSet::new();
        let newer = [Entry {
            memory_id: "a",
            rev: 2,
        }];
        assert_eq!(rrf(&list(&["a"]), &newer, &none, RRF_K), Err(Inconsistent));
        assert_eq!(
            rrf(&list(&["a", "a"]), &[], &none, RRF_K),
            Err(Inconsistent)
        );
    }

    #[test]
    fn identifiers_are_recognised_and_matched_whole() {
        assert_eq!(
            identifiers("Why does ERR_CONN_RESET happen in src/net/retry.rs (v2.1.0)?"),
            ["ERR_CONN_RESET", "src/net/retry.rs", "v2.1.0"]
        );
        assert_eq!(
            identifiers("ADR-0045'te INV-7 ve 4012"),
            ["ADR-0045", "INV-7", "4012"]
        );
        assert!(identifiers("end-to-end tests for the last 3 days.").is_empty());
        assert!(contains_identifier(
            "fails with err_conn_reset.",
            "ERR_CONN_RESET"
        ));
        assert!(contains_identifier("(E42)", "E42"));
        assert!(!contains_identifier("E421 and XE42", "E42"));
        assert!(!contains_identifier("anything", ""));
    }
}
