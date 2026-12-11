//! The lock file of a repository: an exclusive `flock` that keeps two programs off one repository at a time.
//!
//! It behaves as fundament's locks do, so that either program can name the other where they share a file: while a
//! holder has the lock its name is in the file, and the file is truncated on release, so that a loser is not told of a
//! holder that has gone. A lock that is not had within its wait is refused with the holder; there is no way to skip it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, Instant};

use thiserror::Error;

/// How often a lock that is held is asked for again.
const POLL: Duration = Duration::from_millis(200);
/// The most bytes of a holder's record that are read.
const HOLDER_BYTES: usize = 4096;
/// The most characters of a holder shown.
const HOLDER_CHARS: usize = 512;

/// Why no lock was taken.
#[derive(Debug, Error)]
pub enum LockError {
    /// Another program held the lock until the wait was over. `holder` is its record, escaped; empty if it left none.
    #[error("{path}: held by {} after waiting {} s", if holder.is_empty() { "an unknown process" } else { holder }, wait.as_secs())]
    Busy { path: String, holder: String, wait: Duration },
    /// The file cannot be used as a lock.
    #[error("cannot use the lock file {path}: {source}")]
    Unusable { path: String, source: io::Error },
}

/// A held lock. Dropping it truncates the record and unlocks (and does not only close: a child forked meanwhile keeps
/// a copy of the descriptor until it has exec'd).
#[derive(Debug)]
pub struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        // Nothing to be done about a failure: the lock goes with the descriptor in any case.
        let _ = self.0.set_len(0);
        let _ = self.0.unlock();
    }
}

/// A file with a `flock` on it that is given up when this is dropped, not only when the last descriptor of the file is
/// closed. A command that another thread is starting holds a copy of every descriptor from its fork to its exec: a lock
/// that is only closed stays held that long.
#[derive(Debug)]
pub(crate) struct Locked(pub(crate) File);

impl Drop for Locked {
    fn drop(&mut self) {
        // Nothing to be done about a failure: the lock goes with the descriptor in any case.
        let _ = self.0.unlock();
    }
}

impl Locked {
    /// Lock the file at `path` for this user alone (made 0600, so that nobody else can hold it), asking again for up
    /// to `wait`. For a lock that is held for a moment and names no holder.
    ///
    /// # Errors
    /// `WouldBlock` once the wait is over; any other for a file that cannot be opened, is a symlink or is not a
    /// regular file.
    pub(crate) fn wait_for(path: &Path, wait: Duration) -> io::Result<Locked> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        let waiting = Waiting::begin();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Locked(file)),
                Err(TryLockError::Error(e)) => return Err(e),
                Err(TryLockError::WouldBlock) if waiting.passed() < wait => {
                    waiting.pause(Duration::from_millis(5));
                }
                Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::WouldBlock.into()),
            }
        }
    }
}

/// The lock files one program holds, each once however often and under whatever name it is asked for: a `flock`
/// belongs to the open file, so a second opening of the same file would wait for the first.
#[derive(Debug, Default)]
pub struct Locks {
    held: Vec<((u64, u64), Held)>,
}

impl Locks {
    /// Take the lock at `path`, asking again for up to `wait` (zero tries once), and keep it while `self` lives.
    /// `holder` is the record other programs read while the lock is held.
    ///
    /// # Errors
    /// [`LockError::Busy`] once the wait is over; [`LockError::Unusable`] for a file that cannot be opened or written,
    /// is a symlink or is not a regular file.
    pub fn take(&mut self, path: &Path, wait: Duration, holder: &str) -> Result<(), LockError> {
        let shown = || crate::text::for_log(&path.display().to_string());
        let unusable = |source| LockError::Unusable { path: shown(), source };
        // O_NOFOLLOW: the file is truncated and written, by root on a host. O_NONBLOCK: a FIFO must not hold the open.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o644)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(unusable)?;
        let meta = file.metadata().map_err(unusable)?;
        if !meta.is_file() {
            return Err(unusable(io::Error::other("not a regular file")));
        }
        let identity = (meta.dev(), meta.ino());
        if self.held.iter().any(|(held, _)| *held == identity) {
            return Ok(());
        }
        let waiting = Waiting::begin();
        let mut once_more = true;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(source)) => return Err(unusable(source)),
                Err(TryLockError::WouldBlock) => {}
            }
            let left = wait.saturating_sub(waiting.passed());
            if !left.is_zero() {
                waiting.pause(left.min(POLL));
                continue;
            }
            let record = read_holder(&file);
            // An empty record at the end of the wait means the holder is releasing (or has not written yet).
            if record.is_empty() && once_more {
                once_more = false;
                waiting.pause(POLL);
                continue;
            }
            return Err(LockError::Busy { path: shown(), holder: record, wait });
        }
        // From here the drop of `held` releases, whatever happens to the record.
        let held = Held(file);
        held.0.set_len(0).map_err(unusable)?;
        (&held.0).write_all(format!("{holder}\n").as_bytes()).map_err(unusable)?;
        self.held.push((identity, held));
        Ok(())
    }
}

/// The time one wait for a lock has taken, and the pause between two askings: the real clock's. In this crate's own
/// tests a thread may keep that time itself and be told of a pause ([`test_clock`]).
struct Waiting {
    started: Instant,
}

impl Waiting {
    fn begin() -> Waiting {
        Waiting { started: Instant::now() }
    }

    fn passed(&self) -> Duration {
        #[cfg(test)]
        if let Some(passed) = test_clock::PASSED.get() {
            return passed;
        }
        self.started.elapsed()
    }

    fn pause(&self, how_long: Duration) {
        #[cfg(test)]
        if test_clock::pause(how_long) {
            return;
        }
        std::thread::sleep(how_long);
    }
}

#[cfg(test)]
pub(crate) mod test_clock {
    use std::cell::Cell;
    use std::time::Duration;

    thread_local! {
        /// Where set, the time this thread's waits have taken: a pause adds to it and does not sleep.
        pub(crate) static PASSED: Cell<Option<Duration>> = const { Cell::new(None) };
        /// What a test does once when this thread finds a lock held and is about to pause.
        pub(crate) static ON_PAUSE: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    /// Whether the pause is over without sleeping.
    pub(super) fn pause(how_long: Duration) -> bool {
        if let Some(told) = ON_PAUSE.take() {
            told();
        }
        PASSED.get().map(|passed| PASSED.set(Some(passed + how_long))).is_some()
    }
}

/// The record in a lock file, as text that is safe to show; empty if there is none or it cannot be read.
fn read_holder(file: &File) -> String {
    let mut bytes = [0u8; HOLDER_BYTES];
    let n = file.read_at(&mut bytes, 0).unwrap_or(0);
    let record = bytes[..n].trim_ascii();
    crate::text::escape_bytes_clipped(record, HOLDER_CHARS).text
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::thread::JoinHandle;
    use std::time::SystemTime;

    use super::*;
    use crate::books::Books;
    use crate::dump::{self, Dump};
    use crate::guard::{HANG_GUARD, until};
    use crate::ledger::Pair;
    use crate::marker::{Job, JobKind};

    fn take(path: &Path, wait: Duration, holder: &str) -> Result<Locks, LockError> {
        let mut locks = Locks::default();
        locks.take(path, wait, holder).map(|()| locks)
    }

    #[test]
    fn a_held_lock_names_its_holder_to_the_loser_and_the_record_goes_with_the_release() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("repo.lock");
        let first = take(&path, Duration::ZERO, "preserve prune pid 1").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "preserve prune pid 1\n");
        let lost = take(&path, Duration::ZERO, "second").unwrap_err();
        assert!(matches!(&lost, LockError::Busy { holder, .. } if holder == "preserve prune pid 1"), "{lost:?}");
        assert!(lost.to_string().contains("held by preserve prune pid 1 after waiting 0 s"), "{lost}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "preserve prune pid 1\n", "a loser writes nothing");
        drop(first);
        assert_eq!(fs::read_to_string(&path).unwrap(), "", "no holder that has gone is left to be named");
        take(&path, Duration::ZERO, "second").unwrap();
    }

    #[test]
    fn a_lock_is_waited_for_until_it_is_free_or_the_wait_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("repo.lock");
        let held = take(&path, Duration::ZERO, "first").unwrap();
        // the time of these waits is the test's own
        let wait = Duration::from_millis(400);
        test_clock::PASSED.set(Some(Duration::ZERO));
        assert!(matches!(take(&path, wait, "x"), Err(LockError::Busy { .. })));
        assert_eq!(test_clock::PASSED.get(), Some(wait), "it gave up before the wait was over, or after");
        // let go while the next one waits, after its first asking
        test_clock::PASSED.set(Some(Duration::ZERO));
        test_clock::ON_PAUSE.set(Some(Box::new(move || drop(held))));
        take(&path, wait, "second").unwrap();
    }

    #[test]
    fn one_file_asked_for_twice_is_held_once_and_a_holder_record_from_outside_is_escaped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("repo.lock");
        let mut locks = take(&path, Duration::ZERO, "mine").unwrap();
        // Two targets that name one file, under two spellings: no waiting for itself.
        locks.take(&dir.path().join(".").join("repo.lock"), Duration::ZERO, "mine").unwrap();
        fs::write(&path, b"evil\x1b[2J \xff\n").unwrap();
        let lost = take(&path, Duration::ZERO, "x").unwrap_err().to_string();
        assert!(!lost.contains('\x1b') && lost.contains("evil\\u{1b}[2J \\x{ff}"), "{lost}");
    }

    /// Two pipes by which a command says that it has been forked and is then told to go on to its exec. It goes on
    /// when this is dropped, which a failed assertion does too.
    struct Between {
        forked: io::PipeReader,
        go: io::PipeWriter,
    }

    impl Drop for Between {
        fn drop(&mut self) {
            let _ = self.go.write_all(b"g");
        }
    }

    const GUARD_MILLIS: libc::c_int = HANG_GUARD.as_secs() as libc::c_int * 1000;

    /// Start `command` on a thread of its own and hold it between its fork and its exec.
    fn held_before_exec(mut command: Command) -> (Between, JoinHandle<io::Result<Child>>) {
        let (forked, says) = io::pipe().unwrap();
        let (hears, go) = io::pipe().unwrap();
        // SAFETY: between fork and exec only `write` and `poll` are called, both async-signal-safe, on descriptors
        // that the closure owns.
        unsafe {
            command.pre_exec(move || {
                let mut wait = libc::pollfd { fd: hears.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                libc::write(says.as_raw_fd(), b"f".as_ptr().cast(), 1);
                // the hang guard, so that a test run that is killed leaves no child of it waiting for good
                libc::poll(&mut wait, 1, GUARD_MILLIS);
                Ok(())
            });
        }
        // `spawn` returns only after the exec.
        let spawn = std::thread::spawn(move || command.spawn());
        let mut between = Between { forked, go };
        between.forked.read_exact(&mut [0]).unwrap();
        (between, spawn)
    }

    #[test]
    fn a_started_command_inherits_no_lock_or_listener_of_another_job() {
        let dir = tempfile::tempdir().unwrap();
        let books = Books::new(&dir.path().join("ledger.prom"), "preserve_", dir.path().join("markers")).unwrap();
        books.prepare().unwrap();
        let pairs = vec![Pair::new("home", "offsite")];
        let job = Job { id: "j-1".to_owned(), kind: JobKind::Backup, pairs, target: None, started: SystemTime::now() };
        let marker = books.begin(&job).unwrap();
        let guard = dir.path().join("initialized");
        fs::write(&guard, "").unwrap();
        let echo = ["/bin/echo".to_owned(), "data".to_owned()];
        let path = dir.path().join("dumps/chat.dump");
        let dumped = dump::take(&Dump { command: &echo, directory: false, path: &path, guard: &guard }).unwrap();
        let socket = dir.path().join("socket");
        let listener = UnixListener::bind(&socket).unwrap();

        // runs until its input ends, which is not before the test has looked
        let mut cat = Command::new("/bin/cat");
        cat.stdin(Stdio::piped()).stdout(Stdio::null());
        let (between, spawn) = held_before_exec(cat);
        // The command has a copy of every descriptor now. What another job lets go of is free all the same.
        drop(marker);
        drop(dumped);
        let interrupted = books.recover().unwrap().len();
        let guard_free = File::open(&guard).unwrap().try_lock().is_ok();

        // Once it runs its program it has no listener either: a closed one is gone while the command goes on.
        drop(between);
        let mut child = spawn.join().unwrap().unwrap();
        drop(listener);
        // not at once: a command another test is starting holds a copy of the socket until its exec
        // a copy the command kept would answer for as long as it runs, and it runs until the test ends it
        until("the closed listener answers no more", || UnixStream::connect(&socket).is_err().then_some(()));
        let running = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        child.wait().unwrap();
        // asserted once the command is gone, so that a failure leaves nothing running
        assert_eq!(interrupted, 1, "the dropped marker passes for a running job's");
        assert!(guard_free, "the guard of a dump that is over is still locked");
        assert!(running, "the command ended by itself, so the listener's end shows nothing");
    }

    #[test]
    fn a_symlink_or_something_that_is_no_file_is_never_written_to() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "keep me").unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join("link.lock")).unwrap();
        for path in [dir.path().join("link.lock"), dir.path().to_owned(), dir.path().join("no-such-dir/x.lock")] {
            assert!(matches!(take(&path, Duration::ZERO, "x"), Err(LockError::Unusable { .. })), "{path:?}");
        }
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
    }
}
