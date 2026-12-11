//! The hang guard of this crate's tests, for those in `src` and those in `tests` alike (`tests/common` takes this file
//! by its path).
//!
//! A test waits for an event: a message, a line, a state a writer made visible in one step. The guard is no timeout of
//! the test's: its one effect is to turn a wait that never ends into a failure that names what was waited for, and no
//! test passes or fails differently for its length. Where time is what a test is about, the test moves a clock.

#![allow(dead_code, reason = "each test binary uses some of it")]

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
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

/// What the thread `handle` returns; its panic is passed on.
///
/// # Panics
///
/// If it does not end within [`HANG_GUARD`], or it panicked.
#[track_caller]
pub fn join<T>(what: &str, handle: JoinHandle<T>) -> T {
    holds(what, || handle.is_finished());
    handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// The first of `receiver` that `wanted` takes; what came before it goes to `passed`.
///
/// # Errors
///
/// The sender is gone ([`RecvTimeoutError::Disconnected`]), or nothing wanted came within [`HANG_GUARD`].
pub fn recv_where<T>(
    receiver: &Receiver<T>,
    passed: &mut Vec<T>,
    wanted: impl Fn(&T) -> bool,
) -> Result<T, RecvTimeoutError> {
    let begun = Instant::now();
    loop {
        let got = receiver.recv_timeout(HANG_GUARD.saturating_sub(begun.elapsed()))?;
        if wanted(&got) {
            return Ok(got);
        }
        passed.push(got);
        if begun.elapsed() >= HANG_GUARD {
            return Err(RecvTimeoutError::Timeout);
        }
    }
}

/// What `future` comes to.
///
/// # Panics
///
/// If it does not come within [`HANG_GUARD`].
pub async fn within<F: std::future::Future>(what: &str, future: F) -> F::Output {
    match tokio::time::timeout(HANG_GUARD, future).await {
        Ok(value) => value,
        Err(_) => panic!("never came, in {HANG_GUARD:?}: {what}"),
    }
}
