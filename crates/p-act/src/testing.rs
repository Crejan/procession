//! The hang guard of this crate's tests, for those in `src` and those in `tests` alike (and for the scripted broker,
//! which other crates' tests use). Not part of the API.
//!
//! A test waits for an event: a message, a line, a state a writer made visible in one step. The guard is no timeout of
//! the test's: its one effect is to turn a wait that never ends into a failure that names what was waited for, and no
//! test passes or fails differently for its length. Where time is what a test is about, the test moves a clock.

#![allow(dead_code, reason = "each test binary uses some of it")]

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// The one length of this crate's guard.
pub const HANG_GUARD: Duration = Duration::from_secs(120);

/// Waits until `ready` has something, and gives it; `what` names it in the failure.
///
/// # Panics
///
/// If nothing came within [`HANG_GUARD`].
#[track_caller]
pub fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let begun = Instant::now();
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(begun.elapsed() < HANG_GUARD, "never came, in {HANG_GUARD:?}: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// [`until`] for a condition.
///
/// # Panics
///
/// As [`until`].
#[track_caller]
pub fn holds(what: &str, mut condition: impl FnMut() -> bool) {
    until(what, || condition().then_some(()));
}

/// The next of `receiver`.
///
/// # Panics
///
/// If none came within [`HANG_GUARD`], or the sender is gone.
#[track_caller]
pub fn recv<T>(what: &str, receiver: &Receiver<T>) -> T {
    match receiver.recv_timeout(HANG_GUARD) {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error}"),
    }
}
