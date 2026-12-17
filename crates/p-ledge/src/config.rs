//! What the person tells pledge about the world around it: `config.json` in
//! the state directory. In stage 1 (one machine, no broker, no site) this is
//! where pledge learns who the person is, which host key certifies the
//! services' keys, and where the agents reach their services.
//!
//! Every member is optional; without `person` no delegation can be issued, and
//! without the host a service's request is refused.

use std::path::{Path, PathBuf};

use p_act::sign::PublicKey;
use serde::Deserialize;

use crate::error::{Error, Result};

/// Calls an agent may have waiting at once, by default (`doc/approvals.md`, section 7).
pub const DEFAULT_MAX_WAITING: usize = 5;
/// The call deadline an agent is told to use, by default, in seconds.
pub const DEFAULT_DEADLINE_SECONDS: u32 = 120;

/// A host and the key that certifies its services' keys.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostEntry {
    /// The host's name, as a call names it.
    pub host: String,
    /// The host's public key line.
    pub key: String,
}

/// Where an agent reaches a service.
#[derive(Debug, Clone, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceEntry {
    /// The host's name, as a call names it.
    pub host: String,
    /// The service's name.
    pub name: String,
    /// `http` or `https`, no credentials.
    pub url: String,
}

/// The broker (stage 2). Without it, stage 1 is unchanged: no connection, nothing registered.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct BrokerEntry {
    /// `host:port`.
    pub address: String,
    /// The name the broker's certificate must have; the host part of `address` if absent.
    #[serde(default)]
    pub server_name: Option<String>,
    /// The site's TLS root, a PEM certificate: the only anchor for *reaching* the broker.
    pub tls_root: String,
    /// The approvals CA's public key line: the anchor for *who signed what* (the broker's signature on the
    /// standing, the certificates of the person's keys).
    pub site_ca: String,
    /// The site's own SSH CA's public key line, the anchor for its hosts' keys: without it no service's entry is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_ca: Option<String>,
    /// The site's name, if the configuration came from a site bundle. Shown, and compared by `pledge setup`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

impl BrokerEntry {
    /// The name the broker's certificate is checked for.
    #[must_use]
    pub fn name(&self) -> &str {
        self.server_name
            .as_deref()
            .unwrap_or_else(|| self.address.rsplit_once(':').map_or(&self.address, |(host, _)| host))
    }

    pub(crate) fn check(&self) -> std::result::Result<(), String> {
        let host_port =
            self.address.rsplit_once(':').filter(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok());
        if host_port.is_none() {
            return Err("broker.address is host:port".into());
        }
        let name = self.name();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err("broker.server_name is not a name".into());
        }
        // The two anchors, one rule for everyone given both (`p_act::broker_tls::anchors_distinct`): the TLS root is a PEM
        // certificate, the approvals CA an Ed25519 or ECDSA P-256 key line, and never the same key material.
        p_act::broker_tls::anchors_distinct(&self.tls_root, &self.site_ca).map_err(|e| format!("broker.{e}"))?;
        // The third anchor, by the same rule, and not the approvals CA either.
        if let Some(ssh_ca) = &self.ssh_ca {
            let refused = |why: &str| format!("broker.ssh_ca: {why}");
            p_act::broker_tls::anchors_distinct(&self.tls_root, ssh_ca).map_err(|e| refused(e.why()))?;
            if PublicKey::parse(ssh_ca).ok() == PublicKey::parse(&self.site_ca).ok() {
                return Err(refused("the same key as site_ca: the anchors never stand in for each other"));
            }
        }
        if self.site.as_deref().is_some_and(|site| !crate::strict::is_site_name(site)) {
            return Err("broker.site is not a site's name".into());
        }
        Ok(())
    }
}

/// The configuration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Who this pledge is for.
    #[serde(default)]
    pub person: Option<String>,
    /// The hosts pledge knows, with their keys.
    #[serde(default)]
    pub hosts: Vec<HostEntry>,
    /// The services an agent started here may reach.
    #[serde(default)]
    pub services: Vec<ServiceEntry>,
    /// The TLS root for `https` services, a PEM certificate.
    #[serde(default)]
    pub tls_root: Option<String>,
    /// The deadline an agent is told to give its calls.
    #[serde(default)]
    pub deadline_seconds: Option<u32>,
    /// Requests of one agent that may wait at once.
    #[serde(default)]
    pub max_waiting: Option<usize>,
    /// The broker, if there is one (stage 2).
    #[serde(default)]
    pub broker: Option<BrokerEntry>,
    /// A group (of the operating system) that may use `service.sock`.
    #[serde(default)]
    pub service_group: Option<String>,
    /// The program that holds the keys (`doc/holder-protocol.md`), by its absolute path: `pledge serve` starts it
    /// twice, for the keys that ask and for those that do not. Without it the keys are in files.
    #[serde(default)]
    pub key_holder: Option<PathBuf>,
    /// The Mac key holder's identifier (`adr/mac-holder-binds-each-request-to-pledge.md`): `pledge serve` connects
    /// to its two services and starts no program. A Mac only, and never beside `key_holder`.
    #[serde(default)]
    pub key_holder_service: Option<String>,
    /// The program that shows a request (`doc/dialog-protocol.md`), by its absolute path. It can only decline, so it
    /// needs a `key_holder` or a `key_holder_service`, whose prompt is the yes. Without it a request is asked on the
    /// terminal.
    #[serde(default)]
    pub dialog: Option<PathBuf>,
    /// Set by `package_form::apply`, never by the file: the holder and the dialog are the ones a release's package
    /// built into this pledge.
    #[serde(skip)]
    pub fixed_by_package: bool,
}

/// Whether `name` is a service's name as a call and a bundle have it: `[a-z][a-z0-9-]*`.
#[must_use]
pub fn is_service_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `name` is a code signing identifier as the Mac key holder takes one: `[A-Za-z0-9.-]+`. It stands in
/// quotes in the requirement pledge puts on the holder, which no such name can end.
#[must_use]
pub fn is_code_identifier(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}

/// Whether `name` is a group's name a delegation may carry: `[A-Za-z0-9._-]+`, at most 64. A person's name is
/// `p_ermit::text::is_login`, a host's `p_act::is_host_name`.
#[must_use]
pub fn is_group_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl Config {
    /// Reads `path`; a missing file is the empty configuration.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] if the file does not parse or a member is not valid.
    pub fn load(path: &Path) -> Result<Self> {
        // One reader for the shared settings rules (`p_act::settings`): a regular file, owned by root or the
        // running user, not writable by others, one JSON object, no member twice, no trailing text, no byte
        // order mark, at most 1 MiB. Unknown members are refused by `deny_unknown_fields` on these types.
        // Only absence is the empty configuration; anything else wrong with the file is an error.
        match p_act::settings::read_checked(path, p_act::settings::DEFAULT_MAX_BYTES) {
            Ok(bytes) => Self::parse(&bytes, path),
            Err(p_act::settings::SettingsError::NotFound(_)) => Ok(Self::default()),
            Err(e) => {
                Err(Error::Corrupt { path: path.to_owned(), problem: crate::outside::bounded(&e.to_string(), 200) })
            }
        }
    }

    /// The configuration in `bytes`, read from `path` or about to be written there.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] if it does not parse or a member is not valid.
    pub fn parse(bytes: &[u8], path: &Path) -> Result<Self> {
        let corrupt = |problem: String| Error::Corrupt { path: path.to_owned(), problem };
        let config: Self = p_act::settings::parse(bytes)
            .map_err(|e: p_act::settings::SettingsError| corrupt(crate::outside::bounded(&e.to_string(), 200)))?;
        config.check().map_err(corrupt)?;
        Ok(config)
    }

    fn check(&self) -> std::result::Result<(), String> {
        if let Some(broker) = &self.broker {
            broker.check()?;
        }
        if self.person.as_deref().is_some_and(|p| !p_ermit::text::is_login(p)) {
            return Err(format!(
                "person is not a person's name, the login of a Unix account ({})",
                p_ermit::text::LOGIN_RULE
            ));
        }
        for host in &self.hosts {
            if !p_act::is_host_name(&host.host) {
                return Err(format!("host {:?} is not a name", host.host));
            }
            PublicKey::parse(&host.key)
                .map_err(|e| format!("the key of host {}: {e}", crate::outside::bounded(&host.host, 64)))?;
        }
        for (index, service) in self.services.iter().enumerate() {
            if !p_act::is_host_name(&service.host) || service.name.is_empty() {
                return Err(format!("services[{index}] is not valid: a host name and a service name"));
            }
            // The rules of the hand-over (`pact` refuses a bundle that breaks them): said here, before anything is issued,
            // naming the entry and the rule and never the URL.
            if let Err(rule) = p_act::pact::bundle::check_url(&service.url) {
                return Err(format!(
                    "services[{index}] ({}/{}): the url {rule}",
                    service.host,
                    crate::outside::bounded(&service.name, 64)
                ));
            }
        }
        if self
            .deadline_seconds
            .is_some_and(|d| !(1..=p_act::limits::MAX_DEADLINE_AHEAD_SECONDS).contains(&i64::from(d)))
        {
            return Err(format!("deadline_seconds must be 1 to {}", p_act::limits::MAX_DEADLINE_AHEAD_SECONDS));
        }
        if self.max_waiting == Some(0) {
            return Err("max_waiting must be at least 1".into());
        }
        // Never looked up on a search path or beside where pledge was started.
        for (member, program) in [("key_holder", &self.key_holder), ("dialog", &self.dialog)] {
            if program.as_ref().is_some_and(|path| !path.is_absolute()) {
                return Err(format!("{member} is not an absolute path"));
            }
        }
        if let Some(identifier) = &self.key_holder_service {
            if self.key_holder.is_some() {
                return Err("key_holder and key_holder_service are both set: pledge uses one of the two".into());
            }
            if !is_code_identifier(identifier) {
                return Err(
                    "key_holder_service is not a code signing identifier: letters, digits, dots, hyphens".into()
                );
            }
        }
        if self.dialog.is_some() && self.key_holder.is_none() && self.key_holder_service.is_none() {
            return Err("dialog needs key_holder or key_holder_service: the dialog program can only decline, the \
                        holder's prompt is the yes"
                .into());
        }
        Ok(())
    }

    /// The key of `host`, if pledge knows it.
    #[must_use]
    pub fn host_key(&self, host: &str) -> Option<PublicKey> {
        let entry = self.hosts.iter().find(|entry| entry.host == host)?;
        PublicKey::parse(&entry.key).ok()
    }

    /// Requests of one agent that may wait.
    #[must_use]
    pub fn max_waiting(&self) -> usize {
        self.max_waiting.unwrap_or(DEFAULT_MAX_WAITING)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::TestDir;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINrrY2cYwa0G4rWvXYKuvNuJfJTwXhBsGMjR8XF5SU9N";

    fn load(text: &str) -> Result<Config> {
        let dir = TestDir::new("config");
        let path = dir.path().join("config.json");
        crate::testing::write_settings(&path, text);
        Config::load(&path)
    }

    /// The premise of the umask tests: under `umask 002` a plain `fs::write` is 0664.
    #[test]
    fn umask_child_premise() {
        if std::env::var_os("PLEDGE_UMASK_CHILD").is_none() {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("config-umask");
        let path = dir.path().join("plain");
        fs::write(&path, "{}").expect("write");
        assert_eq!(fs::metadata(&path).expect("meta").permissions().mode() & 0o777, 0o664);
        assert!(matches!(Config::load(&path), Err(Error::Corrupt { .. })), "and that file is refused");
    }

    #[test]
    fn the_files_the_tests_write_do_not_lean_on_the_umask() {
        if std::env::var_os("PLEDGE_UMASK_CHILD").is_some() {
            return;
        }
        crate::testing::run_under_umask_002(&[
            "config::tests::umask_child_premise",
            "config::tests::a_full_configuration_loads_and_finds_the_host_key",
            "approvals_tests::a_harmless_request_is_approved_with_the_automatic_key_and_without_asking",
        ]);
    }

    #[test]
    fn a_missing_file_is_the_empty_configuration() {
        let dir = TestDir::new("config-none");
        let config = Config::load(&dir.path().join("none.json")).expect("loads");
        assert!(config.person.is_none() && config.hosts.is_empty());
        assert_eq!(config.max_waiting(), 5);
        assert!(config.host_key("a.example").is_none());
    }

    #[test]
    fn a_full_configuration_loads_and_finds_the_host_key() {
        let config = load(&format!(
            r#"{{"person":"jan","hosts":[{{"host":"a.example","key":"{KEY}"}}],"services":[{{"host":"a.example","name":"probe","url":"http://127.0.0.1:8443/mcp"}}],"deadline_seconds":120,"max_waiting":3}}"#
        ))
        .expect("loads");
        assert_eq!(config.person.as_deref(), Some("jan"));
        assert!(config.host_key("a.example").is_some());
        assert_eq!(config.max_waiting(), 3);
    }

    #[test]
    fn a_file_others_can_write_is_refused_and_one_object_is_required() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("config-mode");
        let path = dir.path().join("config.json");
        fs::write(&path, r#"{"person":"jan"}"#).expect("write");
        for (mode, ok) in [(0o600, true), (0o644, true), (0o664, false), (0o646, false), (0o666, false), (0o620, false)]
        {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("chmod");
            assert_eq!(Config::load(&path).is_ok(), ok, "mode {mode:o}");
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
        for text in [
            "[]",
            r#"[{"person":"jan"}]"#,
            "\"jan\"",
            r#"{"person":"jan"} {"person":"bob"}"#,
            "{\"person\":\"jan\"} // comment",
            "// c\n{}",
        ] {
            fs::write(&path, text).expect("write");
            assert!(matches!(Config::load(&path), Err(Error::Corrupt { .. })), "{text}");
        }
    }

    #[test]
    fn what_the_shared_reader_refuses_that_was_read_before() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("config-shared");
        let path = dir.path().join("config.json");
        let big = format!(r#"{{"person":"jan","tls_root":"{}"}}"#, "x".repeat(1024 * 1024));
        for (what, bytes) in [
            ("a member twice", br#"{"person":"jan","person":"bob"}"#.to_vec()),
            ("a byte order mark", b"\xEF\xBB\xBF{}".to_vec()),
            ("more than 1 MiB", big.into_bytes()),
        ] {
            fs::write(&path, bytes).expect("write");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
            assert!(matches!(Config::load(&path), Err(Error::Corrupt { .. })), "{what}");
        }
        // Not a regular file.
        let directory = dir.path().join("dir.json");
        fs::create_dir(&directory).expect("dir");
        assert!(matches!(Config::load(&directory), Err(Error::Corrupt { .. })), "a directory");
        // What it says never holds a value from the file.
        fs::write(&path, r#"{"person":"top-secret-value","unknown":"also-secret"}"#).expect("write");
        let Err(Error::Corrupt { problem, .. }) = Config::load(&path) else { panic!("refused") };
        assert!(!problem.contains("also-secret") && !problem.contains("top-secret-value"), "{problem}");
    }

    fn broker(root: &str, site_ca: &str) -> String {
        format!(
            r#"{{"broker":{{"address":"broker.example:8443","tls_root":{},"site_ca":"{site_ca}"}}}}"#,
            serde_json::to_string(root).expect("json")
        )
    }

    #[test]
    fn a_broker_needs_a_root_and_a_site_ca_that_are_not_the_same_key_material() {
        let root = include_str!("../testdata/tls_root.pem");
        let same = include_str!("../testdata/tls_root_key.pub").trim();
        let other = include_str!("../testdata/other_key.pub").trim();
        let config = load(&broker(root, other)).expect("a broker with two different anchors");
        let entry = config.broker.expect("broker");
        assert_eq!(entry.name(), "broker.example", "the host part of the address");
        // The same key material as the root's key, as an SSH key: refused.
        let result = load(&broker(root, same));
        let Err(Error::Corrupt { problem, .. }) = result else { panic!("refused: {result:?}") };
        assert!(problem.contains("same key material"), "{problem}");
        // And the other ways it can be wrong.
        for (what, text) in [
            ("no PEM", broker("not a certificate", other)),
            (
                "a root that holds no certificate",
                broker("-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n", other),
            ),
            ("an approvals CA that is not a key", broker(root, "nonsense")),
            ("an RSA approvals CA", broker(root, "ssh-rsa AAAAB3NzaC1yc2E")),
            (
                "an address without a port",
                r#"{"broker":{"address":"broker.example","tls_root":"x","site_ca":"y"}}"#.to_owned(),
            ),
            ("an unknown member", r#"{"broker":{"address":"a:1","tls_root":"x","site_ca":"y","extra":1}}"#.to_owned()),
        ] {
            assert!(matches!(load(&text), Err(Error::Corrupt { .. })), "{what}");
        }
        assert!(load("{}").expect("no broker").broker.is_none(), "stage 1: no broker, nothing changes");
    }

    #[test]
    fn the_ssh_ca_is_a_third_key_and_a_site_is_a_sites_name() {
        let root = include_str!("../testdata/tls_root.pem");
        let root_key = include_str!("../testdata/tls_root_key.pub").trim();
        let ca = include_str!("../testdata/other_key.pub").trim();
        let with = |member: &str, value: &str| {
            let mut config: serde_json::Value = serde_json::from_str(&broker(root, ca)).expect("json");
            config["broker"][member] = value.into();
            load(&config.to_string())
        };
        let good = with("ssh_ca", KEY).expect("three different keys").broker.expect("broker");
        assert_eq!(good.ssh_ca.as_deref(), Some(KEY));
        assert!(with("site", "home").is_ok());
        for (what, member, value) in [
            ("the TLS root's key", "ssh_ca", root_key),
            ("the approvals CA's key", "ssh_ca", ca),
            ("not a key", "ssh_ca", "nonsense"),
            ("not a site's name", "site", "Home"),
        ] {
            let result = with(member, value);
            let Err(Error::Corrupt { problem, .. }) = result else { panic!("{what}: {result:?}") };
            assert!(problem.contains(member) && !problem.contains(value), "{what}: {problem}");
        }
    }

    #[test]
    fn anything_that_is_not_valid_is_an_error() {
        for text in [
            r#"{"person":"j an"}"#.to_owned(),
            r#"{"unknown":1}"#.to_owned(),
            r#"{"hosts":[{"host":"a","key":"nonsense"}]}"#.to_owned(),
            r#"{"hosts":[{"host":"a","key":"ssh-rsa AAAAB3NzaC1yc2E"}]}"#.to_owned(),
            r#"{"services":[{"host":"a","name":"p","url":"ftp://x"}]}"#.to_owned(),
            r#"{"services":[{"host":"a","name":"p","url":"http://user:pw@x/"}]}"#.to_owned(),
            r#"{"deadline_seconds":601}"#.to_owned(),
            r#"{"max_waiting":0}"#.to_owned(),
            "not json".to_owned(),
        ] {
            assert!(matches!(load(&text), Err(Error::Corrupt { .. })), "{text}");
        }
    }

    #[test]
    fn the_programs_of_the_mac_form_are_named_by_absolute_paths_and_the_dialog_needs_the_holder() {
        let config = load(r#"{"key_holder":"/opt/p/holder","dialog":"/opt/p/dialog"}"#).expect("loads");
        assert_eq!(config.key_holder.as_deref(), Some(Path::new("/opt/p/holder")));
        assert_eq!(config.dialog.as_deref(), Some(Path::new("/opt/p/dialog")));
        assert!(load(r#"{"key_holder":"/opt/p/holder"}"#).is_ok(), "the terminal's dialogs with the holder");
        let service = load(r#"{"key_holder_service":"org.example.pledge-1.holder","dialog":"/opt/p/dialog"}"#);
        assert_eq!(service.expect("loads").key_holder_service.as_deref(), Some("org.example.pledge-1.holder"));
        let empty = load("{}").expect("loads");
        assert!(empty.key_holder.is_none() && empty.dialog.is_none(), "the default: keys in files, the terminal");
        for (text, words) in [
            (r#"{"key_holder":"holder"}"#, "key_holder is not an absolute path"),
            (r#"{"key_holder":"./secret-place/holder"}"#, "key_holder is not an absolute path"),
            (r#"{"key_holder":"/opt/p/holder","dialog":"secret-place/dialog"}"#, "dialog is not an absolute path"),
            (r#"{"dialog":"/opt/p/dialog"}"#, "dialog needs key_holder"),
            (r#"{"key_holder":"/opt/p/holder","key_holder_service":"secret-place"}"#, "are both set"),
            // It goes between quotes into the requirement on the holder: nothing may end them.
            (r#"{"key_holder_service":"secret-place\" or anchor trusted"}"#, "not a code signing identifier"),
            (r#"{"key_holder_service":""}"#, "not a code signing identifier"),
        ] {
            let Err(Error::Corrupt { problem, .. }) = load(text) else { panic!("{text} is refused") };
            assert!(problem.contains(words) && !problem.contains("secret-place"), "{text}: {problem}");
        }
    }

    #[test]
    fn a_person_outside_the_login_grammar_does_not_start_pledge_while_a_host_keeps_its_wider_rule() {
        for person in ["Jan", "j.an", "1jan", "-jan", "jan@site", &"j".repeat(33)] {
            match load(&format!(r#"{{"person":"{person}"}}"#)) {
                Err(Error::Corrupt { problem, .. }) => {
                    assert!(problem.starts_with("person is not a person's name"), "{person}: {problem}");
                    assert!(!problem.contains(person), "{person}: {problem}");
                }
                other => panic!("{person}: {other:?}"),
            }
        }
        let config =
            load(&format!(r#"{{"person":"_j-1","hosts":[{{"host":"A.example","key":"{KEY}"}}]}}"#)).expect("loads");
        assert!(config.host_key("A.example").is_some());
    }

    #[test]
    fn a_service_url_that_breaks_the_hand_over_rules_is_refused_at_load_naming_the_entry_and_never_the_url() {
        for url in [
            "http://localhost:8443/mcp",
            "http://127.1:8443/mcp",
            "http://10.0.0.1/mcp",
            "https://10.0.0.1/mcp",
            "http://example.org/mcp",
            "https://user:pw@example.org/mcp",
            "ftp://example.org/",
        ] {
            let text = format!(r#"{{"services":[{{"host":"a","name":"p","url":"{url}"}}]}}"#);
            let Err(Error::Corrupt { problem, .. }) = load(&text) else { panic!("{url} is refused") };
            assert!(problem.contains("services[0]") && problem.contains("a/p"), "{problem}");
            assert!(
                !problem.contains(url) && !problem.contains("example.org") && !problem.contains("10.0.0.1"),
                "{problem}"
            );
        }
        for url in [
            "http://127.0.0.1:8443/mcp",
            "http://127.255.0.9/mcp",
            "http://[::1]:8443/mcp",
            "https://service.example.org/mcp",
        ] {
            let text = format!(r#"{{"services":[{{"host":"a","name":"p","url":"{url}"}}]}}"#);
            assert!(load(&text).is_ok(), "{url}");
        }
    }

    #[test]
    fn the_shipped_example_settings_are_read_by_pledge() {
        let config = load(include_str!("../contrib/config.json")).expect("loads");
        assert_eq!(config.person.as_deref(), Some("kim"));
        assert!(config.host_key("player.example").is_some());
        assert_eq!(config.broker.as_ref().map(BrokerEntry::name), Some("page.example"));
    }
}
