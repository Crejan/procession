//! A process's resource limits: `/proc/<pid>/limits`.
//!
//! The file is a header line, then one line per limit: the name (it contains spaces), the soft and the hard
//! value (a number or `unlimited`), and a unit that some limits lack. The kernel pads the columns with
//! `printf("%-25s %-20s %-20s %-10s")`.
//!
//! A line is parsed from the right: the last word is the unit when it is neither a number nor `unlimited`, then
//! come the hard and the soft value; the rest is the name. The header's column positions are not used: a name
//! longer than its column pushes the later columns to the right, and a missing unit leaves only blanks. Neither
//! a fixed list nor an order of limits is assumed.

use serde::Serialize;

use crate::error::Error;
use crate::root::{Root, read};

/// One value of a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    /// `unlimited`.
    Unlimited,
    /// A number, in the limit's unit.
    Finite(u64),
}

impl Value {
    /// The number, `None` for unlimited.
    #[must_use]
    pub fn finite(self) -> Option<u64> {
        match self {
            Self::Finite(n) => Some(n),
            Self::Unlimited => None,
        }
    }
}

/// A limit's soft and hard value and its unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Limit {
    /// The value the kernel enforces.
    pub soft: Value,
    /// The ceiling the soft value can be raised to.
    pub hard: Value,
    /// The unit column (`bytes`, `us`, ...); `None` when the line has none.
    pub unit: Option<String>,
}

/// The limits of one process, in the order of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Limits {
    /// Each limit by the name the kernel prints (`Max locked memory`), also those this version does not know.
    pub entries: Vec<(String, Limit)>,
}

impl Limits {
    /// The limit printed under `name`, the first when the name is there twice.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Limit> {
        self.entries.iter().find(|(n, _)| n == name).map(|(_, l)| l)
    }

    /// `Max realtime priority` (`RLIMIT_RTPRIO`).
    #[must_use]
    pub fn rtprio(&self) -> Option<&Limit> {
        self.get("Max realtime priority")
    }

    /// `Max nice priority` (`RLIMIT_NICE`), as the kernel prints it: `20 - nice`, not the nice value.
    #[must_use]
    pub fn nice(&self) -> Option<&Limit> {
        self.get("Max nice priority")
    }

    /// `Max realtime timeout` (`RLIMIT_RTTIME`), in microseconds.
    #[must_use]
    pub fn rttime(&self) -> Option<&Limit> {
        self.get("Max realtime timeout")
    }

    /// `Max locked memory` (`RLIMIT_MEMLOCK`), in bytes.
    #[must_use]
    pub fn memlock(&self) -> Option<&Limit> {
        self.get("Max locked memory")
    }
}

fn value(word: &str) -> Option<Value> {
    if word == "unlimited" { Some(Value::Unlimited) } else { word.parse().ok().map(Value::Finite) }
}

fn parse_line(line: &str) -> Option<(String, Limit)> {
    let mut words: Vec<&str> = line.split_whitespace().collect();
    let unit = match words.last() {
        Some(w) if value(w).is_none() => words.pop().map(str::to_string),
        _ => None,
    };
    let hard = value(words.pop()?)?;
    let soft = value(words.pop()?)?;
    if words.is_empty() {
        return None;
    }
    Some((words.join(" "), Limit { soft, hard, unit }))
}

/// Parses the text of `/proc/<pid>/limits`.
///
/// # Errors
/// When the header is missing, or a line does not have a name, a soft and a hard value; the error names the line.
pub fn parse(s: &str) -> Result<Limits, Error> {
    let mut lines = s.lines();
    if !lines.next().is_some_and(|h| h.trim_start().starts_with("Limit")) {
        return Err(Error::parse("limits", "missing header line"));
    }
    let mut entries = Vec::new();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        entries.push(parse_line(line).ok_or_else(|| Error::parse("limits", format!("cannot parse line {line:?}")))?);
    }
    Ok(Limits { entries })
}

/// Reads `/proc/<pid>/limits` under `root`.
///
/// # Errors
/// When the file cannot be read: [`Error::is_gone`] holds for a process that exited, [`Error::is_denied`] for
/// one whose file the caller may not read; or when it cannot be parsed.
pub fn read_limits(root: &Root, pid: i32) -> Result<Limits, Error> {
    parse(&read(&root.proc.join(pid.to_string()).join("limits"))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The three files are written by hand from the kernel's format, not captured from a running system.
    const DEFAULTS: &str = "\
Limit                     Soft Limit           Hard Limit           Units
Max cpu time              unlimited            unlimited            seconds
Max file size             unlimited            unlimited            bytes
Max data size             unlimited            unlimited            bytes
Max stack size            8388608              unlimited            bytes
Max core file size        0                    unlimited            bytes
Max resident set          unlimited            unlimited            bytes
Max processes             63704                63704                processes
Max open files            1024                 524288               files
Max locked memory         65536                65536                bytes
Max address space         unlimited            unlimited            bytes
Max file locks            unlimited            unlimited            locks
Max pending signals       63704                63704                signals
Max msgqueue size         819200               819200               bytes
Max nice priority         0                    0
Max realtime priority     0                    0
Max realtime timeout      unlimited            unlimited            us
";
    const RT: &str = "\
Limit                     Soft Limit           Hard Limit           Units
Max locked memory         65536                65536                bytes
Max nice priority         0                    0
Max realtime priority     50                   99
Max realtime timeout      200000               unlimited            us
";
    const UNLIMITED: &str = "\
Limit                     Soft Limit           Hard Limit           Units
Max locked memory         unlimited            unlimited            bytes
Max nice priority         unlimited            unlimited
Max realtime priority     unlimited            unlimited
Max realtime timeout      unlimited            unlimited            us
";

    fn pair(l: Option<&Limit>) -> (Value, Value) {
        let l = l.unwrap();
        (l.soft, l.hard)
    }

    #[test]
    fn the_four_typed_limits_are_read_with_their_soft_and_hard_values() {
        use Value::{Finite, Unlimited};
        let d = parse(DEFAULTS).unwrap();
        assert_eq!(pair(d.rtprio()), (Finite(0), Finite(0)));
        assert_eq!(pair(d.nice()), (Finite(0), Finite(0)));
        assert_eq!(pair(d.rttime()), (Unlimited, Unlimited));
        assert_eq!(pair(d.memlock()), (Finite(65536), Finite(65536)));
        let r = parse(RT).unwrap();
        assert_eq!(pair(r.rtprio()), (Finite(50), Finite(99)));
        assert_eq!(pair(r.rttime()), (Finite(200_000), Unlimited));
        let u = parse(UNLIMITED).unwrap();
        for l in [u.rtprio(), u.nice(), u.rttime(), u.memlock()] {
            assert_eq!(pair(l), (Unlimited, Unlimited));
        }
    }

    #[test]
    fn unlimited_is_not_a_number() {
        assert_eq!(Value::Unlimited.finite(), None);
        assert_eq!(Value::Finite(0).finite(), Some(0));
    }

    #[test]
    fn a_name_with_spaces_and_a_line_without_a_unit_parse() {
        let d = parse(DEFAULTS).unwrap();
        assert_eq!(d.rtprio().unwrap().unit, None);
        assert_eq!(d.memlock().unwrap().unit.as_deref(), Some("bytes"));
        assert_eq!(d.rttime().unwrap().unit.as_deref(), Some("us"));
    }

    #[test]
    fn an_unknown_limit_name_is_kept_and_a_long_name_does_not_shift_the_columns() {
        let s = "Limit  Soft Limit  Hard Limit  Units\nMax some new thing longer than its column 7 unlimited widgets\n";
        let l = parse(s).unwrap();
        let got = l.get("Max some new thing longer than its column").unwrap();
        assert_eq!((got.soft, got.hard, got.unit.as_deref()), (Value::Finite(7), Value::Unlimited, Some("widgets")));
    }

    #[test]
    fn a_broken_line_is_an_error_naming_it() {
        for bad in ["Max nice priority 0", "Max nice priority x y", "0 0"] {
            let e = parse(&format!("Limit Soft Limit Hard Limit Units\n{bad}\n")).unwrap_err();
            assert!(e.to_string().contains(bad), "{bad:?}: {e}");
        }
        assert!(parse("").is_err());
    }

    #[test]
    fn a_missing_file_is_the_vanished_process_error_and_not_a_denied_one() {
        let t = tempfile::tempdir().unwrap();
        let root = Root::new(t.path().join("proc"), t.path().join("sys"), t.path().join("dev"));
        let e = read_limits(&root, 4242).unwrap_err();
        assert!(e.is_gone() && !e.is_denied());
        std::fs::create_dir_all(root.proc.join("7")).unwrap();
        std::fs::write(root.proc.join("7/limits"), RT).unwrap();
        assert_eq!(read_limits(&root, 7).unwrap().rtprio().unwrap().soft, Value::Finite(50));
    }

    #[test]
    fn a_permission_error_is_denied_and_not_gone() {
        let e = Error::io("/proc/1/limits", std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(e.is_denied() && !e.is_gone());
    }
}
