//! `preserve-helper`: the root launch daemon of a Mac that takes, mounts and removes APFS snapshots for the person's
//! `preserve`, reached over XPC by that program only (`adr/mac-snapshots-through-a-root-helper.md`). It reads no
//! argument, no setting and no variable of its surroundings. Everything it does is in `p_reserve_core::snapshot`.

#[cfg(target_os = "macos")]
fn main() {
    p_reserve_core::snapshot::daemon::run()
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("preserve-helper: this program is for macOS: it takes APFS snapshots");
    std::process::ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use p_reserve_core::snapshot::protocol::{HELPER_IDENTIFIER, HELPER_PROGRAM};

    /// The property list the package installs is the one the constants describe: one label, the program where the package
    /// puts it, and one Mach service of the same name; nothing that starts the helper by itself.
    const PLIST: &str = include_str!("../mac/package/de.c-it-work.procession.preserve.helper.plist");

    #[test]
    fn the_launch_daemons_property_list_names_the_helper_its_program_and_its_one_service_and_starts_nothing_by_itself()
    {
        let key = |name: &str, value: &str| format!("<key>{name}</key>\n\t<string>{value}</string>");
        assert!(PLIST.contains(&key("Label", HELPER_IDENTIFIER)));
        assert!(PLIST.contains(&key("Program", HELPER_PROGRAM)));
        assert!(PLIST.contains(&format!("<key>{HELPER_IDENTIFIER}</key>\n\t\t<true/>")), "its Mach service");
        for forbidden in ["RunAtLoad", "KeepAlive", "StartInterval", "WatchPaths", "UserName", "EnvironmentVariables"] {
            assert!(!PLIST.contains(forbidden), "{forbidden}");
        }
    }
}
