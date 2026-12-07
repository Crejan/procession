//! A service dump as a source: a declared command writes the dump, preserve stores it and removes it.
//!
//! The rules (SPEC, "On a host: the contract with fundament"): without its guard file nothing is dumped; the parent of
//! the dump's path is made with mode 0700; a dump left from before is removed; the command is an argument list, never a
//! shell line, and runs with umask 077; a command that fails, or ends well and leaves nothing, is no dump and what it
//! left is removed.
//!
//! Two jobs of one dump source would write one path, and one could store what the other is half-way through writing.
//! [`take`] therefore holds an exclusive `flock` on the guard file until the [`Dumped`] is dropped; a second job waits.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use p_ermit::spawn::StdioOnly as _;

use crate::lock::Locked;

/// What is dumped, and where to.
#[derive(Debug, Clone, Copy)]
pub struct Dump<'a> {
    /// The program and its arguments.
    pub command: &'a [String],
    /// The command gets `path` as its last argument and makes that directory; otherwise its standard output is
    /// written to `path`.
    pub directory: bool,
    /// Absolute.
    pub path: &'a Path,
    /// The file that says this instance was restored or bootstrapped.
    pub guard: &'a Path,
}

/// Why there is no dump. No text carries a path or an argument.
#[derive(Debug, thiserror::Error)]
pub enum DumpError {
    #[error("the guard file is not there: this instance was never restored or bootstrapped, and is not backed up")]
    NoGuard,
    #[error("cannot look at or lock the guard file: {0}")]
    Guard(io::Error),
    #[error("cannot make the dump's parent directory: {0}")]
    Parent(io::Error),
    #[error("cannot remove the dump left from before: {0}")]
    Stale(io::Error),
    #[error("cannot create the dump file: {0}")]
    Create(io::Error),
    #[error("cannot start the dump command: {0}")]
    Start(io::Error),
    #[error("the dump command failed ({0})")]
    Failed(ExitStatus),
    #[error("the dump command ended well and left no dump (no file, an empty file or an empty directory)")]
    Nothing,
}

/// A dump on the disk, for as long as it takes to store it. Dropped without [`Dumped::remove`], the dump stays (it was
/// not stored) and the next [`take`] removes it.
#[derive(Debug)]
pub struct Dumped {
    path: PathBuf,
    /// Holds the lock on the guard file.
    _guard: Locked,
}

impl Dumped {
    /// Remove the dump: for one that is stored.
    pub fn remove(self) -> io::Result<()> {
        remove_whatever_is_at(&self.path)
    }
}

/// Run the dump command. Its standard error, and in the directory form its standard output, go to this process's
/// standard error.
pub fn take(dump: &Dump<'_>) -> Result<Dumped, DumpError> {
    let guard = hold(dump.guard)?;
    if let Some(parent) = dump.path.parent() {
        make_private(parent).map_err(DumpError::Parent)?;
    }
    remove_left(dump.path, dump.directory).map_err(DumpError::Stale)?;
    if let Err(why) = produce(dump) {
        // What a failed dump left is not a dump. Where it cannot be removed, the next run says so and stores nothing.
        let _ = remove_whatever_is_at(dump.path);
        return Err(why);
    }
    Ok(Dumped { path: dump.path.to_owned(), _guard: guard })
}

/// The guard file, open and locked.
fn hold(guard: &Path) -> Result<Locked, DumpError> {
    let absent = |e: io::Error| match e.kind() {
        ErrorKind::NotFound => DumpError::NoGuard,
        _ => DumpError::Guard(e),
    };
    // Looked at before it is opened: opening a FIFO would wait for a writer.
    if !fs::metadata(guard).map_err(absent)?.is_file() {
        return Err(DumpError::NoGuard);
    }
    let file = File::open(guard).map_err(absent)?;
    file.lock().map_err(DumpError::Guard)?;
    Ok(Locked(file))
}

/// A directory that is there keeps its mode; one that is made gets 0700, and so does every level made above it.
pub(crate) fn make_private(dir: &Path) -> io::Result<()> {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::new(ErrorKind::NotADirectory, "it is not a directory")),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        }
        Err(e) => Err(e),
    }
}

/// Remove a dump of this form that is left from before. A directory where a file is dumped is none of this source's
/// and is left alone.
fn remove_left(path: &Path, directory: bool) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !directory => {
            Err(io::Error::new(ErrorKind::IsADirectory, "a directory is where the dump file belongs"))
        }
        Ok(_) => remove_whatever_is_at(path),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// A file, a link (never what it points to) or a directory with all in it; nothing there is done.
pub(crate) fn remove_whatever_is_at(path: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) => Err(e),
    };
    match removed {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn produce(dump: &Dump<'_>) -> Result<(), DumpError> {
    let [program, arguments @ ..] = dump.command else {
        return Err(DumpError::Start(io::Error::new(ErrorKind::InvalidInput, "no command")));
    };
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    if dump.directory {
        // preserve's standard output is its report: nothing of the command goes there.
        command.arg(dump.path).stdout(io::stderr());
    } else {
        let file =
            OpenOptions::new().write(true).create_new(true).mode(0o600).open(dump.path).map_err(DumpError::Create)?;
        command.stdout(file);
    }
    // SAFETY: between fork and exec only `umask` is called, which is async-signal-safe and cannot fail.
    unsafe {
        command.pre_exec(|| {
            libc::umask(0o077);
            Ok(())
        });
    }
    let status = command.stdio_only().status().map_err(DumpError::Start)?;
    if !status.success() {
        return Err(DumpError::Failed(status));
    }
    let left = fs::symlink_metadata(dump.path).map_err(|_| DumpError::Nothing)?;
    let something = if dump.directory {
        left.is_dir() && fs::read_dir(dump.path).is_ok_and(|mut entries| entries.next().is_some())
    } else {
        left.is_file() && left.len() > 0
    };
    if something { Ok(()) } else { Err(DumpError::Nothing) }
}

#[cfg(test)]
mod tests {
    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    fn sh(script: &str) -> Vec<String> {
        // `$0` is the name, so a directory-form command finds its path in `$1`
        ["/bin/sh", "-c", script, "dump"].map(str::to_owned).to_vec()
    }

    struct World {
        _dir: tempfile::TempDir,
        path: PathBuf,
        guard: PathBuf,
        ran: PathBuf,
    }

    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("initialized");
        fs::write(&guard, "").unwrap();
        World { path: dir.path().join("dumps/chat.dump"), guard, ran: dir.path().join("ran"), _dir: dir }
    }

    impl World {
        fn take(&self, command: &[String], directory: bool) -> Result<Dumped, DumpError> {
            take(&Dump { command, directory, path: &self.path, guard: &self.guard })
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn dump_source_without_its_guard_is_not_dumped() {
        let w = world();
        fs::remove_file(&w.guard).unwrap();
        let command = sh(&format!("touch {}; echo data", w.ran.display()));
        assert!(matches!(w.take(&command, false), Err(DumpError::NoGuard)));
        assert!(!w.ran.exists() && !w.path.exists(), "the command ran");
    }

    #[test]
    fn a_dump_is_readable_by_its_owner_only_in_both_forms() {
        let w = world();
        let file = w.take(&sh("echo data"), false).unwrap();
        assert_eq!(fs::read_to_string(&w.path).unwrap(), "data\n");
        assert_eq!((mode(&w.path), mode(w.path.parent().unwrap())), (0o600, 0o700));
        file.remove().unwrap();
        assert!(!w.path.exists());

        // the path is the last argument, and what the command makes there has the umask 077
        let dir = w.take(&sh("mkdir \"$1\" && echo data > \"$1/database\""), true).unwrap();
        assert_eq!((mode(&w.path), mode(&w.path.join("database"))), (0o700, 0o600));
        dir.remove().unwrap();
        assert!(!w.path.exists());
    }

    #[test]
    fn a_failed_or_empty_dump_leaves_nothing_and_a_stale_one_does_not_pass_for_it() {
        let w = world();
        fs::create_dir_all(w.path.parent().unwrap()).unwrap();
        // a command that ends well and writes nothing, with yesterday's dump in place
        fs::write(&w.path, "yesterday").unwrap();
        assert!(matches!(w.take(&sh("true"), false), Err(DumpError::Nothing)));
        assert!(!w.path.exists(), "the stale dump or the empty one is still there");
        assert!(matches!(w.take(&sh("echo half; exit 7"), false), Err(DumpError::Failed(_))));
        assert!(!w.path.exists());
        assert!(matches!(w.take(&["/no/such/program".to_owned()], false), Err(DumpError::Start(_))));
        assert!(!w.path.exists());

        fs::create_dir_all(w.path.join("old")).unwrap();
        for script in ["true", "mkdir \"$1\"", "mkdir \"$1\" && touch \"$1/half\" && exit 1", "echo x > \"$1\""] {
            assert!(w.take(&sh(script), true).is_err(), "{script}");
            assert!(!w.path.exists(), "{script}");
        }
        // a directory where a file is dumped is not removed
        fs::create_dir_all(w.path.join("someones")).unwrap();
        assert!(matches!(w.take(&sh("echo data"), false), Err(DumpError::Stale(_))));
        assert!(w.path.join("someones").exists());
    }

    #[test]
    fn the_dump_is_held_until_it_is_dropped() {
        let w = world();
        let held = w.take(&sh("echo data"), false).unwrap();
        let other = File::open(&w.guard).unwrap();
        assert!(matches!(other.try_lock(), Err(fs::TryLockError::WouldBlock)), "a second job would not wait");
        drop(held);
        // tried, not waited for: the lock is given up, whoever still holds a copy of the descriptor
        other.try_lock().unwrap();
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let w = world();
        let leak = Leak::new();
        w.take(&sh(&format!("{}echo data", leak.script(&w.ran))), false).unwrap();
        assert_free(&w.ran, "a dump command");
    }
}
