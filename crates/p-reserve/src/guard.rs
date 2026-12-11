//! This crate's hang guard, for tests only: the one ceiling on a wait for what must come. It only turns a wait that
//! never ends into a failure that names what was waited for; no test passes or fails differently for its length.
#![allow(dead_code)]

use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const HANG_GUARD: Duration = Duration::from_secs(120);

/// Looks until `ready` gives something: for what another program does and no event of which reaches the test.
#[track_caller]
pub fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(started.elapsed() < HANG_GUARD, "never came, in {HANG_GUARD:?}: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What `work` gives, a call that blocks until the other side has done its part.
#[track_caller]
pub fn within<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, gave) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    gave.recv_timeout(HANG_GUARD).unwrap_or_else(|e| panic!("never came, in {HANG_GUARD:?}: {what} ({e})"))
}
