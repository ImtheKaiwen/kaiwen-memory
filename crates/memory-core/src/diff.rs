//! Structured diffs and field-level blame over immutable revisions. Pure functions.

use crate::model::{RevisionBody, RevisionEntry};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineOp {
    /// `equal`, `add` or `remove`
    pub op: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyDiff {
    pub fields: Vec<FieldChange>,
    /// Line-level view of the content change (None when unchanged or too large to compute).
    pub content_lines: Option<Vec<LineOp>>,
    pub content_lines_omitted: bool,
    /// True when a field that changes the MEANING of the memory changed.
    pub semantic: bool,
}

const FIELDS: [&str; 11] = [
    "project_id",
    "kind",
    "title",
    "content",
    "status",
    "importance",
    "pinned",
    "verification",
    "source_kind",
    "valid_from",
    "valid_to",
];

fn field_value(b: &RevisionBody, f: &str) -> Value {
    match f {
        "project_id" => json!(b.project_id),
        "kind" => json!(b.kind.as_str()),
        "title" => json!(b.title),
        "content" => json!(b.content),
        "status" => json!(b.status.as_str()),
        "importance" => json!(b.importance),
        "pinned" => json!(b.pinned),
        "verification" => json!(b.verification.as_str()),
        "source_kind" => json!(b.source_kind.as_str()),
        "valid_from" => json!(b.valid_from),
        "valid_to" => json!(b.valid_to),
        "evidence" => json!(b.evidence),
        _ => Value::Null,
    }
}

fn lines(s: &str) -> Vec<&str> {
    s.split('\n').collect()
}

/// Longest-common-subsequence line diff; None when the input is too large (bounded work).
pub fn line_diff(a: &str, b: &str) -> Option<Vec<LineOp>> {
    let (x, y) = (lines(a), lines(b));
    if x.len().saturating_mul(y.len()) > 4_000_000 {
        return None;
    }
    let mut dp = vec![vec![0u32; y.len() + 1]; x.len() + 1];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            dp[i][j] = if x[i] == y[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < x.len() && j < y.len() {
        if x[i] == y[j] {
            out.push(LineOp {
                op: "equal".into(),
                text: x[i].into(),
            });
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(LineOp {
                op: "remove".into(),
                text: x[i].into(),
            });
            i += 1;
        } else {
            out.push(LineOp {
                op: "add".into(),
                text: y[j].into(),
            });
            j += 1;
        }
    }
    out.extend(x[i..].iter().map(|t| LineOp {
        op: "remove".into(),
        text: (*t).into(),
    }));
    out.extend(y[j..].iter().map(|t| LineOp {
        op: "add".into(),
        text: (*t).into(),
    }));
    Some(out)
}

/// Field-level diff. `old = None` means creation (every populated field is an addition).
pub fn diff_bodies(old: Option<&RevisionBody>, new: &RevisionBody) -> BodyDiff {
    let mut fields = Vec::new();
    for f in FIELDS.iter().copied().chain(["evidence"]) {
        let after = field_value(new, f);
        let before = old.map(|o| field_value(o, f));
        if before.as_ref() != Some(&after) {
            fields.push(FieldChange {
                field: f.into(),
                before,
                after: Some(after),
            });
        }
    }
    let content_changed = fields.iter().any(|c| c.field == "content");
    let (content_lines, omitted) = if content_changed {
        match line_diff(old.map_or("", |o| o.content.as_str()), &new.content) {
            Some(l) => (Some(l), false),
            None => (None, true),
        }
    } else {
        (None, false)
    };
    let semantic = old.is_none_or(|o| crate::deps::is_semantic_change(o, new));
    BodyDiff {
        fields,
        content_lines,
        content_lines_omitted: omitted,
        semantic,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldBlame {
    pub field: String,
    pub value: Value,
    /// Revision in which the field took its current value.
    pub rev: u64,
    pub commit_id: String,
    pub commit_seq: u64,
    pub author: String,
    pub at_us: i64,
    pub message: String,
}

/// For each field of the latest revision: the revision (and commit, author, time) that gave it its
/// current value, found by walking the immutable history backwards while the value is unchanged.
pub fn blame(history: &[RevisionEntry]) -> Vec<FieldBlame> {
    let Some(last) = history.last() else {
        return vec![];
    };
    FIELDS
        .iter()
        .copied()
        .chain(["evidence"])
        .map(|f| {
            let current = field_value(&last.body, f);
            let mut origin = history.len() - 1;
            while origin > 0 && field_value(&history[origin - 1].body, f) == current {
                origin -= 1;
            }
            let e = &history[origin];
            FieldBlame {
                field: f.into(),
                value: current,
                rev: e.rev,
                commit_id: e.commit.commit_id.clone(),
                commit_seq: e.commit.seq,
                author: e.commit.author.clone(),
                at_us: e.commit.created_at_us,
                message: e.commit.message.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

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

    #[test]
    fn line_diff_marks_only_changed_lines() {
        let d = line_diff("a\nb\nc", "a\nB\nc\nd").unwrap();
        let ops: Vec<(&str, &str)> = d.iter().map(|o| (o.op.as_str(), o.text.as_str())).collect();
        assert_eq!(
            ops,
            [
                ("equal", "a"),
                ("remove", "b"),
                ("add", "B"),
                ("equal", "c"),
                ("add", "d")
            ]
        );
        assert!(
            line_diff(&"x\n".repeat(3000), &"y\n".repeat(3000)).is_none(),
            "bounded work"
        );
    }

    #[test]
    fn body_diff_lists_changed_fields_and_classifies_semantics() {
        let a = body("t", "one\ntwo");
        let mut b = a.clone();
        b.importance = 70;
        let d = diff_bodies(Some(&a), &b);
        assert_eq!(
            d.fields
                .iter()
                .map(|f| f.field.as_str())
                .collect::<Vec<_>>(),
            ["importance"]
        );
        assert!(!d.semantic && d.content_lines.is_none());
        b.content = "one\n2".into();
        let d = diff_bodies(Some(&a), &b);
        assert!(d.semantic && d.content_lines.is_some());
        let created = diff_bodies(None, &a);
        assert!(created.fields.iter().all(|f| f.before.is_none()) && created.semantic);
    }

    fn entry(rev: u64, body: RevisionBody, author: &str) -> RevisionEntry {
        RevisionEntry {
            rev,
            op: if rev == 1 {
                ChangeOp::Create
            } else {
                ChangeOp::Update
            },
            author_kind: SourceKind::User,
            before_rev: rev.checked_sub(1).filter(|r| *r > 0),
            commit: CommitInfo {
                commit_id: format!("c{rev}"),
                workspace_id: "w".into(),
                seq: rev,
                parent_commit_id: None,
                author: author.into(),
                message: format!("m{rev}"),
                created_at_us: rev as i64,
            },
            body,
            content_sha256: String::new(),
        }
    }

    #[test]
    fn blame_finds_the_revision_that_gave_each_field_its_current_value() {
        let r1 = body("t", "v1");
        let mut r2 = r1.clone();
        r2.content = "v2".into();
        let mut r3 = r2.clone();
        r3.importance = 80;
        let mut r4 = r3.clone();
        r4.content = "v1".into(); // back to an old value: the CURRENT run started at r4
        let h = vec![
            entry(1, r1, "alice"),
            entry(2, r2, "bob"),
            entry(3, r3, "carol"),
            entry(4, r4, "dave"),
        ];
        let b = blame(&h);
        let get = |f: &str| b.iter().find(|x| x.field == f).unwrap();
        assert_eq!(
            (get("title").rev, get("title").author.as_str()),
            (1, "alice")
        );
        assert_eq!(
            (get("content").rev, get("content").author.as_str()),
            (4, "dave")
        );
        assert_eq!(
            (get("importance").rev, get("importance").author.as_str()),
            (3, "carol")
        );
    }
}
