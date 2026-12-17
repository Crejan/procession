//! `place host ...` (SPEC 8): what runs on a host that has the `notice` capability.
//!
//! - `sync`: poll the server for this host's notice with the host token, keep `/run/place/reservation.json`;
//! - `claim` / `unclaim`: the helpers a person runs through `sudo` to reserve or release this host through the server;
//! - `notice`, `gate`, `busy`: PAM and lifecycle readers of the local copy only (`host.rs` has their decisions);
//! - `install` / `uninstall`: the PAM lines, the autostart file, the unit and the tmpfiles line, exactly and marked.
//!
//! The network sits behind [`HostApi`], so everything but the TCP and TLS connection itself is tested against the real
//! router in process. The host token (a secret) is read from `token_file` by the secret rules (a regular file, mode 0600,
//! owned by root or the running user) and is never in an error.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use nix::syslog::{Facility, Priority, Severity};
use serde_json::{Value, json};

use crate::api::{Reply, ReservationRecord};
use crate::config::HostConfig;
use crate::host::{
    Gate, NoticeBody, NoticeFile, REFUSED_FILE, busy, gate, notice_text, read_notice_file, write_notice_file,
};
use crate::validate;

/// Where the copy of the reservation lives on a host.
pub const DEFAULT_STATE_DIR: &str = "/run/place";
/// The file in it.
pub const STATE_FILE: &str = "reservation.json";
/// The program the PAM lines, the autostart file, the unit and the sudo rule name.
pub const DEFAULT_BINARY: &str = "/usr/bin/place";
/// The unit that runs `place host sync`.
pub const HOST_UNIT: &str = include_str!("../contrib/p-lace-host.service");

// --- the network ---------------------------------------------------------------------------------------------------

/// The server's answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpAnswer {
    /// Status code.
    pub status: u16,
    /// The body as text (read by `p_ermit::json`, which refuses a repeated key).
    pub body: String,
    /// The `ETag` header, if any.
    pub etag: Option<String>,
}

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable(pub String);

impl fmt::Display for Unreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The server, as the host sees it: one request, one answer.
pub trait HostApi: Send + Sync {
    /// `method` `path` (under the server's URL) with the host token, an optional JSON body and `If-None-Match`.
    ///
    /// # Errors
    /// The server could not be reached or did not answer HTTP.
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        if_none_match: Option<&str>,
    ) -> Result<HttpAnswer, Unreachable>;
}

/// The real thing: `ureq` to `server` with the token, under the workspace's rules for a URL that a token is sent to
/// (`p_act::url_rule::check_url`: https with a DNS name, or plain http only to a strict loopback literal) and for the https
/// client (`p_act::https::agent`: TLS 1.3 only, exactly one root from `host.tls_root`, no redirect, no proxy from the
/// environment). The plain-http agent for a loopback literal follows no redirect and takes no proxy either.
pub struct UreqApi {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl UreqApi {
    /// A client of `server` (`https://place.example.org`) with the host `token`. `tls_root` is the PEM of the one certificate
    /// the host trusts, needed for an https server.
    ///
    /// # Errors
    /// `server` does not pass the workspace's URL rule (the message says which rule, never the URL); https without a root,
    /// or a root that is not one certificate.
    pub fn new(server: &str, token: String, tls_root: Option<&str>) -> Result<Self, String> {
        p_act::url_rule::check_url(server).map_err(|why| format!("host.server: {why}"))?;
        let base = server.trim_end_matches('/').to_owned();
        let timeout = Duration::from_secs(10);
        let agent = if base.starts_with("https://") {
            let pem = tls_root.ok_or("host.tls_root is required for an https server")?;
            p_act::https::agent(pem, timeout, Duration::from_secs(15)).map_err(|e| format!("host.tls_root: {e}"))?
        } else {
            let config = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .max_redirects_will_error(false)
                .proxy(None)
                .timeout_connect(Some(timeout))
                .timeout_per_read(Some(Duration::from_secs(15)))
                .build();
            ureq::Agent::new_with_config(config)
        };
        Ok(Self { base, token, agent })
    }
}

impl HostApi for UreqApi {
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        if_none_match: Option<&str>,
    ) -> Result<HttpAnswer, Unreachable> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {}", self.token);
        let unreachable = |e: ureq::Error| {
            Unreachable(format!("{}: {}", self.base, match e {
            ureq::Error::Timeout(_) => "timed out".to_owned(),
            ureq::Error::HostNotFound => "the name does not resolve".to_owned(),
            ureq::Error::ConnectionFailed => "the connection failed".to_owned(),
            ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "the TLS handshake failed (the server's certificate is not the configured root's, or it does not speak TLS 1.3)".to_owned(),
            _ => "the request failed".to_owned(),
        }))
        };
        let total = Some(Duration::from_secs(30));
        let mut response = match (method, body) {
            ("GET", _) => {
                let mut r = self.agent.get(&url).config().timeout_global(total).build().header("Authorization", &auth);
                if let Some(e) = if_none_match {
                    r = r.header("If-None-Match", e);
                }
                r.call().map_err(unreachable)?
            }
            ("POST", Some(b)) => self
                .agent
                .post(&url)
                .config()
                .timeout_global(total)
                .build()
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(b.to_string())
                .map_err(unreachable)?,
            ("DELETE", Some(b)) => self
                .agent
                .delete(&url)
                .force_send_body()
                .config()
                .timeout_global(total)
                .build()
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(b.to_string())
                .map_err(unreachable)?,
            _ => return Err(Unreachable("an unsupported request".to_owned())),
        };
        let status = response.status().as_u16();
        let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
        let body = response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()
            .map_err(|_| Unreachable(format!("{}: the answer was not read", self.base)))?;
        Ok(HttpAnswer { status, body, etag })
    }
}

/// The root certificate of the site, from `tls_root`: a regular file owned by root or the running user that group and others
/// cannot write (a settings file's rules; a certificate is not secret).
///
/// # Errors
/// The file is not acceptable or is not text.
pub fn read_tls_root(path: &Path) -> Result<String, String> {
    let bytes = p_ermit::settings::read_checked(path, 64 * 1024).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| format!("{}: not text", path.display()))
}

/// The host token, from `token_file`.
///
/// # Errors
/// The file is not acceptable (a secret's rules), is empty or is not a token; the message names the file, never the token.
pub fn read_token(path: &Path) -> Result<String, String> {
    let bytes = p_ermit::settings::read_secret_checked(path, 4096).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{}: not text", path.display()))?;
    let token = text.trim();
    if token.starts_with(crate::token::PREFIX) && !token.chars().any(char::is_whitespace) {
        Ok(token.to_owned())
    } else {
        Err(format!("{}: does not hold a place token", path.display()))
    }
}

/// This host's resource: `host.resource`, else the short host name.
///
/// # Errors
/// The name is not a resource id.
pub fn resource_name(cfg: &HostConfig, hostname: &dyn Fn() -> Option<String>) -> Result<String, String> {
    let name = if cfg.resource.is_empty() {
        hostname().map(|h| h.split('.').next().unwrap_or("").to_ascii_lowercase()).unwrap_or_default()
    } else {
        cfg.resource.clone()
    };
    validate::word(&name, "resource")
        .map_err(|_| "this host's resource name is not a resource id: set host.resource".to_owned())?;
    Ok(name)
}

/// The short name of this machine.
#[must_use]
pub fn system_hostname() -> Option<String> {
    nix::unistd::gethostname().ok().and_then(|h| h.into_string().ok())
}

// --- sync ----------------------------------------------------------------------------------------------------------

/// What `sync` remembers between polls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncState {
    /// The `ETag` of the last body that was written.
    pub etag: Option<String>,
    /// Whether the last poll failed (so that one line says it starts, and one that it ends).
    pub failing: bool,
}

/// What one poll did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncResult {
    /// A new body was written.
    Updated,
    /// The server said nothing changed; `fetched_at` was renewed.
    Unchanged,
}

/// Why a poll failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    /// No answer, or a server error: the copy stays and ages.
    Unreachable(String),
    /// The server refused (the token is wrong, the resource unknown): its closed code.
    Refused(u16, String),
    /// The answer is not a notice of this resource.
    Invalid(String),
    /// The copy could not be written.
    Write(String),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SyncError::Unreachable(w) => write!(f, "cannot reach the server: {w}"),
            SyncError::Refused(s, c) => write!(f, "the server refused ({s}, {c})"),
            SyncError::Invalid(w) => write!(f, "the answer is not usable: {w}"),
            SyncError::Write(w) => write!(f, "cannot write the copy: {w}"),
        }
    }
}

fn error_code(text: &str) -> String {
    p_ermit::json::parse(text)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
        .filter(|c| c.len() <= 40 && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
        .unwrap_or_else(|| "unknown".to_owned())
}

fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if !dir.exists() {
        std::fs::DirBuilder::new().mode(0o755).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// One poll: ask for the notice (with `If-None-Match` while the copy is the one the tag is for), and write the copy.
///
/// # Errors
/// [`SyncError`]; the old copy is left as it was.
pub fn sync_once(
    api: &dyn HostApi,
    state_dir: &Path,
    resource: &str,
    now: Timestamp,
    st: &mut SyncState,
) -> Result<SyncResult, SyncError> {
    let path = state_dir.join(STATE_FILE);
    let current = read_notice_file(&path).ok().flatten().filter(|f| f.resource == resource);
    // "Not modified" renews the copy, so ask for it only while the copy is the one the tag is for. A reboot wipes /run,
    // and a claim or release on this host writes the copy too.
    if current.as_ref().map(NoticeFile::etag) != st.etag {
        st.etag = None;
    }
    let route = format!("/api/v1/resources/{resource}/notice");
    let answer = api.request("GET", &route, None, st.etag.as_deref()).map_err(|e| SyncError::Unreachable(e.0))?;
    match answer.status {
        304 => {
            let Some(mut file) = current else {
                return Err(SyncError::Invalid("not modified, but there is no copy".to_owned()));
            };
            file.fetched_at = now;
            ensure_dir(state_dir)
                .and_then(|()| write_notice_file(state_dir, &file))
                .map_err(|e| SyncError::Write(e.kind().to_string()))?;
            Ok(SyncResult::Unchanged)
        }
        200 => {
            let mut v = p_ermit::json::parse(&answer.body).map_err(|e| SyncError::Invalid(e.to_string()))?;
            if v.get("type").and_then(Value::as_str) != Some("notice") {
                return Err(SyncError::Invalid("not a notice".to_owned()));
            }
            if let Value::Object(o) = &mut v {
                o.remove("type");
                o.remove("schema_version"); // NoticeBody has its own, equal member
                o.insert("schema_version".into(), 1.into());
            }
            let body: NoticeBody =
                serde_json::from_value(v).map_err(|_| SyncError::Invalid("a member is wrong or unknown".to_owned()))?;
            if body.resource != resource {
                return Err(SyncError::Invalid("the notice is for another resource".to_owned()));
            }
            let file = NoticeFile::new(body, now);
            file.validate().map_err(|w| SyncError::Invalid(w.to_owned()))?;
            ensure_dir(state_dir)
                .and_then(|()| write_notice_file(state_dir, &file))
                .map_err(|e| SyncError::Write(e.kind().to_string()))?;
            st.etag = answer.etag;
            Ok(SyncResult::Updated)
        }
        s @ (400..=499) => Err(SyncError::Refused(s, error_code(&answer.body))),
        s => Err(SyncError::Unreachable(format!("the server answered {s}"))),
    }
}

/// Poll until `pause` says stop: `pause(d)` waits `d` (or returns at once in a test) and returns whether to go on. One
/// line goes to `log` when polling starts failing and one when it works again, not one per poll.
pub fn run_sync(
    api: &dyn HostApi,
    state_dir: &Path,
    resource: &str,
    poll: Duration,
    now: &dyn Fn() -> Timestamp,
    log: &mut dyn FnMut(&str),
    pause: &mut dyn FnMut(Duration) -> bool,
) {
    let mut st = SyncState::default();
    loop {
        match sync_once(api, state_dir, resource, now(), &mut st) {
            Ok(_) => {
                if st.failing {
                    log("place host sync: the server answers again; the copy of the reservation is current");
                    st.failing = false;
                }
            }
            Err(e) => {
                if !st.failing {
                    log(&format!(
                        "place host sync: {e}; the copy of the reservation stays and ages, and is unknown after stale_after"
                    ));
                    st.failing = true;
                }
            }
        }
        if !pause(poll) {
            return;
        }
    }
}

// --- claim and unclaim ---------------------------------------------------------------------------------------------

/// The passwd and group databases, for the sudo caller and for `gate`.
pub trait HostAccounts: Send + Sync {
    /// The login and primary group of `uid`.
    fn user(&self, uid: u32) -> Option<(String, u32)>;
    /// The names of all groups of `login`; an error is never "no groups".
    ///
    /// # Errors
    /// The database could not be read.
    fn groups(&self, login: &str, gid: u32) -> Result<Vec<String>, std::io::Error>;
    /// The primary group of `login`.
    fn primary_gid(&self, login: &str) -> Option<u32>;
}

/// The system's databases.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemHostAccounts;

impl HostAccounts for SystemHostAccounts {
    fn user(&self, uid: u32) -> Option<(String, u32)> {
        let u = nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(uid)).ok().flatten()?;
        Some((u.name, u.gid.as_raw()))
    }
    fn groups(&self, login: &str, gid: u32) -> Result<Vec<String>, std::io::Error> {
        p_ermit::peer::account_groups(login, gid)
            .map_err(|e| std::io::Error::new(e.source_error().kind(), "the group database could not be read"))
    }
    fn primary_gid(&self, login: &str) -> Option<u32> {
        nix::unistd::User::from_name(login).ok().flatten().map(|u| u.gid.as_raw())
    }
}

/// Who asked: the login and groups the request names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// Login.
    pub login: String,
    /// Groups (names).
    pub groups: Vec<String>,
}

/// The caller of `claim`/`unclaim`: from `SUDO_UID` only (argv names nobody), and `SUDO_USER` must match the account of that
/// uid, as the seat helpers do (SPEC 8.4).
///
/// # Errors
/// What is missing or does not match, without echoing the values.
pub fn caller_from_sudo(
    sudo_uid: Option<&str>,
    sudo_user: Option<&str>,
    accounts: &dyn HostAccounts,
) -> Result<Caller, String> {
    let uid: u32 = sudo_uid
        .ok_or("this is run through sudo (SUDO_UID is not set)")?
        .parse()
        .map_err(|_| "SUDO_UID is not a number".to_owned())?;
    let (login, gid) = accounts.user(uid).ok_or("the account of SUDO_UID is not known here")?;
    if sudo_user != Some(login.as_str()) {
        return Err("SUDO_USER does not match the account of SUDO_UID".to_owned());
    }
    let groups =
        accounts.groups(&login, gid).map_err(|_| "the groups of the caller could not be read: try again".to_owned())?;
    Ok(Caller { login, groups })
}

fn refusal_text(answer: &HttpAnswer) -> String {
    let v = p_ermit::json::parse(&answer.body).unwrap_or(Value::Null);
    let code = error_code(&answer.body);
    let message = v["error"]["message"].as_str().unwrap_or("");
    format!("{code}: {}", crate::api::shown(message, 200))
}

/// Why a claim or release did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimError {
    /// The server could not be reached: refused, because a claim the register does not know is what this rule prevents.
    Unreachable(String),
    /// The server's rules said no (`code: words`), or the answer was not understood.
    Refused(String),
}

fn through_server(
    api: &dyn HostApi,
    server: &str,
    method: &str,
    path: &str,
    body: &Value,
) -> Result<Reply, ClaimError> {
    let answer = api.request(method, path, Some(body), None).map_err(|e| {
        ClaimError::Unreachable(format!(
            "cannot reach the server {}: {}; a local claim that the register does not know is refused",
            crate::api::shown(server, 200),
            e.0
        ))
    })?;
    if !(200..300).contains(&answer.status) {
        return Err(ClaimError::Refused(refusal_text(&answer)));
    }
    let v = p_ermit::json::parse(&answer.body)
        .map_err(|_| ClaimError::Refused("the answer is not understood".to_owned()))?;
    serde_json::from_value(v).map_err(|_| ClaimError::Refused("the answer is not understood".to_owned()))
}

/// Reserve this host's resource for `caller` through the server.
///
/// # Errors
/// [`ClaimError`].
pub fn claim(
    api: &dyn HostApi,
    server: &str,
    resource: &str,
    caller: &Caller,
    purpose: &str,
    until: Option<Timestamp>,
) -> Result<ReservationRecord, ClaimError> {
    let body = json!({"login": caller.login, "groups": caller.groups, "purpose": purpose, "until": until.map(|t| t.to_string())});
    match through_server(api, server, "POST", &format!("/api/v1/resources/{resource}/reservations"), &body)? {
        Reply::Reservation(r) => Ok(r),
        _ => Err(ClaimError::Refused("the answer is not understood".to_owned())),
    }
}

/// Release `caller`'s place of this host's resource through the server.
///
/// # Errors
/// [`ClaimError`].
pub fn unclaim(api: &dyn HostApi, server: &str, resource: &str, caller: &Caller) -> Result<(), ClaimError> {
    let body = json!({"login": caller.login, "groups": caller.groups});
    match through_server(api, server, "DELETE", &format!("/api/v1/resources/{resource}/reservations"), &body)? {
        Reply::Released { .. } => Ok(()),
        _ => Err(ClaimError::Refused("the answer is not understood".to_owned())),
    }
}

// --- the local readers ---------------------------------------------------------------------------------------------

/// What `place host notice` prints for `login` (nothing for a login that is allowed, a free host, no copy, or an
/// unreadable one: a copy that cannot be trusted warns nobody).
#[must_use]
pub fn run_notice(state_dir: &Path, login: &str, now: Timestamp, stale_after: Duration) -> Option<String> {
    let file = read_notice_file(&state_dir.join(STATE_FILE)).ok().flatten();
    notice_text(file.as_ref(), login, now, jiff::SignedDuration::try_from(stale_after).ok()?)
}

/// What `place host gate` decides for `pam_user`. A copy that is missing or unreadable, a group lookup that fails, or
/// anything unclear allows: the gate only adds a denial on top of the host's own stack, and only when sure.
#[must_use]
pub fn run_gate(
    state_dir: &Path,
    pam_user: &str,
    accounts: &dyn HostAccounts,
    now: Timestamp,
    stale_after: Duration,
) -> Gate {
    let Ok(stale) = jiff::SignedDuration::try_from(stale_after) else { return Gate::Allow };
    let Ok(Some(file)) = read_notice_file(&state_dir.join(STATE_FILE)) else { return Gate::Allow };
    let groups = accounts.primary_gid(pam_user).and_then(|gid| accounts.groups(pam_user, gid).ok());
    match groups {
        Some(g) => gate(Some(&file), pam_user, &g, now, stale),
        // We cannot tell whether the account is in an exempt group: deny only a login that nothing could exempt.
        None => {
            if file.exempt_groups.is_empty() {
                gate(Some(&file), pam_user, &[], now, stale)
            } else {
                Gate::Allow
            }
        }
    }
}

/// `place host busy`: the answer, or "unknown" (exit 4) for a copy that cannot be read.
#[must_use]
pub fn run_busy(state_dir: &Path, now: Timestamp, stale_after: Duration, fail_open: bool) -> crate::host::Busy {
    let stale = jiff::SignedDuration::try_from(stale_after).unwrap_or(jiff::SignedDuration::from_secs(900));
    match read_notice_file(&state_dir.join(STATE_FILE)) {
        Ok(file) => busy(file.as_ref(), now, stale, fail_open),
        Err(e) => {
            let why = format!(
                "state of the reservation unknown: the local copy cannot be used ({})",
                crate::api::shown(&e.to_string(), 200)
            );
            crate::host::busy_unknown(why, fail_open)
        }
    }
}

// --- install -------------------------------------------------------------------------------------------------------

/// The mark at the end of every PAM line `install` writes, so that `uninstall` removes exactly those.
pub const PAM_MARK: &str = "# p-lace host";

/// A service of the greeter (`gdm-password`, `gdm-fingerprint`, `gdm-smartcard`, `gdm-authd`): there the gate is followed
/// by `pam_nologin` and `pam_deny`, so that the refusal carries a text the greeter shows (SPEC 8.2).
fn is_greeter(service: &str) -> bool {
    service.starts_with("gdm-")
}

/// The warn line, and the gate's lines: one for every service but a greeter's, three for a greeter's. The gate exits 0 and
/// both other lines are skipped; it refuses (or cannot run) and `pam_nologin` shows `refused` as an error message
/// to anyone but uid 0 and returns, and `pam_deny` refuses whatever the text file did.
fn pam_lines(binary: &str, greeter: bool) -> (String, Vec<String>) {
    let session = format!("session optional pam_exec.so stdout quiet {binary} host notice {PAM_MARK}");
    let account = if greeter {
        vec![
            format!("account [success=2 default=ignore] pam_exec.so quiet {binary} host gate {PAM_MARK}"),
            format!("account requisite pam_nologin.so file={DEFAULT_STATE_DIR}/{REFUSED_FILE} {PAM_MARK}"),
            format!("account requisite pam_deny.so {PAM_MARK}"),
        ]
    } else {
        vec![format!("account requisite pam_exec.so stdout quiet {binary} host gate {PAM_MARK}")]
    };
    (session, account)
}

fn autostart(binary: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=place notice\nComment=Tells you when this host is reserved by someone else\nExec={binary} host notice --desktop\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"
    )
}

fn tmpfiles() -> String {
    format!("# p-lace: the copy of this host's reservation\nd {DEFAULT_STATE_DIR} 0755 root root -\n")
}

fn write_file(path: &Path, content: &str, mode: u32) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("p-lace-tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&tmp)?;
    f.set_permissions(std::fs::Permissions::from_mode(mode))?;
    f.write_all(content.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// `with` the PAM lines in `original`: the gate before the first `account` (or `@include`) line, the notice at the end.
fn with_pam_lines(original: &str, binary: &str, greeter: bool) -> String {
    let (session, account) = pam_lines(binary, greeter);
    let mut lines: Vec<String> = original.lines().filter(|l| !l.contains(PAM_MARK)).map(str::to_owned).collect();
    let at = lines.iter().position(|l| {
        let t = l.trim_start();
        t.starts_with("account") || t.starts_with("@include")
    });
    let at = at.unwrap_or(lines.len());
    lines.splice(at..at, account);
    lines.push(session);
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn without_pam_lines(original: &str) -> String {
    let mut out: String = original.lines().filter(|l| !l.contains(PAM_MARK)).collect::<Vec<_>>().join("\n");
    if original.is_empty() || !out.is_empty() {
        out.push('\n');
    }
    out
}

/// What a PAM service name stands for under a root.
enum Service {
    /// This file, and the link it was reached through, if it is one.
    File { path: PathBuf, link: Option<PathBuf> },
    /// There is none (or a link that leads nowhere).
    Missing,
    /// A link that does not stay under `<root>/etc`, or goes on for too long: not ours to write through.
    Left(PathBuf),
}

/// `<root>/etc/pam.d/<name>`, with a symbolic link followed to the file it names, as long as that stays under
/// `<root>/etc`. On Debian `gdm-smartcard` is such a link (the alternatives system points it at one of three files);
/// a write by rename onto the link would replace it with a file and the alternatives system would lose it, so the
/// lines are written into the file and the link stays a link. An absolute link is read as under `root`.
fn service_file(root: &Path, name: &str) -> std::io::Result<Service> {
    let start = root.join("etc/pam.d").join(name);
    let mut path = start.clone();
    for _ in 0..8 {
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Service::Missing),
            Err(e) => return Err(e),
            Ok(m) if !m.file_type().is_symlink() => {
                let link = (path != start).then_some(start);
                return Ok(Service::File { path, link });
            }
            Ok(_) => {
                let to = std::fs::read_link(&path)?;
                let joined = if to.is_absolute() {
                    root.join(to.strip_prefix("/").unwrap_or(&to))
                } else {
                    path.parent().unwrap_or(root).join(to)
                };
                path = lexically_clean(&joined);
                if !path.starts_with(root.join("etc")) {
                    return Ok(Service::Left(path));
                }
            }
        }
    }
    Ok(Service::Left(path))
}

fn lexically_clean(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// What `install` did, one line each.
pub type Report = Vec<String>;

/// Write the PAM lines into the named service files under `root` (`/etc/pam.d/<name>`), the autostart file, the unit and the
/// tmpfiles line. Idempotent; lines of an earlier release are replaced, not doubled. A named PAM service that has no file
/// is reported and skipped; a link is written through (see [`service_file`]).
///
/// # Errors
/// I/O, naming the file.
pub fn install(root: &Path, cfg: &HostConfig, binary: &str) -> Result<Report, String> {
    use std::os::unix::fs::PermissionsExt;
    let mut report = Report::new();
    let io = |p: &Path, e: std::io::Error| format!("{}: {}", p.display(), e.kind());
    for svc in &cfg.pam_services {
        let shown = root.join("etc/pam.d").join(svc);
        match service_file(root, svc).map_err(|e| io(&shown, e))? {
            Service::File { path, link } => {
                let original = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
                let mode = std::fs::metadata(&path).map_err(|e| io(&path, e))?.permissions().mode() & 0o7777;
                write_file(&path, &with_pam_lines(&original, binary, is_greeter(svc)), mode)
                    .map_err(|e| io(&path, e))?;
                report.push(match link {
                    Some(l) => format!("pam: {} (through the link {})", path.display(), l.display()),
                    None => format!("pam: {}", path.display()),
                });
            }
            Service::Missing => report.push(format!("skipped, no such PAM service file: {}", shown.display())),
            Service::Left(to) => report.push(format!(
                "skipped, {} is a link that leaves {}/etc: {}",
                shown.display(),
                root.display(),
                to.display()
            )),
        }
    }
    let files: [(PathBuf, String, u32); 3] = [
        (root.join("etc/xdg/autostart/place-notice.desktop"), autostart(binary), 0o644),
        (root.join("etc/systemd/system/p-lace-host.service"), HOST_UNIT.replace(DEFAULT_BINARY, binary), 0o644),
        (root.join("etc/tmpfiles.d/p-lace.conf"), tmpfiles(), 0o644),
    ];
    for (path, content, mode) in files {
        write_file(&path, &content, mode).map_err(|e| io(&path, e))?;
        report.push(format!("wrote: {}", path.display()));
    }
    Ok(report)
}

/// Remove exactly what `install` wrote, and the text of the last refusal.
///
/// # Errors
/// I/O, naming the file.
pub fn uninstall(root: &Path, cfg: &HostConfig) -> Result<Report, String> {
    use std::os::unix::fs::PermissionsExt;
    let mut report = Report::new();
    let io = |p: &Path, e: std::io::Error| format!("{}: {}", p.display(), e.kind());
    for svc in &cfg.pam_services {
        let shown = root.join("etc/pam.d").join(svc);
        if let Service::File { path, .. } = service_file(root, svc).map_err(|e| io(&shown, e))? {
            let original = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
            if original.contains(PAM_MARK) {
                let mode = std::fs::metadata(&path).map_err(|e| io(&path, e))?.permissions().mode() & 0o7777;
                write_file(&path, &without_pam_lines(&original), mode).map_err(|e| io(&path, e))?;
                report.push(format!("pam: {}", path.display()));
            }
        }
    }
    for rel in [
        "etc/xdg/autostart/place-notice.desktop",
        "etc/systemd/system/p-lace-host.service",
        "etc/tmpfiles.d/p-lace.conf",
        "run/place/refused",
    ] {
        let path = root.join(rel);
        match std::fs::remove_file(&path) {
            Ok(()) => report.push(format!("removed: {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(&path, e)),
        }
    }
    Ok(report)
}

// --- the environment of a host command -----------------------------------------------------------------------------

/// What `place host` reads from its surroundings; tests replace each part.
#[derive(Clone, Default)]
pub struct HostEnv {
    /// Environment variables (`PAM_USER`, `PAM_TYPE`, `SUDO_UID`, `SUDO_USER`); `None` is the process's own.
    pub vars: Option<BTreeMap<String, String>>,
    /// The server; `None` builds one from `host.server` and the token file.
    pub api: Option<Arc<dyn HostApi>>,
    /// The account databases; `None` is the system's.
    pub accounts: Option<Arc<dyn HostAccounts>>,
    /// The short host name; `None` asks the system.
    pub hostname: Option<String>,
    /// Where the copy lives; `None` is [`DEFAULT_STATE_DIR`].
    pub state_dir: Option<PathBuf>,
    /// The `sudo` program; `None` is `sudo` from the path.
    pub sudo: Option<PathBuf>,
    /// Where [`HostEnv::tell_admin`] writes; `None` is the system log.
    pub journal: Option<Journal>,
}

/// A sink for lines to the host's administrator.
pub type Journal = Arc<dyn Fn(&str) + Send + Sync>;

impl fmt::Debug for HostEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostEnv")
    }
}

impl HostEnv {
    /// A variable of the environment.
    #[must_use]
    pub fn var(&self, name: &str) -> Option<String> {
        match &self.vars {
            Some(m) => m.get(name).cloned(),
            None => std::env::var(name).ok(),
        }
    }

    /// One line for the host's administrator, from a command that a login runs: to the system log (facility `auth`),
    /// never to standard output or error. Text from outside is escaped. A log that cannot be written fails nothing.
    pub fn tell_admin(&self, line: &str) {
        let line = crate::api::shown(line, 600);
        match &self.journal {
            Some(sink) => sink(&line),
            None => {
                let priority = Priority::new(Severity::LOG_ERR, Facility::LOG_AUTH);
                let _ = nix::syslog::syslog(priority, line.as_str());
            }
        }
    }

    /// The account databases.
    #[must_use]
    pub fn accounts(&self) -> Arc<dyn HostAccounts> {
        self.accounts.clone().unwrap_or_else(|| Arc::new(SystemHostAccounts))
    }

    /// The directory of the copy.
    #[must_use]
    pub fn state_dir(&self) -> PathBuf {
        self.state_dir.clone().unwrap_or_else(|| PathBuf::from(DEFAULT_STATE_DIR))
    }

    /// This host's resource.
    ///
    /// # Errors
    /// The name is not a resource id.
    pub fn resource(&self, cfg: &HostConfig) -> Result<String, String> {
        resource_name(cfg, &|| self.hostname.clone().or_else(system_hostname))
    }

    /// The server, as the host token reaches it.
    ///
    /// # Errors
    /// No server configured, an unacceptable token file or URL.
    pub fn api(&self, cfg: &HostConfig) -> Result<Arc<dyn HostApi>, String> {
        if let Some(a) = &self.api {
            return Ok(Arc::clone(a));
        }
        if cfg.server.is_empty() {
            return Err("host.server is not set".to_owned());
        }
        p_act::url_rule::check_url(&cfg.server).map_err(|why| format!("host.server: {why}"))?;
        let root = if cfg.server.starts_with("https://") {
            if cfg.tls_root.is_empty() {
                return Err("host.tls_root is required for an https server".to_owned());
            }
            Some(read_tls_root(Path::new(&cfg.tls_root))?)
        } else {
            None
        };
        let token = read_token(Path::new(&cfg.token_file))?;
        Ok(Arc::new(UreqApi::new(&cfg.server, token, root.as_deref())?))
    }
}
