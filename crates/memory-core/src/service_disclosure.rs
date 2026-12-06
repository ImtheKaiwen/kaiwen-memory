//! The single disclosure gate (ADR-0027). Every operation that returns or acts on stored records
//! asks it first.
//!
//! * A USER principal is local human administration: everything its grants allow.
//! * An AGENT principal sees only what the destination the workspace owner BOUND it to may
//!   receive. `local` sees everything, a provider sees what its label level permits, no binding or
//!   an unknown provider sees nothing (`SHARING_POLICY_UNKNOWN`).
//!
//! The decision uses authenticated identity and server-side policy only, never caller input.
//! Withheld records behave like records that do not exist.

use super::*;
use crate::context::Destination;
use crate::event::SharingPolicy;

#[derive(Clone, Debug)]
pub(crate) enum Visibility {
    All,
    Limited {
        destination: Destination,
        policy: Box<SharingPolicy>,
    },
}

impl Visibility {
    pub(crate) fn unrestricted(&self) -> bool {
        matches!(self, Visibility::All)
    }

    pub(crate) fn min_rank(&self) -> u8 {
        match self {
            Visibility::All => 0,
            Visibility::Limited { destination, .. } => destination.min_rank(),
        }
    }

    /// Policy revision the decision was taken from; `None` if no policy is involved.
    pub(crate) fn revision(&self) -> Option<u64> {
        match self {
            Visibility::All => None,
            Visibility::Limited { policy, .. } => Some(policy.revision),
        }
    }

    pub(crate) fn sees(&self, memory_id: &str) -> bool {
        match self {
            Visibility::All => true,
            Visibility::Limited {
                destination,
                policy,
            } => destination.permits(policy.label(memory_id)),
        }
    }

    pub(crate) fn require(&self, memory_id: &str) -> Result<(), E> {
        if self.sees(memory_id) {
            Ok(())
        } else {
            Err(E::NotFound)
        }
    }

    /// Remove every reference to a withheld record from a record the caller may see.
    pub(crate) fn record(&self, mut r: MemoryRecord) -> MemoryRecord {
        if !self.unrestricted() {
            r.marks
                .retain(|m| m.trigger_memory_id.as_deref().is_none_or(|t| self.sees(t)));
            for m in &mut r.marks {
                if !m.path.iter().all(|p| self.sees(p)) {
                    m.path.clear();
                    m.relation_id = None;
                }
            }
        }
        r
    }

    pub(crate) fn changes(&self, mut v: Vec<ValidityChange>) -> Vec<ValidityChange> {
        v.retain(|c| self.sees(&c.memory_id));
        for c in &mut v {
            if !c.path.iter().all(|p| self.sees(p)) {
                c.path.clear();
                c.mark_id = None;
            }
        }
        v
    }

    /// Structured refusals may name or count other records.
    pub(crate) fn error(&self, e: E) -> E {
        match e {
            E::Blocked { code, message, .. } if !self.unrestricted() => E::Blocked {
                code,
                message,
                items: Vec::new(),
            },
            other => other,
        }
    }

    pub(crate) fn written(&self, mut w: Written<MemoryRecord>) -> Result<Written<MemoryRecord>, E> {
        // an idempotent replay returns the CURRENT record, which may no longer be disclosable
        if w.replayed {
            self.require(&w.value.id)?;
        }
        w.value = self.record(w.value);
        w.validity = self.changes(w.validity);
        Ok(w)
    }
}

impl<S: Store> MemoryService<S> {
    /// Access check plus the disclosure decision. Call before touching any record.
    pub(crate) fn visibility(&self, p: &Principal, ws: &str) -> Result<Visibility, E> {
        self.access(p, ws, Need::Read)?;
        if p.kind == PrincipalKind::User {
            return Ok(Visibility::All);
        }
        let policy = self.store.sharing_policy(ws).map_err(map)?;
        match m3::destination(p, &policy, None)? {
            Destination::Local => Ok(Visibility::All),
            destination => Ok(Visibility::Limited {
                destination,
                policy: Box::new(policy),
            }),
        }
    }

    /// A commit is disclosed only if EVERY record it touches or mentions is.
    pub(crate) fn commit_visible(&self, v: &Visibility, c: &CommitSummary) -> Result<bool, E> {
        if v.unrestricted() {
            return Ok(true);
        }
        let ws = c.commit.workspace_id.as_str();
        let mut ids: Vec<String> = c.changes.iter().map(|x| x.memory_id.clone()).collect();
        for ev in &c.events {
            ids.extend(ev.memory_id.clone());
            if ev.kind.starts_with("relation") {
                match self.store.get_relation(ws, &ev.ref_id).map_err(map)? {
                    Some(r) => ids.extend([r.src, r.dst]),
                    None => return Ok(false),
                }
            }
        }
        let mentioned = format!(
            "{} {}",
            c.commit.message,
            serde_json::json!(c.events.iter().map(|e| &e.detail).collect::<Vec<_>>())
        );
        ids.extend(mentioned_memory_ids(&mentioned));
        Ok(ids.iter().all(|id| v.sees(id)))
    }
}

fn mentioned_memory_ids(text: &str) -> Vec<String> {
    text.match_indices("mem_")
        .filter_map(|(i, _)| text.get(i..i + 36))
        .filter(|s| s[4..].bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_string)
        .collect()
}
