//! M5-I (ADR-0054): the pure part of three-way merge. Inputs are three bodies of one record (base,
//! ours = main now, theirs = the branch) and the decisions recorded for its conflicts; the output
//! is the merged body and what is still open. Nothing here reads storage, and nothing is ever
//! decided by which write is newer.
//!
//! Rules (documented in VERSION-CONTROL.md):
//! * a field only one side changed takes that side; the same change on both sides is taken once;
//!   different changes of one field conflict;
//! * archiving against any change of the same record, and a branch change of the text of a record
//!   that main confirmed or classified as protected meanwhile, conflict as a WHOLE record;
//! * `verification` and `source_kind` are never merged as values: they follow the side whose text
//!   the result has. A text neither side had is `unverified`.

use crate::event::Privacy;
use crate::ids::sha256_hex;
use crate::model::{Evidence, MemoryKind, RevisionBody, SourceKind, Status, Verification};
use crate::validity::RelationKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The fields that merge independently of each other.
pub const MERGE_FIELDS: [&str; 8] = [
    "project_id",
    "kind",
    "title",
    "content",
    "importance",
    "pinned",
    "evidence",
    "validity_window",
];

/// The whole record is in conflict (`ours` or `theirs`, no combination).
pub const WHOLE: &str = "record";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Main as it is: the branch's change is not applied.
    Ours,
    /// The branch's change.
    Theirs,
    /// A replacement supplied with the decision.
    Value,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Ours => "ours",
            Side::Theirs => "theirs",
            Side::Value => "value",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "ours" => Side::Ours,
            "theirs" => Side::Theirs,
            "value" => Side::Value,
            _ => return None,
        })
    }
}

/// What a conflict is about. Identities only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Subject {
    Field {
        memory_id: String,
        field: String,
    },
    /// The branch changes a record main does not have (a pick of a later commit).
    MissingOnMain {
        memory_id: String,
    },
    Relation {
        kind: RelationKind,
        src: String,
        dst: String,
        issue: String,
    },
}

impl Subject {
    pub fn memories(&self) -> Vec<String> {
        match self {
            Subject::Field { memory_id, .. } | Subject::MissingOnMain { memory_id } => {
                vec![memory_id.clone()]
            }
            Subject::Relation { src, dst, .. } => vec![src.clone(), dst.clone()],
        }
    }

    /// Stable over recomputation: the same disagreement keeps its identity.
    pub fn id(&self, ws: &str, branch: &str, pick: u64) -> String {
        let s = serde_json::to_string(self).expect("a subject serializes");
        format!(
            "cfl_{}",
            &sha256_hex(format!("{ws}\n{branch}\n{pick}\n{s}").as_bytes())[..32]
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub side: Side,
    pub value: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictState {
    Open,
    /// An agent (or a user who is not a maintainer) suggests a decision. It changes nothing.
    Proposed,
    /// A human maintainer decided.
    Resolved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub id: String,
    pub subject: Subject,
    /// Every record the conflict mentions: a reader must be allowed to see all of them.
    pub involved: Vec<String>,
    pub choices: Vec<Side>,
    pub base: Value,
    pub ours: Value,
    pub theirs: Value,
    /// What both sides were; a decision made on another basis does not count.
    pub basis: String,
    pub state: ConflictState,
    pub decision: Option<Decision>,
    pub decided_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryMerge {
    pub memory_id: String,
    pub create: bool,
    pub base_rev: Option<u64>,
    /// The main revision the merge was computed on (`None`: created by the merge).
    pub ours_rev: Option<u64>,
    pub theirs_rev: u64,
    pub body: RevisionBody,
    /// Fields that differ from main now.
    pub fields: Vec<String>,
    /// The sharing label the record must have after the merge, when main has a wider one (or
    /// none, for a created record that may be shared).
    pub label: Option<Privacy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum RelationMerge {
    Add {
        kind: RelationKind,
        src: String,
        dst: String,
        bind_revision: bool,
    },
    Remove {
        relation_id: String,
        kind: RelationKind,
        src: String,
        dst: String,
    },
}

/// Something of the branch that does not enter main, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub memory_id: String,
    pub reason: String,
}

/// A record whose support did not come along as the branch had it: the merge marks it for review,
/// and the dependency engine then marks what rests on it in turn (not listed here).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Review {
    pub memory_id: String,
    pub reason: String,
    pub trigger: String,
}

/// The complete, deterministic plan of a merge (or of a pick of one branch commit) against main as
/// it is. Internal: it names everything, hidden records included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergePlan {
    pub branch_id: String,
    /// `None`: the whole branch. `Some(n)`: the changes of branch commit `n` against `n - 1`.
    pub pick: Option<u64>,
    pub base_seq: u64,
    pub main_head: u64,
    pub branch_head: u64,
    pub branch_commit_id: String,
    pub policy_revision: u64,
    pub redactions: u64,
    pub memories: Vec<MemoryMerge>,
    pub relations: Vec<RelationMerge>,
    pub conflicts: Vec<Conflict>,
    pub skipped: Vec<Skipped>,
    pub reviews: Vec<Review>,
    /// The most restrictive label of every record the plan mentions.
    pub labels: BTreeMap<String, Privacy>,
}

impl MergePlan {
    pub fn unresolved(&self) -> usize {
        self.conflicts
            .iter()
            .filter(|c| c.state != ConflictState::Resolved)
            .count()
    }
    pub fn is_empty(&self) -> bool {
        self.memories.is_empty() && self.relations.is_empty()
    }
    /// Binds an application to everything the preview rested on: both heads, the base, the policy
    /// revision, the redactions, every change and every decision.
    pub fn token(&self) -> String {
        sha256_hex(
            serde_json::to_string(self)
                .expect("a plan serializes")
                .as_bytes(),
        )
    }
}

pub fn field(b: &RevisionBody, f: &str) -> Value {
    match f {
        "project_id" => json!(b.project_id),
        "kind" => json!(b.kind.as_str()),
        "title" => json!(b.title),
        "content" => json!(b.content),
        "importance" => json!(b.importance),
        "pinned" => json!(b.pinned),
        "evidence" => json!(b.evidence),
        "validity_window" => json!([b.valid_from, b.valid_to]),
        _ => Value::Null,
    }
}

/// Set a merge field from its JSON form. The caller validates the resulting body like any write.
pub fn set_field(b: &mut RevisionBody, f: &str, v: &Value) -> Result<(), String> {
    let bad = || format!("not a value of `{f}`");
    let text = || v.as_str().map(str::to_string).ok_or_else(bad);
    match f {
        "project_id" => {
            b.project_id = if v.is_null() { None } else { Some(text()?) };
        }
        "kind" => b.kind = MemoryKind::parse(&text()?).ok_or_else(bad)?,
        "title" => b.title = text()?.trim().to_string(),
        "content" => b.content = text()?,
        "importance" => {
            b.importance = v
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n <= 100)
                .ok_or_else(bad)?;
        }
        "pinned" => b.pinned = v.as_bool().ok_or_else(bad)?,
        "evidence" => {
            b.evidence = serde_json::from_value::<Vec<Evidence>>(v.clone()).map_err(|_| bad())?;
        }
        "validity_window" => {
            let (from, to): (Option<String>, Option<String>) =
                serde_json::from_value(v.clone()).map_err(|_| bad())?;
            (b.valid_from, b.valid_to) = (from, to);
        }
        _ => return Err(format!("`{f}` cannot be merged by value")),
    }
    Ok(())
}

fn text(b: &RevisionBody) -> (&MemoryKind, &str, &str, &[Evidence]) {
    (&b.kind, &b.title, &b.content, &b.evidence)
}

fn text_of(b: &RevisionBody) -> (MemoryKind, String, String, Vec<Evidence>) {
    (
        b.kind,
        b.title.clone(),
        b.content.clone(),
        b.evidence.clone(),
    )
}

/// A record whose override needs an explicit decision (VERSION-CONTROL, "protected record").
pub fn protected(b: &RevisionBody) -> bool {
    b.verification != Verification::Unverified
        || matches!(
            b.kind,
            MemoryKind::Decision | MemoryKind::Preference | MemoryKind::VerifiedResult
        )
}

/// One disagreement: `(field, base, ours, theirs, choices)`.
pub type Disagreement = (String, Value, Value, Value, Vec<Side>);

/// Merge one record. `decisions`: final decisions by field (or [`WHOLE`]); a field without one
/// keeps `ours` in the returned body and is reported.
pub fn merge_bodies(
    base: Option<&RevisionBody>,
    ours: &RevisionBody,
    theirs: &RevisionBody,
    decisions: &BTreeMap<String, Decision>,
) -> Result<(RevisionBody, Vec<Disagreement>), String> {
    let summary = |b: &RevisionBody| json!({"status": b.status.as_str(), "title": b.title, "content": b.content});
    let whole = |out: &RevisionBody| {
        (
            out.clone(),
            vec![(
                WHOLE.to_string(),
                base.map_or(Value::Null, summary),
                summary(ours),
                summary(theirs),
                vec![Side::Ours, Side::Theirs],
            )],
        )
    };
    if ours == theirs || base == Some(theirs) {
        return Ok((ours.clone(), Vec::new()));
    }
    if base == Some(ours) {
        return Ok((theirs.clone(), Vec::new()));
    }
    // both sides changed (or both created) the record
    let archived = |b: &RevisionBody| b.status == Status::Archived;
    let archive_against_change = archived(ours) != archived(theirs);
    // what a confirmation is about: the text, and the period it is said to hold
    let substance = |b: &RevisionBody| (text_of(b), b.valid_from.clone(), b.valid_to.clone());
    let overrides_protected = protected(ours)
        && substance(ours) != substance(theirs)
        && base.map(substance) != Some(substance(theirs));
    if archive_against_change || overrides_protected {
        return match decisions.get(WHOLE).map(|d| d.side) {
            Some(Side::Ours) => Ok((ours.clone(), whole(ours).1)),
            Some(Side::Theirs) => Ok((theirs.clone(), whole(theirs).1)),
            _ => Ok(whole(ours)),
        };
    }
    let mut out = ours.clone();
    let mut open = Vec::new();
    for f in MERGE_FIELDS {
        let (o, t) = (field(ours, f), field(theirs, f));
        let b = base.map(|b| field(b, f));
        if o == t || b.as_ref() == Some(&t) {
            continue;
        }
        if b.as_ref() == Some(&o) {
            set_field(&mut out, f, &t)?;
            continue;
        }
        if let Some(d) = decisions.get(f) {
            match (d.side, &d.value) {
                (Side::Theirs, _) => set_field(&mut out, f, &t)?,
                (Side::Value, Some(v)) => set_field(&mut out, f, v)?,
                _ => {}
            }
        }
        open.push((
            f.to_string(),
            b.unwrap_or(Value::Null),
            o,
            t,
            vec![Side::Ours, Side::Theirs, Side::Value],
        ));
    }
    let (as_ours, as_theirs) = (text(&out) == text(ours), text(&out) == text(theirs));
    (out.verification, out.source_kind) = match (as_ours, as_theirs) {
        (true, true) => {
            let v = match base.map(|b| b.verification) {
                _ if ours.verification == theirs.verification => ours.verification,
                Some(b) if b == ours.verification => theirs.verification,
                Some(b) if b == theirs.verification => ours.verification,
                _ => Verification::Unverified,
            };
            (v, ours.source_kind)
        }
        (true, false) => (ours.verification, ours.source_kind),
        (false, true) => (theirs.verification, theirs.source_kind),
        (false, false) => (
            Verification::Unverified,
            if ours.source_kind == SourceKind::Agent || theirs.source_kind == SourceKind::Agent {
                SourceKind::Agent
            } else {
                ours.source_kind
            },
        ),
    };
    if out.kind == MemoryKind::VerifiedResult && out.verification == Verification::Unverified {
        // a combination nobody confirmed cannot be a verified result
        return match decisions.get(WHOLE).map(|d| d.side) {
            Some(Side::Ours) => Ok((ours.clone(), whole(ours).1)),
            Some(Side::Theirs) => Ok((theirs.clone(), whole(theirs).1)),
            _ => Ok(whole(ours)),
        };
    }
    Ok((out, open))
}

/// Fields of `after` that differ from `before`.
pub fn changed_fields(before: Option<&RevisionBody>, after: &RevisionBody) -> Vec<String> {
    let mut out: Vec<String> = MERGE_FIELDS
        .iter()
        .filter(|f| before.is_none_or(|b| field(b, f) != field(after, f)))
        .map(|f| f.to_string())
        .collect();
    if before.is_none_or(|b| b.status != after.status) {
        out.push("status".into());
    }
    if before.is_none_or(|b| b.verification != after.verification) {
        out.push("verification".into());
    }
    out
}

/// Would `src -> dst` close a cycle among dependency edges (`edges`: src -> supports)? Too large
/// to verify counts as a cycle.
pub fn closes_cycle(
    edges: &dyn Fn(&str) -> Result<Vec<String>, crate::StoreError>,
    src: &str,
    dst: &str,
    max: usize,
) -> Result<bool, crate::StoreError> {
    if src == dst {
        return Ok(true);
    }
    let mut seen = BTreeSet::new();
    let mut todo = vec![dst.to_string()];
    while let Some(n) = todo.pop() {
        if n == src {
            return Ok(true);
        }
        if !seen.insert(n.clone()) {
            continue;
        }
        if seen.len() > max {
            return Ok(true);
        }
        todo.extend(edges(&n)?);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(title: &str, content: &str) -> RevisionBody {
        RevisionBody {
            project_id: None,
            kind: MemoryKind::Note,
            title: title.into(),
            content: content.into(),
            status: Status::Active,
            importance: 50,
            pinned: false,
            verification: Verification::Unverified,
            source_kind: SourceKind::User,
            evidence: vec![],
            valid_from: None,
            valid_to: None,
        }
    }

    fn run(
        b: Option<&RevisionBody>,
        o: &RevisionBody,
        t: &RevisionBody,
        d: &[(&str, Side, Option<Value>)],
    ) -> (RevisionBody, Vec<String>) {
        let d = d
            .iter()
            .map(|(f, side, value)| {
                (
                    f.to_string(),
                    Decision {
                        side: *side,
                        value: value.clone(),
                    },
                )
            })
            .collect();
        let (m, open) = merge_bodies(b, o, t, &d).unwrap();
        (m, open.into_iter().map(|x| x.0).collect())
    }

    #[test]
    fn one_sided_identical_and_independent_changes_combine() {
        let base = body("t", "c");
        let changed = body("t", "branch");
        assert_eq!(
            run(Some(&base), &base, &changed, &[]),
            (changed.clone(), vec![])
        );
        assert_eq!(
            run(Some(&base), &changed, &base, &[]),
            (changed.clone(), vec![])
        );
        assert_eq!(
            run(Some(&base), &changed, &changed, &[]),
            (changed.clone(), vec![])
        );
        let mut ours = base.clone();
        ours.title = "main title".into();
        ours.importance = 90;
        let (m, open) = run(Some(&base), &ours, &changed, &[]);
        assert!(open.is_empty());
        assert_eq!(
            (m.title.as_str(), m.content.as_str(), m.importance),
            ("main title", "branch", 90)
        );
    }

    #[test]
    fn every_field_conflicts_on_its_own_and_takes_each_decision() {
        let base = body("t", "c");
        let (ours, theirs) = (body("t", "main"), body("t", "branch"));
        let (m, open) = run(Some(&base), &ours, &theirs, &[]);
        assert_eq!(
            (m.content.as_str(), open),
            ("main", vec!["content".to_string()])
        );
        for (side, v, want) in [
            (Side::Ours, None, "main"),
            (Side::Theirs, None, "branch"),
            (Side::Value, Some(json!("both")), "both"),
        ] {
            let (m, open) = run(Some(&base), &ours, &theirs, &[("content", side, v)]);
            // still reported: the caller knows it is decided
            assert_eq!((m.content.as_str(), open.len()), (want, 1));
        }
        // created on both sides: no base, every difference is a conflict
        let (_, open) = run(None, &body("a", "x"), &body("b", "y"), &[]);
        assert_eq!(open, ["title", "content"]);
    }

    #[test]
    fn archiving_against_a_change_is_a_conflict_of_the_whole_record() {
        let base = body("t", "c");
        let mut gone = base.clone();
        gone.status = Status::Archived;
        let changed = body("t", "new");
        for (o, t) in [(&gone, &changed), (&changed, &gone)] {
            let (m, open) = run(Some(&base), o, t, &[]);
            assert_eq!((&m, open), (o, vec![WHOLE.to_string()]));
            let (m, _) = run(Some(&base), o, t, &[(WHOLE, Side::Theirs, None)]);
            assert_eq!(&m, t);
        }
        // archived on one side, untouched on the other: no conflict
        assert_eq!(run(Some(&base), &base, &gone, &[]), (gone.clone(), vec![]));
        assert_eq!(run(Some(&base), &gone, &base, &[]), (gone, vec![]));
    }

    #[test]
    fn a_confirmation_is_never_carried_to_another_text_nor_overridden_silently() {
        let base = body("t", "c");
        let mut confirmed = base.clone();
        confirmed.verification = Verification::UserConfirmed;
        // main confirmed the record while the branch changed its text
        let (_, open) = run(Some(&base), &confirmed, &body("t", "branch"), &[]);
        assert_eq!(open, [WHOLE]);
        // the same for the period a confirmed statement is said to hold
        let mut ended = base.clone();
        ended.valid_to = Some("2026-01-01T00:00:00Z".into());
        let (_, open) = run(Some(&base), &confirmed, &ended, &[]);
        assert_eq!(open, [WHOLE]);
        // both changed the text of a record confirmed on the branch: the combination is unverified
        let mut theirs = body("branch title", "c");
        theirs.verification = Verification::UserConfirmed;
        let (m, open) = run(Some(&base), &body("t", "main"), &theirs, &[]);
        assert!(open.is_empty());
        assert_eq!(m.verification, Verification::Unverified);
    }

    #[test]
    fn values_are_typed_and_cycles_are_found() {
        let mut b = body("t", "c");
        for (f, v) in [
            ("importance", json!(101)),
            ("pinned", json!("yes")),
            ("kind", json!("nothing")),
            ("status", json!("archived")),
        ] {
            assert!(set_field(&mut b, f, &v).is_err(), "{f}");
        }
        let edges = |n: &str| -> Result<Vec<String>, crate::StoreError> {
            Ok(match n {
                "b" => vec!["c".into()],
                "c" => vec!["a".into()],
                _ => vec![],
            })
        };
        assert!(closes_cycle(&edges, "a", "b", 10).unwrap());
        assert!(!closes_cycle(&edges, "x", "b", 10).unwrap());
        assert!(closes_cycle(&edges, "x", "b", 1).unwrap(), "unverifiable");
    }
}
