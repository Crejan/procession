//! The hang guard of this crate's tests, and the two ways to wait under it.
#![allow(dead_code)]

use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The one ceiling on a wait for what must come. It only turns a wait that never ends into a failure that names what
/// was waited for; no verdict depends on its size.
pub const HANG_GUARD: Duration = Duration::from_secs(120);

/// What `wait` gives, which blocks until it has come.
#[track_caller]
pub fn awaited<T: Send + 'static>(what: &str, wait: impl FnOnce() -> T + Send + 'static) -> T {
    let (tell, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(wait());
    });
    heard.recv_timeout(HANG_GUARD).unwrap_or_else(|_| panic!("never came, in {HANG_GUARD:?}: {what}"))
}

/// Looks until `ready` gives something, where no event reaches the test.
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
