//! What every service is set up with, as **values**: the file is the service's, the value is this crate's. A service
//! parses its own file into its own struct (its own members, its own defaults, `deny_unknown_fields`) and builds the shared
//! value through a constructor that checks what the types do not say and both services must agree on; nothing here reads a
//! file or deserializes anything. (The files the paths name are checked where they are read: ownership, modes, key types.)
//!
//! - [`Settings`]: the host, the service's key and the directory of the identifiers it has taken, how many calls may be rated,
//!   waiting or performed at once (`max_waiting`),
//!   and who approves ([`Approver`]). Private fields; made only by [`Settings::local`].
//! - [`Approver::Local`]: one person on this machine, their two approval keys listed directly, pledge's `service.sock`
//!   (stage 1). [`Approver::Broker`]: the site's broker over TLS, the site CA's key standing behind every approval and
//!   clearance (stage 2); made only by [`Settings::broker`]. A service is set up for exactly one, never inferred.
//! - [`COMMON_MEMBERS`] and one list per approver form ([`LOCAL_MEMBERS`], [`BROKER_MEMBERS`]): the names of the members a service's file has for
//!   the shared part; each service tests that its file knows exactly the common ones and those of its approver's form (and
//!   may have more of its own).
//!
//! Errors name the member and say what is wrong, never the value.

use std::fmt;
use std::path::{Path, PathBuf};

/// The members of a service's settings file that every service has, whoever approves: where it is, its key, the directory
/// of the identifiers it has taken, where it listens and how many calls may wait.
pub const COMMON_MEMBERS: [&str; 5] = ["host", "service_key", "used_dir", "listen", "max_waiting"];

/// The members of a service's file for [`Approver::Local`]: one person on this machine, their two approval keys, and pledge's
/// `service.sock`.
pub const LOCAL_MEMBERS: [&str; 5] = ["person", "confirmed_key", "automatic_key", "pledge_socket", "pledge_uid"];

/// The members of a service's file for [`Approver::Broker`], as pledge's `broker` block names them: where the broker is, the
/// name its TLS certificate must have (the host part of `address` if absent), the site's TLS root (the only anchor for
/// *reaching* the broker) and the site CA's public key line (the anchor for *who signed what*).
pub const BROKER_MEMBERS: [&str; 4] = ["address", "server_name", "tls_root", "site_ca"];

/// What is wrong with a member: its name and the rule it breaks. Never the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    member: &'static str,
    why: &'static str,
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
    SettingsError { member, why }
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

    /// The site CA's public key: the anchor for who signed what (the people's approval keys, the broker's clearances).
    #[must_use]
    pub fn site_ca(&self) -> &crate::sign::PublicKey {
        &self.site_ca
    }
}

/// The DER of every certificate in `pem`, or `None` if a block does not read. (Only what the checks need: the blocks are
/// parsed again, by a TLS library, where a connection is made.)
fn pem_certificates(pem: &str) -> Option<Vec<Vec<u8>>> {
    use base64::Engine as _;
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut found = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(BEGIN) {
        let after = &rest[start + BEGIN.len()..];
        let end = after.find(END)?;
        let body: String = after[..end].split_whitespace().collect();
        let der = base64::engine::general_purpose::STANDARD.decode(body).ok()?;
        if der.is_empty() {
            return None;
        }
        found.push(der);
        rest = &after[end + END.len()..];
    }
    // Anything else between or after the blocks that is not whitespace is not a certificate bundle: a key must not ride along.
    let leftover = pem.replace(BEGIN, "").replace(END, "");
    (!leftover.contains("-----")).then_some(found)
}

/// The raw public key bytes inside an SSH public key line: the 32 bytes of an Ed25519 key, or the uncompressed point of a
/// P-256 key; `None` for any other kind.
fn raw_key_bytes(key: &crate::sign::PublicKey) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let blob = base64::engine::general_purpose::STANDARD.decode(key.to_string().split_whitespace().nth(1)?).ok()?;
    let mut rest = blob.as_slice();
    let mut string = || -> Option<&[u8]> {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        let (value, tail) = (tail.len() >= len).then(|| tail.split_at(len))?;
        rest = tail;
        Some(value)
    };
    match string()? {
        b"ssh-ed25519" => string().map(<[u8]>::to_vec),
        b"ecdsa-sha2-nistp256" => {
            string()?;
            string().map(<[u8]>::to_vec)
        }
        _ => None,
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
        if !crate::text::is_name(&person) {
            return Err(refused("person", "not a person's name"));
        }
        if !crate::text::is_name(&host) {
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
    /// key line, and **the two anchors never the same key**: the site CA's key must not occur in the TLS root's certificates,
    /// so that neither can stand in for the other (the key material is compared, not the encoding).
    ///
    /// # Errors
    /// The first member that breaks a rule, by name.
    pub fn broker(parts: BrokerParts) -> Result<Settings, SettingsError> {
        let BrokerParts { host, service_key, used_dir, max_waiting, address, server_name, tls_root, site_ca } = parts;
        if !crate::text::is_name(&host) {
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
        let roots = pem_certificates(&tls_root).ok_or_else(|| refused("tls_root", "not a PEM certificate"))?;
        if roots.is_empty() {
            return Err(refused("tls_root", "holds no certificate"));
        }
        let site_ca =
            crate::sign::PublicKey::parse(&site_ca).map_err(|_| refused("site_ca", "not a public key line"))?;
        let raw = raw_key_bytes(&site_ca).ok_or_else(|| refused("site_ca", "not an Ed25519 or ECDSA P-256 key"))?;
        if roots.iter().any(|der| der.windows(raw.len()).any(|window| window == raw.as_slice())) {
            return Err(refused(
                "site_ca",
                "the same key material as tls_root: the two anchors never stand in for each other",
            ));
        }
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
        // The person's name is today's rule: letters, digits, dot, underscore, hyphen.
        assert!(Settings::local(LocalParts { person: "A.b_c-1".into(), ..parts() }).is_ok());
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
        assert_eq!(COMMON_MEMBERS, ["host", "service_key", "used_dir", "listen", "max_waiting"]);
        assert_eq!(LOCAL_MEMBERS, ["person", "confirmed_key", "automatic_key", "pledge_socket", "pledge_uid"]);
        let mut all: Vec<&str> = COMMON_MEMBERS.iter().chain(LOCAL_MEMBERS.iter()).copied().collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "no name in two lists");
        assert_eq!(all.len(), 10);
    }

    // ---- the broker's form ----

    /// A certificate authority's PEM and, for a site CA, a public key line made from the same P-256 key (so that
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

    #[test]
    fn the_three_member_lists_share_no_name() {
        let mut all: Vec<&str> = COMMON_MEMBERS.iter().chain(&LOCAL_MEMBERS).chain(&BROKER_MEMBERS).copied().collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "no name in two lists: {all:?}");
    }
}
