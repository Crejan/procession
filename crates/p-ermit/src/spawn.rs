//! A program started with its standard input, output and error and no other descriptor of this process.
//!
//! Close-on-exec alone does not keep that promise. On Apple targets `std` makes a socket, an accepted connection and a
//! pipe in one call and sets close-on-exec in a second, and `Command::spawn` does not close what is not marked: a spawn
//! on another thread in between passes the descriptor on. So the child marks every descriptor above 2 itself, after its
//! fork and before its exec, whoever made it and however. `std` then starts the program by fork and exec, not by
//! `posix_spawn`.
//!
//! A program that is to be given a descriptor gets it as one of the three standard streams. There is no list of
//! others to keep, because no program here is given one.

use std::os::unix::process::CommandExt;
use std::process::Command;

/// Descriptors from 3 up to here are marked at least, and at most: the open-file limit lies between for any program
/// that does not raise it far.
const MARKED_AT_LEAST: libc::c_long = 256;
const MARKED_AT_MOST: libc::c_long = 65_536;

/// See the [module](self). A `tokio` command is reached through its `as_std_mut`.
pub trait StdioOnly {
    /// Whatever this command starts holds descriptors 0 to 2 and no other of this process: every one from 3 up to the
    /// open-file limit (read now; at most 65536) is marked close-on-exec in the child.
    fn stdio_only(&mut self) -> &mut Self;
}

impl StdioOnly for Command {
    fn stdio_only(&mut self) -> &mut Self {
        // Read here: `sysconf` is not on the list of what may be called between fork and exec.
        // SAFETY: `sysconf` takes no pointer.
        let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        let end = limit.clamp(MARKED_AT_LEAST, MARKED_AT_MOST) as libc::c_int;
        // SAFETY: the closure runs in the forked child before `exec`, calls only `fcntl`, which is
        // async-signal-safe, and allocates nothing.
        unsafe {
            self.pre_exec(move || {
                // Marked, not closed: `std` reports an `exec` that failed over a descriptor of its own, which has to
                // stay open until then. A number that is not open gives an error that means nothing here.
                for fd in 3..end {
                    libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                }
                Ok(())
            });
        }
        self
    }
}

/// For the tests of what starts a program: a descriptor left open on purpose, and what the started shell says of it.
#[cfg(any(test, feature = "test-support"))]
pub mod leak {
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::path::Path;

    /// A descriptor of this process without close-on-exec, as one is for an instant on a Mac.
    pub struct Leak(OwnedFd);

    impl Leak {
        /// # Panics
        /// `/dev/null` cannot be opened or its descriptor duplicated.
        #[must_use]
        #[allow(clippy::new_without_default)]
        pub fn new() -> Leak {
            let null = File::open("/dev/null").expect("/dev/null");
            // `F_DUPFD`, not `F_DUPFD_CLOEXEC`. From 200 up: a shell uses low numbers for itself (the script it
            // reads, a redirection it saved), and 200 is below the smallest usual open-file limit (256 on a Mac).
            // SAFETY: `fcntl` on an open descriptor; the number it returns is new and owned by nothing else.
            let fd = unsafe { libc::fcntl(null.as_raw_fd(), libc::F_DUPFD, 200) };
            assert!(fd >= 200, "F_DUPFD: {}", std::io::Error::last_os_error());
            // SAFETY: as above.
            Leak(unsafe { OwnedFd::from_raw_fd(fd) })
        }

        /// A line of shell that writes to `report` whether the shell that runs it holds the descriptor.
        #[must_use]
        pub fn script(&self, report: &Path) -> String {
            let fd = self.0.as_raw_fd();
            let report = report.display();
            format!("if [ -e /dev/fd/{fd} ]; then echo held; else echo free; fi > '{report}'\n")
        }
    }

    /// That the shell ran its [`Leak::script`] and did not hold the descriptor.
    ///
    /// # Panics
    /// It held it, or wrote no report.
    #[track_caller]
    pub fn assert_free(report: &Path, started_by: &str) {
        let said = std::fs::read_to_string(report).unwrap_or_else(|e| panic!("{started_by}: no report: {e}"));
        assert_eq!(said, "free\n", "{started_by}: the started program holds a descriptor of its parent");
    }
}

/// For the tests that write a program and start it: a stand-in for `sudo`, `ssh` and the like.
#[cfg(any(test, feature = "test-support"))]
pub mod stand_in {
    use std::fs::Permissions;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    /// Writes `text` to the program `path` with `mode`, so that it can be started at once.
    ///
    /// A child process writes the file; this process never has it open for writing. Linux refuses to start a file
    /// that anyone has open for writing ("Text file busy"). Tests run on parallel threads, and a child that another
    /// thread starts holds a copy of every descriptor of this process until its own `exec`, close-on-exec or not.
    /// A file this process wrote itself can so still be open for writing after it was closed here.
    ///
    /// # Panics
    /// The file cannot be written or its mode not set.
    #[track_caller]
    pub fn write(path: &Path, text: &str, mode: u32) {
        let mut writer = Command::new("/bin/sh")
            .args(["-c", "exec /bin/cat > \"$1\"", "sh"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("the writer of a stand-in program");
        let mut input = writer.stdin.take().expect("a pipe to the writer");
        input.write_all(text.as_bytes()).expect("the text of a stand-in program");
        drop(input);
        let ended = writer.wait().expect("the writer of a stand-in program");
        assert!(ended.success(), "{}: not written: {ended}", path.display());
        std::fs::set_permissions(path, Permissions::from_mode(mode)).expect("the mode of a stand-in program");
    }
}

#[cfg(test)]
mod tests {
    use super::leak::{Leak, assert_free};
    use super::*;

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("report");
        let leak = Leak::new();
        let shell = || {
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(leak.script(&report));
            command
        };
        // Without the helper it does reach the program: otherwise the line below would show nothing.
        assert!(shell().status().unwrap().success());
        assert_eq!(std::fs::read_to_string(&report).unwrap(), "held\n");
        assert!(shell().stdio_only().status().unwrap().success());
        assert_free(&report, "stdio_only");
        // A program that cannot be run is still said to the caller: nothing `std` needs for that is closed.
        let missing = Command::new(dir.path().join("no-such-program")).stdio_only().status();
        assert_eq!(missing.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
