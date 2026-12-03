//! `/etc/porter.json`: the broker form of the shared layer (its common members and the `broker` block), the members of
//! the service's entry in the broker's list (`url` and `host_cert`, both or neither), and porter's own: `person`,
//! `host_key`, `sudo`, `runner` and `catalogues`. One JSON object, read under p-act's rules; an unknown member is
//! refused. The service and the runner read the same file: it holds no secret. `host` has no default: it must be the
//! site file's name for this host.

use std::path::{Path, PathBuf};

use crate::{Catalogue, mail};

/// Where the service and the runner read the settings.
pub const DEFAULT_FILE: &str = "/etc/porter.json";

fn default_service_key() -> PathBuf {
    "/etc/porter/service-key".into()
}
fn default_used_dir() -> PathBuf {
    "/var/lib/porter/used".into()
}
fn default_listen() -> String {
    "127.0.0.1:8445".into()
}
fn default_max_waiting() -> usize {
    16
}
fn default_host_key() -> PathBuf {
    "/etc/ssh/ssh_host_ed25519_key".into()
}
fn default_sudo() -> PathBuf {
    "/usr/bin/sudo".into()
}
fn default_runner() -> PathBuf {
    "/usr/local/bin/porter".into()
}

/// The catalogues that are switched on, each with its site values. A catalogue is compiled in; the file switches it on.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogues {
    #[serde(default)]
    pub mail: Option<mail::Site>,
}

/// The file as it is written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub host: String,
    /// The one person the service performs for: their login.
    pub person: String,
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
    /// The host key `porter setup` certifies the service's key with.
    #[serde(default = "default_host_key")]
    pub host_key: PathBuf,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub host_cert: Option<PathBuf>,
    #[serde(default = "default_sudo")]
    pub sudo: PathBuf,
    /// This program's path as the sudo rules name it.
    #[serde(default = "default_runner")]
    pub runner: PathBuf,
    pub catalogues: Catalogues,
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

    /// What can be said of the file alone.
    fn checked(self) -> Result<Settings, String> {
        if !p_act::is_host_name(&self.host) {
            return Err("host: not a host's name".into());
        }
        if !p_ermit::text::is_login(&self.person) {
            return Err("person: not a login".into());
        }
        self.http_settings()?;
        self.entry_settings()?;
        for (member, path) in [("host_key", &self.host_key), ("sudo", &self.sudo), ("runner", &self.runner)] {
            if !path.is_absolute() {
                return Err(format!("{member}: not an absolute path"));
            }
        }
        match &self.catalogues.mail {
            Some(site) => site.check().map_err(|e| format!("catalogues.mail.{e}"))?,
            None => return Err("catalogues: none is on".into()),
        }
        Ok(self)
    }

    /// The catalogues that are on.
    #[must_use]
    pub fn catalogues(&self) -> Vec<Box<dyn Catalogue>> {
        self.catalogues.mail.iter().map(|site| Box::new(mail::Mail::new(site.clone())) as Box<dyn Catalogue>).collect()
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

    /// The example a roll-out renders (`contrib/porter.json`), read by this reader, made of the shared layer's members
    /// and porter's own and nothing else.
    #[test]
    fn the_shipped_example_settings_are_read_by_the_service() {
        let text = include_str!("../contrib/porter.json");
        let settings = Settings::parse(text).expect("contrib/porter.json is read");
        assert_eq!(settings.catalogues().len(), 1);
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        let names = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<BTreeSet<String>>();
        let mut wanted: BTreeSet<String> = COMMON_MEMBERS.iter().map(|m| (*m).to_owned()).collect();
        wanted.extend(["person", "broker", "host_key", "sudo", "runner", "catalogues"].map(str::to_owned));
        wanted.extend(p_act::service::ENTRY_MEMBERS.map(str::to_owned));
        assert_eq!(names(&value), wanted);
        assert_eq!(names(&value["broker"]), BROKER_MEMBERS.iter().map(|m| (*m).to_owned()).collect());
        assert_eq!(names(&value["catalogues"]["mail"]), ["account", "city", "gc", "home"].map(str::to_owned).into());
    }
}
