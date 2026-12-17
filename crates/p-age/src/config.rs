//! The broker's configuration file (JSON), and the broker built from it.
//!
//! Every setting that has a sensible default is optional. The file's format is
//! an interim one: the workspace convention is TOML, which needs a dependency
//! the owner has not approved.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use p_act::broker::ClientRelease;
use serde::Deserialize;
use thiserror::Error;

use crate::core::{Core, Settings, Trust};
use crate::crypto::SshCrypto;
use crate::log::{FileLog, LogSink, MemoryLog, StderrLog};
use crate::net::{Broker, Clock, SystemClock, Timeouts};
use crate::services::Services;
use crate::site::{DirectoryWatch, Site};

/// Why the configuration could not be used.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(transparent)]
    Settings(#[from] p_act::settings::SettingsError),
    #[error("the site file: {0}")]
    Site(#[from] crate::site::SiteError),
    #[error(transparent)]
    Perm(#[from] crate::perm::PermError),
    #[error(transparent)]
    State(#[from] crate::core::StateError),
    #[error(transparent)]
    Administrators(#[from] crate::admin::GroupError),
    #[error("`listen` names no address")]
    NoAddress,
    #[error("`directory_max_age_seconds` must be from {min} to {max}", min = DIRECTORY_MAX_AGE.start(), max = DIRECTORY_MAX_AGE.end())]
    DirectoryMaxAge,
    #[error("`client_release`: {0}")]
    ClientRelease(p_act::ParseError),
    #[error("the approvals CA key {path}: {}", crate::util::shown(why))]
    SiteCa { path: String, why: String },
    #[error("cannot open the log {path}: {source}")]
    Log { path: String, source: std::io::Error },
}

/// The value of `log` that sends the entries to standard error, not to a file.
pub const LOG_TO_STDERR: &str = "stderr";

/// What `directory_max_age_seconds` may be: below a minute a file could age out before the sweep has looked at its
/// successor; a year bounds the arithmetic.
const DIRECTORY_MAX_AGE: std::ops::RangeInclusive<u64> = 60..=31_536_000;

fn five() -> usize {
    5
}

/// A source address is not a machine: an office behind one NAT address has every person's pledge on it, and one host's
/// services hold one connection per waiting request.
fn per_address() -> usize {
    64
}

fn max_connections() -> usize {
    512
}

/// The release of pledge the site has pinned.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientReleaseRow {
    pub tag: String,
    /// The digest of that release's package: `sha256:` and 64 hex digits.
    pub sha256: String,
}

/// The configuration file: one JSON object, an unknown member refused, the file refused if anyone but its owner
/// or root can write it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The site file: persons, hosts, keys.
    pub site: PathBuf,
    /// Where to listen, `host:port`, one or several. A service and a pledge may use the same address; all
    /// addresses behave the same.
    pub listen: Vec<String>,
    /// The TLS certificate chain and key (PEM), from the site's TLS root.
    pub tls_cert: PathBuf,
    pub tls_key: PathBuf,
    /// The broker's private key; its certificate (`broker`, from the approvals CA) is `<key>-cert.pub` beside it.
    pub broker_key: PathBuf,
    /// Where the register is kept across restarts.
    pub state_dir: PathBuf,
    /// The log: a JSON line per request, appended to this file; or, with the value [`LOG_TO_STDERR`], written to
    /// standard error (a file of that name is written `./stderr`).
    pub log: PathBuf,
    /// The approvals CA's public key, one `.pub` line: what the broker's own certificate (`<broker_key>-cert.pub`, beside the
    /// key: there is no member for it) and the approval-key certificates are checked against. Required: there is no mode
    /// in which the broker does not check its own certificate.
    pub site_ca: PathBuf,
    /// A directory whose `*-cert.pub` files are the certificates the broker carries to pledge (a separate input; the
    /// site file has none). Owned by root or the broker's user, not writable by group or others.
    #[serde(default)]
    pub certificates: Option<PathBuf>,
    /// The site CA's revocation list: a file with one PEM block `X509 CRL`, which the broker hands unjudged to every signed-in
    /// pledge (the message `tls-crl`) and reads again at most once a minute when it changed. Only its form is looked at. A
    /// file that is not a list is not taken and the held one stays; nothing stops because of a list that is late or missing.
    #[serde(default)]
    pub tls_crl: Option<PathBuf>,
    /// A group whose members may use `admin.sock` as themselves (so that the register says who blocked). Absent: the
    /// broker's own user and root. Resolved to a gid once at start; unknown, group 0 and the broker's own primary
    /// group are refused. Linux only. In stage 3 the name comes from the site file.
    #[serde(default)]
    pub administrators_group: Option<String>,
    /// The release of pledge the standing names to every pledge. Absent: it names none. It decides nothing.
    #[serde(default)]
    pub client_release: Option<ClientReleaseRow>,
    /// How many requests of one agent may wait (five by default).
    #[serde(default = "five")]
    pub waiting_per_agent: usize,
    /// How old `directory.json` may be, from its `as_of`, in seconds (60 to 31536000); past it the broker has no
    /// usable directory data. Absent: the file does not age. The value is the site's; there is no default.
    #[serde(default)]
    pub directory_max_age_seconds: Option<u64>,
    /// Connections in total, and from one address.
    #[serde(default = "max_connections")]
    pub max_connections: usize,
    #[serde(default = "per_address")]
    pub max_connections_per_address: usize,
}

impl Config {
    /// Read the file with `p_act::settings`: one JSON object, no duplicate member, no unknown member, a regular file
    /// that nobody but its owner (or root) can write. At least one address to listen on.
    pub fn read(path: &Path) -> Result<Config, ConfigError> {
        let config: Config = p_act::settings::read(path)?;
        if config.listen.is_empty() {
            return Err(ConfigError::NoAddress);
        }
        if config.directory_max_age_seconds.is_some_and(|s| !DIRECTORY_MAX_AGE.contains(&s)) {
            return Err(ConfigError::DirectoryMaxAge);
        }
        config.release()?;
        Ok(config)
    }

    fn release(&self) -> Result<Option<ClientRelease>, ConfigError> {
        let row = self.client_release.as_ref();
        row.map(|r| ClientRelease::new(&r.tag, &r.sha256)).transpose().map_err(ConfigError::ClientRelease)
    }

    /// The broker this configuration describes, not yet listening.
    pub fn build(&self) -> Result<Arc<Broker>, ConfigError> {
        self.assemble(true, Arc::new(SystemClock))
    }

    /// As [`Config::build`], on a clock of the caller's (a test's).
    pub fn build_on(&self, clock: Arc<dyn Clock>) -> Result<Arc<Broker>, ConfigError> {
        self.assemble(true, clock)
    }

    /// As [`Config::build`], with the same refusals in the same order, but nothing made, written or changed: a
    /// missing state directory is not made (the register is missing then), the log is not made and nothing is
    /// written to it. `page check`.
    pub fn check(&self) -> Result<Arc<Broker>, ConfigError> {
        self.assemble(false, Arc::new(SystemClock))
    }

    fn assemble(&self, effects: bool, clock: Arc<dyn Clock>) -> Result<Arc<Broker>, ConfigError> {
        let group = self.administrators_group.as_deref().map(crate::admin::resolve_group).transpose()?;
        let now = clock.now();
        let (watch, view) = DirectoryWatch::start(&self.site, &Site::directory_path(&self.site), now)?;
        let site = Arc::new(view);
        let register_path = self.state_dir.join("register.json");
        let gid = group.as_ref().map(|g| g.gid);
        let register = if effects {
            Core::read_state_for(&register_path, gid)?
        } else {
            Core::look_at_state_for(&register_path, gid)?
        };
        let services_path = self.state_dir.join(crate::services::FILE_NAME);
        let services = Services::read(&services_path, &site)?;
        let log_error = |source| ConfigError::Log { path: self.log.display().to_string(), source };
        let log: Box<dyn LogSink> = match (self.log.as_os_str() == LOG_TO_STDERR, effects) {
            (true, true) => Box::new(StderrLog),
            (false, true) => Box::new(FileLog::open(&self.log).map_err(log_error)?),
            (true, false) => Box::new(MemoryLog::default()),
            (false, false) => {
                FileLog::check(&self.log).map_err(log_error)?;
                Box::new(MemoryLog::default())
            }
        };
        let crypto = Arc::new(SshCrypto::new(&self.broker_key));
        // The CA key is trust material: read with the same rule as a settings file.
        let sa = |why: String| ConfigError::SiteCa { path: self.site_ca.display().to_string(), why };
        let bytes = p_act::settings::read_checked(&self.site_ca, 4096).map_err(|e| sa(e.to_string()))?;
        let text = String::from_utf8(bytes).map_err(|_| sa("not UTF-8".to_owned()))?;
        let site_ca = p_act::sign::PublicKey::parse(text.trim_end()).map_err(|e| sa(e.to_string()))?;
        let core = Core::new(
            Arc::clone(&site),
            Settings {
                waiting_per_agent: self.waiting_per_agent,
                directory_max_age_seconds: self.directory_max_age_seconds,
            },
            register,
            Some(self.state_dir.join("register.json")),
            crypto.clone(),
            log,
            Trust { site_ca: site_ca.clone(), now },
        );
        let core = core
            .with_administrators(group)
            .with_services(services, effects.then_some(services_path), now)
            .with_client_release(self.release()?)
            .with_directory_watch(watch, now);
        let core = match &self.tls_crl {
            Some(path) => core.with_tls_crl(path.clone(), now),
            None => core,
        };
        let core = match &self.certificates {
            Some(directory) => {
                core.with_certificates(crate::certs::CertificateInput { site_ca, directory: directory.clone() }, now)
            }
            None => core,
        };
        Ok(Broker::new(core, crypto, site, clock, Timeouts::default(), 8))
    }
}
