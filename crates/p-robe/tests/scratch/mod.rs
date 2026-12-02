//! A directory for one test, **removed when the test ends**, also when it fails (the guard is dropped while the panic
//! unwinds). Nothing a test run makes stays behind. Keep the guard alive for as long as anything uses the path (a child
//! process, a thread), and let it drop last.
#![allow(dead_code)]

use std::ops::Deref;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Scratch(tempfile::TempDir);

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        self.0.path()
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        self.0.path()
    }
}

/// A new directory `probe-<name>-<random>` under the temporary directory.
pub fn new(name: &str) -> Scratch {
    make(&std::env::temp_dir(), name)
}

/// The longest temporary directory [`for_sockets`] takes as it is. A socket's path has 103 bytes on macOS; the longest
/// name here makes a directory of 31, and the real pledge binds a socket 38 below it
/// (`run/issue-<16 hex digits>/issue.sock`).
const SHORT_BASE: usize = 30;

/// As [`new`], where a Unix socket can be bound and its path stays short: `/tmp/claude` when it is there, else the
/// temporary directory, or `/tmp` when that one's path is long (49 bytes in a person's session on a Mac). Mode 0755 as
/// the directories of the stage-1 runs always were under the usual umask (a child may be another user).
pub fn for_sockets(name: &str) -> Scratch {
    use std::os::unix::fs::PermissionsExt;
    let tmp = std::env::temp_dir();
    let base = if Path::new("/tmp/claude").is_dir() {
        PathBuf::from("/tmp/claude")
    } else if tmp.as_os_str().len() <= SHORT_BASE {
        tmp
    } else {
        PathBuf::from("/tmp")
    };
    let dir = make(&base, name);
    std::fs::set_permissions(&*dir, std::fs::Permissions::from_mode(0o755)).expect("mode of a scratch directory");
    dir
}

fn make(base: &Path, name: &str) -> Scratch {
    Scratch(tempfile::Builder::new().prefix(&format!("probe-{name}-")).tempdir_in(base).expect("scratch directory"))
}
