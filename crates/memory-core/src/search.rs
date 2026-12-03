//! Search text handling: optional EXPERIMENTAL normalisation of the derived index text and safe
//! construction of FTS5 query expressions. Stored memory content is never altered; only the copy
//! placed in the FTS index and the query text are normalised.
//!
//! The Turkish strategies are experimental and configurable (ADR-0010): they can merge distinct
//! words (`cam`/`çam`) and prefix matching can relate unrelated words (`yazı`/`yazıcı`). Default: off.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Normalization {
    #[serde(rename = "none")]
    None,
    /// Turkic case mapping (I to dotless i, dotted capital I to i), then lowercase.
    #[serde(rename = "turkic")]
    Turkic,
    /// Turkic lowercase then ASCII fold of Turkish letters.
    #[serde(rename = "turkic_ascii")]
    TurkicAscii,
}

impl Normalization {
    pub fn as_str(self) -> &'static str {
        match self {
            Normalization::None => "none",
            Normalization::Turkic => "turkic",
            Normalization::TurkicAscii => "turkic_ascii",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [Self::None, Self::Turkic, Self::TurkicAscii]
            .into_iter()
            .find(|n| n.as_str() == s)
    }
    /// FTS5 tokenizer matching the normalisation.
    pub fn fts_tokenizer(self) -> &'static str {
        match self {
            Normalization::None => "unicode61",
            _ => "unicode61 remove_diacritics 0",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchConfig {
    pub normalization: Normalization,
    /// 0 = exact terms only. N >= 4: terms of 4+ characters match on their first N characters.
    pub prefix_len: u8,
    /// EXPERIMENTAL five-character prefix retrieval for context compilation. Default: off.
    #[serde(default)]
    pub expansion: Expansion,
}

/// How context compilation widens the exact-token query (which stays the default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expansion {
    #[default]
    Off,
    /// Every eligible term matches on its first five characters; one ranking.
    Prefix5,
    /// Exact matches first; records found only by prefix rank below all of them.
    Hybrid,
    /// Like hybrid, but only for terms that no deliverable record matches exactly.
    Fallback,
}

impl Expansion {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "prefix5" => Some(Self::Prefix5),
            "hybrid" => Some(Self::Hybrid),
            "fallback" => Some(Self::Fallback),
            _ => None,
        }
    }
}

const PREFIX_CHARS: usize = 5;
const MAX_EXPANDED_TERMS: usize = 24;

/// `(exact, prefix)` expressions per expandable term. Not expanded: quoted phrases, identifiers
/// (anything with a digit or inner punctuation) and words under four characters. A suffix after an
/// apostrophe is dropped (`Lantern'da` is searched as `lantern*`).
pub fn expansion_terms(text: &str, cfg: SearchConfig, workspace_id: &str) -> Vec<(String, String)> {
    let scope = quote(&scope_token(workspace_id));
    let wrap = |clause: String| format!("scope:{scope} AND ({clause})");
    let mut out: Vec<(String, String)> = Vec::new();
    for (i, seg) in text.split('"').enumerate() {
        if i % 2 == 1 {
            continue;
        }
        for word in normalize(seg, cfg.normalization).split_whitespace() {
            let word = word.split(['\'', '\u{2019}']).next().unwrap_or_default();
            let toks = subtokens(word);
            let [t] = toks.as_slice() else { continue };
            if t.chars().count() < 4 || t.chars().any(char::is_numeric) {
                continue;
            }
            let stem: String = t.chars().take(PREFIX_CHARS).collect();
            let pair = (wrap(quote(t)), wrap(format!("{}*", quote(&stem))));
            if out.len() < MAX_EXPANDED_TERMS && !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

/// The `prefix5` strategy: the exact expression with every expandable term also as a prefix.
pub fn build_prefix_query(text: &str, cfg: SearchConfig, workspace_id: &str) -> Option<String> {
    let exact = build_fts_query(text, cfg, workspace_id);
    let scope = format!("scope:{} AND (", quote(&scope_token(workspace_id)));
    let prefixes: Vec<String> = expansion_terms(text, cfg, workspace_id)
        .iter()
        .filter_map(|(_, p)| Some(p.strip_prefix(&scope)?.strip_suffix(')')?.to_string()))
        .collect();
    match exact {
        Some(e) if !prefixes.is_empty() => Some(format!(
            "{} OR {})",
            e.strip_suffix(')')?,
            prefixes.join(" OR ")
        )),
        other => other,
    }
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            normalization: Normalization::None,
            prefix_len: 0,
            expansion: Expansion::Off,
        }
    }
}

fn turkic_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'I' => out.push('\u{0131}'),
            '\u{0130}' => out.push('i'),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

fn ascii_fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' => 'i',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            'â' => 'a',
            'î' => 'i',
            'û' => 'u',
            other => other,
        })
        .collect()
}

pub fn normalize(s: &str, n: Normalization) -> String {
    match n {
        Normalization::None => s.to_string(),
        Normalization::Turkic => turkic_lower(s),
        Normalization::TurkicAscii => ascii_fold(&turkic_lower(s)),
    }
}

fn subtokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn quote(s: &str) -> String {
    // quotes end the FTS5 string; control characters (NUL) truncate it in the C layer
    let clean: String = s.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    format!("\"{clean}\"")
}

/// The scope token stored in the FTS `scope` column for a workspace id.
pub fn scope_token(workspace_id: &str) -> String {
    workspace_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Build a safe FTS5 MATCH expression: `scope:"<ws>" AND (term OR term ...)`.
/// Every user token is double-quoted and stripped of quotes and control characters, so FTS5
/// operators in user text are literal. Quoted segments are phrases; hyphenated identifiers become
/// phrases of their sub-tokens. Returns `None` when nothing searchable remains.
pub fn build_fts_query(text: &str, cfg: SearchConfig, workspace_id: &str) -> Option<String> {
    let mut clauses: Vec<String> = Vec::new();
    for (i, seg) in text.split('"').enumerate() {
        let seg = normalize(seg, cfg.normalization);
        if i % 2 == 1 {
            let toks = subtokens(&seg);
            if !toks.is_empty() {
                clauses.push(quote(&toks.join(" ")));
            }
            continue;
        }
        for word in seg.split_whitespace() {
            let toks = subtokens(word);
            match toks.len() {
                0 => {}
                1 => {
                    let t = &toks[0];
                    if cfg.prefix_len >= 4 && t.chars().count() >= 4 {
                        let stem: String = t.chars().take(cfg.prefix_len as usize).collect();
                        clauses.push(format!("{}*", quote(&stem)));
                    } else {
                        clauses.push(quote(t));
                    }
                }
                _ => clauses.push(quote(&toks.join(" "))),
            }
        }
    }
    if clauses.is_empty() {
        return None;
    }
    Some(format!(
        "scope:{} AND ({})",
        quote(&scope_token(workspace_id)),
        clauses.join(" OR ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: SearchConfig = SearchConfig {
        normalization: Normalization::None,
        prefix_len: 0,
        expansion: Expansion::Off,
    };

    #[test]
    fn operators_in_user_text_are_literal() {
        let q = build_fts_query("a AND b OR NOT c NEAR(d e) f:g", PLAIN, "ws_abc123").unwrap();
        assert_eq!(
            q,
            "scope:\"wsabc123\" AND (\"a\" OR \"AND\" OR \"b\" OR \"OR\" OR \"NOT\" OR \"c\" OR \"NEAR d\" OR \"e\" OR \"f g\")"
        );
    }

    #[test]
    fn empty_and_symbol_only_queries_have_no_expression() {
        for q in ["", "   ", "***", "\"\"", "--- ()", "\u{0}"] {
            assert_eq!(build_fts_query(q, PLAIN, "ws_x"), None, "{q:?}");
        }
    }

    #[test]
    fn control_characters_and_quotes_cannot_escape() {
        let q = build_fts_query("x\u{0}y \"unbalanced", PLAIN, "ws_x").unwrap();
        assert!(!q.contains('\u{0}'));
        assert_eq!(q.matches('"').count() % 2, 0, "{q}");
    }

    #[test]
    fn phrases_and_identifiers() {
        let q = build_fts_query("\"tek yazıcı\" kaiwen-memory ADR-0003", PLAIN, "ws_x").unwrap();
        assert!(
            q.contains("\"tek yazıcı\"")
                && q.contains("\"kaiwen memory\"")
                && q.contains("\"ADR 0003\""),
            "{q}"
        );
    }

    #[test]
    fn turkish_normalisation_is_opt_in_and_never_touches_stored_text() {
        let original = "İstanbul IŞIK çağrı";
        assert_eq!(normalize(original, Normalization::None), original);
        assert_eq!(
            normalize(original, Normalization::Turkic),
            "istanbul ışık çağrı"
        );
        assert_eq!(
            normalize(original, Normalization::TurkicAscii),
            "istanbul isik cagri"
        );
        let fold = SearchConfig {
            normalization: Normalization::TurkicAscii,
            prefix_len: 5,
            expansion: Expansion::Off,
        };
        let q = build_fts_query("veritabanlarının ışık", fold, "ws_x").unwrap();
        assert!(q.contains("\"verit\"*") && q.contains("\"isik\"*"), "{q}");
        assert_eq!(Normalization::parse("turkic"), Some(Normalization::Turkic));
        assert_eq!(Normalization::parse("english"), None);
    }

    #[test]
    fn scope_token_has_no_separators() {
        assert_eq!(scope_token("ws_0123abcd"), "ws0123abcd");
    }
}
