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
        let started = Instant::now();
        let mut once_more = true;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(source)) => return Err(unusable(source)),
                Err(TryLockError::WouldBlock) => {}
            }
            let left = wait.saturating_sub(started.elapsed());
            if !left.is_zero() {
                std::thread::sleep(left.min(POLL));
                continue;
            }
            let record = read_holder(&file);
            // An empty record at the end of the wait means the holder is releasing (or has not written yet).
            if record.is_empty() && once_more {
                once_more = false;
                std::thread::sleep(POLL);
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

    use super::*;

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
        let started = Instant::now();
        assert!(matches!(take(&path, Duration::from_millis(400), "x"), Err(LockError::Busy { .. })));
        assert!(started.elapsed() >= Duration::from_millis(400));
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        take(&path, Duration::from_secs(20), "second").unwrap();
        releaser.join().unwrap();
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
