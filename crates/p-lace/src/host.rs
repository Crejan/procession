//! `notice`: the host knows who holds it (SPEC 8), as far as it needs no network.
//!
//! The server's part is a read model ([`Core::notice`]: what a host should show, and an ETag). The host's part
//! reads one local file, `/run/place/reservation.json`, and decides from it alone: what to print at login
//! ([`notice_text`]), whether to refuse a login ([`gate`]), whether the resource is reserved ([`busy`]). All of these
//! are functions of the file's content, the clock and the caller; the clock is a parameter. `sync` and `claim`, which
//! talk to the server, are not here.
//!
//! The file is a read copy of the register, never a source of truth, and **text another writer could have touched**:
//! it is validated when read (refused whole if it fails) and escaped when printed.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::{SignedDuration, Timestamp};
use p_ermit::text;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Refusal, Result};
use crate::model::Reservation;
use crate::ops::Core;
use crate::store::Store;
use crate::validate;

/// Exit code of `place host busy` and `place busy`: free.
pub const EXIT_FREE: u8 = 0;
/// Exit code for a refusal (also: `host gate` denying a login).
pub const EXIT_REFUSED: u8 = 1;
/// Exit code for a usage error.
pub const EXIT_USAGE: u8 = 2;
/// Exit code of `busy`: reserved.
pub const EXIT_HELD: u8 = 3;
/// Exit code of `busy`: unknown (no file, or stale).
pub const EXIT_UNKNOWN: u8 = 4;

/// Largest notice file the host reads, in bytes.
pub const MAX_NOTICE_BYTES: u64 = 1024 * 1024;
/// Most holders and most allowed logins in one file.
pub const MAX_HOLDERS: usize = 1000;

/// What `notice` does on a login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Tell the person who logs in.
    Warn,
    /// Refuse accounts that are not exempt, while the file is fresh.
    Enforce,
}

/// One holder, as a host shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoticeHolder {
    /// Login.
    pub login: String,
    /// Display name (the login if none is known).
    pub name: String,
    /// The holder's purpose.
    pub purpose: String,
    /// Since when.
    pub since: Timestamp,
    /// The end, or `None`.
    pub until: Option<Timestamp>,
}

/// What the server answers to `GET resources/<id>/notice`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoticeBody {
    /// Always 1.
    pub schema_version: u32,
    /// The resource.
    pub resource: String,
    /// The mode.
    pub mode: Mode,
    /// Groups never gated: the resource's and the server's `admin_groups` and the capability's `exempt_groups`.
    pub exempt_groups: Vec<String>,
    /// Who holds it now (reservations that are over are left out).
    pub holders: Vec<NoticeHolder>,
    /// Every holder, sharee and login an adapter added.
    pub allowed_logins: Vec<String>,
}

impl NoticeBody {
    /// The ETag of this body: it changes when, and only when, what a host would show changes.
    #[must_use]
    pub fn etag(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let digest = Sha256::digest(bytes);
        let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        format!("\"{hex}\"")
    }
}

/// `/run/place/reservation.json`: the body and the time of the last successful fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoticeFile {
    /// Always 1.
    pub schema_version: u32,
    /// The resource.
    pub resource: String,
    /// When the server last answered.
    pub fetched_at: Timestamp,
    /// The mode.
    pub mode: Mode,
    /// Exempt groups.
    pub exempt_groups: Vec<String>,
    /// Holders.
    pub holders: Vec<NoticeHolder>,
    /// Allowed logins.
    pub allowed_logins: Vec<String>,
}

impl NoticeFile {
    /// The file a host writes after fetching `body` at `fetched_at`.
    #[must_use]
    pub fn new(body: NoticeBody, fetched_at: Timestamp) -> Self {
        Self {
            schema_version: body.schema_version,
            resource: body.resource,
            fetched_at,
            mode: body.mode,
            exempt_groups: body.exempt_groups,
            holders: body.holders,
            allowed_logins: body.allowed_logins,
        }
    }

    /// The `ETag` of the body this file holds ([`NoticeBody::etag`]).
    pub(crate) fn etag(&self) -> String {
        NoticeBody {
            schema_version: self.schema_version,
            resource: self.resource.clone(),
            mode: self.mode,
            exempt_groups: self.exempt_groups.clone(),
            holders: self.holders.clone(),
            allowed_logins: self.allowed_logins.clone(),
        }
        .etag()
    }

    /// A file that fails this is refused whole (README: a state file of a program's own that fails validation when
    /// read back).
    pub(crate) fn validate(&self) -> std::result::Result<(), &'static str> {
        let plain = |s: &str, max: usize| text::check(s).is_ok() && s.chars().count() <= max;
        if self.schema_version != 1 {
            return Err("schema_version is not 1");
        }
        if validate::word(&self.resource, "resource").is_err() {
            return Err("resource is not a resource id");
        }
        if self.holders.len() > MAX_HOLDERS
            || self.allowed_logins.len() > MAX_HOLDERS * 4
            || self.exempt_groups.len() > 4 * validate::MAX_ITEMS
        {
            return Err("too many entries");
        }
        if !self.exempt_groups.iter().chain(&self.allowed_logins).all(|s| validate::account(s, "x").is_ok()) {
            return Err("a login or group name is not acceptable");
        }
        let ok = self.holders.iter().all(|h| {
            validate::account(&h.login, "x").is_ok()
                && plain(&h.name, validate::MAX_NAME)
                && plain(&h.purpose, validate::MAX_PURPOSE)
        });
        if ok { Ok(()) } else { Err("a holder has text that is not acceptable") }
    }
}

/// Why the file could not be used. Never carries a value from the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileError(pub String);

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FileError {}

/// Read the notice file: owner root or the running user, not writable by group or others, size limit, strict JSON
/// (repeated key refused), validated. `Ok(None)` if there is no file.
///
/// # Errors
/// The file exists and is not acceptable; the caller decides what that means (`gate` and `notice`: as free; `busy`:
/// unknown).
pub fn read_notice_file(path: &Path) -> std::result::Result<Option<NoticeFile>, FileError> {
    let label = path.display().to_string();
    let bytes = match p_ermit::settings::read_checked(path, MAX_NOTICE_BYTES) {
        Ok(b) => b,
        Err(p_ermit::settings::SettingsError::NotFound(_)) => return Ok(None),
        Err(e) => return Err(FileError(format!("{label}: {e}"))),
    };
    let file: NoticeFile = p_ermit::json::from_slice(&bytes).map_err(|e| FileError(format!("{label}: {e}")))?;
    file.validate().map_err(|why| FileError(format!("{label}: {why}")))?;
    Ok(Some(file))
}

/// Write the notice file atomically: a temporary file in the same directory, mode 0644 set explicitly, flushed, then
/// renamed over `dir/reservation.json`.
///
/// # Errors
/// I/O.
pub fn write_notice_file(dir: &Path, file: &NoticeFile) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(file).map_err(std::io::Error::other)?;
    write_whole(dir, "reservation.json", &bytes)
}

/// The text a login that the gate refused is shown on a greeter (SPEC 8.2), `dir/refused`: what the gate printed,
/// written just before it exits non-zero, whole or not at all.
///
/// # Errors
/// I/O.
pub fn write_refused_text(dir: &Path, text: &str) -> std::io::Result<()> {
    write_whole(dir, REFUSED_FILE, text.as_bytes())
}

/// The name of the refusal text in the directory of the copy; the PAM line of the greeter services names it.
pub const REFUSED_FILE: &str = "refused";

/// A temporary file of a name of its own in `dir` (writers run beside each other: the sync service, a claim or release
/// on the host, two refused logins), mode 0644 set explicitly, flushed, then renamed over `dir/name`.
fn write_whole(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let nth = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.{}.{nth}.tmp", std::process::id()));
    let written = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o644).open(&tmp)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, dir.join(name))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

// --- the server's read model ---------------------------------------------------------------------------------

impl<S: Store> Core<S> {
    /// Who holds `resource` now: its open reservations whose end has not come, oldest first.
    ///
    /// # Errors
    /// `unknown-resource`.
    pub fn holders(&self, resource: &str, now: Timestamp) -> Result<Vec<NoticeHolder>> {
        self.resource(resource)?;
        self.store.transaction(|tx| {
            let mut open: Vec<Reservation> =
                tx.reservations_of(resource)?.into_iter().filter(|r| r.until.is_none_or(|u| u > now)).collect();
            open.sort_by(|a, b| (a.since, &a.holder).cmp(&(b.since, &b.holder)));
            open.iter()
                .map(|r| {
                    let name = tx
                        .person(&r.holder)?
                        .map(|p| p.name)
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| r.holder.clone());
                    Ok(NoticeHolder {
                        login: r.holder.clone(),
                        name,
                        purpose: r.purpose.clone(),
                        since: r.since,
                        until: r.until,
                    })
                })
                .collect()
        })
    }

    /// What a host of `resource` should show (SPEC 8.1). Needs the `notice` capability.
    ///
    /// # Errors
    /// `unknown-resource`; `invalid` if the resource has no `notice` capability.
    pub fn notice(&self, resource: &str, now: Timestamp) -> Result<NoticeBody> {
        let res = self.resource(resource)?;
        let Some(settings) = res.def.capabilities.get("notice") else {
            return Err(Refusal::invalid("resource", "has no notice capability").into());
        };
        let mode =
            if settings.get("mode").and_then(|m| m.as_str()) == Some("enforce") { Mode::Enforce } else { Mode::Warn };
        let mut exempt: Vec<String> = res.def.admin_groups.clone();
        exempt.extend(self.policy.admin_groups.iter().cloned());
        exempt.extend(
            settings
                .get("exempt_groups")
                .and_then(|g| g.as_array())
                .into_iter()
                .flatten()
                .filter_map(|g| g.as_str().map(str::to_owned)),
        );
        exempt.sort();
        exempt.dedup();
        let holders = self.holders(resource, now)?;
        let mut allowed: Vec<String> = holders.iter().map(|h| h.login.clone()).collect();
        for r in self.reservations(resource)?.into_iter().filter(|r| r.until.is_none_or(|u| u > now)) {
            allowed.extend(r.shared_with);
            allowed.extend(r.logins);
        }
        allowed.sort();
        allowed.dedup();
        Ok(NoticeBody {
            schema_version: 1,
            resource: res.def.id,
            mode,
            exempt_groups: exempt,
            holders,
            allowed_logins: allowed,
        })
    }
}

// --- the host's decisions ------------------------------------------------------------------------------------

/// What the local copy says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostState {
    /// No file was ever written.
    Missing,
    /// Dated more than `stale_after` before or after the host's clock: nothing says it is current. `since` is its date,
    /// `was_held` what it said.
    Stale {
        /// `fetched_at` of the copy.
        since: Timestamp,
        /// Whether it then named a holder.
        was_held: bool,
    },
    /// Fresh, nobody holds it.
    Free,
    /// Fresh, held by these (those whose end has not come).
    Held(Vec<NoticeHolder>),
}

/// The state of `file` at `now`, the one judgement of whether a copy is current. A holder whose `until` has passed
/// counts as gone. A copy dated more than `stale_after` ahead of `now` (the clock was stepped back) is as stale as one
/// that old, or `enforce` would go on refusing until the clock had caught up.
#[must_use]
pub fn state(file: Option<&NoticeFile>, now: Timestamp, stale_after: SignedDuration) -> HostState {
    let Some(f) = file else { return HostState::Missing };
    let active: Vec<NoticeHolder> = f.holders.iter().filter(|h| h.until.is_none_or(|u| u > now)).cloned().collect();
    if now.duration_since(f.fetched_at).abs() > stale_after {
        return HostState::Stale { since: f.fetched_at, was_held: !f.holders.is_empty() };
    }
    if active.is_empty() { HostState::Free } else { HostState::Held(active) }
}

fn shown(s: &str, max: usize) -> String {
    text::escape_clipped(s, max).text
}

/// One holder as the one line `notice`, `gate` and `busy` print: `reserved by NAME (login) since S, until U|open-ended`
/// and `: purpose`. Every string from outside is escaped and cut.
#[must_use]
pub fn holder_line(h: &NoticeHolder) -> String {
    let until = h.until.map_or_else(|| "open-ended".to_owned(), |u| format!("until {u}"));
    let purpose = if h.purpose.is_empty() { String::new() } else { format!(": {}", shown(&h.purpose, 200)) };
    format!("reserved by {} ({}) since {}, {until}{purpose}", shown(&h.name, 100), shown(&h.login, 64), h.since)
}

/// What to print at login for `login` (SPEC 8.2, warn): nothing for a person who is allowed, or when the resource is
/// free or there never was a file; else who holds it. When the copy is stale and last named a holder, that the state is
/// unknown. Every string from the file is escaped.
#[must_use]
pub fn notice_text(
    file: Option<&NoticeFile>,
    login: &str,
    now: Timestamp,
    stale_after: SignedDuration,
) -> Option<String> {
    let allowed = file.is_some_and(|f| f.allowed_logins.iter().any(|l| l == login));
    match state(file, now, stale_after) {
        HostState::Missing | HostState::Free => None,
        _ if allowed => None,
        HostState::Held(h) => Some(h.iter().map(holder_line).collect::<Vec<_>>().join("\n")),
        HostState::Stale { since, was_held: true } => Some(format!("state of the reservation unknown since {since}")),
        HostState::Stale { .. } => None,
    }
}

/// What `host gate` decides at the account phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// Let the login go on to the rest of the PAM stack.
    Allow,
    /// Refuse it, with this reason.
    Deny(String),
}

/// Refuse only when the resource is held, the file is fresh, the mode is `enforce`, and `pam_user` is not root, not
/// allowed, and in none of the exempt groups (`user_groups` are the groups of `pam_user` on this host). Every other
/// case allows: a missing, stale or unreadable file must never lock people out.
#[must_use]
pub fn gate(
    file: Option<&NoticeFile>,
    pam_user: &str,
    user_groups: &[String],
    now: Timestamp,
    stale_after: SignedDuration,
) -> Gate {
    let Some(f) = file else { return Gate::Allow };
    let HostState::Held(holders) = state(file, now, stale_after) else { return Gate::Allow };
    let exempt = pam_user == "root"
        || f.allowed_logins.iter().any(|l| l == pam_user)
        || user_groups.iter().any(|g| f.exempt_groups.contains(g));
    if f.mode != Mode::Enforce || exempt {
        return Gate::Allow;
    }
    Gate::Deny(holders.iter().map(holder_line).collect::<Vec<_>>().join("; "))
}

/// The answer of `place host busy`: an exit code (SPEC 8.3) and what to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Busy {
    /// The exit code: [`EXIT_FREE`], [`EXIT_HELD`] or [`EXIT_UNKNOWN`].
    pub code: u8,
    /// For standard output.
    pub stdout: String,
    /// For standard error.
    pub stderr: String,
}

/// "Unknown" as `place host busy` says it: exit 4 and why. `fail_open` turns it into 0, with the reason on standard
/// error, for callers that must not stall on a dead server.
#[must_use]
pub fn busy_unknown(why: String, fail_open: bool) -> Busy {
    if fail_open {
        Busy { code: EXIT_FREE, stdout: String::new(), stderr: why }
    } else {
        Busy { code: EXIT_UNKNOWN, stdout: why, stderr: String::new() }
    }
}

/// Answer "is this resource reserved" from the local copy; "unknown" is [`busy_unknown`].
#[must_use]
pub fn busy(file: Option<&NoticeFile>, now: Timestamp, stale_after: SignedDuration, fail_open: bool) -> Busy {
    let answer = |code, stdout: String| Busy { code, stdout, stderr: String::new() };
    let unknown = |why: String| busy_unknown(why, fail_open);
    match state(file, now, stale_after) {
        HostState::Free => answer(EXIT_FREE, String::new()),
        HostState::Held(h) => answer(EXIT_HELD, h.iter().map(holder_line).collect::<Vec<_>>().join("; ")),
        HostState::Missing => unknown("state of the reservation unknown: this host has no copy of it".to_owned()),
        HostState::Stale { since, .. } => unknown(format!("state of the reservation unknown since {since}")),
    }
}

/// The answer of `place busy <id>` from the server's own holders (never unknown).
#[must_use]
pub fn busy_from_holders(holders: &[NoticeHolder]) -> Busy {
    if holders.is_empty() {
        Busy { code: EXIT_FREE, stdout: String::new(), stderr: String::new() }
    } else {
        Busy {
            code: EXIT_HELD,
            stdout: holders.iter().map(holder_line).collect::<Vec<_>>().join("; "),
            stderr: String::new(),
        }
    }
}
