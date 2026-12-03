//! Deterministic extraction of EXPLICITLY marked statements from a user's message (ADR-0029). Only
//! a line that begins with a fixed marker is taken, verbatim. Nothing is interpreted or inferred,
//! and the result is never more than an unverified record: a marker grants no authority.

use crate::model::MemoryKind;

pub const MAX_STATEMENTS: usize = 5;
const MIN_CHARS: usize = 8;
const MAX_CHARS: usize = 500;

/// `(marker, kind, title prefix)`. Decisions and preferences become proposals and notes: only a
/// user principal can record the authoritative kinds.
const MARKERS: [(&str, MemoryKind, &str); 7] = [
    ("decision:", MemoryKind::Proposal, "Stated decision"),
    ("preference:", MemoryKind::Note, "Stated preference"),
    ("constraint:", MemoryKind::Note, "Stated constraint"),
    ("fact:", MemoryKind::Observation, "Stated fact"),
    ("change:", MemoryKind::Observation, "Stated change"),
    ("remember:", MemoryKind::Note, "Asked to remember"),
    ("remember that ", MemoryKind::Note, "Asked to remember"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub kind: MemoryKind,
    pub label: &'static str,
    pub text: String,
}

impl Statement {
    /// Identity for deduplication: kind label and wording, ignoring case and spacing.
    pub fn identity(&self) -> String {
        let words: Vec<String> = self
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        format!("{}\n{}", self.label, words.join(" "))
    }
}

/// Quoted, indented, fenced and `<pasted_content>` lines are skipped: they are usually pasted
/// material. Unmarked pastes cannot be told apart, which is one reason this is off by default.
pub fn statements(message: &str) -> Vec<Statement> {
    let mut out: Vec<Statement> = Vec::new();
    let (mut fenced, mut pasted) = (false, false);
    for raw in message.lines() {
        if raw.contains("<pasted_content") {
            pasted = true;
        }
        if pasted {
            pasted = !raw.contains("</pasted_content");
            continue;
        }
        if raw.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || raw.starts_with("    ") || raw.starts_with('\t') {
            continue;
        }
        let line = raw.trim();
        let line = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .unwrap_or(line);
        let Some((marker, kind, label)) = MARKERS.iter().find(|(m, ..)| {
            line.get(..m.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(m))
        }) else {
            continue;
        };
        let text = line[marker.len()..].trim();
        let n = text.chars().count();
        // a question is not a statement; a redacted secret leaves nothing worth keeping
        if !(MIN_CHARS..=MAX_CHARS).contains(&n)
            || text.ends_with('?')
            || text.contains("[REDACTED")
        {
            continue;
        }
        let s = Statement {
            kind: *kind,
            label,
            text: text.to_string(),
        };
        if !out.iter().any(|o| o.identity() == s.identity()) {
            out.push(s);
        }
        if out.len() == MAX_STATEMENTS {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_unquoted_markers_are_taken_once() {
        let message = "Decision: the queue is a ring buffer\n\
            - preference: short answers please\n\
            decision:   The queue IS a ring buffer\n\
            > Decision: quoted from someone else\n\
            \x20   Decision: indented paste\n\
            ```\nDecision: inside a code fence\n```\n\
            <pasted_content id=\"1\">\nDecision: from a pasted document\n</pasted_content id=\"1\">\n\
            We made a decision: not at line start\n\
            Decision: should we use a ring buffer?\n\
            Fact: tiny\n\
            Remember that the build needs nightly";
        let got = statements(message);
        let texts: Vec<&str> = got.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "the queue is a ring buffer",
                "short answers please",
                "the build needs nightly"
            ]
        );
        assert_eq!(got[0].kind, MemoryKind::Proposal);
        assert_eq!(got[1].kind, MemoryKind::Note);
        assert!(statements("ordinary talk with no markers").is_empty());
        assert!(statements("Ünïcode: ç").is_empty());
    }
}
