//! Phase timing for the lexical and context-compilation profile (A1). Compiled only with the
//! `profile` feature; a default build contains none of it and the reference code is unchanged.
//! Phases are thread-local (a search runs on the caller's thread); write jobs are timed globally.

#[cfg(feature = "profile")]
mod imp {
    use std::cell::RefCell;
    use std::time::Instant;

    #[derive(Clone, Debug, Default)]
    pub struct Phase {
        pub nanos: u64,
        pub calls: u64,
        /// a free counter (rows seen, rows kept, ...), summed
        pub count: u64,
    }

    thread_local! {
        static P: RefCell<Vec<(&'static str, Phase)>> = const { RefCell::new(Vec::new()) };
    }

    /// (queue wait, execution) in nanoseconds of every foreground write job. Process-wide,
    /// because the writer is its own thread.
    static WRITES: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());

    pub fn write_job(wait_ns: u64, exec_ns: u64) {
        WRITES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((wait_ns, exec_ns));
    }

    pub fn take_write_jobs() -> Vec<(u64, u64)> {
        std::mem::take(&mut *WRITES.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub struct Span(&'static str, Instant);

    pub fn begin(name: &'static str) -> Span {
        Span(name, Instant::now())
    }

    fn with(name: &'static str, f: impl FnOnce(&mut Phase)) {
        P.with(|p| {
            let mut p = p.borrow_mut();
            if let Some((_, ph)) = p.iter_mut().find(|(n, _)| *n == name) {
                f(ph);
            } else {
                let mut ph = Phase::default();
                f(&mut ph);
                p.push((name, ph));
            }
        });
    }

    impl Drop for Span {
        fn drop(&mut self) {
            let ns = self.1.elapsed().as_nanos() as u64;
            with(self.0, |ph| {
                ph.nanos += ns;
                ph.calls += 1;
            });
        }
    }

    pub fn add(name: &'static str, v: u64) {
        with(name, |ph| ph.count += v);
    }

    pub fn reset() {
        P.with(|p| p.borrow_mut().clear());
    }

    pub fn take() -> Vec<(&'static str, Phase)> {
        P.with(|p| std::mem::take(&mut *p.borrow_mut()))
    }
}

#[cfg(feature = "profile")]
pub use imp::*;

/// What `span!` yields without the feature: nothing to time, but a value that is dropped.
#[cfg(not(feature = "profile"))]
pub struct Off;

#[cfg(not(feature = "profile"))]
impl Drop for Off {
    fn drop(&mut self) {}
}

/// Start timing a phase; the value stops it when dropped or passed to `end!` (no-op without the
/// feature).
macro_rules! span {
    ($n:expr) => {{
        #[cfg(feature = "profile")]
        {
            $crate::prof::begin($n)
        }
        #[cfg(not(feature = "profile"))]
        {
            let _ = $n;
            $crate::prof::Off
        }
    }};
}

/// Stop a phase started with `span!` now.
macro_rules! end {
    ($g:expr) => {
        drop($g);
    };
}

/// Add to a phase's free counter (no-op without the feature).
macro_rules! count {
    ($n:expr, $v:expr) => {
        #[cfg(feature = "profile")]
        $crate::prof::add($n, ($v) as u64);
        #[cfg(not(feature = "profile"))]
        let _ = ($n, &($v));
    };
}

pub(crate) use {count, end, span};
