//! The checks on `--cpu` and `--priority` that need no measurement. On macOS both are refused. On Linux an RT
//! priority is refused for a thread whose affinity reaches outside p-usher's allowed set, since p-usher would move
//! the thread mid-measurement.

use std::path::Path;

use p_roc::usher::{self, AllowedSet, Mode};
use p_roc::{CpuSet, Root};

use crate::error::Error;

/// Refuses an RT thread whose `affinity` is not inside `allowed`, naming both sets.
///
/// # Errors
/// [`Error::Refused`].
pub fn check_placement(affinity: &CpuSet, allowed: &CpuSet) -> Result<(), Error> {
    let outside = affinity.difference(allowed);
    if allowed.is_empty() || !outside.is_empty() {
        let allowed = if allowed.is_empty() { "empty".to_owned() } else { allowed.to_string() };
        return Err(Error::Refused(format!(
            "an RT priority on CPUs {affinity}: p-usher's allowed set is {allowed}, and p-usher would move the thread"
        )));
    }
    Ok(())
}

/// [`check_placement`] against `a`. Without p-usher's file, or with `mode = "report"`, the SPEC does not say what
/// holds, so the RT priority is refused.
///
/// # Errors
/// [`Error::Refused`].
pub fn check_against(affinity: &CpuSet, a: &AllowedSet) -> Result<(), Error> {
    if !a.config_file {
        return Err(Error::Refused(format!(
            "an RT priority needs p-usher's allowed set, and {} does not exist",
            usher::CONFIG_PATH
        )));
    }
    if a.mode == Some(Mode::Report) {
        return Err(Error::Refused("an RT priority while p-usher is in report mode is not decided yet".into()));
    }
    check_placement(affinity, &a.cpus)
}

/// p-usher's allowed set on this host: its file read as p-usher reads it, the CPU files from `root`.
fn allowed_set(root: &Root, config: &Path) -> Result<AllowedSet, Error> {
    let keys: Option<usher::Keys> = p_ermit::settings::read_toml_optional(config)
        .map_err(|e| Error::Config { path: config.display().to_string(), detail: e.to_string() })?;
    usher::allowed_set(root, keys.as_ref()).map_err(|e| Error::Failed(format!("p-usher's allowed set: {e}")))
}

/// The checks for the options of `stat` (and later `bench`).
///
/// # Errors
/// [`Error::Refused`] on macOS for either option; on Linux for an RT priority that [`check_against`] refuses.
/// [`Error::Config`] or [`Error::Failed`] when p-usher's allowed set cannot be read.
pub fn check(cpu: Option<u32>, priority: Option<u8>) -> Result<(), Error> {
    if cfg!(not(target_os = "linux")) {
        if cpu.is_some() || priority.is_some() {
            return Err(Error::Refused("--cpu and --priority (or [stat] cpu and priority) are Linux only".into()));
        }
        return Ok(());
    }
    if priority.is_some() {
        let affinity = match cpu {
            Some(c) => CpuSet::from_iter([c]),
            None => p_roc::sys::get_affinity(0).map_err(|e| Error::Failed(format!("reading the affinity: {e}")))?,
        };
        check_against(&affinity, &allowed_set(&Root::system(), Path::new(usher::CONFIG_PATH))?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use p_roc::usher::Source;

    fn set(s: &str) -> CpuSet {
        CpuSet::parse_list(s).unwrap()
    }

    #[test]
    fn rt_priority_outside_the_allowed_set_is_refused_naming_the_set() {
        assert!(check_placement(&set("8"), &set("8-15")).is_ok());
        assert!(check_placement(&set("8-15"), &set("8-15")).is_ok());
        let e = check_placement(&set("7-8"), &set("8-15")).unwrap_err();
        assert_eq!(e.exit_code(), 4);
        assert!(e.to_string().contains("allowed set is 8-15"), "{e}");
        assert!(check_placement(&set("8"), &CpuSet::new()).unwrap_err().to_string().contains("allowed set is empty"));
    }

    #[test]
    fn rt_priority_is_refused_without_p_usher_file_or_in_report_mode() {
        let a = |config_file, mode| AllowedSet { cpus: set("8-15"), source: Source::SysfsIsolated, config_file, mode };
        assert!(check_against(&set("8"), &a(true, None)).is_ok());
        assert!(check_against(&set("8"), &a(true, Some(Mode::Enforce))).is_ok());
        assert_eq!(check_against(&set("8"), &a(false, None)).unwrap_err().exit_code(), 4);
        assert_eq!(check_against(&set("8"), &a(true, Some(Mode::Report))).unwrap_err().exit_code(), 4);
    }
}
