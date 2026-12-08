//! Diagnostics of `StoreError::Timeout`, which has three unrelated origins that look the same to a
//! caller. Records what was happening when one occurred; changes no behaviour. Nothing here holds
//! record content.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Where a `Timeout` came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeoutOrigin {
    /// The acknowledgement did not arrive in time. The write was admitted: **outcome unknown**.
    AckWait,
    /// SQLite stayed busy or locked for `busy_timeout`. Nothing of that group was committed.
    SqliteBusy,
    /// No read connection became free. Nothing was started by that step.
    ReaderLease,
}

/// What the writer thread is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WriterPhase {
    #[default]
    Idle,
    /// Waiting for the SQLite write lock.
    Begin,
    Execute,
    /// COMMIT: includes the WAL flush and any automatic checkpoint.
    Commit,
    /// Committed, before the replies are sent.
    AfterCommit,
}

#[derive(Clone, Debug)]
pub struct TimeoutReport {
    pub origin: TimeoutOrigin,
    /// Time actually spent waiting (more than the limit means the waiting thread ran late).
    pub waited: Duration,
    /// `AckWait`: how long after submission the writer took the job; `None` if still queued.
    pub taken_after: Option<Duration>,
    pub writer_phase: WriterPhase,
    pub phase_for: Duration,
    /// The writer was running a derived-data (background) transaction.
    pub writer_background: bool,
    /// `AckWait`: the reply was already there when the wait gave up (a late waiter).
    pub reply_was_ready: bool,
}

#[derive(Default)]
struct State {
    phase: WriterPhase,
    since: Option<Instant>,
    background: bool,
    last: Option<TimeoutReport>,
}

#[derive(Default)]
pub(crate) struct Probe(Mutex<State>);

impl Probe {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn enter(&self, phase: WriterPhase) {
        let mut s = self.state();
        s.phase = phase;
        s.since = Some(Instant::now());
    }

    pub(crate) fn lane(&self, background: bool) {
        self.state().background = background;
    }

    pub(crate) fn record(
        &self,
        origin: TimeoutOrigin,
        waited: Duration,
        taken_after: Option<Duration>,
        reply_was_ready: bool,
    ) {
        let mut s = self.state();
        s.last = Some(TimeoutReport {
            origin,
            waited,
            taken_after,
            writer_phase: s.phase,
            phase_for: s.since.map_or(Duration::ZERO, |t| t.elapsed()),
            writer_background: s.background,
            reply_was_ready,
        });
    }

    pub(crate) fn last(&self) -> Option<TimeoutReport> {
        self.state().last.clone()
    }
}
