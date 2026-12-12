//! M5-I (R-21): bisect. A bounded, read-only search for the first commit at which a caller-supplied
//! predicate turns from good to bad, over the snapshots the caller may see, on main or on a branch.
//!
//! The predicate is a deterministic function of a snapshot supplied by the (in-process) caller: no
//! command is run and no model is called. It is shown only visible records.
//!
//! * [`Order::Monotonic`]: the caller DECLARES that once bad the predicate stays bad. Both ends are
//!   evaluated (good must be good, bad must be bad) and then a binary search runs. A predicate that
//!   breaks its declaration between evaluated commits cannot be detected; one that breaks it at an
//!   evaluated pair is (the commit before the answer is always evaluated and must be good).
//! * [`Order::Unordered`]: no assumption. Every visible commit of the range is evaluated in order,
//!   and the number of good/bad changes is reported.
//!
//! A conclusion is given only when a VISIBLE commit accounts for the change. When the state had
//! already changed before that commit, the answer is `Inconclusive`, never a guess.

use super::*;
use crate::branch::BranchQuery;
use crate::history::{HistoricalRead, HistoryCaps};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Verdict {
    Good,
    Bad,
    /// The predicate cannot judge this snapshot.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Monotonic,
    Unordered,
}

/// What a predicate is shown: the visible records of one snapshot, by id.
pub struct BisectSnapshot<'a> {
    pub records: &'a [BranchItem],
}

impl BisectSnapshot<'_> {
    pub fn get(&self, id: &str) -> Option<&BranchItem> {
        self.records.iter().find(|r| r.memory_id == id)
    }
}

/// Must be a pure function of the snapshot.
pub trait SnapshotPredicate {
    fn judge(&self, s: &BisectSnapshot) -> Verdict;
}

impl<F: Fn(&BisectSnapshot) -> Verdict> SnapshotPredicate for F {
    fn judge(&self, s: &BisectSnapshot) -> Verdict {
        self(s)
    }
}

#[derive(Clone, Debug)]
pub struct BisectRequest {
    /// `None`: main.
    pub branch: Option<String>,
    /// A commit the caller may see (number, id or tag; `base` on a branch).
    pub good: String,
    /// As `good`, or `head`.
    pub bad: String,
    pub order: Order,
    /// Snapshots evaluated at most (1 to [`MAX_EVALUATIONS`]).
    pub max_evaluations: usize,
}

pub const MAX_EVALUATIONS: usize = 256;
/// Commits a range may span.
pub const MAX_RANGE: u64 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum BisectOutcome {
    /// The first visible commit at which the predicate is bad, and bad because of that commit.
    Found { commit_id: String, seq: u64 },
    /// No conclusion can be established over the history the caller may see.
    Inconclusive { reason: &'static str },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BisectResult {
    pub outcome: BisectOutcome,
    /// Visible commits evaluated, in the order they were: `(number, verdict)`.
    pub evaluated: Vec<(u64, Verdict)>,
    /// Changes of verdict along the range ([`Order::Unordered`] only).
    pub changes: Option<usize>,
}

struct Probe {
    policy: u64,
    verdict: Verdict,
}

impl<S: Store> MemoryService<S> {
    pub fn bisect(
        &self,
        p: &Principal,
        ws: &str,
        req: &BisectRequest,
        predicate: &dyn SnapshotPredicate,
    ) -> Result<BisectResult, E> {
        if !(1..=MAX_EVALUATIONS).contains(&req.max_evaluations) {
            return Err(E::invalid("max_evaluations", "1-256"));
        }
        // one redaction state for the whole search
        self.coherent(p, ws, || self.bisect_once(p, ws, req, predicate))
    }

    /// The verdict on the state at `seq`, over what `p` may see there.
    fn probe(
        &self,
        p: &Principal,
        ws: &str,
        branch: Option<&str>,
        seq: u64,
        predicate: &dyn SnapshotPredicate,
    ) -> Result<Probe, E> {
        let (policy, items) = match branch {
            Some(b) => {
                let (snap, info, reader) = self.branch_snapshot(p, ws, b, Some(seq))?;
                (
                    snap.policy.revision,
                    Self::items(&snap, info.base_seq, &reader),
                )
            }
            None => {
                self.access(p, ws, Need::Read)?;
                let read = self
                    .store
                    .historical_snapshot(ws, seq, &HistoryCaps::HARD)
                    .map_err(map)?;
                let HistoricalRead::Snapshot(snap) = read else {
                    return Err(E::Blocked {
                        code: "HISTORY_LIMIT_EXCEEDED",
                        message: "a snapshot of the range is too large to be read exactly".into(),
                        items: vec![],
                    });
                };
                let reader = branch_svc::Reader::new(m3::destination(p, &snap.policy, None)?);
                (snap.policy.revision, Self::items(&snap, u64::MAX, &reader))
            }
        };
        Ok(Probe {
            policy,
            verdict: predicate.judge(&BisectSnapshot { records: &items }),
        })
    }

    /// `(number, id)` of every commit in `(after, upto]` the caller may see, oldest first.
    fn visible_range(
        &self,
        p: &Principal,
        ws: &str,
        branch: Option<&str>,
        after: u64,
        upto: u64,
    ) -> Result<Vec<(u64, String)>, E> {
        let mut out = Vec::new();
        let mut before = Some(upto + 1);
        loop {
            let found: Vec<(u64, String)> = match branch {
                Some(b) => self
                    .branch_log(p, ws, b, Some(50), before)?
                    .into_iter()
                    .map(|e| (e.commit.seq, e.commit.commit_id))
                    .collect(),
                None => self
                    .log(
                        p,
                        ws,
                        None,
                        Some(50),
                        before.map(|b| b.to_string()).as_deref(),
                    )?
                    .items
                    .into_iter()
                    .map(|c| (c.commit.seq, c.commit.commit_id))
                    .collect(),
            };
            let done = found.len() < 50 || found.last().is_some_and(|(s, _)| *s <= after);
            before = found.last().map(|(s, _)| *s);
            out.extend(found.into_iter().filter(|(s, _)| *s > after));
            if done {
                out.reverse();
                return Ok(out);
            }
        }
    }

    fn bisect_once(
        &self,
        p: &Principal,
        ws: &str,
        req: &BisectRequest,
        predicate: &dyn SnapshotPredicate,
    ) -> Result<BisectResult, E> {
        let branch = req.branch.as_deref();
        let resolve = |r: &str| -> Result<u64, E> {
            match branch {
                Some(b) => Ok(match self.branch_at(p, ws, b, r)? {
                    Some(n) => n,
                    None => {
                        self.branch_query(p, ws, b, &BranchQuery::Info)?
                            .0
                            .branch
                            .head_seq
                    }
                }),
                None if r == "head" => self
                    .store
                    .resolve_commit(ws, r)
                    .map_err(map)?
                    .ok_or(E::NotFound),
                None => Ok(self.show_commit(p, ws, r)?.commit.seq),
            }
        };
        let (good, bad) = (resolve(&req.good)?, resolve(&req.bad)?);
        if good >= bad || bad - good > MAX_RANGE {
            return Err(E::invalid(
                "range",
                "`good` must be an earlier commit than `bad`, within the supported range",
            ));
        }
        let commits = self.visible_range(p, ws, branch, good, bad)?;
        let mut evaluated = Vec::new();
        let mut policy = None;
        let mut spent = 0usize;
        // `shown`: the commit is one the caller may be told about
        let mut judge = |seq: u64, shown: bool| -> Result<Verdict, E> {
            if spent >= req.max_evaluations {
                return Err(E::Blocked {
                    code: "BISECT_LIMIT",
                    message: "the search needs more evaluations than allowed: narrow the range or raise the limit".into(),
                    items: vec![],
                });
            }
            spent += 1;
            let r = self.probe(p, ws, branch, seq, predicate)?;
            // every snapshot under ONE policy revision, or the search is taken again
            if *policy.get_or_insert(r.policy) != r.policy {
                return Err(m3::stale());
            }
            if shown {
                evaluated.push((seq, r.verdict));
            }
            Ok(r.verdict)
        };
        let mut changes = None;
        let outcome = 'search: {
            let no = |reason| BisectOutcome::Inconclusive { reason };
            let last_is_bad_end = commits.last().is_some_and(|(s, _)| *s == bad);
            if judge(good, true)? != Verdict::Good {
                break 'search no("the predicate is not good at the good end");
            }
            if judge(bad, last_is_bad_end)? != Verdict::Bad {
                break 'search no("the predicate is not bad at the bad end");
            }
            // index of the first bad visible commit; `commits.len()`: none of them is
            let first = match req.order {
                Order::Unordered => {
                    let (mut first, mut prev, mut n) = (None, Verdict::Good, 0);
                    for (i, (seq, _)) in commits.iter().enumerate() {
                        let v = if *seq == bad {
                            Verdict::Bad
                        } else {
                            judge(*seq, true)?
                        };
                        if v == Verdict::Unknown {
                            break 'search no("the predicate cannot judge a commit of the range");
                        }
                        n += usize::from(v != prev);
                        if v == Verdict::Bad && first.is_none() {
                            first = Some(i);
                        }
                        prev = v;
                    }
                    changes = Some(n);
                    first.unwrap_or(commits.len())
                }
                Order::Monotonic => {
                    // invariant: everything before `lo` is good, everything from `hi` on is bad
                    let (mut lo, mut hi) = (0, commits.len());
                    if last_is_bad_end {
                        hi -= 1;
                    }
                    while lo < hi {
                        let mid = lo + (hi - lo) / 2;
                        match judge(commits[mid].0, true)? {
                            Verdict::Good => lo = mid + 1,
                            Verdict::Bad => hi = mid,
                            Verdict::Unknown => {
                                break 'search no(
                                    "the predicate cannot judge a commit of the range",
                                );
                            }
                        }
                    }
                    lo
                }
            };
            let Some((seq, commit_id)) = commits.get(first) else {
                break 'search no("no visible commit accounts for the change");
            };
            // the state right before that commit must still be good: otherwise something the
            // caller may not see changed it, and this commit would be blamed wrongly
            let previous = if first == 0 {
                good
            } else {
                commits[first - 1].0
            };
            if previous + 1 != *seq && judge(seq - 1, false)? != Verdict::Good {
                break 'search no("no visible commit accounts for the change");
            }
            BisectOutcome::Found {
                commit_id: commit_id.clone(),
                seq: *seq,
            }
        };
        Ok(BisectResult {
            outcome,
            evaluated,
            changes,
        })
    }
}
