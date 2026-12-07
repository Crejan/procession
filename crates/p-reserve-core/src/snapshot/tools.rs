//! The helper's commands as macOS has them: `tmutil` for a local snapshot and for removing it, `mount_apfs` for the
//! read-only mount of it, `umount`. Each runs from a fixed absolute path, with an argument list the helper builds
//! only from its own values, no input, and an environment of nothing but `PATH=/usr/bin:/bin:/usr/sbin:/sbin`; a
//! command that does not end in [`LIMIT`] is killed. (`adr/mac-snapshots-through-a-root-helper.md`, point 4.)

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use p_ermit::spawn::StdioOnly as _;

use super::helper::{Commands, Failure, is_date};
use super::protocol::DATA_VOLUME;

/// How long one command may run.
pub const LIMIT: Duration = Duration::from_secs(300);
/// What of a command's output is read.
const OUTPUT: u64 = 64 * 1024;
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// What `tmutil localsnapshot` says before the date.
const CREATED: &str = "Created local snapshot with date: ";

/// The commands, and the volume they act on.
#[derive(Debug, Clone)]
pub struct Tools {
    pub tmutil: PathBuf,
    pub mount_apfs: PathBuf,
    pub umount: PathBuf,
    pub volume: PathBuf,
}

impl Tools {
    /// The commands of a Mac, at the paths they have there.
    #[must_use]
    pub fn system() -> Tools {
        Tools {
            tmutil: "/usr/bin/tmutil".into(),
            mount_apfs: "/sbin/mount_apfs".into(),
            umount: "/sbin/umount".into(),
            volume: DATA_VOLUME.into(),
        }
    }
}

struct Ended {
    success: bool,
    stdout: String,
    stderr: String,
}

fn read_some(from: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut text = Vec::new();
        let _ = from.take(OUTPUT).read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    })
}

fn run(program: &Path, args: &[&OsStr], limit: Duration) -> Result<Ended, Failure> {
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdio_only()
        .spawn()
        .map_err(|e| Failure::new(format!("{} cannot be run: {e}", program.display())))?;
    let stdout = read_some(child.stdout.take().ok_or_else(|| Failure::new("no standard output"))?);
    let stderr = read_some(child.stderr.take().ok_or_else(|| Failure::new("no standard error"))?);
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::new(format!("{} did not end within {} s", program.display(), limit.as_secs())));
            }
            Err(e) => return Err(Failure::new(format!("{}: {e}", program.display()))),
        }
    };
    Ok(Ended {
        success: status.success(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

fn failed(what: &str, ended: &Ended) -> Failure {
    let words = ended.stderr.trim();
    Failure {
        // `mount_apfs` says so when the process may not read what it is asked to mount.
        needs_full_disk_access: words.contains("Operation not permitted"),
        detail: format!("{what} failed: {}", words.lines().next().unwrap_or("no words")),
    }
}

impl Commands for Tools {
    fn take_snapshot(&self) -> Result<String, Failure> {
        let ended = run(&self.tmutil, &[OsStr::new("localsnapshot")], LIMIT)?;
        if !ended.success {
            return Err(failed("tmutil localsnapshot", &ended));
        }
        ended
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix(CREATED))
            .map(str::trim)
            .filter(|date| is_date(date))
            .map(str::to_owned)
            .ok_or_else(|| Failure::new("tmutil localsnapshot named no snapshot date"))
    }

    fn mount(&self, date: &str, at: &Path) -> Result<(), Failure> {
        let name = format!("com.apple.TimeMachine.{date}.local");
        let ended = run(
            &self.mount_apfs,
            &[
                OsStr::new("-s"),
                OsStr::new(&name),
                OsStr::new("-o"),
                OsStr::new("rdonly,nobrowse"),
                self.volume.as_os_str(),
                at.as_os_str(),
            ],
            LIMIT,
        )?;
        if ended.success { Ok(()) } else { Err(failed("mount_apfs", &ended)) }
    }

    fn unmount(&self, at: &Path) -> Result<(), Failure> {
        let ended = run(&self.umount, &[at.as_os_str()], LIMIT)?;
        if ended.success { Ok(()) } else { Err(failed("umount", &ended)) }
    }

    fn delete_snapshot(&self, date: &str) -> Result<(), Failure> {
        let ended = run(&self.tmutil, &[OsStr::new("deletelocalsnapshots"), OsStr::new(date)], LIMIT)?;
        if ended.success { Ok(()) } else { Err(failed("tmutil deletelocalsnapshots", &ended)) }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    /// A script that stands in for a command: it appends its arguments and its whole environment to `log`, then
    /// prints `says` and ends with `code`.
    fn fake(dir: &Path, name: &str, says: &str, code: i32) -> PathBuf {
        let path = dir.join(name);
        let log = dir.join("log");
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"{name} $*\" >> '{}'\nenv | sort >> '{}'\necho '{says}'\necho 'Operation not permitted' >&2\nexit {code}\n",
                log.display(),
                log.display()
            ),
        )
        .expect("script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
        path
    }

    fn tools(dir: &Path, says: &str, code: i32) -> Tools {
        Tools {
            tmutil: fake(dir, "tmutil", says, code),
            mount_apfs: fake(dir, "mount_apfs", "", code),
            umount: fake(dir, "umount", "", code),
            volume: "/the/volume".into(),
        }
    }

    #[test]
    fn each_command_gets_the_arguments_the_helper_builds_and_an_environment_of_nothing_but_the_path() {
        let dir = tempfile::tempdir().expect("dir");
        let t = tools(dir.path(), "NOTE: purgeable\nCreated local snapshot with date: 2026-12-07-103045", 0);
        assert_eq!(t.take_snapshot().as_deref(), Ok("2026-12-07-103045"));
        t.mount("2026-12-07-103045", Path::new("/run/u/1")).expect("mount");
        t.unmount(Path::new("/run/u/1")).expect("unmount");
        t.delete_snapshot("2026-12-07-103045").expect("delete");
        let log = std::fs::read_to_string(dir.path().join("log")).expect("log");
        let calls: Vec<&str> =
            log.lines().filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase()) && !l.contains('=')).collect();
        assert_eq!(
            calls,
            [
                "tmutil localsnapshot",
                "mount_apfs -s com.apple.TimeMachine.2026-12-07-103045.local -o rdonly,nobrowse /the/volume /run/u/1",
                "umount /run/u/1",
                "tmutil deletelocalsnapshots 2026-12-07-103045",
            ]
        );
        let variables: std::collections::BTreeSet<&str> = log.lines().filter(|l| l.contains('=')).collect();
        // `env` itself may add `_` or `PWD`/`SHLVL` of the shell; nothing of the caller's environment is there.
        for line in &variables {
            let name = line.split('=').next().unwrap_or("");
            assert!(["PATH", "PWD", "SHLVL", "_", "OLDPWD"].contains(&name), "{line}");
        }
        assert!(variables.contains("PATH=/usr/bin:/bin:/usr/sbin:/sbin"));
    }

    #[test]
    fn a_snapshot_whose_date_is_not_one_is_refused_and_a_refusal_for_want_of_access_is_told_from_any_other() {
        let dir = tempfile::tempdir().expect("dir");
        for says in ["", "Created local snapshot with date: ../../x", "Created local snapshot with date: 2026-12-07"] {
            assert!(tools(dir.path(), says, 0).take_snapshot().is_err(), "{says}");
        }
        let failed = tools(dir.path(), "", 1).mount("2026-12-07-103045", Path::new("/m")).expect_err("exit 1");
        assert!(failed.needs_full_disk_access, "the words `Operation not permitted`");
        let missing = Tools { umount: dir.path().join("nothing"), ..tools(dir.path(), "", 0) };
        assert!(!missing.unmount(Path::new("/m")).expect_err("no program").needs_full_disk_access);
    }

    #[test]
    fn a_command_that_does_not_end_in_its_time_is_killed_and_is_a_failure() {
        let dir = tempfile::tempdir().expect("dir");
        let slow = dir.path().join("slow");
        std::fs::write(&slow, "#!/bin/sh\nexec sleep 30\n").expect("script");
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let started = Instant::now();
        let ended = run(&slow, &[], Duration::from_millis(200));
        assert!(ended.is_err() && started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = tempfile::tempdir().expect("dir");
        let report = dir.path().join("report");
        let leak = Leak::new();
        let script = leak.script(&report);
        let ended = run(Path::new("/bin/sh"), &[OsStr::new("-c"), script.as_ref()], Duration::from_secs(20));
        assert!(ended.expect("ran").success);
        assert_free(&report, "a snapshot tool");
    }
}
