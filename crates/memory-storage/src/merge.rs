//! M5-I (ADR-0054): three-way merge against the database. [`plan`] is computed the same way for a
//! preview (a read transaction) and for an application (the writer's transaction): the application
//! recomputes it and applies it only if it is, bit for bit, the plan the maintainer saw. The pure
//! field rules are `memory_core::merge`; the write goes through main's own commit engine.

use crate::branch_access::{caller, changed, creation_label, min_rank, narrower, open, visible};
use crate::branch_commit::{remember, replay};
use crate::migrate::db_err;
use crate::overlay::{self, Overlay, redacted};
use crate::write::{Fault, Faults, MergeExtra, blocked, exec_commit_with, map_write};
use memory_core::StoreError;
use memory_core::branch::*;
use memory_core::deps::{DependencyGraph, is_semantic_change};
use memory_core::event::Privacy;
use memory_core::history::HistRelation;
use memory_core::ids::new_id;
use memory_core::merge::*;
use memory_core::model::*;
use memory_core::search::SearchConfig;
use memory_core::store::{
    CommitOp, CommitRequest, MemoryChange, NewEvidence, NewRelation, WriteOutcome,
};
use memory_core::validity::{EvidenceKind, EvidenceState, RelationKind, Validity};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn column(
    c: &Connection,
    sql: &str,
    p: &[&dyn rusqlite::ToSql],
) -> Result<Vec<String>, StoreError> {
    c.prepare_cached(sql)
        .and_then(|mut s| s.query_map(p, |r| r.get(0))?.collect())
        .map_err(db_err)
}

struct Stored {
    basis: String,
    state: String,
    decision: Option<Decision>,
    by: Option<String>,
}

/// What the inbox says about conflict `id`, if it was decided on exactly this `basis`.
fn decided(
    c: &Connection,
    b: &Branch,
    id: &str,
    basis: &str,
) -> Result<(ConflictState, Option<Decision>, Option<String>), StoreError> {
    let s: Option<Stored> = c
        .query_row(
            "SELECT basis, state, side, value_json, decided_by FROM merge_conflicts WHERE workspace_id = ?1 AND branch_id = ?2 AND id = ?3",
            params![b.workspace_id, b.id, id],
            |r| {
                let side: Option<String> = r.get(2)?;
                let value: Option<String> = r.get(3)?;
                Ok(Stored {
                    basis: r.get(0)?,
                    state: r.get(1)?,
                    decision: side.as_deref().and_then(Side::parse).map(|side| Decision {
                        side,
                        value: value.and_then(|v| serde_json::from_str(&v).ok()),
                    }),
                    by: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(db_err)?;
    Ok(match s {
        Some(s) if s.basis == basis => match s.state.as_str() {
            "resolved" => (ConflictState::Resolved, s.decision, s.by),
            "proposed" => (ConflictState::Proposed, s.decision, s.by),
            _ => (ConflictState::Open, None, None),
        },
        _ => (ConflictState::Open, None, None),
    })
}

const PURGED: &str = "evidence_of_a_purged_session_left_out";

/// Nothing on main may newly cite a purged session (its trigger refuses the row). A reference the
/// branch took before the purge is left out, and the preview says so. True: something was.
fn drop_purged(
    c: &Connection,
    ws: &str,
    body: &mut RevisionBody,
    known: &[Evidence],
) -> Result<bool, StoreError> {
    let n = body.evidence.len();
    let mut kept = Vec::with_capacity(n);
    for e in std::mem::take(&mut body.evidence) {
        if known.contains(&e) || !crate::branch_commit::purged(c, ws, &e.reference)? {
            kept.push(e);
        }
    }
    body.evidence = kept;
    Ok(body.evidence.len() != n)
}

struct Builder<'a> {
    c: &'a Connection,
    b: &'a Branch,
    pick: u64,
    conflicts: Vec<Conflict>,
}

impl Builder<'_> {
    /// Report a conflict and return the FINAL decision on it, if a maintainer made one.
    fn conflict(
        &mut self,
        subject: Subject,
        basis: String,
        choices: Vec<Side>,
        sides: [Value; 3],
    ) -> Result<Option<Decision>, StoreError> {
        let id = subject.id(&self.b.workspace_id, &self.b.id, self.pick);
        let (state, decision, decided_by) = decided(self.c, self.b, &id, &basis)?;
        let [base, ours, theirs] = sides;
        self.conflicts.push(Conflict {
            id,
            involved: subject.memories(),
            subject,
            choices,
            base,
            ours,
            theirs,
            basis,
            state,
            decision: decision.clone(),
            decided_by,
        });
        Ok(decision.filter(|_| state == ConflictState::Resolved))
    }
}

fn relation_key(r: &HistRelation) -> (&'static str, String, String) {
    (r.kind.as_str(), r.src.clone(), r.dst.clone())
}

/// The active relation of main between two records, whatever its id.
fn main_relation(
    c: &Connection,
    ws: &str,
    kind: RelationKind,
    src: &str,
    dst: &str,
) -> Result<Option<String>, StoreError> {
    c.query_row(
        "SELECT id FROM relations WHERE workspace_id = ?1 AND kind = ?2 AND src_memory_id = ?3 AND dst_memory_id = ?4 AND removed_commit_seq IS NULL",
        params![ws, kind.as_str(), src, dst],
        |r| r.get(0),
    )
    .optional()
    .map_err(db_err)
}

/// The merge of the whole branch (`pick` None) or of one branch commit against main NOW.
pub(crate) fn plan(c: &Connection, b: &Branch, pick: Option<u64>) -> Result<MergePlan, StoreError> {
    let ws = b.workspace_id.as_str();
    let at = pick.unwrap_or(b.head_seq);
    if at > b.head_seq || pick == Some(0) {
        return Err(StoreError::NotFound);
    }
    let main_head: i64 = c
        .query_row(
            "SELECT commit_head FROM workspaces WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let theirs = Overlay::new(c, b, at);
    // the explicit parent snapshot: the branch's base, or the branch right before the commit
    let parent = Overlay::new(c, b, pick.map_or(0, |n| n - 1));
    let first = pick.unwrap_or(1);
    let mut x = Builder {
        c,
        b,
        pick: pick.unwrap_or(0),
        conflicts: Vec::new(),
    };
    let mut memories: Vec<MemoryMerge> = Vec::new();
    let mut skipped: BTreeMap<String, String> = BTreeMap::new();
    let mut reviews: BTreeSet<Review> = BTreeSet::new();
    let mut notes: Vec<Skipped> = Vec::new();
    let mut labels: BTreeMap<String, Privacy> = BTreeMap::new();
    let ours_of = |id: &str| crate::read::get_memory(c, ws, id);

    let touched = column(
        c,
        "SELECT DISTINCT memory_id FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 AND commit_seq BETWEEN ?3 AND ?4 ORDER BY memory_id",
        &[&ws, &b.id, &(first as i64), &(at as i64)],
    )?;
    for id in &touched {
        labels.insert(id.clone(), theirs.label(id)?);
        if redacted(c, ws, id)? {
            // by identity, whatever its text was edited to: it never enters main again
            skipped.insert(id.clone(), "redacted".into());
            continue;
        }
        let t = theirs.record(id)?.ok_or(StoreError::NotFound)?;
        let base = parent.record(id)?;
        let base_body = base.as_ref().map(|r| &r.record.body);
        let ours = ours_of(id)?;
        let theirs_body = &t.record.body;
        let current = overlay::main_label(c, ws, id)?;
        match &ours {
            None => {
                if base.is_some() {
                    x.conflict(
                        Subject::MissingOnMain {
                            memory_id: id.clone(),
                        },
                        format!("-/{}", t.record.rev),
                        vec![Side::Ours],
                        [
                            Value::Null,
                            Value::Null,
                            json!({"title": theirs_body.title}),
                        ],
                    )?;
                    skipped.insert(id.clone(), "missing_on_main".into());
                    continue;
                }
                if theirs_body.status == Status::Archived {
                    skipped.insert(id.clone(), "archived_on_branch".into());
                    continue;
                }
                // the initial label of a new record is decided NOW, under the current default of
                // whoever created it, and never above what its text was written under
                let creator: String = c
                    .query_row(
                        "SELECT author_principal FROM branch_revisions WHERE workspace_id = ?1 AND branch_id = ?2 AND memory_id = ?3 AND rev = 1",
                        params![ws, b.id, id],
                        |r| r.get(0),
                    )
                    .map_err(db_err)?;
                let label = narrower(t.label, creation_label(c, ws, &creator)?);
                let mut body = theirs_body.clone();
                if drop_purged(c, ws, &mut body, &[])? {
                    notes.push(Skipped {
                        memory_id: id.clone(),
                        reason: PURGED.into(),
                    });
                }
                memories.push(MemoryMerge {
                    memory_id: id.clone(),
                    create: true,
                    base_rev: None,
                    ours_rev: None,
                    theirs_rev: t.record.rev,
                    fields: changed_fields(None, &body),
                    body,
                    label: (label != Privacy::LocalOnly).then_some(label),
                });
            }
            Some(o) => {
                let basis = format!(
                    "{}/{}/{}",
                    base.as_ref().map_or(0, |r| r.record.rev),
                    o.rev,
                    t.record.rev
                );
                let merge = |d: &BTreeMap<String, Decision>| {
                    merge_bodies(base_body, &o.body, theirs_body, d).map_err(StoreError::Invalid)
                };
                // a decision can make the record a conflict as a whole (a result nobody confirmed),
                // which may itself be decided: repeat until nothing new is decided
                let mut decisions = BTreeMap::new();
                let mut body = loop {
                    let (body, open) = merge(&decisions)?;
                    let mut decided = false;
                    for (f, vb, vo, vt, choices) in open {
                        let subject = Subject::Field {
                            memory_id: id.clone(),
                            field: f.clone(),
                        };
                        if x.conflicts.iter().any(|c| c.subject == subject) {
                            continue;
                        }
                        if let Some(d) =
                            x.conflict(subject, basis.clone(), choices, [vb, vo, vt])?
                        {
                            decisions.insert(f, d);
                            decided = true;
                        }
                    }
                    if !decided {
                        break body;
                    }
                };
                if drop_purged(c, ws, &mut body, &o.body.evidence)? {
                    notes.push(Skipped {
                        memory_id: id.clone(),
                        reason: PURGED.into(),
                    });
                }
                if body != o.body {
                    memories.push(MemoryMerge {
                        memory_id: id.clone(),
                        create: false,
                        base_rev: base.as_ref().map(|r| r.record.rev),
                        ours_rev: Some(o.rev),
                        theirs_rev: t.record.rev,
                        fields: changed_fields(Some(&o.body), &body),
                        body,
                        label: (t.label.rank() < current.rank()).then_some(t.label),
                    });
                }
            }
        }
    }

    // what a record is on main after the merge, as far as relations are concerned
    let merged = |id: &str| -> Result<Option<(Status, Validity, RevisionBody)>, StoreError> {
        if let Some(m) = memories.iter().find(|m| m.memory_id == id) {
            let v = match m.create {
                true => Validity::Current,
                false => ours_of(id)?.map_or(Validity::Current, |o| o.validity),
            };
            return Ok(Some((m.body.status, v, m.body.clone())));
        }
        Ok(ours_of(id)?.map(|o| (o.body.status, o.validity, o.body)))
    };
    let mut relations: Vec<RelationMerge> = Vec::new();

    // removals first: a relation the branch took away
    let removed = column(
        c,
        "SELECT relation_id FROM branch_relation_removals WHERE workspace_id = ?1 AND branch_id = ?2 AND removed_seq BETWEEN ?3 AND ?4 ORDER BY relation_id",
        &[&ws, &b.id, &(first as i64), &(at as i64)],
    )?;
    let mut gone: BTreeSet<String> = BTreeSet::new();
    for rid in &removed {
        let Some(rel) = parent.relation(rid)? else {
            continue; // added and removed within the same range: nothing happened
        };
        for id in [&rel.src, &rel.dst] {
            labels.insert(id.clone(), theirs.label(id)?);
        }
        let Some(active) = main_relation(c, ws, rel.kind, &rel.src, &rel.dst)? else {
            continue; // main removed it too, or never had it
        };
        let mut remove = active == *rid;
        if !remove && (redacted(c, ws, &rel.src)? || redacted(c, ws, &rel.dst)?) {
            // a conflict about a redacted record cannot be decided any more: main's relation stays
            for id in [&rel.src, &rel.dst] {
                if redacted(c, ws, id)? {
                    skipped.insert(id.clone(), "redacted".into());
                }
            }
            continue;
        }
        if !remove {
            // main replaced it (a revalidation binds it to a newer revision) while the branch
            // removed it
            let d = x.conflict(
                Subject::Relation {
                    kind: rel.kind,
                    src: rel.src.clone(),
                    dst: rel.dst.clone(),
                    issue: "changed_on_main_removed_on_branch".into(),
                },
                active.clone(),
                vec![Side::Ours, Side::Theirs],
                [json!(rid), json!(active), Value::Null],
            )?;
            remove = d.is_some_and(|d| d.side == Side::Theirs);
        }
        if remove {
            gone.insert(active.clone());
            relations.push(RelationMerge::Remove {
                relation_id: active,
                kind: rel.kind,
                src: rel.src,
                dst: rel.dst,
            });
        }
    }

    // additions, dependencies before the kinds that end validity
    let mut added: Vec<HistRelation> = Vec::new();
    for rid in column(
        c,
        "SELECT id FROM branch_relations WHERE workspace_id = ?1 AND branch_id = ?2 AND created_seq BETWEEN ?3 AND ?4 ORDER BY id",
        &[&ws, &b.id, &(first as i64), &(at as i64)],
    )? {
        if let Some(r) = theirs.relation(&rid)? {
            added.push(HistRelation {
                id: r.id,
                kind: r.kind,
                src: r.src,
                dst: r.dst,
                bound_rev: r.bound_rev,
            });
        }
    }
    added.sort_by_key(|r| (!r.kind.is_dependency(), relation_key(r)));
    let mut new_edges: Vec<(String, String)> = Vec::new();
    for r in &added {
        for id in [&r.src, &r.dst] {
            labels.insert(id.clone(), theirs.label(id)?);
        }
        let mut dropped = false;
        for id in [&r.src, &r.dst] {
            if redacted(c, ws, id)? {
                skipped.insert(id.clone(), "redacted".into());
            }
            dropped |= skipped.contains_key(id.as_str());
        }
        if dropped {
            // the record stays, its lost support does not go unnoticed
            if r.kind.is_dependency() && !skipped.contains_key(&r.src) && merged(&r.src)?.is_some()
            {
                reviews.insert(Review {
                    memory_id: r.src.clone(),
                    reason: "support_not_merged".into(),
                    trigger: r.dst.clone(),
                });
            }
            continue;
        }
        match main_relation(c, ws, r.kind, &r.src, &r.dst)? {
            Some(id) if !gone.contains(&id) => continue, // the same relation on both sides
            Some(_) => {}
            // the parent snapshot had it (the branch took it away and put it back) and main
            // removed it: removed on one side, unchanged on the other
            None if parent
                .relations_of(&r.src)?
                .iter()
                .any(|p| relation_key(p) == relation_key(r)) =>
            {
                continue;
            }
            None => {}
        }
        let (s, d) = (merged(&r.src)?, merged(&r.dst)?);
        let issue = match (&s, &d) {
            (None, _) | (_, None) => Some("endpoint_missing_on_main"),
            (Some((Status::Archived, ..)), _) | (_, Some((Status::Archived, ..))) => {
                Some("endpoint_archived")
            }
            (_, Some((_, v, _))) if r.kind.is_dependency() && *v != Validity::Current => {
                Some("support_not_valid")
            }
            _ if r.kind == RelationKind::Supersedes
                && main_relation(c, ws, r.kind, &r.dst, &r.src)?
                    .is_some_and(|id| !gone.contains(&id)) =>
            {
                Some("superseded_the_other_way")
            }
            _ if r.kind.is_dependency() => {
                let g = crate::versioning::SqlGraph { c, ws };
                let edges = |n: &str| -> Result<Vec<String>, StoreError> {
                    let mut v: Vec<String> = g
                        .supports_of(n)?
                        .into_iter()
                        .filter(|e| !gone.contains(&e.relation_id))
                        .map(|e| e.dependent)
                        .collect();
                    v.extend(
                        new_edges
                            .iter()
                            .filter(|(s, _)| s == n)
                            .map(|(_, d)| d.clone()),
                    );
                    Ok(v)
                };
                closes_cycle(&edges, &r.src, &r.dst, 1000)?.then_some("dependency_cycle")
            }
            _ => None,
        };
        if let Some(issue) = issue {
            let rev =
                |id: &str| -> Result<u64, StoreError> { Ok(ours_of(id)?.map_or(0, |o| o.rev)) };
            // only main's side can be kept: the relation cannot exist there
            x.conflict(
                Subject::Relation {
                    kind: r.kind,
                    src: r.src.clone(),
                    dst: r.dst.clone(),
                    issue: issue.into(),
                },
                format!("{}/{}/{}", rev(&r.src)?, rev(&r.dst)?, r.id),
                vec![Side::Ours],
                [Value::Null, Value::Null, json!(r.kind.as_str())],
            )?;
            continue;
        }
        if r.kind.is_dependency() {
            new_edges.push((r.src.clone(), r.dst.clone()));
            // the dependent was written against a revision of its support that main does not end
            // up with: it is flagged, like any dependent of a changed support
            if let (Some(bound), Some((_, _, now))) = (r.bound_rev, &d)
                && theirs
                    .body_at(&r.dst, bound)?
                    .is_none_or(|was| is_semantic_change(&was, now))
            {
                reviews.insert(Review {
                    memory_id: r.src.clone(),
                    reason: "support_changed".into(),
                    trigger: r.dst.clone(),
                });
            }
        }
        relations.push(RelationMerge::Add {
            kind: r.kind,
            src: r.src.clone(),
            dst: r.dst.clone(),
            bind_revision: r.bound_rev.is_some(),
        });
    }

    Ok(MergePlan {
        branch_id: b.id.clone(),
        pick,
        base_seq: b.base_seq,
        main_head: main_head as u64,
        branch_head: b.head_seq,
        // (a branch without commits has an empty plan, like one whose commits a reader may not see)
        branch_commit_id: match at {
            0 => String::new(),
            n => crate::branch_commit::info(c, ws, &b.id, n)?.commit_id,
        },
        policy_revision: crate::inbox::policy_revision(c, ws)?,
        redactions: crate::inbox::redaction_count(c, ws)?,
        memories,
        relations,
        conflicts: x.conflicts,
        skipped: skipped
            .into_iter()
            .map(|(memory_id, reason)| Skipped { memory_id, reason })
            .chain(notes)
            .collect(),
        reviews: reviews.into_iter().collect(),
        labels,
    })
}

// ------------------------------------------------------------------------------ the inbox

pub(crate) fn record_conflicts(
    c: &Connection,
    cmd: &BranchCommand,
) -> Result<BranchOutcome, StoreError> {
    let BranchCommand::RecordConflicts {
        workspace_id: ws,
        branch_id,
        by,
        pick,
        now_us,
    } = cmd
    else {
        return Err(StoreError::Internal("unexpected command".into()));
    };
    let who = caller(c, ws, by)?;
    let b = visible(c, ws, &who, branch_id)?;
    if !who.grant.write {
        return Err(changed());
    }
    min_rank(c, ws, &who)?;
    open(&b)?;
    for x in plan(c, &b, *pick)?.conflicts {
        let subject =
            serde_json::to_string(&x.subject).map_err(|e| StoreError::Internal(e.to_string()))?;
        // a known conflict keeps its decision while its basis holds, and reopens when a side moved
        let n = c
            .execute(
                "UPDATE merge_conflicts SET basis = ?4, state = 'open', side = NULL, value_json = NULL, decided_by = NULL, decided_at_us = NULL
                 WHERE workspace_id = ?1 AND branch_id = ?2 AND id = ?3 AND basis <> ?4 AND state <> 'redacted'",
                params![ws, b.id, x.id, x.basis],
            )
            .map_err(map_write)?;
        if n == 0 {
            c.execute(
                "INSERT INTO merge_conflicts(workspace_id, branch_id, id, pick_seq, subject_json, basis, state, created_at_us) VALUES (?1,?2,?3,?4,?5,?6,'open',?7) ON CONFLICT DO NOTHING",
                params![ws, b.id, x.id, pick.unwrap_or(0) as i64, subject, x.basis, now_us],
            )
            .map_err(map_write)?;
        }
        for id in &x.involved {
            c.execute(
                "INSERT INTO merge_conflict_memories(workspace_id, branch_id, conflict_id, memory_id) VALUES (?1,?2,?3,?4) ON CONFLICT DO NOTHING",
                params![ws, b.id, x.id, id],
            )
            .map_err(map_write)?;
        }
    }
    Ok(BranchOutcome::Done)
}

pub(crate) fn decide(c: &Connection, cmd: &BranchCommand) -> Result<BranchOutcome, StoreError> {
    let BranchCommand::Decide {
        workspace_id: ws,
        branch_id,
        by,
        pick,
        conflict_id,
        basis,
        decision,
        now_us,
    } = cmd
    else {
        return Err(StoreError::Internal("unexpected command".into()));
    };
    let who = caller(c, ws, by)?;
    let b = visible(c, ws, &who, branch_id)?;
    if !who.grant.write {
        return Err(changed());
    }
    let rank = min_rank(c, ws, &who)?;
    open(&b)?;
    let p = plan(c, &b, *pick)?;
    let x = p
        .conflicts
        .iter()
        .find(|x| x.id == *conflict_id)
        .filter(|x| {
            x.involved
                .iter()
                .all(|id| p.labels.get(id).is_some_and(|l| l.rank() >= rank))
        })
        .ok_or(StoreError::NotFound)?;
    if x.basis != *basis {
        return Err(blocked(
            "STALE_CONFLICT",
            "one side changed since this conflict was shown: look at it again",
            vec![],
        ));
    }
    if !x.choices.contains(&decision.side)
        || (decision.side == Side::Value) != decision.value.is_some()
    {
        return Err(StoreError::Invalid(
            "that decision is not possible for this conflict".into(),
        ));
    }
    if x.state == ConflictState::Resolved && !who.maintainer {
        return Err(changed());
    }
    let value = decision
        .value
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| StoreError::Internal(e.to_string()))?;
    let n = c
        .execute(
            "UPDATE merge_conflicts SET state = ?4, side = ?5, value_json = ?6, decided_by = ?7, decided_at_us = ?8
             WHERE workspace_id = ?1 AND branch_id = ?2 AND id = ?3 AND basis = ?9",
            params![
                ws,
                b.id,
                x.id,
                if who.maintainer { "resolved" } else { "proposed" },
                decision.side.as_str(),
                value,
                who.id,
                now_us,
                basis
            ],
        )
        .map_err(map_write)?;
    if n == 1 {
        Ok(BranchOutcome::Done)
    } else {
        // not recorded in the inbox (or recorded on another basis): prepare the merge first
        Err(blocked(
            "STALE_CONFLICT",
            "the conflict is not in the inbox as shown: prepare the merge again",
            vec![],
        ))
    }
}

// ------------------------------------------------------------------------------- applying

fn stale_preview() -> StoreError {
    blocked(
        "STALE_PREVIEW",
        "main, the branch, the policy, a redaction or a decision changed since the preview: preview again",
        vec![],
    )
}

pub(crate) fn apply(
    c: &Connection,
    cmd: &BranchCommand,
    cfg: SearchConfig,
    faults: &Faults,
) -> Result<BranchOutcome, StoreError> {
    let BranchCommand::Merge {
        workspace_id: ws,
        branch_id,
        by,
        pick,
        token,
        idempotency_key,
        request_digest,
        message,
        limits,
        replay_only,
        now_us,
    } = cmd
    else {
        return Err(StoreError::Internal("unexpected command".into()));
    };
    let who = caller(c, ws, by)?;
    let b = visible(c, ws, &who, branch_id)?;
    if !who.maintainer || !who.grant.write {
        return Err(changed());
    }
    if let Some((seq, _)) = replay(
        c,
        ws,
        &who.id,
        &b.id,
        idempotency_key.as_deref(),
        request_digest,
    )? {
        return Ok(BranchOutcome::Merged {
            parents: crate::branch::merge_parents(c, ws, seq)?.ok_or(StoreError::NotFound)?,
            commit: None,
            replayed: true,
        });
    }
    open(&b)?;
    if *replay_only {
        return Err(stale_preview());
    }
    // recomputed HERE: both heads, the policy, the redactions, every change and every decision
    let p = plan(c, &b, *pick)?;
    if p.token() != *token {
        return Err(stale_preview());
    }
    if p.unresolved() > 0 {
        return Err(blocked(
            "MERGE_CONFLICTS",
            "the merge has unresolved conflicts: nothing was applied",
            p.conflicts
                .iter()
                .filter(|x| x.state != ConflictState::Resolved)
                .map(|x| x.id.clone())
                .collect(),
        ));
    }
    if p.is_empty() {
        return Err(blocked(
            "NOTHING_TO_MERGE",
            "main already has everything this merge would bring",
            vec![],
        ));
    }
    let at = pick.unwrap_or(b.head_seq);
    let ops = ops(c, ws, &p)?;
    let req = CommitRequest {
        workspace_id: ws.clone(),
        principal_id: who.id.clone(),
        idempotency_key: None,
        request_digest: request_digest.clone(),
        message: message.clone(),
        now_us: *now_us,
        ops,
        expect_impact: None,
        limits: *limits,
        initial_label: None,
        operation: None,
    };
    let labels: Vec<(String, Privacy)> = p
        .memories
        .iter()
        .filter_map(|m| m.label.map(|l| (m.memory_id.clone(), l)))
        .collect();
    let parents = |main_seq: i64| -> Result<(), StoreError> {
        c.execute(
            "INSERT INTO merge_parents(workspace_id, main_seq, kind, main_parent_seq, branch_id, branch_seq, branch_commit_id, base_seq, applied_by, applied_at_us) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                ws,
                main_seq,
                if pick.is_some() { "cherry_pick" } else { "merge" },
                main_seq - 1,
                b.id,
                at as i64,
                p.branch_commit_id,
                b.base_seq as i64,
                who.id,
                now_us
            ],
        )
        .map(drop)
        .map_err(map_write)
    };
    let extra = MergeExtra {
        parents: &parents,
        labels: &labels,
        reviews: &p.reviews,
    };
    let WriteOutcome::Commit { outcome, .. } =
        exec_commit_with(c, &req, cfg, faults, Some(&extra))?
    else {
        return Err(StoreError::Internal("unexpected outcome".into()));
    };
    faults.hit(Fault::BeforeMergeFinish)?;
    let seq = outcome.commit.seq;
    c.execute(
        "UPDATE merge_conflicts SET state = 'applied' WHERE workspace_id = ?1 AND branch_id = ?2 AND pick_seq = ?3 AND state = 'resolved'",
        params![ws, b.id, pick.unwrap_or(0) as i64],
    )
    .map_err(map_write)?;
    if pick.is_none() {
        c.execute(
            "UPDATE branches SET state = 'merged', merged_at_us = ?3 WHERE workspace_id = ?1 AND id = ?2",
            params![ws, b.id, now_us],
        )
        .map_err(map_write)?;
    }
    remember(
        c,
        ws,
        &who.id,
        &b.id,
        idempotency_key.as_deref(),
        request_digest,
        seq,
        None,
        *now_us,
        true,
    )?;
    Ok(BranchOutcome::Merged {
        parents: crate::branch::merge_parents(c, ws, seq)?.ok_or(StoreError::NotFound)?,
        commit: Some(outcome),
        replayed: false,
    })
}

/// The plan as operations of main's own commit engine.
fn ops(c: &Connection, ws: &str, p: &MergePlan) -> Result<Vec<CommitOp>, StoreError> {
    let mut ops = Vec::new();
    let mut revs: BTreeMap<String, u64> = BTreeMap::new();
    for m in &p.memories {
        let rev = m.ours_rev.map_or(1, |r| r + 1);
        revs.insert(m.memory_id.clone(), rev);
        let known = match m.ours_rev {
            Some(_) => crate::read::get_memory(c, ws, &m.memory_id)?
                .map(|o| o.body.evidence)
                .unwrap_or_default(),
            None => Vec::new(),
        };
        ops.push(CommitOp::Memory(match m.ours_rev {
            None => MemoryChange::Create {
                memory_id: m.memory_id.clone(),
                body: m.body.clone(),
            },
            Some(expected_rev) => MemoryChange::Update {
                memory_id: m.memory_id.clone(),
                expected_rev,
                op: if m.body.status == Status::Archived {
                    ChangeOp::Archive
                } else {
                    ChangeOp::Update
                },
                body: m.body.clone(),
            },
        }));
        // references only: a merge approves and verifies nothing
        for e in m.body.evidence.iter().filter(|e| !known.contains(e)) {
            ops.push(CommitOp::AddEvidence(NewEvidence {
                id: new_id("ev"),
                memory_id: m.memory_id.clone(),
                memory_rev: rev,
                kind: EvidenceKind::parse_alias(&e.kind).unwrap_or(EvidenceKind::AgentAssertion),
                reference: e.reference.clone(),
                digest_sha256: None,
                note: e.note.clone(),
                source_kind: m.body.source_kind,
                state: EvidenceState::Asserted,
                state_by: None,
            }));
        }
    }
    let rev = |id: &String| -> Result<u64, StoreError> {
        match revs.get(id) {
            Some(r) => Ok(*r),
            None => crate::read::get_memory(c, ws, id)?
                .map(|o| o.rev)
                .ok_or(StoreError::NotFound),
        }
    };
    for r in &p.relations {
        ops.push(match r {
            RelationMerge::Remove { relation_id, .. } => CommitOp::RemoveRelation {
                relation_id: relation_id.clone(),
            },
            RelationMerge::Add {
                kind,
                src,
                dst,
                bind_revision,
            } => CommitOp::AddRelation(NewRelation {
                id: new_id("rel"),
                kind: *kind,
                src_rev: rev(src)?,
                dst_rev: rev(dst)?,
                src: src.clone(),
                dst: dst.clone(),
                bind_revision: *bind_revision,
            }),
        });
    }
    Ok(ops)
}
