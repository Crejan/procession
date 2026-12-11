//! The hang guard of this crate's tests, for those in `src` and those in `tests` alike.
//!
//! A test waits for an event: a message, a line, a state a writer made visible in one step. The guard is no timeout of
//! the test's: its one effect is to turn a wait that never ends into a failure that names what was waited for, and no
//! test passes or fails differently for its length. Where time is what a test is about, the test moves a clock
//! (`crate::ticks`, the rig's clock) and waits here for what the program does then.

#![allow(dead_code, reason = "each test binary uses some of it")]

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The one length of this crate's guard.
pub const HANG_GUARD: Duration = Duration::from_secs(120);

/// What `ready` has, once it has something; `None` when the guard's time has passed, for a caller that fails and says
/// what else it knows. A wait that ends so is a failure, never a result of the test.
pub fn poll<T>(mut ready: impl FnMut() -> Option<T>) -> Option<T> {
    let begun = Instant::now();
    loop {
        if let Some(found) = ready() {
            return Some(found);
        }
        if begun.elapsed() >= HANG_GUARD {
            return None;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits until `ready` has something, and gives it; `what` names it in the failure.
///
/// # Panics
///
/// If nothing came within [`HANG_GUARD`].
#[track_caller]
pub fn until<T>(what: &str, ready: impl FnMut() -> Option<T>) -> T {
    match poll(ready) {
        Some(found) => found,
        None => panic!("never came, in {HANG_GUARD:?}: {what}"),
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

/// The first of `receiver` that is `wanted`; those before it are taken and dropped.
///
/// # Errors
///
/// When the guard's time has passed or the sender is gone: the caller fails, and says what else it knows.
pub fn first<T>(receiver: &Receiver<T>, mut wanted: impl FnMut(&T) -> bool) -> Result<T, RecvTimeoutError> {
    let begun = Instant::now();
    loop {
        let value = receiver.recv_timeout(HANG_GUARD.saturating_sub(begun.elapsed()))?;
        if wanted(&value) {
            return Ok(value);
        }
    }
}

/// All of `receiver` until its senders are gone, or what had come when the guard's time passed: for what a failing test
/// prints.
pub fn rest<T>(receiver: &Receiver<T>) -> Vec<T> {
    let begun = Instant::now();
    std::iter::from_fn(|| receiver.recv_timeout(HANG_GUARD.saturating_sub(begun.elapsed())).ok()).collect()
}

/// What `work` gives, run on a thread of its own, so that a call that never returns fails the test instead of holding
/// it.
///
/// # Panics
///
/// If `work` does not end within [`HANG_GUARD`], or panics.
#[track_caller]
pub fn ran<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    recv(what, &result)
}
