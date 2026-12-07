//! Where a test of this crate makes its directory: private to the test, with a path short enough for the Unix sockets
//! bound below it. The tests of the lib use it, and the tests of the real binary do by its path.

use std::fs::DirBuilder;
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The longest path a Unix socket can have on macOS; Linux allows four bytes more.
pub const SOCKET_PATH_MAX: usize = 103;

/// The room kept below a test's directory. The longest path a test binds there is pledge's issuing socket,
/// `/work/issue-<16 hex digits>/issue.sock`, 39 bytes; the rest is spare.
pub const ROOM_BELOW: usize = 48;

/// The directory of test `name` under `base`: `<prefix>-<pid>-<n>-<name>`, the name cut to what leaves [`ROOM_BELOW`].
/// `None` if `base` is too long even without the name.
pub fn under(base: &Path, prefix: &str, pid: u32, n: u32, name: &str) -> Option<PathBuf> {
    let unique = format!("{prefix}-{}-{n}", pid % 100_000);
    let room = (SOCKET_PATH_MAX - ROOM_BELOW).checked_sub(base.join(&unique).as_os_str().len())?;
    let mut named = format!("-{name}");
    let mut end = named.len().min(room);
    while !named.is_char_boundary(end) {
        end -= 1;
    }
    named.truncate(end);
    Some(base.join(unique + named.trim_end_matches('-')))
}

/// The environment variable by which a script says which run a directory is of: what it holds is part of the name,
/// `<prefix>-<run>-<pid>-<n>-<name>`. `ci/hand-test/pty-check.sh` looks for what its own run left, and removes it, by
/// that; without it a run could not be told from another one's at the same time.
const RUN_VAR: &str = "PL_TEST_RUN";

/// Makes the directory of test `name`, mode 0700: under the temporary directory if its path is short enough, else under
/// `/tmp`, else under `/tmp/claude`, the one place where the sandbox of this development environment lets a socket be
/// bound.
///
/// # Panics
///
/// If none of them takes a directory in which a socket can be bound.
pub fn make(prefix: &str, name: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let prefix = match std::env::var(RUN_VAR) {
        Ok(run) if !run.is_empty() => format!("{prefix}-{run}"),
        _ => prefix.to_owned(),
    };
    let bases = [std::env::temp_dir(), PathBuf::from("/tmp"), PathBuf::from("/tmp/claude")];
    for base in &bases {
        // A name that is taken (left by an earlier process of this id) is passed over, never used.
        for _ in 0..100 {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let Some(dir) = under(base, &prefix, std::process::id(), n, name) else { break };
            match DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) if can_bind(&dir) => return dir,
                Ok(()) => {
                    let _ = std::fs::remove_dir(&dir);
                    break;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
    }
    panic!("no directory for a test in which a Unix socket can be bound, tried under {bases:?}");
}

fn can_bind(dir: &Path) -> bool {
    let probe = dir.join("p.sock");
    let bound = UnixListener::bind(&probe).is_ok();
    let _ = std::fs::remove_file(probe);
    bound
}
