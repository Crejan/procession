//! p-usher's allowed set A, as p-usher computes it from the same files: `allowed_cpus` from `/etc/p-usher.toml` if
//! the key is there, else `/sys/devices/system/cpu/isolated`; then the online part of it.
//!
//! p-roc has no TOML parser. The caller reads the file into [`Keys`] the way p-usher reads its own
//! (`p_ermit::settings::read_toml_optional`) and passes the result, `None` for a missing file, to [`allowed_set`].
//! [`Keys`] ignores every other key of p-usher's file and refuses an `allowed_cpus` that p-usher refuses.
//!
//! Says nothing about a p-usher started with another `--config`.

use serde::{Deserialize, Deserializer, Serialize};

use crate::cpus;
use crate::cpuset::CpuSet;
use crate::error::Error;
use crate::root::Root;

/// p-usher's default configuration file.
pub const CONFIG_PATH: &str = "/etc/p-usher.toml";

/// p-usher's `mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Moves threads.
    Enforce,
    /// Reports only; moves nothing.
    Report,
}

/// The keys of p-usher's file that decide A. Unknown keys are ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Keys {
    /// `allowed_cpus`, a CPU list.
    #[serde(deserialize_with = "cpu_list")]
    pub allowed_cpus: Option<CpuSet>,
    /// `mode`, when the key is there.
    pub mode: Option<Mode>,
}

fn cpu_list<'de, D: Deserializer<'de>>(d: D) -> Result<Option<CpuSet>, D::Error> {
    let s = String::deserialize(d)?;
    CpuSet::parse_list(&s).map(Some).map_err(serde::de::Error::custom)
}

/// Where A came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// `allowed_cpus` in the file.
    Config,
    /// `/sys/devices/system/cpu/isolated`.
    SysfsIsolated,
}

/// A and the facts beside it that each tool weighs itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AllowedSet {
    /// The online part of A.
    pub cpus: CpuSet,
    /// Where A came from.
    pub source: Source,
    /// Whether the configuration file exists.
    pub config_file: bool,
    /// `mode` from the file, when the key is there (p-usher's default is enforce).
    pub mode: Option<Mode>,
}

/// A from `keys` (`None`: no configuration file) and the CPU files under `root`.
///
/// # Errors
/// When `online`, or `isolated` where it is needed, cannot be read or parsed.
pub fn allowed_set(root: &Root, keys: Option<&Keys>) -> Result<AllowedSet, Error> {
    let online = cpus::online(root)?;
    let (wanted, source) = match keys.and_then(|k| k.allowed_cpus.clone()) {
        Some(set) => (set, Source::Config),
        None => (cpus::sysfs_isolated(root)?, Source::SysfsIsolated),
    };
    Ok(AllowedSet {
        cpus: wanted.intersection(&online),
        source,
        config_file: keys.is_some(),
        mode: keys.and_then(|k| k.mode),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_set_is_the_online_part_of_allowed_cpus_else_of_sysfs_isolated() {
        let t = tempfile::tempdir().unwrap();
        let cpu = t.path().join("sys/devices/system/cpu");
        std::fs::create_dir_all(&cpu).unwrap();
        std::fs::write(cpu.join("online"), "0-11\n").unwrap();
        std::fs::write(cpu.join("isolated"), "4-7\n").unwrap();
        let root = Root::new(t.path().join("proc"), t.path().join("sys"), t.path().join("dev"));
        let set = |s: &str| CpuSet::parse_list(s).unwrap();

        let keys = Keys { allowed_cpus: Some(set("8-15")), mode: Some(Mode::Report) };
        let a = allowed_set(&root, Some(&keys)).unwrap();
        assert_eq!(
            a,
            AllowedSet { cpus: set("8-11"), source: Source::Config, config_file: true, mode: Some(Mode::Report) }
        );

        let a = allowed_set(&root, Some(&Keys::default())).unwrap();
        assert_eq!((a.cpus, a.source, a.config_file, a.mode), (set("4-7"), Source::SysfsIsolated, true, None));

        let a = allowed_set(&root, None).unwrap();
        assert_eq!((a.cpus, a.source, a.config_file), (set("4-7"), Source::SysfsIsolated, false));
    }
}
