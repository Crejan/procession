//! One call per identity at a time: an exclusive `flock` on
//! `<dir>/<identity>.lock`, held until the call is done.

use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// What the dispatcher reads the time from: the clock a call's deadline is judged by, and the one a wait for the
/// lock is measured and slept by. The machine's ([`System`]) in every build; only a unit test of this crate has
/// another to put in its place.
pub(crate) trait Time: Send + Sync {
    /// Seconds since the epoch.
    fn unix(&self) -> i64;
    /// A reading that only goes forward, from some fixed instant.
    fn monotonic(&self) -> Duration;
    /// Lets `how_long` pass.
    fn pause(&self, how_long: Duration);
}

/// The machine's time.
pub(crate) struct System;

impl Time for System {
    fn unix(&self) -> i64 {
        p_act::Timestamp::now().map_or(0, p_act::Timestamp::unix)
    }

    fn monotonic(&self) -> Duration {
        static FROM: OnceLock<Instant> = OnceLock::new();
        FROM.get_or_init(Instant::now).elapsed()
    }

    fn pause(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }
}

/// A time that only the test moves: a pause takes none of the machine's.
#[cfg(test)]
pub(crate) mod fake {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type AtPause = Box<dyn FnMut(usize) + Send>;

    pub(crate) struct Moved {
        unix: Box<dyn Fn() -> i64 + Send + Sync>,
        passed: Mutex<Duration>,
        pauses: AtomicUsize,
        at_pause: Mutex<Option<AtPause>>,
    }

    impl Moved {
        /// The seconds since the epoch are what `unix` says; the other clock stands until something pauses.
        pub(crate) fn reading(unix: impl Fn() -> i64 + Send + Sync + 'static) -> Arc<Moved> {
            Arc::new(Moved {
                unix: Box::new(unix),
                passed: Mutex::default(),
                pauses: AtomicUsize::new(0),
                at_pause: Mutex::new(None),
            })
        }

        /// Runs `run` at every pause, with its number from 1: where a test makes the world change during a wait.
        pub(crate) fn at_pause(&self, run: impl FnMut(usize) + Send + 'static) {
            *self.at_pause.lock().unwrap() = Some(Box::new(run));
        }

        pub(crate) fn pauses(&self) -> usize {
            self.pauses.load(Ordering::SeqCst)
        }
    }

    impl super::Time for Moved {
        fn unix(&self) -> i64 {
            (self.unix)()
        }

        fn monotonic(&self) -> Duration {
            *self.passed.lock().unwrap()
        }

        fn pause(&self, how_long: Duration) {
            *self.passed.lock().unwrap() += how_long;
            let number = self.pauses.fetch_add(1, Ordering::SeqCst) + 1;
            assert!(number < 100_000, "a wait that its own clock never ends");
            if let Some(run) = self.at_pause.lock().unwrap().as_mut() {
                run(number);
            }
        }
    }
}

/// Why no lock was taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    /// Another call of this identity runs.
    Busy,
    /// The lock cannot be used: a symlink, or it cannot be opened.
    Refused(String),
}

/// The lock of one identity, held while this lives. Dropping it unlocks and does not only close: the lock
/// is the open file's, and a child forked meanwhile keeps a copy of the descriptor until it has exec'd.
#[derive(Debug)]
pub struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: `flock` on a descriptor this value owns, with constant flags.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// What [`take`] found.
#[derive(Debug)]
pub enum Taken {
    /// The lock, held while the value lives.
    Held(Held),
    /// There is no lock directory; the call runs unlocked, and says so.
    NoDirectory,
}

/// Takes the lock of `identity`.
///
/// # Errors
/// [`Fault::Busy`] when another call holds it, [`Fault::Refused`] when the
/// lock file is a symlink or cannot be opened.
pub fn take(dir: &Path, identity: &str) -> Result<Taken, Fault> {
    if !dir.is_dir() {
        return Ok(Taken::NoDirectory);
    }
    let path = dir.join(format!("{identity}.lock"));
    if path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(Fault::Refused("lock file is a symlink".into()));
    }
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o644)
        .open(&path)
        .map_err(|error| Fault::Refused(format!("cannot open lock: {error}")))?;
    // SAFETY: `flock` on a descriptor this function owns, with constant flags.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        Ok(Taken::Held(Held(file)))
    } else {
        Err(Fault::Busy)
    }
}

/// How often a held lock is asked for again.
const STEP: Duration = Duration::from_millis(20);

/// As [`take`], but a lock that is held is waited for, up to `max` by `time`, asking again every [`STEP`] (a
/// `flock` that blocks cannot be given up on without a thread). `max` of zero is [`take`].
///
/// # Errors
/// As [`take`]; [`Fault::Busy`] only after `max` has passed.
pub(crate) fn take_waiting(dir: &Path, identity: &str, max: Duration, time: &dyn Time) -> Result<Taken, Fault> {
    let started = time.monotonic();
    loop {
        match take(dir, identity) {
            Err(Fault::Busy) => match pause(max, time.monotonic().saturating_sub(started)) {
                Some(pause) => time.pause(pause),
                None => return Err(Fault::Busy),
            },
            other => return other,
        }
    }
}

/// How long to sleep before asking again, `elapsed` into a wait of `max`: `None` once the time is up.
/// One clock reading decides both whether and how long.
fn pause(max: Duration, elapsed: Duration) -> Option<Duration> {
    let left = max.saturating_sub(elapsed);
    (!left.is_zero()).then(|| left.min(STEP))
}

/// Why a directory or file that root executes from is not safe, or `None`:
/// not owned by root, or writable by group or others.
#[must_use]
pub fn loose(uid: u32, mode: u32) -> Option<String> {
    if uid != 0 {
        Some(format!("owned by uid {uid}"))
    } else if mode & 0o022 != 0 {
        Some(format!("mode {:04o}", mode & 0o7777))
    } else {
        None
    }
}

/// The state of the lock directory, in words, for `sys kit`: `None` if fine.
#[must_use]
pub fn directory_problem(dir: &Path) -> Option<String> {
    match dir.symlink_metadata() {
        Err(_) => Some("missing: calls run unlocked".into()),
        Ok(meta) if !meta.is_dir() => Some("not a directory: calls run unlocked".into()),
        Ok(meta) => loose(meta.uid(), meta.mode()).map(|why| format!("not safe: {why}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_call_of_the_same_identity_is_busy_until_the_first_is_done() {
        let dir = crate::testdir::new("lock");
        let first = take(&dir, "jan").unwrap();
        assert!(matches!(first, Taken::Held(_)));
        assert_eq!(take(&dir, "jan").unwrap_err(), Fault::Busy);
        drop(first);
        assert!(matches!(take(&dir, "jan"), Ok(Taken::Held(_))));
    }

    #[test]
    fn the_lock_is_free_once_its_holder_is_done_though_a_copy_of_the_descriptor_lives_on() {
        let dir = crate::testdir::new("lock");
        let Taken::Held(first) = take(&dir, "jan").unwrap() else { panic!("no lock directory") };
        // What a child forked meanwhile has until it has exec'd: another descriptor of the same open file.
        let copy = first.0.try_clone().unwrap();
        drop(first);
        assert!(matches!(take(&dir, "jan"), Ok(Taken::Held(_))));
        drop(copy);
    }

    #[test]
    fn a_lock_that_is_held_is_waited_for_until_it_is_free_or_the_time_is_up() {
        let dir = crate::testdir::new("lock");
        let held = take(&dir, "jan").unwrap();
        let clock = || fake::Moved::reading(|| 0);
        let max = STEP * 15;
        // Time up: busy, after the time asked.
        let time = clock();
        assert_eq!(take_waiting(&dir, "jan", max, &*time).unwrap_err(), Fault::Busy);
        assert_eq!((time.monotonic(), time.pauses()), (max, 15));
        // Zero is no wait.
        let time = clock();
        assert_eq!(take_waiting(&dir, "jan", Duration::ZERO, &*time).unwrap_err(), Fault::Busy);
        assert_eq!(time.pauses(), 0);
        // Freed during the wait, at its third pause: taken then.
        let time = clock();
        let mut held = Some(held);
        time.at_pause(move |number| {
            if number == 3 {
                drop(held.take());
            }
        });
        assert!(matches!(take_waiting(&dir, "jan", max, &*time).unwrap(), Taken::Held(_)));
        assert_eq!(time.pauses(), 3);
        // What is not a wait's business is refused at once, without a pause: a symlink, no directory.
        let time = clock();
        std::os::unix::fs::symlink(dir.join("x"), dir.join("eva.lock")).unwrap();
        assert!(matches!(take_waiting(&dir, "eva", max, &*time), Err(Fault::Refused(_))));
        assert!(matches!(take_waiting(&dir.join("absent"), "jan", max, &*time), Ok(Taken::NoDirectory)));
        assert_eq!(time.pauses(), 0);
    }

    #[test]
    fn a_wait_whose_time_is_up_ends_wherever_the_clock_stands() {
        let max = STEP * 15;
        assert_eq!(pause(max, Duration::ZERO), Some(STEP));
        assert_eq!(pause(max, max - STEP / 4), Some(STEP / 4));
        // At the limit and past it (the clock moved on since the lock was asked for): no pause, no underflow.
        assert_eq!(pause(max, max), None);
        assert_eq!(pause(max, Duration::MAX), None);
        assert_eq!(pause(Duration::ZERO, STEP), None);
    }

    #[test]
    fn another_identity_is_not_held_up() {
        let dir = crate::testdir::new("lock");
        let _jan = take(&dir, "jan").unwrap();
        assert!(matches!(take(&dir, "eva").unwrap(), Taken::Held(_)));
    }

    #[test]
    fn a_missing_directory_means_no_lock() {
        let dir = crate::testdir::new("lock").join("absent");
        assert!(matches!(take(&dir, "jan").unwrap(), Taken::NoDirectory));
        assert_eq!(directory_problem(&dir).unwrap(), "missing: calls run unlocked");
    }

    #[test]
    fn a_symlinked_lock_file_is_refused() {
        let dir = crate::testdir::new("lock");
        let target = dir.join("elsewhere");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, dir.join("jan.lock")).unwrap();
        assert_eq!(take(&dir, "jan").unwrap_err(), Fault::Refused("lock file is a symlink".into()));
    }

    #[test]
    fn what_root_executes_from_must_belong_to_root_and_be_closed() {
        assert_eq!(loose(0, 0o755), None);
        assert_eq!(loose(0, 0o700), None);
        assert_eq!(loose(1000, 0o755).unwrap(), "owned by uid 1000");
        assert_eq!(loose(0, 0o775).unwrap(), "mode 0775");
        assert_eq!(loose(0, 0o757).unwrap(), "mode 0757");
    }
}
