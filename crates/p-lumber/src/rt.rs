//! The checks on `--cpu` and `--priority` that need no measurement. On macOS both are refused. On Linux an RT
//! priority is refused for a thread whose affinity reaches outside p-usher's allowed set, since p-usher would move
//! the thread mid-measurement.

use p_roc::CpuSet;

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

/// The checks for the options of `stat` (and later `bench`).
///
/// # Errors
/// [`Error::Refused`] on macOS for either option; on Linux for an RT priority while p-usher's allowed set cannot be
/// read in this build.
pub fn check(cpu: Option<u32>, priority: Option<u8>) -> Result<(), Error> {
    if cfg!(not(target_os = "linux")) {
        if cpu.is_some() || priority.is_some() {
            return Err(Error::Refused("--cpu and --priority (or [stat] cpu and priority) are Linux only".into()));
        }
        return Ok(());
    }
    if priority.is_some() {
        // The reader of p-usher's allowed set is not in p-roc yet; without it check_placement has no set to check.
        return Err(Error::Refused(
            "an RT priority needs p-usher's allowed set, and this build has no reader for it".into(),
        ));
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
    fn rt_priority_outside_the_allowed_set_is_refused_naming_the_set() {
        assert!(check_placement(&set("8"), &set("8-15")).is_ok());
        assert!(check_placement(&set("8-15"), &set("8-15")).is_ok());
        let e = check_placement(&set("7-8"), &set("8-15")).unwrap_err();
        assert_eq!(e.exit_code(), 4);
        assert!(e.to_string().contains("allowed set is 8-15"), "{e}");
        assert!(check_placement(&set("8"), &CpuSet::new()).unwrap_err().to_string().contains("allowed set is empty"));
    }
}
