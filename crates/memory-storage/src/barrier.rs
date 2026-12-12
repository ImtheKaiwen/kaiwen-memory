//! The read barrier of a prepared redaction (ADR-0052 Part C, WP-03 corrections).
//!
//! A `prepared` ledger record is an irreversible obligation, but SQLite knows nothing about it
//! until the redaction's transaction commits. Between the two, every read of the covered content
//! would still find it. What an obligation covers cannot be told apart exactly at read time (the
//! commit messages, tags, receipts, operations and derived data it reaches are decided by the
//! plan inside the writer), so the WHOLE workspace is withheld: no content read of it answers
//! until the obligation is applied. Nothing here discards, finalizes or applies an obligation.
//!
//! The barrier goes up BEFORE the writer starts a transaction that may record an obligation and
//! comes down only after the ledger AND the database were read again and agree that nothing is
//! owed. When the ledger cannot be read or verified, the workspace stays withheld.

use memory_core::StoreError;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(crate) const CODE: &str = "REDACTION_PENDING";

pub(crate) fn withheld() -> StoreError {
    StoreError::Blocked {
        code: CODE,
        message: "a confirmed redaction in this workspace is recorded but not finished, so the \
                  workspace's content is withheld: the owner repeats the same confirmation, or \
                  the service is restarted, to complete it"
            .into(),
        items: Vec::new(),
    }
}

#[derive(Default)]
struct State {
    /// Bumped each time a redaction of the workspace may become durable.
    epochs: HashMap<String, u64>,
    /// Workspaces whose redaction is being executed by the writer right now.
    running: BTreeSet<String>,
    /// Workspaces that owe an obligation, or for which that cannot be ruled out.
    owed: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct Barrier {
    state: Mutex<State>,
    settled: Condvar,
}

impl Barrier {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The writer is about to run confirmed redactions of these workspaces.
    pub(crate) fn raise(&self, workspaces: &BTreeSet<String>) {
        let mut s = self.lock();
        for ws in workspaces {
            *s.epochs.entry(ws.clone()).or_default() += 1;
            s.running.insert(ws.clone());
        }
    }

    /// The writer's group is over. `owed` is what the ledger holds and the database does not
    /// have, read after the group; `Err` (the ledger cannot be trusted) keeps everything that was
    /// owed and adds `unproven`, the workspaces whose redaction did not commit.
    pub(crate) fn settle(
        &self,
        owed: Result<BTreeSet<String>, StoreError>,
        unproven: BTreeSet<String>,
    ) {
        let mut s = self.lock();
        match owed {
            Ok(o) => s.owed = o,
            Err(_) => s.owed.extend(unproven),
        }
        s.running.clear();
        drop(s);
        self.settled.notify_all();
    }

    pub(crate) fn owed(&self) -> BTreeSet<String> {
        self.lock().owed.clone()
    }

    /// Admission of a content read: refused while an obligation is owed. A redaction that is
    /// running normally is waited for (`wait`), so ordinary redactions do not fail readers.
    fn admit(&self, ws: &str, wait: Duration) -> Result<u64, StoreError> {
        let until = Instant::now() + wait;
        let mut s = self.lock();
        loop {
            if s.owed.contains(ws) {
                return Err(withheld());
            }
            if !s.running.contains(ws) {
                return Ok(s.epochs.get(ws).copied().unwrap_or(0));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(withheld());
            }
            s = self
                .settled
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn unchanged(&self, ws: &str, epoch: u64) -> bool {
        let s = self.lock();
        !s.owed.contains(ws) && s.epochs.get(ws).copied().unwrap_or(0) == epoch
    }

    /// Run a content read of `ws`. Its result is handed out only if no redaction of the workspace
    /// could have become durable between its start and its end; otherwise it is read again.
    pub(crate) fn read<T>(
        &self,
        ws: &str,
        wait: Duration,
        mut f: impl FnMut() -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        for _ in 0..3 {
            let epoch = self.admit(ws, wait)?;
            let out = f();
            if self.unchanged(ws, epoch) {
                return out;
            }
        }
        Err(withheld())
    }

    /// The same for a read whose consumer keeps what it was shown: never run twice.
    pub(crate) fn read_once<T>(
        &self,
        ws: &str,
        wait: Duration,
        f: impl FnOnce() -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let epoch = self.admit(ws, wait)?;
        let out = f();
        if self.unchanged(ws, epoch) {
            out
        } else {
            Err(withheld())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_millis(20);

    fn ws() -> BTreeSet<String> {
        BTreeSet::from(["w".to_string()])
    }

    #[test]
    fn a_read_that_overlaps_a_redaction_is_taken_again() {
        let b = Barrier::default();
        let mut calls = 0;
        let got = b.read("w", WAIT, || {
            calls += 1;
            if calls == 1 {
                // the whole redaction happens while this read is running
                b.raise(&ws());
                b.settle(Ok(BTreeSet::new()), BTreeSet::new());
                return Ok("old text");
            }
            Ok("redacted")
        });
        assert_eq!((got.unwrap(), calls), ("redacted", 2));
        // a consumer that keeps what it saw is refused instead
        let once = b.read_once("w", WAIT, || {
            b.raise(&ws());
            b.settle(Ok(BTreeSet::new()), BTreeSet::new());
            Ok("old text")
        });
        assert!(once.is_err());
    }

    #[test]
    fn a_read_that_ends_after_the_obligation_became_durable_is_refused() {
        let b = Barrier::default();
        let got = b.read("w", WAIT, || {
            b.raise(&ws());
            b.settle(Ok(ws()), BTreeSet::new());
            Ok("old text")
        });
        assert!(got.is_err());
        assert!(b.read("other", WAIT, || Ok(())).is_ok());
        // only what the ledger and the database say lifts it
        b.settle(Err(StoreError::Timeout), BTreeSet::new());
        assert!(b.read("w", WAIT, || Ok(())).is_err());
        b.settle(Ok(BTreeSet::new()), BTreeSet::new());
        assert!(b.read("w", WAIT, || Ok(())).is_ok());
    }

    #[test]
    fn a_writer_that_never_reports_back_leaves_the_workspace_withheld() {
        let b = Barrier::default();
        b.raise(&ws());
        assert!(b.read("w", WAIT, || Ok(())).is_err());
    }
}
