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
        Source::StatusFile => format!("the running p-usher's {}", usher::status_path(&Root::system()).display()),
        Source::Config => format!("allowed_cpus in {}", usher::CONFIG_PATH),
        Source::SysfsIsolated => "/sys/devices/system/cpu/isolated, p-usher's default".to_owned(),
    };
    let would = match a.mode {
        Mode::Enforce => "move",
        Mode::Report => "report",
    };
    Err(Error::Refused(format!(
        "an RT priority on CPUs {affinity}: p-usher's allowed set is {} (from {source}), and p-usher would {would} \
         the thread",
        a.cpus
    )))
}

/// p-usher's allowed set on this host: the running daemon's status file, else its file read as p-usher reads it
/// with the CPU files from `root`.
fn allowed_set(root: &Root, config: &Path) -> Result<AllowedSet, Error> {
    let failed = |e: p_roc::Error| Error::Failed(format!("p-usher's allowed set: {e}"));
    if let Some(a) = usher::from_status(root).map_err(failed)? {
        return Ok(a);
    }
    let keys: Option<usher::Keys> = p_ermit::settings::read_toml_optional(config)
        .map_err(|e| Error::Config { path: config.display().to_string(), detail: e.to_string() })?;
    usher::from_config(root, keys.as_ref()).map_err(failed)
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

    #[test]
    fn rt_priority_outside_the_allowed_set_is_refused_naming_set_source_and_mode() {
        let a = |cpus: &str, source, mode| AllowedSet { cpus: set(cpus), source, mode };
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
    }

    #[test]
    fn rt_priority_is_not_refused_while_the_allowed_set_is_empty() {
        let a = AllowedSet { cpus: CpuSet::new(), source: Source::SysfsIsolated, mode: Mode::Enforce };
        assert!(check_placement(&set("0-3"), &a).is_ok());
    }

    #[test]
    fn the_running_daemon_s_status_file_wins_over_p_usher_s_file() {
        let t = tempfile::tempdir().unwrap();
        let cpu = t.path().join("sys/devices/system/cpu");
        std::fs::create_dir_all(&cpu).unwrap();
        std::fs::write(cpu.join("online"), "0-11\n").unwrap();
        std::fs::write(cpu.join("isolated"), "4-7\n").unwrap();
        let root =
            Root::new(t.path().join("proc"), t.path().join("sys"), t.path().join("dev")).with_run(t.path().join("run"));
        let config = t.path().join("p-usher.toml");
        std::fs::write(&config, "allowed_cpus = \"8-11\"\n").unwrap();
        std::fs::set_permissions(&config, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        assert_eq!(allowed_set(&root, &config).unwrap().source, Source::Config);

        std::fs::create_dir_all(usher::status_path(&root).parent().unwrap()).unwrap();
        std::fs::write(usher::status_path(&root), r#"{"mode":"report","allowed":"2-3"}"#).unwrap();
        let a = allowed_set(&root, &config).unwrap();
        assert_eq!((a.cpus, a.source, a.mode), (set("2-3"), Source::StatusFile, Mode::Report));

        std::fs::write(usher::status_path(&root), "{}").unwrap();
        assert_eq!(allowed_set(&root, &config).unwrap_err().exit_code(), 3);
    }
}
