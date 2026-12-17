//! `/etc/p-lace.toml` (SPEC 12): every key optional, defaults work for a server on loopback behind a proxy on the
//! same host. The file is read by `p_ermit::settings` (regular file, owner root or the running user, no group or
//! other write bit, size limit, unknown key refused, key given twice refused, no value in an error), then checked once
//! more here, member by member. An error names the file and the member and never repeats a value.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use ipnet::IpNet;
use jiff::SignedDuration;
use p_ermit::settings::SettingsError;
use serde::Deserialize;
use serde_json::Value;

use crate::ops::Policy;
use crate::validate;

/// Where the server and `place host` read their settings.
pub const DEFAULT_PATH: &str = "/etc/p-lace.toml";

/// A configuration error: the file, the member and what is wrong, never the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// The file (or `<memory>`).
    pub file: String,
    /// The member as `table.key`, empty if it is the file as a whole.
    pub member: String,
    /// What is wrong.
    pub why: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.member.is_empty() {
            write!(f, "{}: {}", self.file, self.why)
        } else {
            write!(f, "{}: {}: {}", self.file, self.member, self.why)
        }
    }
}

impl std::error::Error for ConfigError {}

/// A duration written `<digits><unit>`, unit one of `s`, `m`, `h`, `d`; more than zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Dur(pub SignedDuration);

impl Dur {
    const fn secs(s: i64) -> Self {
        Dur(SignedDuration::from_secs(s))
    }
}

impl TryFrom<String> for Dur {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        const BAD: &str = "a duration is digits and one of s, m, h, d";
        let unit = s.chars().last().ok_or(BAD)?;
        let digits = &s[..s.len() - unit.len_utf8()];
        let per = match unit {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86400,
            _ => return Err(BAD),
        };
        if digits.is_empty() || digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BAD);
        }
        let n: i64 = digits.parse().map_err(|_| BAD)?;
        if n == 0 {
            return Err("a duration is more than zero");
        }
        Ok(Dur::secs(n * per))
    }
}

macro_rules! default_fn {
    ($name:ident, $ty:ty, $v:expr) => {
        fn $name() -> $ty {
            $v
        }
    };
}
default_fn!(d_listen, String, "127.0.0.1:8470".into());
default_fn!(d_socket, String, "/run/p-lace/place.sock".into());
default_fn!(d_database, String, "/var/lib/p-lace/place.db".into());
default_fn!(d_proxies, Vec<String>, vec!["127.0.0.1/32".into(), "::1/128".into()]);
default_fn!(d_user, String, "Remote-User".into());
default_fn!(d_groups, String, "Remote-Groups".into());
default_fn!(d_name, String, "Remote-Name".into());
default_fn!(d_email, String, "Remote-Email".into());
default_fn!(d_max_until, Dur, Dur::secs(90 * 86400));
default_fn!(d_groups_age, Dur, Dur::secs(7 * 86400));
default_fn!(d_retries, u32, 5);
default_fn!(d_status_cache, Dur, Dur::secs(15));
default_fn!(d_parallel, u32, 8);
default_fn!(d_timeout, Dur, Dur::secs(60));
default_fn!(d_token_file, String, "/etc/p-lace/host-token".into());
default_fn!(d_poll, Dur, Dur::secs(30));
default_fn!(d_stale, Dur, Dur::secs(15 * 60));
default_fn!(
    d_pam,
    Vec<String>,
    ["sshd", "gdm-password", "gdm-fingerprint", "gdm-smartcard", "gdm-authd"].map(String::from).to_vec()
);

/// `[server]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ServerConfig {
    /// TCP listener of the web UI, the API and tokens; empty: off (only the local socket).
    #[serde(default = "d_listen")]
    pub listen: String,
    /// Unix socket of the local command line.
    #[serde(default = "d_socket")]
    pub socket: String,
    /// The SQLite file.
    #[serde(default = "d_database")]
    pub database: String,
    /// Addresses or prefixes that may assert identity headers.
    #[serde(default = "d_proxies")]
    pub trusted_proxies: Vec<String>,
    /// Header with the login.
    #[serde(default = "d_user")]
    pub user_header: String,
    /// Header with the comma-separated groups.
    #[serde(default = "d_groups")]
    pub groups_header: String,
    /// Header with the display name.
    #[serde(default = "d_name")]
    pub name_header: String,
    /// Header with the mail address.
    #[serde(default = "d_email")]
    pub email_header: String,
    /// The server's administrator groups.
    pub admin_groups: Vec<String>,
    /// How far ahead a reservation's end may be.
    #[serde(default = "d_max_until")]
    pub max_until: Dur,
    /// How old asserted groups may be where the cache stands in for a request's groups (person tokens, hand-over).
    #[serde(default = "d_groups_age")]
    pub token_groups_max_age: Dur,
    /// TCP listener of the MCP service; empty: off.
    pub mcp_listen: String,
    /// Prometheus base URL; empty: no status. The workspace URL rule: plain http to a loopback literal only, no credentials.
    pub prometheus_url: String,
    /// The one TLS root for an https `prometheus_url`: a PEM file (a settings file's rules). Required for https.
    pub prometheus_tls_root: String,
    /// Tries of a reconcile before `status` is asked whether the target matches.
    #[serde(default = "d_retries")]
    pub adapter_retries: u32,
    /// How long an adapter's or Prometheus's status is reused.
    #[serde(default = "d_status_cache")]
    pub status_cache: Dur,
    /// Adapter calls at once.
    #[serde(default = "d_parallel")]
    pub adapter_parallel: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            listen: d_listen(),
            socket: d_socket(),
            database: d_database(),
            trusted_proxies: d_proxies(),
            user_header: d_user(),
            groups_header: d_groups(),
            name_header: d_name(),
            email_header: d_email(),
            admin_groups: Vec::new(),
            max_until: d_max_until(),
            token_groups_max_age: d_groups_age(),
            mcp_listen: String::new(),
            prometheus_url: String::new(),
            prometheus_tls_root: String::new(),
            adapter_retries: d_retries(),
            status_cache: d_status_cache(),
            adapter_parallel: d_parallel(),
        }
    }
}

/// `[adapters.<name>]`: the command and time limit, and every other key, which the adapter receives as `config`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AdapterConfig {
    /// The command, argv style; the verb is appended.
    pub command: Vec<String>,
    /// Time limit of one call.
    #[serde(default = "d_timeout")]
    pub timeout: Dur,
    /// The adapter's own settings.
    #[serde(flatten)]
    pub config: BTreeMap<String, Value>,
}

/// `[host]`: on a host, read by `place host ...`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HostConfig {
    /// The server's URL.
    pub server: String,
    /// File with the host token (0600, secret rules).
    #[serde(default = "d_token_file")]
    pub token_file: String,
    /// The one TLS root the host trusts for an https server: a PEM file (a settings file's rules). Required for https; there are
    /// no public roots.
    pub tls_root: String,
    /// The resource; empty: the short host name.
    pub resource: String,
    /// Polling interval of `place host sync`.
    #[serde(default = "d_poll")]
    pub poll: Dur,
    /// After this the copy of the register counts as stale.
    #[serde(default = "d_stale")]
    pub stale_after: Dur,
    /// PAM service files that get the notice.
    #[serde(default = "d_pam")]
    pub pam_services: Vec<String>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            server: String::new(),
            token_file: d_token_file(),
            tls_root: String::new(),
            resource: String::new(),
            poll: d_poll(),
            stale_after: d_stale(),
            pam_services: d_pam(),
        }
    }
}

/// The whole file.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// `[server]`.
    pub server: ServerConfig,
    /// `[links.<kind>]`: name to link template (templates are checked when `minijinja` is there).
    pub links: BTreeMap<String, BTreeMap<String, String>>,
    /// `[adapters.<name>]`.
    pub adapters: BTreeMap<String, AdapterConfig>,
    /// `[host]`.
    pub host: HostConfig,
}

fn err(file: &str, member: &str, why: &str) -> ConfigError {
    ConfigError { file: file.to_owned(), member: member.to_owned(), why: why.to_owned() }
}

/// Why the file at `path` was refused. For its mode p-ermit advises `chmod 600`, which would keep the commands that do
/// not run as root (the desktop notice, `place reserve`) from reading this one.
fn why_refused(path: &str, e: &SettingsError) -> String {
    let SettingsError::WritableByOthers { mode, .. } = e else { return e.to_string() };
    let word = format!("'{}'", path.replace('\'', "'\\''"));
    format!(
        "can be written by someone other than its owner (mode {mode:04o}); it must not be writable by its group or by others, and all must be able to read it: as root, run `chown root {word} && chmod 644 {word}`"
    )
}

/// Parse an address or a prefix; a bare address is a host route.
pub(crate) fn parse_net(s: &str) -> Option<IpNet> {
    s.parse::<IpNet>().ok().or_else(|| s.parse::<IpAddr>().ok().map(IpNet::from))
}

/// A header name: an HTTP token.
pub(crate) fn is_header_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

impl Config {
    /// Read and check the file at `path`; a file that does not exist is the defaults.
    ///
    /// # Errors
    /// The file is not acceptable (owner, mode, size, syntax, unknown or repeated key), or a member is wrong.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let label = path.display().to_string();
        let found = p_ermit::settings::read_toml_optional::<Config>(path)
            .map_err(|e| err(&label, "", &why_refused(&label, &e)))?;
        let cfg = found.unwrap_or_default();
        cfg.check(&label)?;
        Ok(cfg)
    }

    /// Parse and check a document that is already in memory.
    ///
    /// # Errors
    /// As [`Config::load`].
    pub fn parse(bytes: &[u8]) -> Result<Config, ConfigError> {
        let cfg: Config = p_ermit::settings::parse_toml(bytes).map_err(|e| err("<memory>", "", &e.to_string()))?;
        cfg.check("<memory>")?;
        Ok(cfg)
    }

    /// Check every member that serde could not.
    ///
    /// # Errors
    /// The first wrong member.
    pub fn check(&self, file: &str) -> Result<(), ConfigError> {
        let s = &self.server;
        let bad = |m: &str, w: &str| Err(err(file, m, w));
        if !s.listen.is_empty() && s.listen.parse::<SocketAddr>().is_err() {
            return bad("server.listen", "is neither empty (off) nor an address:port");
        }
        if !s.mcp_listen.is_empty() && s.mcp_listen.parse::<SocketAddr>().is_err() {
            return bad("server.mcp_listen", "is neither empty nor an address:port");
        }
        if !self.host.server.is_empty() {
            if let Err(why) = p_act::url_rule::check_url(&self.host.server) {
                return bad("host.server", why);
            }
            if self.host.server.starts_with("https://") && self.host.tls_root.is_empty() {
                return bad(
                    "host.tls_root",
                    "is required when host.server is https (the site's one TLS root, a PEM file)",
                );
            }
        }
        for (m, p) in
            [("server.socket", &s.socket), ("server.database", &s.database), ("host.token_file", &self.host.token_file)]
        {
            if !p.starts_with('/') || p.contains('\0') {
                return bad(m, "is not an absolute path");
            }
        }
        if s.trusted_proxies.iter().any(|n| parse_net(n).is_none()) {
            return bad("server.trusted_proxies", "has an entry that is not an address or a prefix");
        }
        let headers = [&s.user_header, &s.groups_header, &s.name_header, &s.email_header];
        if !headers.iter().all(|h| is_header_name(h)) {
            return bad("server.*_header", "is not a header name");
        }
        let lower: std::collections::BTreeSet<String> = headers.iter().map(|h| h.to_ascii_lowercase()).collect();
        if lower.len() != 4 {
            return bad("server.*_header", "two identity headers have the same name");
        }
        if s.admin_groups.iter().any(|g| validate::account(g, "admin_groups").is_err()) {
            return bad("server.admin_groups", "has an entry that is not a group name");
        }
        if !s.prometheus_url.is_empty() {
            if let Err(why) = p_act::url_rule::check_url(&s.prometheus_url) {
                return bad("server.prometheus_url", why);
            }
            if s.prometheus_url.contains('?') {
                return bad("server.prometheus_url", "has a query string");
            }
            if s.prometheus_url.starts_with("https://") && s.prometheus_tls_root.is_empty() {
                return bad(
                    "server.prometheus_tls_root",
                    "is required when server.prometheus_url is https (one TLS root, a PEM file)",
                );
            }
        }
        if !s.prometheus_tls_root.is_empty()
            && (!s.prometheus_tls_root.starts_with('/') || s.prometheus_tls_root.contains('\0'))
        {
            return bad("server.prometheus_tls_root", "is not an absolute path");
        }
        if s.adapter_parallel == 0 || s.adapter_retries == 0 {
            return bad("server.adapter_parallel", "adapter_parallel and adapter_retries are at least 1");
        }
        for (name, a) in &self.adapters {
            let m = format!("adapters.{name}");
            if validate::word(name, "adapters").is_err() || name == "notice" {
                return bad(&m, "is not a usable adapter name (a word; `notice` is built in)");
            }
            if a.command.is_empty() || a.command.iter().any(|c| c.is_empty() || c.contains('\0')) {
                return bad(&format!("{m}.command"), "is empty or has an empty argument");
            }
            if !a.command[0].starts_with('/') {
                return bad(&format!("{m}.command"), "does not start with an absolute path");
            }
        }
        for (kind, templates) in &self.links {
            if validate::word(kind, "links").is_err() {
                return bad("links", "has a table that is not named after a kind");
            }
            for (title, template) in templates {
                if validate::plain_nonempty(title, "links", validate::MAX_LABEL_VALUE).is_err() {
                    return bad(&format!("links.{kind}"), "has a title that is not acceptable");
                }
                if validate::plain_nonempty(template, "links", validate::MAX_URL).is_err() {
                    return bad(&format!("links.{kind}.{title}"), "is not acceptable text");
                }
                if let Err(why) = crate::links::check_syntax(template) {
                    return bad(&format!("links.{kind}.{title}"), why);
                }
            }
        }
        if !self.host.tls_root.is_empty() && (!self.host.tls_root.starts_with('/') || self.host.tls_root.contains('\0'))
        {
            return bad("host.tls_root", "is not an absolute path");
        }
        if self.host.pam_services.iter().any(|p| validate::word(p, "pam_services").is_err()) {
            return bad("host.pam_services", "has an entry that is not a service file name");
        }
        Ok(())
    }

    /// The rules' settings.
    #[must_use]
    pub fn policy(&self) -> Policy {
        Policy {
            admin_groups: self.server.admin_groups.clone(),
            max_until: self.server.max_until.0,
            adapters: self.adapters.keys().cloned().collect(),
            groups_max_age: self.server.token_groups_max_age.0,
            kind_links: self.links.clone(),
        }
    }
}
