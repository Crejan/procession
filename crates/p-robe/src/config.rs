//! `/etc/probe.json`: the service's settings, one JSON object (settings files are JSON for all
//! programs). An unknown member is refused, and so is a file that anyone but its owner or root can
//! write. Every member but `person`, `confirmed_key`, `automatic_key` and `pledge_socket` has a default.

use std::path::{Path, PathBuf};

/// Where `probe` reads its settings.
pub const DEFAULT_FILE: &str = "/etc/probe.json";
/// The host key of a Linux host that has an Ed25519 one.
pub const DEFAULT_HOST_KEY: &str = "/etc/ssh/ssh_host_ed25519_key";
/// Where the service's key and its certificate are when nothing says otherwise.
pub const DEFAULT_SERVICE_KEY: &str = "/etc/probe/service-key";

fn default_service_key() -> PathBuf {
    DEFAULT_SERVICE_KEY.into()
}
fn default_used_dir() -> PathBuf {
    "/var/lib/probe/used".into()
}
fn default_listen() -> String {
    "127.0.0.1:8765".into()
}
fn default_max_waiting() -> usize {
    16
}
fn default_probe() -> PathBuf {
    "/usr/local/bin/probe".into()
}
fn default_host_key() -> PathBuf {
    DEFAULT_HOST_KEY.into()
}

/// The service's settings as a file gives them. Read by `p_act::settings` (one JSON object, no member twice,
/// no trailing text, a regular file owned by root or the running user that nobody else can write); an unknown
/// member is refused by `deny_unknown_fields`, which is this type's to say.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub host: Option<String>,
    pub person: String,
    pub confirmed_key: PathBuf,
    pub automatic_key: PathBuf,
    #[serde(default = "default_service_key")]
    pub service_key: PathBuf,
    pub pledge_socket: PathBuf,
    /// The uid of the person on the machine the socket is on; the default is the uid that owns the socket's directory.
    #[serde(default)]
    pub pledge_uid: Option<u32>,
    #[serde(default = "default_used_dir")]
    pub used_dir: PathBuf,
    #[serde(default = "default_listen")]
    pub listen: String,
    /// The certificate (a chain, PEM) the listener presents, and its key: both or neither. With them `listen` may be any IP
    /// address; without, loopback only.
    #[serde(default)]
    pub tls_cert: Option<PathBuf>,
    #[serde(default)]
    pub tls_key: Option<PathBuf>,
    /// Calls being rated, waiting or performed at once; the next is answered busy before it is rated.
    #[serde(default = "default_max_waiting")]
    pub max_waiting: usize,
    #[serde(default = "default_probe")]
    pub probe: PathBuf,
    /// The host key `probe setup` certifies the service's key with.
    #[serde(default = "default_host_key")]
    pub host_key: PathBuf,
}

impl Config {
    /// Parses a settings document in memory, with the same rules as a file.
    ///
    /// # Errors
    /// What `p_act::settings` says, or what is wrong with a value.
    pub fn parse(text: &str) -> Result<Config, String> {
        p_act::settings::parse::<Config>(text.as_bytes()).map_err(|e| e.to_string()).and_then(Config::checked)
    }

    /// Reads the settings file at `path` with `p_act::settings::read`.
    ///
    /// # Errors
    /// Why not, with the path.
    pub fn load(path: &Path) -> Result<Config, String> {
        Config::load_optional(path)?.ok_or(format!("{}: no such file", path.display()))
    }

    /// As [`Config::load`], and `None` if there is no such file.
    ///
    /// # Errors
    /// The file is there and refused.
    pub fn load_optional(path: &Path) -> Result<Option<Config>, String> {
        match p_act::settings::read_optional::<Config>(path) {
            Ok(Some(config)) => config.checked().map(Some).map_err(|e| format!("{}: {e}", path.display())),
            Ok(None) => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// The shared settings this file describes, checked by `p_act`'s constructor (the person's and the host's name, absolute
    /// paths, two different approval keys, at least one call that may wait). `host` is the file's member or the system's
    /// name and `pledge_uid` the file's member or the user of the socket's directory: the service resolves its own defaults.
    ///
    /// # Errors
    /// The first member that breaks a rule, by name.
    pub fn settings(&self, host: String, pledge_uid: u32) -> Result<p_act::service::Settings, String> {
        p_act::service::Settings::local(p_act::service::LocalParts {
            host,
            service_key: self.service_key.clone(),
            used_dir: self.used_dir.clone(),
            max_waiting: self.max_waiting,
            person: self.person.clone(),
            confirmed_key: self.confirmed_key.clone(),
            automatic_key: self.automatic_key.clone(),
            pledge_socket: self.pledge_socket.clone(),
            pledge_uid,
        })
        .map_err(|e| e.to_string())
    }

    /// Where the listener listens and with what, checked by `p_act`'s constructor: an IP literal with a port from 1 to 65535
    /// (no host name, no port 0); **loopback only** unless `tls_cert` and `tls_key` are both given (absolute paths: both or
    /// neither), which let it be any address.
    ///
    /// # Errors
    /// `listen: ...` and the rule it breaks, never the value.
    pub fn http_settings(&self) -> Result<p_act::service::http::HttpSettings, String> {
        p_act::service::http::HttpSettings::configured(&self.listen, self.tls_cert.as_deref(), self.tls_key.as_deref())
            .map_err(|e| e.to_string())
    }

    /// What the types do not say, by the shared constructor. The host and the user of the socket are only known when
    /// serving, so what is checked here is the rest, with stand-ins for those two.
    fn checked(self) -> Result<Config, String> {
        self.settings(self.host.clone().unwrap_or_else(|| "host".into()), 0)?;
        self.http_settings()?;
        Ok(self)
    }
}

/// The certificate beside the service's key (`<key>-cert.pub`), where `config` (if there is one) says the key is,
/// else the default.
#[must_use]
pub fn certificate_path(config: Option<&Config>) -> PathBuf {
    let key = config.map_or_else(|| PathBuf::from(DEFAULT_SERVICE_KEY), |c| c.service_key.clone());
    p_act::service::certificate_path(&key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const MINIMAL: &str = r#"{"person":"jan","confirmed_key":"/k/c.pub","automatic_key":"/k/a.pub","pledge_socket":"/run/p/service.sock"}"#;

    fn with(extra: &str) -> String {
        format!("{}, {extra}}}", MINIMAL.trim_end_matches('}'))
    }

    #[test]
    fn the_file_knows_exactly_the_common_members_and_those_of_its_approver_and_has_its_own_besides() {
        use p_act::service::settings::{COMMON_MEMBERS, LOCAL_MEMBERS};
        let error = Config::parse(r#"{"nonsense":1}"#).unwrap_err();
        // "unknown field `nonsense`, expected one of `host`, `person`, ..." : the members the file has.
        let known: std::collections::BTreeSet<&str> =
            error.split("expected one of").nth(1).unwrap().split('`').skip(1).step_by(2).collect();
        // probe is set up for one person on this machine: the common members and `Approver::Local`'s, and its own.
        let mut expected: std::collections::BTreeSet<&str> =
            COMMON_MEMBERS.iter().chain(LOCAL_MEMBERS.iter()).copied().collect();
        let own = ["probe", "host_key"];
        assert!(own.iter().all(|m| !expected.contains(m)), "its own are not shared");
        expected.extend(own);
        assert_eq!(known, expected);
    }

    #[test]
    fn the_shared_rules_are_p_acts_and_name_the_member() {
        for (text, needle) in [
            (
                r#"{"person":"j an","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c"}"#,
                "person: not a person's name",
            ),
            (
                r#"{"person":"jan","confirmed_key":"a","automatic_key":"/b","pledge_socket":"/c"}"#,
                "confirmed_key: not an absolute path",
            ),
            (
                r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/a","pledge_socket":"/c"}"#,
                "automatic_key: the same file as confirmed_key",
            ),
            (&with(r#""max_waiting":0"#), "max_waiting: at least 1"),
            (&with(r#""host":"a b""#), "host: not a host's name"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert!(error.contains(needle), "{text}: {error}");
        }
    }

    #[test]
    fn the_tls_files_are_both_or_neither_absolute_and_only_with_them_may_the_listener_leave_loopback() {
        let cert_key = r#""tls_cert":"/etc/probe/tls.pem", "tls_key":"/etc/probe/tls.key""#;
        // Neither: the default, loopback only; the two are None.
        let plain = Config::parse(MINIMAL).unwrap();
        assert_eq!((plain.tls_cert.as_deref(), plain.tls_key.as_deref()), (None, None));
        assert!(plain.http_settings().is_ok());
        // Both: any address, the paths kept.
        let tls = Config::parse(&with(&format!(r#""listen":"10.1.2.3:8443", {cert_key}"#))).unwrap();
        assert_eq!(tls.tls_cert.as_deref(), Some(Path::new("/etc/probe/tls.pem")));
        assert_eq!(tls.tls_key.as_deref(), Some(Path::new("/etc/probe/tls.key")));
        assert!(tls.http_settings().is_ok());
        // Both with a loopback address is allowed too.
        assert!(Config::parse(&with(cert_key)).is_ok());
        // Refused, each naming its member (never a value).
        for (extra, needle) in [
            (r#""tls_cert":"/etc/probe/tls.pem""#, "tls_key: tls_cert is given and needs it"),
            (r#""tls_key":"/etc/probe/tls.key""#, "tls_cert: tls_key is given and needs it"),
            (r#""tls_cert":"tls.pem", "tls_key":"/etc/probe/tls.key""#, "tls_cert: not an absolute path"),
            (r#""tls_cert":"/etc/probe/tls.pem", "tls_key":"tls.key""#, "tls_key: not an absolute path"),
            (r#""listen":"10.1.2.3:8443""#, "listen: not a loopback address"),
            (r#""listen":"0.0.0.0:8443""#, "listen: not a loopback address"),
            (r#""listen":"example.org:8443", "tls_cert":"/a", "tls_key":"/b""#, "listen: not an IP address and a port"),
            (r#""listen":"10.1.2.3:0", "tls_cert":"/a", "tls_key":"/b""#, "listen: port 0"),
        ] {
            let error = Config::parse(&with(extra)).unwrap_err();
            assert!(error.contains(needle), "{extra}: {error}");
            for value in ["10.1.2.3", "tls.pem", "tls.key", "example.org"] {
                assert!(!error.contains(value), "the value {value} is not echoed: {error}");
            }
        }
    }

    #[test]
    fn a_minimal_file_gets_the_defaults() {
        let config = Config::parse(MINIMAL).unwrap();
        assert_eq!((config.max_waiting, config.listen.as_str(), config.host.as_deref()), (16, "127.0.0.1:8765", None));
        assert_eq!(config.used_dir, PathBuf::from("/var/lib/probe/used"));
    }

    #[test]
    fn the_certificate_is_beside_the_key_the_file_names_or_the_default() {
        assert_eq!(certificate_path(None), PathBuf::from("/etc/probe/service-key-cert.pub"));
        let config = Config::parse(&with(r#""service_key":"/k/svc","host_key":"/k/host""#)).unwrap();
        assert_eq!(certificate_path(Some(&config)), PathBuf::from("/k/svc-cert.pub"));
        assert_eq!(config.host_key, PathBuf::from("/k/host"));
        assert_eq!(Config::parse(MINIMAL).unwrap().host_key, PathBuf::from(DEFAULT_HOST_KEY));
    }

    #[test]
    fn what_is_wrong_is_named_and_no_value_is_echoed() {
        for (text, needle) in [
            ("", "not one JSON object"),
            ("{}", "missing field `person`"),
            ("[]", "not one JSON object"),
            ("# a comment", "not one JSON object"),
            (&with(r#""x":1"#), "unknown field `x`"),
            (&with(r#""max_waiting":"many""#), "wrong kind"),
            (&with(r#""max_waiting":-1"#), "wrong kind"),
            (&with(r#""pledge_uid":99999999999"#), "wrong kind"),
            (&with(r#""listen":5"#), "wrong kind"),
            (r#"{"person":"j an","confirmed_key":"a","automatic_key":"b","pledge_socket":"c"}"#, "not a person's name"),
            // What p_act::settings refuses and the old reader let through:
            (&with(r#""listen":"a", "listen":"b""#), "not one JSON object"),
            (&format!("{MINIMAL} trailing"), "not one JSON object"),
            (&format!("\u{feff}{MINIMAL}"), "byte order mark"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert!(error.contains(needle), "{text:?}: {error}");
        }
        let error = Config::parse(&with(r#""listen":"a-secret-value-123", "bogus":1"#)).unwrap_err();
        assert!(!error.contains("a-secret-value-123"), "{error}");
    }

    #[test]
    fn a_file_is_read_with_p_acts_rules_a_missing_one_is_none() {
        let dir = crate::testdir::new("config");
        let file = dir.join("probe.json");
        std::fs::write(&file, MINIMAL).unwrap();
        for (mode, ok) in [
            (0o600, true),
            (0o644, true),
            (0o640, true),
            (0o660, false),
            (0o666, false),
            (0o602, false),
            (0o620, false),
        ] {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(Config::load(&file).is_ok(), ok, "{mode:o}");
        }
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(Config::load(&file).unwrap_err().contains("can be written by someone other than its owner"));
        assert_eq!(Config::load_optional(&dir.join("absent")), Ok(None));
        assert!(Config::load(&dir.join("absent")).unwrap_err().contains("no such file"));
        assert!(Config::load_optional(&dir).is_err(), "a directory is not a settings file");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Config::load(&file).is_ok());
        std::fs::write(&file, "{").unwrap();
        assert!(Config::load(&file).unwrap_err().starts_with(&file.display().to_string()));
        // A member twice at the top: refused (the old reader kept the last).
        std::fs::write(&file, with(r#""listen":"a", "listen":"b""#)).unwrap();
        assert!(Config::load(&file).is_err());
    }
}
