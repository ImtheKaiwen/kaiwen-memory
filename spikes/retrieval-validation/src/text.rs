//! Text normalisation and FTS5 query construction. Spike code.

/// Application-side normalisation applied to BOTH indexed text and queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Norm {
    /// Text is indexed as written; only the FTS5 tokenizer folds it.
    None,
    /// Turkic case mapping (I -> dotless i, dotted capital I -> i) then lowercase.
    Turkic,
    /// Turkic lowercase, then ASCII-fold the Turkish letters (c, g, dotless i, o, s, u).
    /// Lenient: users who type without Turkish characters still match, at a precision cost.
    TurkicAscii,
}

pub fn turkic_lower(s: &str) -> String {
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

pub fn ascii_fold_tr(s: &str) -> String {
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

pub fn normalize(s: &str, n: Norm) -> String {
    match n {
        Norm::None => s.to_string(),
        Norm::Turkic => turkic_lower(s),
        Norm::TurkicAscii => ascii_fold_tr(&turkic_lower(s)),
    }
}

/// How query terms are matched against the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QMode {
    Exact,
    /// Long terms become prefix queries on their first `n` characters, a cheap
    /// approximation of suffix stripping for agglutinative Turkish (roots come first).
    Prefix(usize),
}

/// Tokenizer family of the FTS table; trigram needs raw (not sub-tokenised) terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Word,
    Trigram,
}

/// Alphanumeric sub-tokens of a string (what unicode61 would split it into).
pub fn subtokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn quote(s: &str) -> String {
    // Quotes would end the FTS5 string; control characters (NUL!) truncate it in the C layer.
    let clean: String = s.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    format!("\"{clean}\"")
}

/// Build a safe FTS5 MATCH expression: scope filter AND (term OR term ...).
/// Every user token is double-quoted and stripped of quotes, so FTS5 operators in user text
/// (AND, OR, NOT, NEAR, `*`, `:`, `-`, parentheses) are always literal. Quoted segments in
/// the query are phrases; hyphenated identifiers become phrases of their sub-tokens.
/// Returns `None` when nothing searchable remains.
pub fn build_fts_query(
    text: &str,
    norm: Norm,
    mode: QMode,
    tok: Tok,
    scope: &str,
) -> Option<String> {
    let mut clauses: Vec<String> = Vec::new();
    for (i, seg) in text.split('"').enumerate() {
        let inside = i % 2 == 1;
        let seg = normalize(seg, norm);
        if inside {
            let toks = subtokens(&seg);
            if toks.is_empty() {
                continue;
            }
            clauses.push(match tok {
                Tok::Word => quote(&toks.join(" ")),
                Tok::Trigram => quote(seg.trim()),
            });
            continue;
        }
        for word in seg.split_whitespace() {
            let toks = subtokens(word);
            match toks.len() {
                0 => {}
                1 => {
                    let t = &toks[0];
                    let len = t.chars().count();
                    clauses.push(match (mode, tok) {
                        (QMode::Prefix(n), Tok::Word) if len >= 4 => {
                            let stem: String = t.chars().take(n.max(4)).collect();
                            format!("{}*", quote(&stem))
                        }
                        _ => quote(t),
                    });
                }
                _ => clauses.push(match tok {
                    Tok::Word => quote(&toks.join(" ")),
                    Tok::Trigram => quote(word.trim_matches(|c: char| !c.is_alphanumeric())),
                }),
            }
        }
    }
    if clauses.is_empty() {
        return None;
    }
    Some(format!(
        "scope:{} AND ({})",
        quote(scope),
        clauses.join(" OR ")
    ))
}
