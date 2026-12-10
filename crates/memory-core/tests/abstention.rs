//! The pipeline invariants of the abstention infrastructure, with SYNTHETIC rules. Nothing here is
//! evidence about quality: no real rule exists.

use memory_core::abstention::*;
use std::collections::BTreeSet;

fn cand(id: &str, role: Role, rank: usize) -> Candidate {
    Candidate {
        id: id.into(),
        role,
        score: 1.0 / (rank as f64 + 1.0),
        rank,
    }
}

fn set() -> Vec<Candidate> {
    vec![
        cand("pinned", Role::Mandatory, 0),
        cand("dep", Role::Dependency, 1),
        cand("a", Role::Optional, 2),
        cand("b", Role::Optional, 3),
    ]
}

/// Names every candidate it has ever heard of, and some it has not.
struct RejectEverything;
impl Rule for RejectEverything {
    fn id(&self) -> &str {
        "reject-everything"
    }
    fn version(&self) -> u32 {
        1
    }
    fn calibration(&self) -> Option<&Calibration> {
        None
    }
    fn reject(&self, optional: &[&Candidate]) -> BTreeSet<String> {
        let mut s: BTreeSet<String> = optional.iter().map(|c| c.id.clone()).collect();
        s.extend(["pinned", "dep", "unknown"].map(String::from));
        s
    }
}

struct Calibrated(Calibration);
impl Rule for Calibrated {
    fn id(&self) -> &str {
        "calibrated"
    }
    fn version(&self) -> u32 {
        2
    }
    fn calibration(&self) -> Option<&Calibration> {
        Some(&self.0)
    }
    fn reject(&self, _: &[&Candidate]) -> BTreeSet<String> {
        BTreeSet::new()
    }
}

#[test]
fn keep_all_changes_nothing() {
    let o = apply(&KeepAll, "space-1", Retrieval::Full, &set()).unwrap();
    assert_eq!(o.state, State::Applied);
    assert_eq!(o.kept, ["pinned", "dep", "a", "b"]);
    assert!(o.rejected.is_empty() && !o.abstained);
}

#[test]
fn a_rule_can_never_remove_mandatory_or_dependency_material() {
    let o = apply(&RejectEverything, "space-1", Retrieval::Full, &set()).unwrap();
    assert_eq!(o.kept, ["pinned", "dep"], "only optional candidates can go");
    assert_eq!(o.rejected, ["a", "b"]);
    assert!(o.abstained, "no optional candidate delivered");
}

#[test]
fn abstaining_needs_optional_candidates_to_reject() {
    let only_mandatory = vec![cand("pinned", Role::Mandatory, 0)];
    let o = apply(
        &RejectEverything,
        "space-1",
        Retrieval::Full,
        &only_mandatory,
    )
    .unwrap();
    assert!(!o.abstained);
    assert_eq!(o.kept, ["pinned"]);
}

#[test]
fn partial_or_unavailable_retrieval_is_not_an_abstention() {
    for r in [Retrieval::Partial, Retrieval::Unavailable] {
        let o = apply(&RejectEverything, "space-1", r, &set()).unwrap();
        assert_eq!(o.state, State::NotApplicable, "{r:?}");
        assert!(o.rejected.is_empty() && !o.abstained, "{r:?}");
        assert_eq!(o.kept.len(), 4);
    }
}

#[test]
fn a_calibration_belongs_to_one_space_and_one_rule_version() {
    let ok = Calibration {
        space_id: "space-1".into(),
        rule_id: "calibrated".into(),
        rule_version: 2,
        fitted_on: "synthetic".into(),
    };
    assert!(apply(&Calibrated(ok.clone()), "space-1", Retrieval::Full, &set()).is_ok());
    for bad in [
        Calibration {
            space_id: "space-2".into(),
            ..ok.clone()
        },
        Calibration {
            rule_id: "other".into(),
            ..ok.clone()
        },
        Calibration {
            rule_version: 1,
            ..ok.clone()
        },
    ] {
        assert_eq!(
            apply(&Calibrated(bad), "space-1", Retrieval::Full, &set()),
            Err(Refused::CalibrationMismatch)
        );
    }
}

#[test]
fn the_outcome_carries_what_a_receipt_needs_to_replay_the_decision() {
    let cal = Calibration {
        space_id: "space-1".into(),
        rule_id: "calibrated".into(),
        rule_version: 2,
        fitted_on: "synthetic".into(),
    };
    let o = apply(&Calibrated(cal.clone()), "space-1", Retrieval::Full, &set()).unwrap();
    assert_eq!(
        (o.rule_id.as_str(), o.rule_version, o.space_id.as_str()),
        ("calibrated", 2, "space-1")
    );
    assert_eq!(o.calibration, Some(cal));
    // the decision is a pure function of its inputs: no embedding is needed to replay it
    let again = apply(
        &Calibrated(o.calibration.clone().unwrap()),
        "space-1",
        Retrieval::Full,
        &set(),
    )
    .unwrap();
    assert_eq!(o, again);
}
