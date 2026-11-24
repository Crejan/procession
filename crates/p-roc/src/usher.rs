//! p-usher's allowed set A and its mode. From the running daemon's status file `/run/p-usher/state.json` when it
//! exists ([`from_status`]); else as p-usher computes it ([`from_config`]): `allowed_cpus` from `/etc/p-usher.toml`
//! if the key is there, else `/sys/devices/system/cpu/isolated`; then the online part of it.
//!
//! The status file is what the daemon uses, also one started with another `--config`. Nothing in it tells whether
//! the daemon that wrote it still runs.
//!
//! p-roc has no TOML parser. The caller reads the file into [`Keys`] the way p-usher reads its own
//! (`p_ermit::settings::read_toml_optional`) and passes the result, `None` for a missing file, to [`from_config`].
//! [`Keys`] ignores every other key of p-usher's file and refuses an `allowed_cpus` that p-usher refuses.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};

use crate::cpus;
use crate::cpuset::CpuSet;
use crate::error::Error;
use crate::root::Root;

/// p-usher's default configuration file.
pub const CONFIG_PATH: &str = "/etc/p-usher.toml";

/// p-usher's status file, under [`Root::run`].
pub const STATUS_FILE: &str = "p-usher/state.json";

/// p-usher's `mode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Moves threads.
    #[default]
    Enforce,
    /// Reports only; moves nothing.
    Report,
}

/// The keys of p-usher's file that decide A. Unknown keys are ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Keys {
    /// `allowed_cpus`, a CPU list.
    #[serde(deserialize_with = "optional_cpu_list")]
    pub allowed_cpus: Option<CpuSet>,
    /// `mode`, when the key is there.
    pub mode: Option<Mode>,
}

/// The fields of p-usher's status file that decide A. Both are required; the others are ignored.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Status {
    /// `allowed`: the online part of A as the daemon last computed it.
    #[serde(deserialize_with = "cpu_list")]
    pub allowed: CpuSet,
    /// `mode`.
    pub mode: Mode,
}

fn cpu_list<'de, D: Deserializer<'de>>(d: D) -> Result<CpuSet, D::Error> {
    let s = String::deserialize(d)?;
    CpuSet::parse_list(&s).map_err(serde::de::Error::custom)
}

fn optional_cpu_list<'de, D: Deserializer<'de>>(d: D) -> Result<Option<CpuSet>, D::Error> {
    cpu_list(d).map(Some)
}

/// Where A came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The running daemon's status file.
    StatusFile,
    /// `allowed_cpus` in the configuration file.
    Config,
    /// `/sys/devices/system/cpu/isolated`.
    SysfsIsolated,
}

/// A, its mode and where it came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AllowedSet {
    /// The online part of A.
    pub cpus: CpuSet,
    /// Where A came from.
    pub source: Source,
    /// The mode: the status file's, else the file's key, else p-usher's default.
    pub mode: Mode,
}

/// The status file's path under `root`.
#[must_use]
pub fn status_path(root: &Root) -> PathBuf {
    root.run.join(STATUS_FILE)
}

/// A from the status file under `root`; `None` when the file does not exist.
///
/// # Errors
/// When the file exists but cannot be read, is not JSON, or lacks `allowed` or `mode`.
pub fn from_status(root: &Root) -> Result<Option<AllowedSet>, Error> {
    let path = status_path(root);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io(path, e)),
    };
    let s: Status = serde_json::from_slice(&bytes).map_err(|e| Error::parse(path.display().to_string(), e))?;
    Ok(Some(AllowedSet { cpus: s.allowed, source: Source::StatusFile, mode: s.mode }))
}

/// A as p-usher computes it from `keys` (`None`: no configuration file) and the CPU files under `root`.
///
/// # Errors
/// When `online`, or `isolated` where it is needed, cannot be read or parsed.
pub fn from_config(root: &Root, keys: Option<&Keys>) -> Result<AllowedSet, Error> {
    let online = cpus::online(root)?;
    let (wanted, source) = match keys.and_then(|k| k.allowed_cpus.clone()) {
        Some(set) => (set, Source::Config),
        None => (cpus::sysfs_isolated(root)?, Source::SysfsIsolated),
    };
    Ok(AllowedSet { cpus: wanted.intersection(&online), source, mode: keys.and_then(|k| k.mode).unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(s: &str) -> CpuSet {
        CpuSet::parse_list(s).unwrap()
    }

    fn fixture(t: &tempfile::TempDir) -> Root {
        let cpu = t.path().join("sys/devices/system/cpu");
        std::fs::create_dir_all(&cpu).unwrap();
        std::fs::create_dir_all(t.path().join("run/p-usher")).unwrap();
        std::fs::write(cpu.join("online"), "0-11\n").unwrap();
        std::fs::write(cpu.join("isolated"), "4-7\n").unwrap();
        Root::new(t.path().join("proc"), t.path().join("sys"), t.path().join("dev")).with_run(t.path().join("run"))
    }

    #[test]
    fn computed_set_is_the_online_part_of_allowed_cpus_else_of_sysfs_isolated() {
        let t = tempfile::tempdir().unwrap();
        let root = fixture(&t);

        let keys = Keys { allowed_cpus: Some(set("8-15")), mode: Some(Mode::Report) };
        let a = from_config(&root, Some(&keys)).unwrap();
        assert_eq!(a, AllowedSet { cpus: set("8-11"), source: Source::Config, mode: Mode::Report });

        let a = from_config(&root, Some(&Keys::default())).unwrap();
        assert_eq!(a, AllowedSet { cpus: set("4-7"), source: Source::SysfsIsolated, mode: Mode::Enforce });

        let a = from_config(&root, None).unwrap();
        assert_eq!(a, AllowedSet { cpus: set("4-7"), source: Source::SysfsIsolated, mode: Mode::Enforce });
    }

    #[test]
    fn status_file_is_absent_or_read_whole_and_a_broken_one_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        let root = fixture(&t);
        assert_eq!(from_status(&root).unwrap(), None);

        let write = |text: &str| std::fs::write(status_path(&root), text).unwrap();
        write(r#"{"mode":"report","allowed":"9-10","housekeeping":"0-8,11","staleness":{},"events":[]}"#);
        assert_eq!(
            from_status(&root).unwrap(),
            Some(AllowedSet { cpus: set("9-10"), source: Source::StatusFile, mode: Mode::Report })
        );
        for broken in ["", "{", r#"{"mode":"enforce"}"#, r#"{"allowed":"8"}"#, r#"{"mode":"off","allowed":"8"}"#] {
            write(broken);
            assert!(from_status(&root).is_err(), "{broken:?}");
        }
    }
}
