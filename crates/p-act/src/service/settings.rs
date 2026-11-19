//! What every service is set up with, as **values**: the file is the service's, the value is this crate's. A service
//! parses its own file into its own struct (its own members, its own defaults, `deny_unknown_fields`) and builds the shared
//! value through a constructor that checks what the types do not say and both services must agree on; nothing here reads a
//! file or deserializes anything. (The files the paths name are checked where they are read: ownership, modes, key types.)
//!
//! - [`Settings`]: the host, the service's key and the directory of the identifiers it has taken, how many calls may wait,
//!   and who approves ([`Approver`]). Private fields; made only by [`Settings::local`].
//! - [`Approver::Local`]: one person on this machine, their two approval keys listed directly, pledge's `service.sock`
//!   (stage 1). The broker's form joins with the transport that uses it: nothing that cannot be built is constructible.
//! - [`COMMON_MEMBERS`] and one list per approver form ([`LOCAL_MEMBERS`]): the names of the members a service's file has for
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
/// `service.sock`. The broker's form will have a list of its own beside this one when it exists.
pub const LOCAL_MEMBERS: [&str; 5] = ["person", "confirmed_key", "automatic_key", "pledge_socket", "pledge_uid"];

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

/// Who approves for a service: exactly one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approver {
    /// One person on this machine, through pledge's `service.sock`.
    Local(Local),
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

    /// How many calls may wait at once.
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
        let Approver::Local(local) = settings.approver();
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
}
