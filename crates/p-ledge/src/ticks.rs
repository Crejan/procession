//! The monotonic time pledge measures its own limits by: how long a dialog or a presence check may wait, how long a
//! line may take, how long a connection may be silent. What a certificate or a request says in dates is read on the
//! other clock, [`crate::shared::Shared::now`].
//!
//! A release has one such clock, the system's. Another is made in a test build only: nothing a program that runs reads
//! (no variable, file or build feature) can set it.

use std::sync::Arc;
use std::time::Instant;

/// A monotonic clock. [`Default`] is the system's.
#[derive(Clone)]
pub struct Ticks(Arc<dyn Fn() -> Instant + Send + Sync>);

impl Default for Ticks {
    fn default() -> Self {
        Self(Arc::new(Instant::now))
    }
}

impl std::fmt::Debug for Ticks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ticks")
    }
}

impl Ticks {
    /// The time now.
    #[must_use]
    pub fn now(&self) -> Instant {
        (self.0)()
    }

    /// How long ago `then`, a time of this clock, was.
    #[must_use]
    pub fn since(&self, then: Instant) -> std::time::Duration {
        self.now().saturating_duration_since(then)
    }
}

/// A test's own clock: it stands until the test moves it.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Hand(Arc<std::sync::Mutex<HandState>>);

#[cfg(test)]
struct HandState {
    now: Instant,
    looks: std::collections::HashMap<std::thread::ThreadId, usize>,
}

#[cfg(test)]
impl Hand {
    pub(crate) fn new() -> Self {
        let state = HandState { now: Instant::now(), looks: std::collections::HashMap::new() };
        Self(Arc::new(std::sync::Mutex::new(state)))
    }

    /// `seconds` on this clock. A test writes the lengths of its own clock so: they are no time that passes.
    pub(crate) fn secs(seconds: u64) -> std::time::Duration {
        std::time::Duration::new(seconds, 0)
    }

    /// The clock this hand moves.
    pub(crate) fn ticks(&self) -> Ticks {
        let state = Arc::clone(&self.0);
        Ticks(Arc::new(move || {
            let mut state = state.lock().expect("clock");
            *state.looks.entry(std::thread::current().id()).or_default() += 1;
            state.now
        }))
    }

    pub(crate) fn advance(&self, by: std::time::Duration) {
        self.0.lock().expect("clock").now += by;
    }

    /// How often `thread` has read the clock: the event that says it has set its limit (one read) or looked at it again.
    pub(crate) fn looks(&self, thread: std::thread::ThreadId) -> usize {
        self.0.lock().expect("clock").looks.get(&thread).copied().unwrap_or_default()
    }

    /// Waits until whatever waits on this clock has looked at it again, more than once: it has set its limit and has
    /// had its chance with the time as it stands.
    #[track_caller]
    pub(crate) fn looked_again(&self) {
        let seen = self.all_looks();
        crate::testing::guard::holds("a look at the test's clock", || self.all_looks() >= seen + 3);
    }

    /// How often any thread has read the clock.
    pub(crate) fn all_looks(&self) -> usize {
        self.0.lock().expect("clock").looks.values().sum()
    }
}
