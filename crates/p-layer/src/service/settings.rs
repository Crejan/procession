//! `/etc/player.json`: the service's settings, the broker form of the shared layer (its common members and the `broker`
//! block), those of the service's entry in the broker's list (`url` and `host_cert`, both or neither) and p-layer's own:
//! `daemon_socket` and `host_key`. One JSON object, read under p-act's rules; an unknown member, and so every member of the
//! local form, is refused. `host` has no default: it must be the site file's name for this
//! host, byte for byte, and the system's name is not that by any rule.

use std::path::{Path, PathBuf};

/// Where `player service` reads its settings.
pub const DEFAULT_FILE: &str = "/etc/player.json";

fn default_service_key() -> PathBuf {
    "/etc/player/service-key".into()
}
fn default_used_dir() -> PathBuf {
    "/var/lib/player/used".into()
}
fn default_listen() -> String {
    "127.0.0.1:8444".into()
}
fn default_max_waiting() -> usize {
    16
}
fn default_daemon_socket() -> PathBuf {
    "/run/p-layer/p-layer.sock".into()
}
fn default_host_key() -> PathBuf {
    "/etc/ssh/ssh_host_ed25519_key".into()
}

/// The file as it is written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub host: String,
    #[serde(default = "default_service_key")]
    pub service_key: PathBuf,
    #[serde(default = "default_used_dir")]
    pub used_dir: PathBuf,
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default)]
    pub tls_cert: Option<PathBuf>,
    #[serde(default)]
    pub tls_key: Option<PathBuf>,
    #[serde(default = "default_max_waiting")]
    pub max_waiting: usize,
    pub broker: p_act::service::BrokerBlock,
    /// The daemon's Unix socket, whose `GET` routes the views are.
    #[serde(default = "default_daemon_socket")]
    pub daemon_socket: PathBuf,
    /// The host key `player service setup` certifies the service's key with.
    #[serde(default = "default_host_key")]
    pub host_key: PathBuf,
    /// The URL agents reach the service at. With it and `host_cert` the service enters itself in the broker's list of
    /// services; with neither it does not.
    #[serde(default)]
    pub url: Option<String>,
    /// The host's SSH host certificate, the one of `host_key`.
    #[serde(default)]
    pub host_cert: Option<PathBuf>,
}

impl Settings {
    /// Parses a settings document in memory, with the rules of a file.
    ///
    /// # Errors
    /// What `p_act::settings` says, or the member and the rule it breaks.
    pub fn parse(text: &str) -> Result<Settings, String> {
        p_act::settings::parse::<Settings>(text.as_bytes()).map_err(|e| e.to_string()).and_then(Settings::checked)
    }

    /// Reads the file at `path`.
    ///
    /// # Errors
    /// Why not, with the path.
    pub fn load(path: &Path) -> Result<Settings, String> {
        p_act::settings::read::<Settings>(path)
            .map_err(|e| e.to_string())
            .and_then(Settings::checked)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// What can be said of the file alone: the host's name, the listener, p-layer's paths.
    fn checked(self) -> Result<Settings, String> {
        if !p_act::is_host_name(&self.host) {
            return Err("host: not a host's name".into());
        }
        self.http_settings()?;
        self.entry_settings()?;
        for (member, path) in [("daemon_socket", &self.daemon_socket), ("host_key", &self.host_key)] {
            if !path.is_absolute() {
                return Err(format!("{member}: not an absolute path"));
            }
        }
        Ok(self)
    }

    /// Where the listener listens: loopback only, unless `tls_cert` and `tls_key` are both given.
    ///
    /// # Errors
    /// The member and the rule, never the value.
    pub fn http_settings(&self) -> Result<p_act::service::http::HttpSettings, String> {
        p_act::service::http::HttpSettings::configured(&self.listen, self.tls_cert.as_deref(), self.tls_key.as_deref())
            .map_err(|e| e.to_string())
    }

    /// What the service's entry in the broker's list is made with; `None` if it enters itself nowhere.
    ///
    /// # Errors
    /// `url` without `host_cert` or the reverse, or the rule a member breaks; never the value.
    pub fn entry_settings(&self) -> Result<Option<p_act::service::EntrySettings>, String> {
        p_act::service::EntrySettings::configured(self.url.as_deref(), self.host_cert.as_deref())
            .map_err(|e| e.to_string())
    }

    /// The shared settings: `p_act` reads the block's two files once and checks them and the rest.
    ///
    /// # Errors
    /// The first member that breaks a rule, by name.
    pub fn shared(&self) -> Result<p_act::service::Settings, String> {
        self.broker
            .settings(p_act::service::CommonParts {
                host: self.host.clone(),
                service_key: self.service_key.clone(),
                used_dir: self.used_dir.clone(),
                max_waiting: self.max_waiting,
            })
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p_act::service::settings::{BROKER_MEMBERS, COMMON_MEMBERS};
    use std::collections::BTreeSet;

    /// The example a roll-out renders (`contrib/player.json`), read by this reader, made of the shared layer's members
    /// and p-layer's own and nothing else.
    #[test]
    fn the_shipped_example_settings_are_read_by_the_player_service() {
        let text = include_str!("../../contrib/player.json");
        let settings = Settings::parse(text).expect("contrib/player.json is read");
        assert_eq!(settings.daemon_socket, Path::new("/run/p-layer/p-layer.sock"));
        assert_eq!(settings.used_dir, Path::new("/var/lib/player/used"));
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        let names = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<BTreeSet<String>>();
        let mut wanted: BTreeSet<String> = COMMON_MEMBERS.iter().map(|m| (*m).to_owned()).collect();
        wanted.extend(["broker", "daemon_socket", "host_key"].map(str::to_owned));
        wanted.extend(p_act::service::ENTRY_MEMBERS.map(str::to_owned));
        assert_eq!(names(&value), wanted);
        assert_eq!(names(&value["broker"]), BROKER_MEMBERS.iter().map(|m| (*m).to_owned()).collect());
    }

    /// The rule is p-act's (`HttpSettings::configured`); this is that the service's reader, and so `serve` and `check`,
    /// applies it.
    #[test]
    fn a_listener_off_loopback_without_tls_is_refused() {
        let mut value: serde_json::Value = serde_json::from_str(include_str!("../../contrib/player.json")).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("tls_cert");
        object.remove("tls_key");
        let error = Settings::parse(&value.to_string()).unwrap_err();
        assert!(error.starts_with("listen: not a loopback address"), "{error}");
        value["listen"] = "127.0.0.1:8444".into();
        assert!(Settings::parse(&value.to_string()).is_ok());
    }

    #[test]
    fn one_of_the_two_settings_of_the_entry_without_the_other_is_refused() {
        let example: serde_json::Value = serde_json::from_str(include_str!("../../contrib/player.json")).unwrap();
        let without = |members: &[&str]| {
            let mut value = example.clone();
            members.iter().for_each(|m| drop(value.as_object_mut().unwrap().remove(*m)));
            Settings::parse(&value.to_string())
        };
        assert!(without(&[]).unwrap().entry_settings().unwrap().is_some());
        assert_eq!(without(&["url", "host_cert"]).unwrap().entry_settings(), Ok(None));
        assert!(without(&["url"]).unwrap_err().starts_with("url: host_cert is given"));
        assert!(without(&["host_cert"]).unwrap_err().starts_with("host_cert: url is given"));
    }

    #[test]
    fn a_member_of_the_local_form_or_a_missing_host_is_refused() {
        let text = include_str!("../../contrib/player.json");
        let mut value: serde_json::Value = serde_json::from_str(text).unwrap();
        value["person"] = "jan".into();
        assert!(Settings::parse(&value.to_string()).unwrap_err().contains("unknown field `person`"));
        let mut value: serde_json::Value = serde_json::from_str(text).unwrap();
        value.as_object_mut().unwrap().remove("host");
        assert!(Settings::parse(&value.to_string()).unwrap_err().contains("missing field `host`"));
    }
}
