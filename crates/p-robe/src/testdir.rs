//! A fresh directory for a unit test, **removed when the test ends** (also when it fails: the guard is dropped while the
//! panic unwinds). Nothing a test run makes stays behind.

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

/// The directory of one test. Removed, with what is in it, when this is dropped: keep it alive for as long as anything uses
/// the path (a child process, a thread, a socket), and drop it last.
#[derive(Debug)]
pub struct Dir(tempfile::TempDir);

impl Dir {
    /// The path, for a place that wants an owned one (the guard must outlive its use).
    #[must_use]
    pub fn to_path_buf(&self) -> PathBuf {
        self.0.path().to_path_buf()
    }
}

impl Deref for Dir {
    type Target = Path;

    fn deref(&self) -> &Path {
        self.0.path()
    }
}

impl AsRef<Path> for Dir {
    fn as_ref(&self) -> &Path {
        self.0.path()
    }
}

/// A new, empty directory under the temporary directory, named `probe-<name>-<random>` (made, never reused).
///
/// # Panics
/// The directory cannot be made.
#[must_use]
pub fn new(name: &str) -> Dir {
    in_base(&std::env::temp_dir(), name)
}

/// A new directory where a Unix socket can be bound (a short path: `/tmp/claude` when it is there), mode 0700.
///
/// # Panics
/// The directory cannot be made.
#[must_use]
pub fn for_sockets(name: &str) -> Dir {
    let base = if Path::new("/tmp/claude").is_dir() { PathBuf::from("/tmp/claude") } else { std::env::temp_dir() };
    in_base(&base, name)
}

fn in_base(base: &Path, name: &str) -> Dir {
    let dir = tempfile::Builder::new().prefix(&format!("probe-{name}-")).tempdir_in(base).expect("temporary directory");
    Dir(dir)
}

/// A value that uses files in a directory, with the directory's guard: the files are there as long as the value is.
/// (A helper that returns a path into a directory it made would otherwise remove it as it returns.)
#[derive(Debug)]
pub struct Kept<T>(pub T, #[allow(dead_code)] pub Dir);

impl<T> Deref for Kept<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Kept<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
