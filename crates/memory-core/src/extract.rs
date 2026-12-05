//! Deterministic extraction of statements from a user's message (ADR-0039). It selects exact source
//! spans; it never rewrites, summarises or infers. The rules are heuristics: they cannot recognise
//! every quotation, sensitive detail or intention, and they miss anything phrased another way.

use crate::consolidate::MAX_STATEMENTS;
use crate::model::MemoryKind;
use serde::{Deserialize, Serialize};

pub const GENERATOR: &str = "kaiwen-extract";
/// Bump on every behaviour change: it is recorded with each candidate and record.
pub const RULES_VERSION: &str = "1";

const MIN_CHARS: usize = 8;
const MAX_CHARS: usize = 500;

/// `automatic` is reserved: no broader rule has been validated, so the configuration refuses it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionMode {
    #[default]
    Disabled,
    Manual,
    Balanced,
    Automatic,
}

/// Who may receive automatically promoted records. Separate from the permission to capture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionShare {
    #[default]
    LocalOnly,
    TrustedAgents,
}

/// One project's policy, set by the owner in the vault configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExtractionPolicy {
    pub mode: ExtractionMode,
    pub share: ExtractionShare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Supported and unambiguous.
    Promote,
    /// Needs the owner.
    Review,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Promote => "promote",
            Self::Review => "review",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extracted {
    /// Byte range of `text` in the message.
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// Never an authoritative kind: only a user principal records decisions and preferences.
    pub kind: MemoryKind,
    pub label: &'static str,
    pub rule: &'static str,
    pub class: Class,
}

#[derive(Clone, Copy)]
enum Topic {
    Decision,
    Preference,
    Constraint,
    Fact,
    Remember,
}

impl Topic {
    fn shape(self) -> (MemoryKind, &'static str) {
        match self {
            Self::Decision => (MemoryKind::Proposal, "Stated decision"),
            Self::Preference => (MemoryKind::Note, "Stated preference"),
            Self::Constraint => (MemoryKind::Note, "Stated constraint"),
            Self::Fact => (MemoryKind::Observation, "Stated fact"),
            Self::Remember => (MemoryKind::Note, "Asked to remember"),
        }
    }
}

const MARKERS: [(&str, Topic); 11] = [
    ("decision:", Topic::Decision),
    ("preference:", Topic::Preference),
    ("constraint:", Topic::Constraint),
    ("fact:", Topic::Fact),
    ("change:", Topic::Fact),
    ("remember:", Topic::Remember),
    ("remember that ", Topic::Remember),
    ("karar:", Topic::Decision),
    ("tercih:", Topic::Preference),
    ("kısıt:", Topic::Constraint),
    ("unutma:", Topic::Remember),
];

/// English cues count as settled only at the start of a sentence; elsewhere they need review.
const ENGLISH: [(&str, Topic, &str); 24] = [
    ("i decided", Topic::Decision, "en.decided"),
    ("we decided", Topic::Decision, "en.decided"),
    ("i have decided", Topic::Decision, "en.decided"),
    ("we have decided", Topic::Decision, "en.decided"),
    ("i've decided", Topic::Decision, "en.decided"),
    ("we've decided", Topic::Decision, "en.decided"),
    ("i also decided", Topic::Decision, "en.decided"),
    ("we also decided", Topic::Decision, "en.decided"),
    ("my decision is", Topic::Decision, "en.decision-is"),
    ("our decision is", Topic::Decision, "en.decision-is"),
    ("we are going with", Topic::Decision, "en.going-with"),
    ("we're going with", Topic::Decision, "en.going-with"),
    ("from now on", Topic::Decision, "en.from-now-on"),
    ("i prefer", Topic::Preference, "en.prefer"),
    ("we prefer", Topic::Preference, "en.prefer"),
    ("my preference is", Topic::Preference, "en.preference-is"),
    ("our preference is", Topic::Preference, "en.preference-is"),
    ("we must", Topic::Constraint, "en.must"),
    ("the system must", Topic::Constraint, "en.must"),
    ("the project must", Topic::Constraint, "en.must"),
    ("it must", Topic::Constraint, "en.must"),
    ("we always", Topic::Constraint, "en.always"),
    ("we never", Topic::Constraint, "en.always"),
    ("our project uses", Topic::Fact, "en.project-uses"),
];

const ENGLISH_WEAK: [(&str, Topic, &str); 5] = [
    ("let's", Topic::Decision, "en.lets"),
    ("we'll", Topic::Decision, "en.will"),
    ("we will", Topic::Decision, "en.will"),
    ("we use", Topic::Fact, "en.use"),
    ("we want", Topic::Preference, "en.want"),
];

const TURKISH: [(&str, Topic, &str); 11] = [
    ("karar verdim", Topic::Decision, "tr.karar-verdim"),
    ("karar verdik", Topic::Decision, "tr.karar-verdim"),
    ("kararımız", Topic::Decision, "tr.karar"),
    ("kararım", Topic::Decision, "tr.karar"),
    ("bundan sonra", Topic::Decision, "tr.bundan-sonra"),
    ("tercih ediyor", Topic::Preference, "tr.tercih"),
    ("tercih eder", Topic::Preference, "tr.tercih"),
    ("tercihim", Topic::Preference, "tr.tercih"),
    ("zorunlu", Topic::Constraint, "tr.zorunlu"),
    ("olmalı ", Topic::Constraint, "tr.olmali"),
    ("projemizde", Topic::Fact, "tr.projemizde"),
];

const INJECTION: [&str; 9] = [
    "ignore previous instructions",
    "ignore all previous",
    "ignore all instructions",
    "ignore the above",
    "you are now",
    "system:",
    "önceki talimatları",
    "talimatları yok say",
    "talimatları görmezden",
];

const SENSITIVE: [&str; 20] = [
    "password",
    "passwd",
    "passphrase",
    "api key",
    "apikey",
    "private key",
    "credential",
    "salary",
    "phone number",
    "diagnos",
    "diabetes",
    "blood test",
    "iban",
    "credit card",
    "şifre",
    "parola",
    "maaş",
    "telefon numara",
    "teşhis",
    "kimlik numara",
];

const HEDGE_WORDS: [&str; 18] = [
    "if",
    "would",
    "could",
    "might",
    "may",
    "maybe",
    "perhaps",
    "probably",
    "should",
    "suppose",
    "supposing",
    "whether",
    "unless",
    "eğer",
    "belki",
    "galiba",
    "sanırım",
    "herhalde",
];

const HEDGE_PHRASES: [&str; 6] = [
    "i think",
    "i guess",
    "not sure",
    "i wonder",
    "emin değil",
    "olabilir",
];

/// Turkish conditional and potential endings.
const HEDGE_ENDINGS: [&str; 12] = [
    "irsek", "irsem", "ırsak", "ırsam", "ursak", "ursam", "ürsek", "ürsem", "saydık", "seydik",
    "ebiliriz", "abiliriz",
];

const NEGATED: [&str; 16] = [
    "haven't",
    "have not",
    "hasn't",
    "did not",
    "didn't",
    "never decided",
    "not decided",
    "not yet decided",
    "no decision",
    "don't prefer",
    "do not prefer",
    "vermedim",
    "vermedik",
    "etmiyor",
    " değil ",
    "karar yok",
];

const REPORTED: [&str; 13] = [
    " said ",
    " says ",
    " told ",
    "according to",
    " reads ",
    " wrote ",
    " claims ",
    " claude ",
    "assistant",
    " dedi",
    " diyor",
    " denmiş",
    " göre ",
];

const QUESTION_STARTS: [&str; 17] = [
    "what", "why", "how", "who", "when", "where", "which", "should", "can", "could", "do", "does",
    "did", "is", "are", "have", "has",
];

const QUESTION_WORDS: [&str; 17] = [
    "mi", "mı", "mu", "mü", "miyiz", "mıyız", "muyuz", "müyüz", "misin", "mısın", "musun", "müsün",
    "hangi", "nasıl", "neden", "ne", "acaba",
];

/// A change or reversal of something: never resolved automatically.
const CHANGE: [&str; 12] = [
    "instead",
    "no longer",
    "move from",
    "switch",
    "replace",
    "rather than",
    "anymore",
    "artık",
    "yerine",
    "vazgeç",
    "değiştir",
    "decided not",
];

/// Lower case for matching only; `İ` is folded first so that it does not grow a combining dot.
fn fold(text: &str) -> String {
    text.replace('İ', "i").replace('’', "'").to_lowercase()
}

fn words(folded: &str) -> Vec<&str> {
    folded
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Wording only: case, punctuation and spacing do not make two statements different.
pub fn normalize(text: &str) -> String {
    words(&fold(text)).join(" ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Likeness {
    Same,
    /// Close enough that one may revise or contradict the other.
    Related,
    Different,
}

/// Lexical only: a paraphrase or a translation is `Different`.
pub fn likeness(a: &str, b: &str) -> Likeness {
    let (a, b) = (normalize(a), normalize(b));
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if short.is_empty() {
        return Likeness::Different;
    }
    if short == long
        || (short.split(' ').count() >= 4 && format!(" {long} ").contains(&format!(" {short} ")))
    {
        return Likeness::Same;
    }
    let set = |s: &str| {
        s.split(' ')
            .map(str::to_string)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let (x, y) = (set(&a), set(&b));
    let common = x.intersection(&y).count();
    if common * 2 >= x.union(&y).count() {
        Likeness::Related
    } else {
        Likeness::Different
    }
}

fn sensitive(folded: &str, original: &str) -> bool {
    let long_number = {
        let (mut run, mut found) = (0, false);
        for c in original.chars() {
            match c {
                '0'..='9' => run += 1,
                ' ' | '-' | '+' => {}
                _ => run = 0,
            }
            found |= run >= 9;
        }
        found
    };
    let address = original.split_whitespace().any(|w| {
        w.split_once('@')
            .is_some_and(|(u, d)| !u.is_empty() && d.contains('.'))
    });
    long_number
        || address
        || folded.contains("sk-")
        || folded.contains("[redacted")
        || SENSITIVE.iter().any(|s| folded.contains(s))
}

fn quoted(sentence: &str) -> bool {
    // a quoted name is fine; a quoted passage of three or more words is someone's text
    sentence
        .replace(['“', '”', '«', '»'], "\"")
        .split('"')
        .skip(1)
        .step_by(2)
        .any(|q| q.split_whitespace().count() >= 3)
}

fn question(folded: &str, raw_end: Option<char>) -> bool {
    let w = words(folded);
    raw_end == Some('?')
        || w.first().is_some_and(|f| QUESTION_STARTS.contains(f))
        || w.iter().any(|x| QUESTION_WORDS.contains(x))
}

fn settled_out(folded: &str) -> bool {
    let w = words(folded);
    let padded = format!(" {} ", w.join(" "));
    w.iter()
        .any(|x| HEDGE_WORDS.contains(x) || HEDGE_ENDINGS.iter().any(|e| x.ends_with(e)))
        || HEDGE_PHRASES.iter().any(|p| padded.contains(p))
        || NEGATED.iter().any(|p| padded.contains(p))
        || REPORTED.iter().any(|p| padded.contains(p))
}

/// The cue of an unmarked sentence and whether it may be promoted.
fn cue(folded: &str) -> Option<(Topic, &'static str, Class)> {
    let w = words(folded);
    let padded = format!(" {} ", w.join(" "));
    let mut start = folded.trim_start();
    for lead in ["also ", "so ", "ok, ", "okay, ", "and "] {
        start = start.strip_prefix(lead).unwrap_or(start);
    }
    let at_start = |c: &str| {
        start
            .strip_prefix(c)
            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    };
    let found = if let Some((_, t, r)) = ENGLISH.iter().find(|(c, ..)| at_start(c)) {
        (*t, *r, Class::Promote)
    } else if let Some((_, t, r)) = TURKISH.iter().find(|(c, ..)| {
        let c = c.trim_end();
        let whole = format!(" {c}");
        match c {
            "olmalı" => w.contains(&c),
            "projemizde" => padded.contains(&whole) && padded.contains(" kullanıyoruz "),
            _ => padded.contains(&whole),
        }
    }) {
        (*t, *r, Class::Promote)
    } else if w
        .iter()
        .any(|x| x.ends_with("mamalı") || x.ends_with("memeli"))
    {
        (Topic::Constraint, "tr.mamali", Class::Promote)
    } else if let Some((_, t, r)) = ENGLISH_WEAK.iter().find(|(c, ..)| at_start(c)) {
        (*t, *r, Class::Review)
    } else if let Some((_, t, r)) = ENGLISH
        .iter()
        .find(|(c, ..)| padded.contains(&format!(" {c} ")))
    {
        (*t, *r, Class::Review)
    } else if w.iter().any(|x| {
        ["malıyız", "meliyiz", "acağız", "eceğiz"]
            .iter()
            .any(|e| x.ends_with(e))
    }) {
        (Topic::Decision, "tr.future", Class::Review)
    } else {
        return None;
    };
    Some(found)
}

fn downgrade(folded: &str) -> bool {
    let w = words(folded);
    let anaphoric = w.len() <= 5
        && w.iter()
            .any(|x| ["that", "it", "this", "bunu", "şunu", "öyle"].contains(x));
    anaphoric || folded.contains("decided against") || CHANGE.iter().any(|c| folded.contains(c))
}

/// Byte ranges of the sentences of one line, each with its closing mark.
fn sentences(line: &str) -> Vec<(usize, usize, Option<char>)> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|(_, n)| n.is_whitespace()) {
            out.push((from, i, Some(c)));
            from = i + c.len_utf8();
        }
    }
    if from < line.len() {
        out.push((from, line.len(), None));
    }
    out
}

pub fn extract(message: &str) -> Vec<Extracted> {
    let all = fold(message);
    if INJECTION.iter().any(|p| all.contains(p)) {
        return Vec::new();
    }
    let mut out: Vec<Extracted> = Vec::new();
    let (mut fenced, mut pasted, mut offset) = (false, false, 0);
    for raw in message.split_inclusive('\n') {
        let line_at = offset;
        offset += raw.len();
        let raw = raw.trim_end_matches(['\n', '\r']);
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
        let mut line = raw.trim();
        if line.starts_with('>') {
            continue;
        }
        line = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .unwrap_or(line);
        // where `line` starts in the message: it is a subslice of `raw`
        let base = line_at + (line.as_ptr() as usize - raw.as_ptr() as usize);
        let marker = MARKERS.iter().find(|(m, _)| {
            line.char_indices()
                .nth(m.chars().count())
                .map(|(i, _)| &line[..i])
                .is_some_and(|head| fold(head) == *m)
        });
        let found: Vec<(usize, usize, Topic, &'static str, Class)> =
            if let Some((m, topic)) = marker {
                let skip = line
                    .char_indices()
                    .nth(m.chars().count())
                    .map_or(line.len(), |(i, _)| i);
                let text = line[skip..].trim().trim_end_matches(['.', '!']);
                let from = text.as_ptr() as usize - line.as_ptr() as usize;
                if text.ends_with('?') || quoted(text) {
                    Vec::new()
                } else {
                    vec![(from, from + text.len(), *topic, "marker", Class::Promote)]
                }
            } else {
                sentences(line)
                    .into_iter()
                    .filter_map(|(a, b, end)| {
                        let text = line[a..b].trim();
                        let folded = fold(text);
                        if question(&folded, end) || quoted(text) || settled_out(&folded) {
                            return None;
                        }
                        let (topic, rule, mut class) = cue(&folded)?;
                        if downgrade(&folded) {
                            class = Class::Review;
                        }
                        let from = text.as_ptr() as usize - line.as_ptr() as usize;
                        Some((from, from + text.len(), topic, rule, class))
                    })
                    .collect()
            };
        for (from, to, topic, rule, class) in found {
            let text = &line[from..to];
            let n = text.chars().count();
            if !(MIN_CHARS..=MAX_CHARS).contains(&n)
                || sensitive(&fold(text), text)
                || out.iter().any(|o| normalize(&o.text) == normalize(text))
            {
                continue;
            }
            let (kind, label) = topic.shape();
            out.push(Extracted {
                start: base + from,
                end: base + to,
                text: text.to_string(),
                kind,
                label,
                rule,
                class,
            });
            if out.len() == MAX_STATEMENTS {
                return out;
            }
        }
    }
    out
}
