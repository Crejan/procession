//! `/etc/p-layer.toml`. Every key is optional.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Deserializer};

pub const DEFAULT_PATH: &str = "/etc/p-layer.toml";

/// The shortest `sample_interval` accepted.
pub const MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The Unix socket of the daemon.
    pub socket: PathBuf,
    /// The read-only TCP listener; off when absent. Loopback only.
    pub listen: Option<SocketAddr>,
    /// Read and checked; nothing uses it before tuning is built.
    pub admin_group: String,
    /// Read and checked; nothing uses it before tuning is built.
    pub max_user_priority: u8,
    #[serde(deserialize_with = "duration")]
    pub sample_interval: Duration,
    /// Read and checked; nothing uses it before debug wrappers are built.
    pub debug_wrapper: Vec<DebugWrapper>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugWrapper {
    pub id: String,
    pub command: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            socket: "/run/p-layer/p-layer.sock".into(),
            listen: None,
            admin_group: "wheel".into(),
            max_user_priority: 90,
            sample_interval: Duration::from_secs(1),
            debug_wrapper: Vec::new(),
        }
    }
}

fn duration<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    let s = String::deserialize(d)?;
    humantime::parse_duration(&s).map_err(|_| serde::de::Error::custom("not a duration such as \"1s\""))
}

impl Config {
    /// What the keys must satisfy beyond their type.
    ///
    /// # Errors
    /// The key and what is wrong with it; only `sample_interval` names its value.
    pub fn validate(&self) -> Result<(), String> {
        if self.listen.is_some_and(|a| !a.ip().is_loopback()) {
            return Err("listen: only a loopback address; the TCP listener has no peer identity".into());
        }
        if !(1..=99).contains(&self.max_user_priority) {
            return Err("max_user_priority: a realtime priority is 1 to 99".into());
        }
        if self.sample_interval < MIN_SAMPLE_INTERVAL {
            return Err(format!(
                "sample_interval: {} is under the floor of {}",
                humantime::format_duration(self.sample_interval),
                humantime::format_duration(MIN_SAMPLE_INTERVAL)
            ));
        }
        Ok(())
    }

    /// Reads and validates the file at `path`. A missing file gives the defaults, unless the path was
    /// given on the command line (`explicit`).
    ///
    /// # Errors
    /// What p-ermit refuses about the file, or [`Config::validate`], prefixed with the path.
    pub fn load(path: &Path, explicit: bool) -> Result<Self, String> {
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let cfg = match p_ermit::settings::read_toml_optional::<Self>(path).map_err(|e| at(&e))? {
            Some(cfg) => cfg,
            None if explicit => return Err(at(&"no such file")),
            None => Self::default(),
        };
        cfg.validate().map_err(|e| at(&e))?;
        Ok(cfg)
    }
}
