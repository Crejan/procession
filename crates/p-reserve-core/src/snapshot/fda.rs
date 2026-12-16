//! Full Disk Access, checked and explained (`adr/mac-snapshots-through-a-root-helper.md`, points 11 to 13).
//!
//! macOS shields Mail, Messages, Safari and the protected folders from every program the person has not granted Full
//! Disk Access (System Settings, Privacy and Security). A backup without it has gaps the person did not choose, so the
//! daemon checks before a run, and anew for each `status`, by opening one shielded file read-only and closing it
//! unread, and the front ends say what the answer means. The check tests the process as it runs: macOS judges the responsible process, so preserve started
//! by its launch agent is judged itself and preserve started in Terminal is judged as Terminal.

use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::ledger::Cause;

/// The file the check opens: the system's privacy database, which exists on every Mac and which only a process with
/// Full Disk Access may open. Whether it is the right one on each macOS version is hand check H8.
pub const PROBE: &str = "/Library/Application Support/com.apple.TCC/TCC.db";

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// The file opened.
    Granted,
    /// macOS refused the open for want of the grant.
    Missing,
    /// The check cannot tell: the file is not there, or the open failed in another way.
    Unknown,
}

impl Access {
    /// The code a front end shows.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Access::Granted => "granted",
            Access::Missing => "missing",
            Access::Unknown => "unknown",
        }
    }
}

/// The probe of a Mac.
#[must_use]
pub fn system_probe() -> PathBuf {
    PROBE.into()
}

/// Opens `probe` read-only and closes it unread.
#[must_use]
pub fn check(probe: &Path) -> Access {
    match File::open(probe) {
        Ok(_) => Access::Granted,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Access::Missing,
        Err(_) => Access::Unknown,
    }
}

/// What a ledger cause means to the person and what to do about it, for the command line and the apps; `None` for a
/// cause that needs no explanation beyond its name.
#[must_use]
pub fn explain(cause: Cause) -> Option<&'static str> {
    match cause {
        Cause::NoFileAccess => Some(
            "preserve has no Full Disk Access, so a backup would leave out what macOS shields (Mail, Messages, \
             Safari, protected folders). Grant it: System Settings, Privacy and Security, Full Disk Access, add \
             /usr/local/bin/preserve",
        ),
        Cause::HelperNeedsFileAccess => Some(
            "the snapshot helper needs Full Disk Access too. Grant it: System Settings, Privacy and Security, Full \
             Disk Access, add /usr/local/libexec/preserve/preserve-helper",
        ),
        Cause::HelperUnreachable => Some(
            "the snapshot helper does not answer: it comes with the package and is started by launchd; reinstall the \
             package if it is missing",
        ),
        Cause::NoBackup => Some("pledge keeps no backup target from the site: the site has stated no backup for you"),
        Cause::Unavailable => Some("pledge has no backup target it can give: ask pledge, whose log says why"),
        Cause::Refused => Some("pledge does not give preserve its backup target"),
        Cause::PledgeUnreachable => Some("pledge does not answer: it is not running"),
        Cause::OwnSignature => Some(
            "preserve's own code signature does not read as a release's or could not be read: install the release's \
             package again",
        ),
        Cause::ExcludesRefused => Some(
            "~/.backup_excludes cannot be used, so nothing was stored (preserve does not fall back to the default \
             list). Fix the file or remove it: it is yours alone to write, a regular file of at most 64 KiB, one \
             pattern per line, and no line starts with `!`",
        ),
        Cause::HelperRefused | Cause::Interrupted => None,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_file_that_opens_is_granted_one_macos_refuses_is_missing_and_one_that_is_not_there_is_unknown() {
        let dir = tempfile::tempdir().expect("dir");
        let there = dir.path().join("probe");
        std::fs::write(&there, "x").expect("file");
        assert_eq!(check(&there), Access::Granted);
        assert_eq!(check(&dir.path().join("nothing")), Access::Unknown);
        std::fs::set_permissions(&there, std::fs::Permissions::from_mode(0o000)).expect("mode");
        // Root opens anything: the refusal is only seen by a user.
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(check(&there), Access::Missing);
        }
    }

    #[test]
    fn the_codes_are_the_three_the_record_names() {
        let names = [Access::Granted, Access::Missing, Access::Unknown].map(Access::name);
        assert_eq!(names, ["granted", "missing", "unknown"]);
        assert!(explain(Cause::NoFileAccess).is_some_and(|words| words.contains("Full Disk Access")));
    }
}
