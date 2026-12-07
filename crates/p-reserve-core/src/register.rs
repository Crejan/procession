//! fundament's restore-test register: one line per run of `verify`, appended to a file that also holds the lines a
//! person writes after a test by hand.
//!
//! `<date> | auto: <how> out of <target> | <n>s | ok|fail | <notes>`
//!
//! What reads the file takes the date from the first field and `ok` or `fail` from the fourth. `ok` is said only where
//! something was verified and nothing failed: a run that proved nothing must not look like a test.

use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::text::{for_log, shown};

/// What one run of the restore test did, as its line says it.
#[derive(Debug, Default)]
pub struct Run<'a> {
    /// Whether a dump source was among the pairs, and whether a tree was.
    pub dumps: bool,
    pub trees: bool,
    /// The targets of the pairs, each named once.
    pub targets: Vec<&'a str>,
    pub seconds: u64,
    pub verified: usize,
    pub skipped: usize,
    /// The source and the reason of each pair that failed.
    pub failed: Vec<(&'a str, &'a str)>,
}

impl Run<'_> {
    /// The line for `date` (`YYYY-MM-DD`), without its line break; it holds none.
    pub fn line(&self, date: &str) -> String {
        let how = match (self.dumps, self.trees) {
            (true, true) => "restored and listed and sha256 round-trip",
            (true, false) => "restored and listed",
            _ => "sha256 round-trip",
        };
        // `restic:<name>`: the words fundament's own program writes for a repository
        let targets: Vec<String> = self.targets.iter().map(|name| format!("restic:{}", shown(name))).collect();
        let ok = self.verified > 0 && self.failed.is_empty();
        let mut line = format!(
            "{date} | auto: {how} out of {} | {}s | {} | {} verified, {} failed, {} skipped",
            targets.join(", "),
            self.seconds.max(1),
            if ok { "ok" } else { "fail" },
            self.verified,
            self.failed.len(),
            self.skipped,
        );
        if self.verified == 0 {
            line.push_str(" - nothing was verified");
        }
        for (source, why) in &self.failed {
            line.push_str(&format!(" - {}: {}", shown(source), for_log(why)));
        }
        line
    }
}

/// Append `line` and a line break to `file`, which is made where it is not there. A last line without its break (one
/// written by hand) is ended first, so that the two do not run into one.
pub fn append(file: &Path, line: &str) -> io::Result<()> {
    let mut register = OpenOptions::new().read(true).append(true).create(true).open(file)?;
    let mut text = String::new();
    if register.metadata()?.len() > 0 {
        let mut last = [0];
        register.seek(SeekFrom::End(-1))?;
        register.read_exact(&mut last)?;
        if last != *b"\n" {
            text.push('\n');
        }
    }
    text.push_str(line);
    text.push('\n');
    // one write, so that two runs that end at once do not mix their lines
    register.write_all(text.as_bytes())
}

/// The date at `unix_secs` in the local time zone, `YYYY-MM-DD`; `None` where the system cannot tell.
pub fn local_date(unix_secs: u64) -> Option<String> {
    let time = libc::time_t::try_from(unix_secs).ok()?;
    // SAFETY: `tm` is plain data for which all zeroes is a value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live values of the types the call expects, and it writes only into `tm`.
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return None;
    }
    Some(format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_register_line_says_ok_only_for_a_proof_without_a_failure_and_stays_one_line() {
        let outcome = |line: &str| line.split('|').nth(3).unwrap().trim().to_owned();
        let mut run = Run { dumps: true, targets: vec!["chat"], verified: 1, ..Run::default() };
        assert_eq!(
            run.line("2026-12-07"),
            "2026-12-07 | auto: restored and listed out of restic:chat | 1s | ok | 1 verified, 0 failed, 0 skipped"
        );
        run.skipped = 1;
        assert_eq!(outcome(&run.line("d")), "ok");
        run.failed = vec![("chat", "two\nlines \u{2028}and | a bar"), ("other", "gone")];
        let line = run.line("2026-12-07");
        assert_eq!(outcome(&line), "fail", "{line}");
        assert!(!line.contains('\n') && !line.contains('\u{2028}'), "{line}");
        assert!(line.contains(" - chat: two") && line.ends_with(" - other: gone"), "{line}");
        // nothing proved is not a pass, whether or not something failed
        let nothing = Run { trees: true, targets: vec!["a", "b"], seconds: 90, skipped: 2, ..Run::default() };
        assert_eq!(
            nothing.line("2026-12-07"),
            "2026-12-07 | auto: sha256 round-trip out of restic:a, restic:b | 90s | fail | 0 verified, 0 failed, \
             2 skipped - nothing was verified"
        );
    }

    #[test]
    fn a_line_is_appended_after_what_is_there_even_without_its_line_break() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("restore-tests.log");
        append(&file, "first").unwrap();
        append(&file, "second").unwrap();
        OpenOptions::new().append(true).open(&file).unwrap().write_all(b"by hand").unwrap();
        append(&file, "third").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "first\nsecond\nby hand\nthird\n");
    }
}
