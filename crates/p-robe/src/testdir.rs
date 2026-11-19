//! A fresh directory under the temporary directory, for the unit tests.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new, empty directory. It is not removed: the temporary directory is the sandbox's. The names carry the process id and
/// a counter, and a name that already exists (a process of an earlier run had the same id, and its directory was never
/// removed) is skipped: the directory is made with `create_dir`, which refuses an existing one, so a test never starts in
/// what another left (a lock file, a symlink).
#[must_use]
pub fn new(name: &str) -> PathBuf {
    loop {
        let dir = std::env::temp_dir().join(format!(
            "probe-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("temporary directory {}: {e}", dir.display()),
        }
    }
}
