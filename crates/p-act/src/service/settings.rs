//! What every service is set up with, as **values**: the file is the service's, the value is this crate's. A service
//! parses its own file into its own struct (its own members, its own defaults, `deny_unknown_fields`) and builds the shared
//! value through a constructor that checks what the types do not say and both services must agree on; nothing here reads a
//! file or deserializes anything. (The files the paths name are checked where they are read: ownership, modes, key types.)
//!
//! - [`Settings`]: the host, the service's key and the directory of the identifiers it has taken, how many calls may be rated,
//!   waiting or performed at once (`max_waiting`),
//!   and who approves ([`Approver`]). Private fields; made only by [`Settings::local`].
//! - [`Approver::Local`]: one person on this machine, their two approval keys listed directly, pledge's `service.sock`
//!   (stage 1). [`Approver::Broker`]: the site's broker over TLS, the approvals CA's key standing behind every approval and
//!   clearance (stage 2); made only by [`Settings::broker`]. A service is set up for exactly one, never inferred.
//! - [`COMMON_MEMBERS`] and one list per approver form ([`LOCAL_MEMBERS`], [`BROKER_MEMBERS`]): the names of the members a service's file has for
//!   the shared part; each service tests that its file knows exactly the common ones and those of its approver's form (and
//!   may have more of its own).
//!
//! Errors name the member and say what is wrong, never the value.

use std::fmt;
use std::path::{Path, PathBuf};

/// The members of a service's settings file that every service has, whoever approves: where it is, its key, the directory
/// of the identifiers it has taken, where it listens (and the host certificate and key if it listens with TLS: both or
/// neither, `tls_cert` and `tls_key`, absolute paths) and how many calls may wait.
pub const COMMON_MEMBERS: [&str; 7] =
    ["host", "service_key", "used_dir", "listen", "tls_cert", "tls_key", "max_waiting"];

/// The members of a service's file for [`Approver::Local`]: one person on this machine, their two approval keys, and pledge's
/// `service.sock`.
pub const LOCAL_MEMBERS: [&str; 5] = ["person", "confirmed_key", "automatic_key", "pledge_socket", "pledge_uid"];

/// The members of a service's file for [`Approver::Broker`], as pledge's `broker` block names them: where the broker is, the
/// name its TLS certificate must have (the host part of `address` if absent), the site's TLS root (the only anchor for
/// *reaching* the broker) and the approvals CA's public key line (the anchor for *who signed what*).
pub const BROKER_MEMBERS: [&str; 4] = ["address", "server_name", "tls_root", "site_ca"];

/// What is wrong with a member: its name and the rule it breaks. Never the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    member: &'static str,
    why: std::borrow::Cow<'static, str>,
}

impl SettingsError {
    /// The member's name, as in [`COMMON_MEMBERS`] and [`LOCAL_MEMBERS`].
    #[must_use]
    pub fn member(&self) -> &'static str {
        self.member
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.member, self.why)
    }
}

impl std::error::Error for SettingsError {}

pub(crate) fn refused(member: &'static str, why: &'static str) -> SettingsError {
    SettingsError { member, why: std::borrow::Cow::Borrowed(why) }
}

/// As [`refused`], with words made at the time (a file that cannot be read says why, naming the file as it was given; never what
/// is in it).
fn refused_with(member: &'static str, why: String) -> SettingsError {
    SettingsError { member, why: std::borrow::Cow::Owned(why) }
}

/// What a service gives the constructor for one person on this machine ([`Settings::local`]). The service resolved its own
/// defaults first (the host from the file or the system's name, the user of pledge's socket).
#[derive(Debug, Clone)]
pub struct LocalParts {
    pub host: String,
    pub service_key: PathBuf,
    pub used_dir: PathBuf,
    pub max_waiting: usize,
    pub person: String,
    pub confirmed_key: PathBuf,
    pub automatic_key: PathBuf,
    pub pledge_socket: PathBuf,
    pub pledge_uid: u32,
}

/// One person on this machine whose approvals count (stage 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    person: String,
    confirmed_key: PathBuf,
    automatic_key: PathBuf,
    pledge_socket: PathBuf,
    pledge_uid: u32,
}

impl Local {
    /// The person.
    #[must_use]
    pub fn person(&self) -> &str {
        &self.person
    }

    /// The public key of the person's confirmed approval key.
    #[must_use]
    pub fn confirmed_key(&self) -> &Path {
        &self.confirmed_key
    }

    /// The public key of the person's automatic approval key.
    #[must_use]
    pub fn automatic_key(&self) -> &Path {
        &self.automatic_key
    }

    /// pledge's `service.sock`.
    #[must_use]
    pub fn pledge_socket(&self) -> &Path {
        &self.pledge_socket
    }

    /// The user of the person on this machine: the directory, the socket and the peer must be theirs.
    #[must_use]
    pub fn pledge_uid(&self) -> u32 {
        self.pledge_uid
    }
}

/// The `broker` member of a service's file, the one form of it for every service on the shared code: an object with exactly
/// these members ([`BROKER_MEMBERS`]; the file's reader refuses any other). `tls_root` and `site_ca` are **absolute paths**:
///
/// - `tls_root`: a PEM file holding **exactly one certificate**, the only anchor for reaching the broker;
/// - `site_ca`: a file holding **exactly one public-key line**, the anchor for who signed what.
///
/// Both are read **once, at the start**, under the settings rules (`p_ermit::settings::read_checked`: a regular file, the
/// running user's or root's, not writable by group or others, bounded; they are not secrets), and then the checks of
/// [`Settings::broker`] run on what was read. **A change needs a restart.** An error names the member (`broker.tls_root`,
/// `broker.site_ca`, `broker.address`, `broker.server_name`) and never what a file holds.
///
/// A service puts this in its own file struct as `broker: Option<BrokerBlock>`; whether a file names the broker or one person on
/// this machine is the service's to refuse in both directions (a service is set up for exactly one approver, never inferred).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrokerBlock {
    /// `host:port`.
    pub address: String,
    /// The name the broker's certificate must have; the host part of `address` if absent.
    #[serde(default)]
    pub server_name: Option<String>,
    /// Absolute path of a PEM file with exactly one certificate.
    pub tls_root: PathBuf,
    /// Absolute path of a file with exactly one public-key line.
    pub site_ca: PathBuf,
}

/// What a service has besides the `broker` block when it builds [`Settings`] from one ([`BrokerBlock::settings`]): its host, its
/// key, the directory of the identifiers, how many calls may be handled at once. Resolved by the service, as for
/// [`LocalParts`].
#[derive(Debug, Clone)]
pub struct CommonParts {
    pub host: String,
    pub service_key: PathBuf,
    pub used_dir: PathBuf,
    pub max_waiting: usize,
}

/// A certificate file or a key-line file is at most this large.
const MAX_ANCHOR_FILE_BYTES: u64 = 64 * 1024;

impl BrokerBlock {
    /// The member's name as the file has it (`broker.<member>`).
    fn in_block(error: SettingsError) -> SettingsError {
        let member = match error.member {
            "address" => "broker.address",
            "server_name" => "broker.server_name",
            "tls_root" => "broker.tls_root",
            "site_ca" => "broker.site_ca",
            other => other,
        };
        SettingsError { member, why: error.why }
    }

    /// Reads one of the two files as text, under the settings rules.
    fn read_text(path: &Path, member: &'static str) -> Result<String, SettingsError> {
        if !path.is_absolute() {
            return Err(refused(member, "not an absolute path"));
        }
        let bytes = p_ermit::settings::read_checked(path, MAX_ANCHOR_FILE_BYTES)
            .map_err(|e| refused_with(member, format!("cannot be read: {e}")))?;
        String::from_utf8(bytes).map_err(|_| refused(member, "is not UTF-8 text"))
    }

    /// The settings of a service whose approvals come from the site's broker: the two files read, then [`Settings::broker`].
    ///
    /// # Errors
    /// The first member that breaks a rule, as `broker.<member>`, and the rule; never what a file holds.
    pub fn settings(&self, common: CommonParts) -> Result<Settings, SettingsError> {
        let root = Self::read_text(&self.tls_root, "broker.tls_root")?;
        if crate::anchors::certificate_count(&root) != Some(1) {
            return Err(refused("broker.tls_root", "must hold exactly one certificate in PEM"));
        }
        let ca = Self::read_text(&self.site_ca, "broker.site_ca")?;
        let line = ca.strip_suffix('\n').unwrap_or(&ca);
        if line.is_empty() || line.contains('\n') || line.contains('\r') {
            return Err(refused("broker.site_ca", "must hold exactly one public-key line"));
        }
        let CommonParts { host, service_key, used_dir, max_waiting } = common;
        Settings::broker(BrokerParts {
            host,
            service_key,
            used_dir,
            max_waiting,
            address: self.address.clone(),
            server_name: self.server_name.clone(),
            tls_root: root,
            site_ca: line.to_owned(),
        })
        .map_err(Self::in_block)
    }
}

/// What a service gives the constructor for the site's broker ([`Settings::broker`]). The text members are as the file has
/// them: `tls_root` the PEM text (not a path), `site_ca` one public key line.
#[derive(Debug, Clone)]
pub struct BrokerParts {
    pub host: String,
    pub service_key: PathBuf,
    pub used_dir: PathBuf,
    pub max_waiting: usize,
    /// `host:port`.
    pub address: String,
    /// The name the broker's certificate must have; the host part of `address` if `None`.
    pub server_name: Option<String>,
    pub tls_root: String,
    pub site_ca: String,
}

/// The site's broker: where it is, how it is reached, and who the site's signatures are checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broker {
    address: String,
    server_name: Option<String>,
    tls_root: String,
    site_ca: crate::sign::PublicKey,
}

impl Broker {
    /// `host:port`.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The name the broker's TLS certificate is checked for: `server_name`, or the host part of `address`.
    #[must_use]
    pub fn server_name(&self) -> &str {
        self.server_name
            .as_deref()
            .unwrap_or_else(|| self.address.rsplit_once(':').map_or(&self.address, |(host, _)| host))
    }

    /// The site's TLS root, PEM text: the only anchor for reaching the broker. It decides nothing that is signed.
    #[must_use]
    pub fn tls_root(&self) -> &str {
        &self.tls_root
    }

    /// The approvals CA's public key: the anchor for who signed what (the people's approval keys, the broker's clearances).
    #[must_use]
    pub fn site_ca(&self) -> &crate::sign::PublicKey {
        &self.site_ca
    }
}

/// Who approves for a service: exactly one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approver {
    /// One person on this machine, through pledge's `service.sock`.
    Local(Local),
    /// The site's broker, over TLS (stage 2).
    Broker(Broker),
}

/// What a service is set up with. A service is set up for exactly one [`Approver`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    host: String,
    service_key: PathBuf,
    used_dir: PathBuf,
    max_waiting: usize,
    approver: Approver,
}

impl Settings {
    /// The settings of a service for one person on this machine, with what the types do not say checked: the person's name
    /// and the host's name (`[A-Za-z0-9._-]+`, at most 64 characters: what a call and a principal can hold), every path
    /// absolute, the two approval keys not the same file, at least one call may wait.
    ///
    /// # Errors
    /// The first member that breaks a rule, by name.
    pub fn local(parts: LocalParts) -> Result<Settings, SettingsError> {
        let LocalParts {
            host,
            service_key,
            used_dir,
            max_waiting,
            person,
            confirmed_key,
            automatic_key,
            pledge_socket,
            pledge_uid,
        } = parts;
        if !p_ermit::text::is_login(&person) {
            return Err(refused("person", "not a person's name"));
        }
        if !crate::text::is_host_name(&host) {
            return Err(refused("host", "not a host's name"));
        }
        for (member, path) in [
            ("confirmed_key", &confirmed_key),
            ("automatic_key", &automatic_key),
            ("service_key", &service_key),
            ("pledge_socket", &pledge_socket),
            ("used_dir", &used_dir),
        ] {
            if !path.is_absolute() {
                return Err(refused(member, "not an absolute path"));
            }
        }
        if confirmed_key == automatic_key {
            return Err(refused("automatic_key", "the same file as confirmed_key"));
        }
        if max_waiting == 0 {
            return Err(refused("max_waiting", "at least 1"));
        }
        Ok(Settings {
            host,
            service_key,
            used_dir,
            max_waiting,
            approver: Approver::Local(Local { person, confirmed_key, automatic_key, pledge_socket, pledge_uid }),
        })
    }

    /// The settings of a service whose approvals come from the site's broker, with what the types do not say checked: the
    /// host's name, the paths absolute, at least one call may wait, `address` as `host:port` with a port, a server name
    /// without whitespace, `tls_root` one or more PEM certificates and nothing else, `site_ca` an Ed25519 or ECDSA P-256 public
    /// key line, and **the two anchors never the same key**: the approvals CA's key must not occur in the TLS root's certificates,
    /// so that neither can stand in for the other (the key material is compared, not the encoding).
    ///
    /// # Errors
    /// The first member that breaks a rule, by name.
    pub fn broker(parts: BrokerParts) -> Result<Settings, SettingsError> {
        let BrokerParts { host, service_key, used_dir, max_waiting, address, server_name, tls_root, site_ca } = parts;
        if !crate::text::is_host_name(&host) {
            return Err(refused("host", "not a host's name"));
        }
        for (member, path) in [("service_key", &service_key), ("used_dir", &used_dir)] {
            if !path.is_absolute() {
                return Err(refused(member, "not an absolute path"));
            }
        }
        if max_waiting == 0 {
            return Err(refused("max_waiting", "at least 1"));
        }
        if !address.rsplit_once(':').is_some_and(|(h, port)| !h.is_empty() && port.parse::<u16>().is_ok()) {
            return Err(refused("address", "not host:port"));
        }
        let named = server_name.as_deref().unwrap_or_else(|| address.rsplit_once(':').map_or("", |(h, _)| h));
        if named.is_empty() || named.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(refused("server_name", "not a name"));
        }
        // The one rule for the two anchors (also pledge's): what is wrong is said by member and rule, never by value.
        crate::anchors::anchors_distinct(&tls_root, &site_ca).map_err(|e| refused(e.member(), e.why()))?;
        let site_ca =
            crate::sign::PublicKey::parse(&site_ca).map_err(|_| refused("site_ca", "not a public key line"))?;
        Ok(Settings {
            host,
            service_key,
            used_dir,
            max_waiting,
            approver: Approver::Broker(Broker { address, server_name, tls_root, site_ca }),
        })
    }

    /// `service.host` of the calls this service takes.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The service's key (its certificate is [`certificate_path`] of it).
    #[must_use]
    pub fn service_key(&self) -> &Path {
        &self.service_key
    }

    /// The directory of the identifiers of calls the service has taken.
    #[must_use]
    pub fn used_dir(&self) -> &Path {
        &self.used_dir
    }

    /// How many calls may be rated, waiting or performed at once (a slot from before the first `rate` to the end of the call).
    #[must_use]
    pub fn max_waiting(&self) -> usize {
        self.max_waiting
    }

    /// Who approves.
    #[must_use]
    pub fn approver(&self) -> &Approver {
        &self.approver
    }
}

/// The certificate beside the service's key: `<key>-cert.pub`, as `ssh-keygen` names it.
#[must_use]
pub fn certificate_path(service_key: &Path) -> PathBuf {
    let mut certificate = service_key.as_os_str().to_owned();
    certificate.push("-cert.pub");
    PathBuf::from(certificate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> LocalParts {
        LocalParts {
            host: "a.example".into(),
            service_key: "/etc/probe/service-key".into(),
            used_dir: "/var/lib/probe/used".into(),
            max_waiting: 16,
            person: "jan".into(),
            confirmed_key: "/k/c.pub".into(),
            automatic_key: "/k/a.pub".into(),
            pledge_socket: "/run/p/service.sock".into(),
            pledge_uid: 1000,
        }
    }

    #[test]
    fn good_parts_make_settings_that_say_what_they_were_given() {
        let settings = Settings::local(parts()).unwrap();
        assert_eq!(settings.host(), "a.example");
        assert_eq!(settings.service_key(), Path::new("/etc/probe/service-key"));
        assert_eq!(settings.used_dir(), Path::new("/var/lib/probe/used"));
        assert_eq!(settings.max_waiting(), 16);
        let Approver::Local(local) = settings.approver() else { panic!("local") };
        assert_eq!(local.person(), "jan");
        assert_eq!(local.confirmed_key(), Path::new("/k/c.pub"));
        assert_eq!(local.automatic_key(), Path::new("/k/a.pub"));
        assert_eq!(local.pledge_socket(), Path::new("/run/p/service.sock"));
        assert_eq!(local.pledge_uid(), 1000);
    }

    #[test]
    fn every_rule_names_its_member_and_never_the_value() {
        let with = |change: &dyn Fn(&mut LocalParts)| {
            let mut p = parts();
            change(&mut p);
            Settings::local(p).unwrap_err()
        };
        for (member, why, error) in [
            ("person", "not a person's name", with(&|p| p.person = "j an".into())),
            ("person", "not a person's name", with(&|p| p.person = String::new())),
            ("person", "not a person's name", with(&|p| p.person = "a".repeat(65))),
            ("person", "not a person's name", with(&|p| p.person = "j\u{85}n".into())),
            ("host", "not a host's name", with(&|p| p.host = "a b".into())),
            ("host", "not a host's name", with(&|p| p.host = String::new())),
            ("confirmed_key", "not an absolute path", with(&|p| p.confirmed_key = "c.pub".into())),
            ("automatic_key", "not an absolute path", with(&|p| p.automatic_key = "a.pub".into())),
            ("service_key", "not an absolute path", with(&|p| p.service_key = "key".into())),
            ("pledge_socket", "not an absolute path", with(&|p| p.pledge_socket = "s.sock".into())),
            ("used_dir", "not an absolute path", with(&|p| p.used_dir = "used".into())),
            ("automatic_key", "the same file as confirmed_key", with(&|p| p.automatic_key = p.confirmed_key.clone())),
            ("max_waiting", "at least 1", with(&|p| p.max_waiting = 0)),
        ] {
            assert_eq!((error.member(), error.to_string()), (member, format!("{member}: {why}")));
        }
        // The value is nowhere in the message, whatever it was.
        let error = with(&|p| p.person = "secret-person value".into());
        assert!(!error.to_string().contains("secret"), "{error}");
        // The person's name is a login (formats section 2).
        assert!(Settings::local(LocalParts { person: "_b_c-1".into(), ..parts() }).is_ok());
        assert!(Settings::local(LocalParts { person: "A.b_c-1".into(), ..parts() }).is_err());
        assert!(Settings::local(LocalParts { max_waiting: 1, ..parts() }).is_ok());
    }

    #[test]
    fn the_certificate_is_beside_the_key() {
        assert_eq!(
            certificate_path(Path::new("/etc/probe/service-key")),
            PathBuf::from("/etc/probe/service-key-cert.pub")
        );
        assert_eq!(certificate_path(Path::new("/k/svc")), PathBuf::from("/k/svc-cert.pub"));
    }

    #[test]
    fn the_member_names_are_the_documents_the_common_ones_and_one_list_per_approver() {
        assert_eq!(COMMON_MEMBERS, ["host", "service_key", "used_dir", "listen", "tls_cert", "tls_key", "max_waiting"]);
        assert_eq!(LOCAL_MEMBERS, ["person", "confirmed_key", "automatic_key", "pledge_socket", "pledge_uid"]);
        let mut all: Vec<&str> = COMMON_MEMBERS.iter().chain(LOCAL_MEMBERS.iter()).copied().collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "no name in two lists");
        assert_eq!(all.len(), 12);
    }

    // ---- the broker's form ----

    /// A certificate authority's PEM and, for an approvals CA, a public key line made from the same P-256 key (so that
    /// "the same key material in both anchors" can be tested), and another key's line.
    fn anchors() -> (String, String, String) {
        use base64::Engine as _;
        use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
        let line = |key: &KeyPair| {
            let mut blob = Vec::new();
            for part in [&b"ecdsa-sha2-nistp256"[..], b"nistp256", key.public_key_raw()] {
                blob.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
                blob.extend_from_slice(part);
            }
            format!("ecdsa-sha2-nistp256 {}", base64::engine::general_purpose::STANDARD.encode(blob))
        };
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root = params.self_signed(&key).unwrap().pem();
        (root, line(&key), line(&KeyPair::generate().unwrap()))
    }

    fn broker_parts(root: &str, site_ca: &str) -> BrokerParts {
        BrokerParts {
            host: "a.example".into(),
            service_key: "/etc/probe/service-key".into(),
            used_dir: "/var/lib/probe/used".into(),
            max_waiting: 16,
            address: "broker.example:8443".into(),
            server_name: None,
            tls_root: root.into(),
            site_ca: site_ca.into(),
        }
    }

    #[test]
    fn a_broker_form_says_what_it_was_given_and_the_name_defaults_to_the_host_of_the_address() {
        let (root, _same, other) = anchors();
        let settings = Settings::broker(broker_parts(&root, &other)).unwrap();
        let Approver::Broker(broker) = settings.approver() else { panic!("broker") };
        assert_eq!((broker.address(), broker.server_name()), ("broker.example:8443", "broker.example"));
        assert_eq!(broker.tls_root(), root);
        assert_eq!(broker.site_ca().to_string(), other);
        let named =
            Settings::broker(BrokerParts { server_name: Some("b.example".into()), ..broker_parts(&root, &other) })
                .unwrap();
        let Approver::Broker(named) = named.approver() else { panic!("broker") };
        assert_eq!(named.server_name(), "b.example");
        assert_eq!(BROKER_MEMBERS, ["address", "server_name", "tls_root", "site_ca"]);
    }

    #[test]
    fn every_broker_rule_names_its_member_and_never_the_value() {
        let (root, same, other) = anchors();
        let with = |change: &dyn Fn(&mut BrokerParts)| {
            let mut p = broker_parts(&root, &other);
            change(&mut p);
            Settings::broker(p).unwrap_err()
        };
        let key_not_cert = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
        for (member, error) in [
            ("host", with(&|p| p.host = "a b".into())),
            ("service_key", with(&|p| p.service_key = "key".into())),
            ("used_dir", with(&|p| p.used_dir = "used".into())),
            ("max_waiting", with(&|p| p.max_waiting = 0)),
            ("address", with(&|p| p.address = "broker.example".into())),
            ("address", with(&|p| p.address = "broker.example:notaport".into())),
            ("address", with(&|p| p.address = ":8443".into())),
            ("server_name", with(&|p| p.server_name = Some(String::new()))),
            ("server_name", with(&|p| p.server_name = Some("a b".into()))),
            ("tls_root", with(&|p| p.tls_root = "not a certificate".into())),
            ("tls_root", with(&|p| p.tls_root = String::new())),
            ("tls_root", with(&|p| p.tls_root = key_not_cert.into())),
            ("tls_root", with(&|p| p.tls_root = format!("{root}{key_not_cert}"))),
            ("site_ca", with(&|p| p.site_ca = "nonsense".into())),
            ("site_ca", with(&|p| p.site_ca = "ssh-rsa AAAAB3NzaC1yc2E".into())),
            ("site_ca", with(&|p| p.site_ca = same.clone())),
        ] {
            assert_eq!(error.member(), member, "{error}");
        }
        let same_error = with(&|p| p.site_ca = same.clone());
        assert!(same_error.to_string().contains("never stand in for each other"), "{same_error}");
        let secret = with(&|p| p.address = "secret-host-without-port".into());
        assert!(!secret.to_string().contains("secret"), "{secret}");
    }

    // ---- the broker block of a service's file ----

    use std::os::unix::fs::PermissionsExt as _;

    fn common() -> CommonParts {
        CommonParts {
            host: "a.example".into(),
            service_key: "/etc/probe/service-key".into(),
            used_dir: "/var/lib/probe/used".into(),
            max_waiting: 16,
        }
    }

    /// A directory with the two anchor files, and the block that names them.
    fn block_in(dir: &tempfile::TempDir, root: &str, line: &str) -> BrokerBlock {
        let (root_path, ca_path) = (dir.path().join("root.pem"), dir.path().join("site-ca.pub"));
        for (path, text) in [(&root_path, root), (&ca_path, line)] {
            std::fs::write(path, text).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        BrokerBlock { address: "broker.example:8443".into(), server_name: None, tls_root: root_path, site_ca: ca_path }
    }

    #[test]
    fn the_block_has_exactly_the_broker_members_and_nothing_else() {
        let error = serde_json::from_str::<BrokerBlock>(r#"{"nonsense":1}"#).unwrap_err().to_string();
        let known: std::collections::BTreeSet<&str> =
            error.split("expected one of").nth(1).unwrap().split('`').skip(1).step_by(2).collect();
        assert_eq!(known, BROKER_MEMBERS.iter().copied().collect(), "{error}");
        let ok: BrokerBlock = serde_json::from_str(
            r#"{"address":"b.example:1","tls_root":"/r.pem","site_ca":"/c.pub","server_name":"b.example"}"#,
        )
        .unwrap();
        assert_eq!((ok.server_name.as_deref(), ok.address.as_str()), (Some("b.example"), "b.example:1"));
        let without: BrokerBlock = serde_json::from_str(r#"{"address":"b:1","tls_root":"/r","site_ca":"/c"}"#).unwrap();
        assert_eq!(without.server_name, None, "optional, the host of the address if absent");
        assert!(
            serde_json::from_str::<BrokerBlock>(r#"{"address":"b:1","tls_root":"/r"}"#).is_err(),
            "site_ca is required"
        );
        assert!(
            serde_json::from_str::<BrokerBlock>(r#"{"address":"b:1","tls_root":"/r","site_ca":"/c","extra":1}"#)
                .is_err()
        );
    }

    #[test]
    fn two_files_are_read_once_and_the_checks_of_settings_broker_run_on_what_was_read() {
        let (root, same, other) = anchors();
        let dir = tempfile::tempdir().unwrap();
        let settings = block_in(&dir, &root, &format!("{other}\n")).settings(common()).unwrap();
        let Approver::Broker(broker) = settings.approver() else { panic!("broker") };
        assert_eq!((broker.address(), broker.server_name()), ("broker.example:8443", "broker.example"));
        assert_eq!((broker.tls_root(), broker.site_ca().to_string().as_str()), (root.as_str(), other.as_str()));
        // A line without a final line feed is as good.
        assert!(block_in(&dir, &root, &other).settings(common()).is_ok());
        // What `Settings::broker` refuses is refused, named as the file names it.
        let error = block_in(&dir, &root, &same).settings(common()).unwrap_err();
        assert_eq!(error.member(), "broker.site_ca");
        assert!(error.to_string().contains("never stand in for each other"), "{error}");
        let mut named = block_in(&dir, &root, &other);
        named.address = "no-port".into();
        assert_eq!(named.settings(common()).unwrap_err().member(), "broker.address");
        named.address = "b.example:1".into();
        named.server_name = Some("a b".into());
        assert_eq!(named.settings(common()).unwrap_err().member(), "broker.server_name");
        // The service's own parts are refused by their own names.
        let mut bad = common();
        bad.max_waiting = 0;
        assert_eq!(block_in(&dir, &root, &other).settings(bad).unwrap_err().member(), "max_waiting");
    }

    #[test]
    fn every_fault_of_a_file_names_its_member_and_never_what_the_file_holds() {
        let (root, _same, other) = anchors();
        let second_root = anchors().0;
        let dir = tempfile::tempdir().unwrap();
        let line = format!("{other}\n");
        type Spoil = Box<dyn Fn(&mut BrokerBlock, &tempfile::TempDir)>;
        let cases: Vec<(&str, Spoil, &str, &str)> = vec![
            (
                "a relative root",
                Box::new(|b, _| b.tls_root = "root.pem".into()),
                "broker.tls_root",
                "not an absolute path",
            ),
            ("a relative CA", Box::new(|b, _| b.site_ca = "ca.pub".into()), "broker.site_ca", "not an absolute path"),
            (
                "a missing root",
                Box::new(|b, d| b.tls_root = d.path().join("absent")),
                "broker.tls_root",
                "cannot be read",
            ),
            ("a missing CA", Box::new(|b, d| b.site_ca = d.path().join("absent")), "broker.site_ca", "cannot be read"),
            (
                "a directory for the root",
                Box::new(|b, d| b.tls_root = d.path().to_path_buf()),
                "broker.tls_root",
                "cannot be read",
            ),
            (
                "a root that others can write",
                Box::new(|b, _| std::fs::set_permissions(&b.tls_root, std::fs::Permissions::from_mode(0o666)).unwrap()),
                "broker.tls_root",
                "cannot be read",
            ),
            (
                "a CA that others can write",
                Box::new(|b, _| std::fs::set_permissions(&b.site_ca, std::fs::Permissions::from_mode(0o666)).unwrap()),
                "broker.site_ca",
                "cannot be read",
            ),
            (
                "a root with no certificate",
                Box::new(|b, _| std::fs::write(&b.tls_root, "nothing").unwrap()),
                "broker.tls_root",
                "exactly one certificate",
            ),
            (
                "a root with two",
                Box::new(move |b, _| std::fs::write(&b.tls_root, format!("{root}{second_root}")).unwrap()),
                "broker.tls_root",
                "exactly one certificate",
            ),
            (
                "a root that is not UTF-8",
                Box::new(|b, _| std::fs::write(&b.tls_root, [0xff, 0xfe]).unwrap()),
                "broker.tls_root",
                "not UTF-8",
            ),
            (
                "an empty CA",
                Box::new(|b, _| std::fs::write(&b.site_ca, "").unwrap()),
                "broker.site_ca",
                "exactly one public-key line",
            ),
            (
                "two lines in the CA",
                Box::new(move |b, _| std::fs::write(&b.site_ca, format!("{line}{line}")).unwrap()),
                "broker.site_ca",
                "exactly one public-key line",
            ),
            (
                "a CA that is not a key",
                Box::new(|b, _| std::fs::write(&b.site_ca, "SECRET-nonsense\n").unwrap()),
                "broker.site_ca",
                "not a public key line",
            ),
        ];
        let (root, other) = (anchors().0, anchors().2);
        for (what, spoil, member, rule) in cases {
            let mut block = block_in(&dir, &root, &other);
            // Each case on files of its own, so that none spoils the next.
            for (name, text) in [("root.pem", root.as_str()), ("site-ca.pub", other.as_str())] {
                let path = dir.path().join(name);
                std::fs::write(&path, text).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
            spoil(&mut block, &dir);
            let error = block.settings(common()).unwrap_err();
            assert_eq!(error.member(), member, "{what}: {error}");
            assert!(
                error.to_string().starts_with(&format!("{member}: ")) && error.to_string().contains(rule),
                "{what}: {error}"
            );
            assert!(!error.to_string().contains("SECRET") && !error.to_string().contains("BEGIN"), "{what}: {error}");
        }
    }

    #[test]
    fn the_three_member_lists_share_no_name() {
        let mut all: Vec<&str> = COMMON_MEMBERS.iter().chain(&LOCAL_MEMBERS).chain(&BROKER_MEMBERS).copied().collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "no name in two lists: {all:?}");
    }
}
