//! M5-F3 infrastructure: the PIPELINE a relevance or abstention rule would run in, with the
//! invariants enforced by the pipeline and not left to the rule. **No real rule exists here, none
//! is proposed and nothing is tuned**: the only rule shipped is [`KeepAll`], which rejects nothing.
//! Thresholds, calibration data and the choice of a production strategy need the independent v2
//! evaluation (maintainer decisions of 2026-12-10).
//!
//! What the pipeline guarantees whatever the rule does:
//!
//! * a **mandatory** memory (pinned) and a **dependency support** are never removed, never counted
//!   as noise and never judged on their own relevance;
//! * a rule sees only the candidates it is handed, which the caller has already restricted to the
//!   records the reader may see: a hidden record cannot change a decision (the caller's duty,
//!   tested in the service layer; here a rule has no other input);
//! * under **partial** or **unavailable** retrieval nothing is rejected and nothing abstains: the
//!   answer is reported as `NotApplicable`, never as "nothing is relevant";
//! * a calibration belongs to one embedding space and one rule version: a mismatch refuses the
//!   rule instead of applying another space's numbers;
//! * the outcome names the rule, its version, the space and the calibration, so a receipt can
//!   replay the decision without re-embedding anything.

use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Pinned: delivered by the compiler's rules.
    Mandatory,
    /// Delivered because a chosen record needs it.
    Dependency,
    /// Everything retrieval offers: the only thing a rule may touch.
    Optional,
}

/// What a channel could do for this query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Retrieval {
    Full,
    /// Some records have no usable vector.
    Partial,
    /// The channel did not run: the answer is a fallback.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub role: Role,
    /// A score of ONE embedding space or one lexical profile: never comparable to another's.
    pub score: f64,
    pub rank: usize,
}

/// The space and calibration a rule's numbers belong to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Calibration {
    pub space_id: String,
    pub rule_id: String,
    pub rule_version: u32,
    /// The data the numbers were fixed on (for the record only).
    pub fitted_on: String,
}

pub trait Rule {
    fn id(&self) -> &str;
    fn version(&self) -> u32;
    /// The calibration this rule was fixed with; `None` for a rule with no numbers.
    fn calibration(&self) -> Option<&Calibration>;
    /// Ids of OPTIONAL candidates to reject. Ids that are not optional candidates are ignored by
    /// the pipeline, which is the point.
    fn reject(&self, optional: &[&Candidate]) -> BTreeSet<String>;
}

/// The rule that rejects nothing: the only one that exists.
pub struct KeepAll;

impl Rule for KeepAll {
    fn id(&self) -> &str {
        "keep-all"
    }
    fn version(&self) -> u32 {
        1
    }
    fn calibration(&self) -> Option<&Calibration> {
        None
    }
    fn reject(&self, _: &[&Candidate]) -> BTreeSet<String> {
        BTreeSet::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The rule ran on a full retrieval.
    Applied,
    /// Partial or unavailable retrieval: nothing was judged.
    NotApplicable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Refused {
    /// The rule's calibration is for another space or another rule version.
    CalibrationMismatch,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outcome {
    pub state: State,
    pub kept: Vec<String>,
    pub rejected: Vec<String>,
    /// No optional candidate delivered (mandatory and dependency material may remain).
    pub abstained: bool,
    pub rule_id: String,
    pub rule_version: u32,
    pub space_id: String,
    pub calibration: Option<Calibration>,
}

/// Run `rule` over candidates of ONE query in the embedding space `space_id`.
pub fn apply(
    rule: &dyn Rule,
    space_id: &str,
    retrieval: Retrieval,
    candidates: &[Candidate],
) -> Result<Outcome, Refused> {
    if let Some(c) = rule.calibration()
        && (c.space_id != space_id || c.rule_id != rule.id() || c.rule_version != rule.version())
    {
        return Err(Refused::CalibrationMismatch);
    }
    let all: Vec<String> = candidates.iter().map(|c| c.id.clone()).collect();
    let mut out = Outcome {
        state: State::NotApplicable,
        kept: all,
        rejected: Vec::new(),
        abstained: false,
        rule_id: rule.id().into(),
        rule_version: rule.version(),
        space_id: space_id.into(),
        calibration: rule.calibration().cloned(),
    };
    if retrieval != Retrieval::Full {
        return Ok(out);
    }
    let optional: Vec<&Candidate> = candidates
        .iter()
        .filter(|c| c.role == Role::Optional)
        .collect();
    let asked = rule.reject(&optional);
    // only an optional candidate can be rejected, whatever the rule names
    let rejected: BTreeSet<&str> = optional
        .iter()
        .map(|c| c.id.as_str())
        .filter(|id| asked.contains(*id))
        .collect();
    out.state = State::Applied;
    out.kept = candidates
        .iter()
        .filter(|c| !rejected.contains(c.id.as_str()))
        .map(|c| c.id.clone())
        .collect();
    out.rejected = candidates
        .iter()
        .filter(|c| rejected.contains(c.id.as_str()))
        .map(|c| c.id.clone())
        .collect();
    out.abstained = !optional.is_empty() && rejected.len() == optional.len();
    Ok(out)
}
