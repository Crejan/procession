//! The checks on `--cpu` and `--priority` that need no measurement. On macOS both are refused. On Linux an RT
//! priority is refused for a thread whose affinity reaches outside p-usher's allowed set, since p-usher would move
//! (or in report mode report) the thread mid-measurement.

use std::path::Path;

use p_roc::usher::{self, AllowedSet, Mode, Source};
use p_roc::{CpuSet, Root};

use crate::error::Error;

/// Refuses an RT thread whose `affinity` is not inside `a`, naming the set, where it came from and the mode. An
/// empty set is no refusal: p-usher then evaluates no thread.
///
/// # Errors
/// [`Error::Refused`].
pub fn check_placement(affinity: &CpuSet, a: &AllowedSet) -> Result<(), Error> {
    if a.cpus.is_empty() || affinity.difference(&a.cpus).is_empty() {
        return Ok(());
    }
    let source = match a.source {
        Source::StatusFile => {
            format!("p-usher's last used configuration, {}", usher::status_path(&Root::system()).display())
        }
        Source::Config => format!("allowed_cpus in {}", usher::CONFIG_PATH),
        Source::SysfsIsolated => "/sys/devices/system/cpu/isolated, p-usher's default".to_owned(),
    };
    let would = match a.mode {
        Mode::Enforce => "move",
        Mode::Report => "report",
    };
    let fault = a.faulty_status_file.as_ref().map(|f| format!("; the status file is faulty and was skipped: {f}"));
    Err(Error::Refused(format!(
        "an RT priority on CPUs {affinity}: p-usher's allowed set is {} (from {source}), and p-usher would {would} \
         the thread{}",
        a.cpus,
        fault.unwrap_or_default()
    )))
}

/// p-usher's allowed set on this host: its status file when well-formed, else its file read as p-usher reads it
/// with the CPU files from `root`.
fn allowed_set(root: &Root, config: &Path) -> Result<AllowedSet, Error> {
    usher::allowed_set(
        root,
        || {
            p_ermit::settings::read_toml_optional(config)
                .map_err(|e| Error::Config { path: config.display().to_string(), detail: e.to_string() })
        },
        |e| Error::Failed(format!("p-usher's allowed set: {e}")),
    )
}

/// The checks for the options of `stat` (and later `bench`).
///
/// # Errors
/// [`Error::Refused`] on macOS for either option; on Linux for an RT priority that [`check_placement`] refuses.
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
        check_placement(&affinity, &allowed_set(&Root::system(), Path::new(usher::CONFIG_PATH))?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(s: &str) -> CpuSet {
        CpuSet::parse_list(s).unwrap()
    }

    fn a(cpus: &str, source: Source, mode: Mode) -> AllowedSet {
        AllowedSet { cpus: set(cpus), source, mode, faulty_status_file: None }
    }

    #[test]
    fn rt_priority_outside_the_allowed_set_is_refused_naming_set_source_and_mode() {
        for source in [Source::StatusFile, Source::Config, Source::SysfsIsolated] {
            for mode in [Mode::Enforce, Mode::Report] {
                assert!(check_placement(&set("8"), &a("8-15", source, mode)).is_ok());
                assert!(check_placement(&set("8-15"), &a("8-15", source, mode)).is_ok());
                let e = check_placement(&set("7-8"), &a("8-15", source, mode)).unwrap_err();
                assert_eq!(e.exit_code(), 4);
                assert!(e.to_string().contains("allowed set is 8-15 (from "), "{e}");
            }
        }
        let e = check_placement(&set("7"), &a("8", Source::StatusFile, Mode::Report)).unwrap_err().to_string();
        assert!(e.contains("/run/p-usher/state.json") && e.contains("would report"), "{e}");
        let faulty = AllowedSet { faulty_status_file: Some("bad".into()), ..a("8", Source::Config, Mode::Enforce) };
        let e = check_placement(&set("7"), &faulty).unwrap_err().to_string();
        assert!(e.contains("status file is faulty and was skipped: bad"), "{e}");
    }

    #[test]
    fn rt_priority_is_not_refused_while_the_allowed_set_is_empty() {
        assert!(check_placement(&set("0-3"), &a("", Source::SysfsIsolated, Mode::Enforce)).is_ok());
    }
}
