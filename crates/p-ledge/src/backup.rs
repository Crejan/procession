//! A person's backup target (ADR `a-mac-gets-its-backup-target-from-the-site-bundle`): the bundle's `backup` member
//! (`doc/approval-formats.md`, section 10), `backup/site.json`, in which a setup keeps it, and the answer of
//! `backup.target`.
//!
//! pledge only carries it: it logs in nowhere with it, and holds no repository password for it.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::broker_tls::anchors_distinct;
use p_act::sign::PublicKey;
use p_act::url_rule::is_dns_name;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::agent::host_key::HostKey;
use crate::control::{Code, plain};
use crate::error::{Error, Result};
use crate::paths::check_private;
use crate::shared::Shared;
use crate::strict::{FormatError, Members, is_site_name, wrong};
use crate::vpn::Vpn;

/// The directory in the state directory.
pub const DIR_NAME: &str = "backup";
/// The bundle's `backup`, kept.
pub const SITE_FILE: &str = "site.json";
/// The freshness limits are at most a year.
const MAX_HOURS: u64 = 8760;

/// Where this person's Mac backs up. It holds no key of the person and no password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    /// The provider's DNS name.
    pub host: String,
    /// The SSH port.
    pub port: u16,
    /// The account at the provider for this person.
    pub user: String,
    /// The repository's path in the account.
    pub path: String,
    /// The provider's host key, one key line. It vouches for that one server and certifies nothing.
    pub host_key: String,
    /// The hours within which the last backup counts as fresh.
    pub fresh_within_hours: u64,
    /// The hours after which it is stale.
    pub stale_after_hours: u64,
    /// What the site keeps of this person's snapshots, where it sets that: it binds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,
}

/// The most snapshots a rule of a retention may keep.
const MAX_KEEP: u64 = 100_000;

/// What a rule of a retention keeps: the newest N snapshots of its kind, or every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The newest N, from 1 to 100000.
    Count(u32),
    /// Every snapshot of the rule's kind: `"unlimited"`.
    Unlimited,
}

impl Keep {
    fn of(value: &Value) -> Option<Keep> {
        match value {
            Value::Number(n) => {
                n.as_u64().filter(|n| (1..=MAX_KEEP).contains(n)).and_then(|n| u32::try_from(n).ok()).map(Keep::Count)
            }
            Value::String(word) if word == "unlimited" => Some(Keep::Unlimited),
            _ => None,
        }
    }

    fn to_json(self) -> Value {
        match self {
            Keep::Count(n) => json!(n),
            Keep::Unlimited => json!("unlimited"),
        }
    }
}

impl Serialize for Keep {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Keep {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Keep, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Keep::of(&value).ok_or_else(|| serde::de::Error::custom("a number from 1 to 100000, or \"unlimited\""))
    }
}

/// The site's retention for a person's Mac, as rules with the words of preserve's `[site.retention]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Retention {
    /// The newest N snapshots.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_last: Option<Keep>,
    /// The newest snapshot of each of the last N hours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_hourly: Option<Keep>,
    /// Of each of the last N days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_daily: Option<Keep>,
    /// Of each of the last N weeks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_weekly: Option<Keep>,
    /// Of each of the last N months.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_monthly: Option<Keep>,
    /// Of each of the last N years.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_yearly: Option<Keep>,
    /// Every snapshot made within N days of the newest one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_within_days: Option<Keep>,
}

impl Retention {
    /// Reads the member: an object of at least one rule, each a number or `"unlimited"`.
    fn read(mut m: Members) -> std::result::Result<Self, FormatError> {
        let mut rule = |name: &'static str| -> std::result::Result<Option<Keep>, FormatError> {
            m.take_if_there(name).map(|value| Keep::of(&value).ok_or_else(|| wrong(name, KEEP))).transpose()
        };
        let retention = Self {
            keep_last: rule("keep_last")?,
            keep_hourly: rule("keep_hourly")?,
            keep_daily: rule("keep_daily")?,
            keep_weekly: rule("keep_weekly")?,
            keep_monthly: rule("keep_monthly")?,
            keep_yearly: rule("keep_yearly")?,
            keep_within_days: rule("keep_within_days")?,
        };
        m.finish()?;
        retention.check()?;
        Ok(retention)
    }

    fn check(&self) -> std::result::Result<(), FormatError> {
        if *self == Self::default() {
            return Err(wrong("retention", "an object of at least one rule"));
        }
        Ok(())
    }

    /// The rules that are set, as `backup.target` answers them.
    fn to_json(self) -> Value {
        let mut rules = Map::new();
        for (name, keep) in [
            ("keep_last", self.keep_last),
            ("keep_hourly", self.keep_hourly),
            ("keep_daily", self.keep_daily),
            ("keep_weekly", self.keep_weekly),
            ("keep_monthly", self.keep_monthly),
            ("keep_yearly", self.keep_yearly),
            ("keep_within_days", self.keep_within_days),
        ] {
            if let Some(keep) = keep {
                rules.insert(name.to_owned(), keep.to_json());
            }
        }
        Value::Object(rules)
    }
}

const KEEP: &str = "a whole number from 1 to 100000, or \"unlimited\"";

impl Backup {
    /// Reads the member, of a bundle with these anchors.
    pub(crate) fn read(
        mut m: Members,
        tls_root: &str,
        approvals_ca: &PublicKey,
        ssh_ca: &PublicKey,
        vpn: Option<&Vpn>,
    ) -> std::result::Result<Self, FormatError> {
        let host = m.string("host")?;
        let port = m.number("port")?;
        let port = u16::try_from(port).map_err(|_| wrong("port", PORT))?;
        let user = m.string("user")?;
        let path = m.string("path")?;
        let host_key = m.key("host_key")?;
        let fresh_within_hours = m.number("fresh_within_hours")?;
        let stale_after_hours = m.number("stale_after_hours")?;
        let retention = m.has("retention").then(|| m.object("retention").and_then(Retention::read)).transpose()?;
        m.finish()?;
        let backup = Self {
            host,
            port,
            user,
            path,
            host_key: host_key.to_string(),
            fresh_within_hours,
            stale_after_hours,
            retention,
        };
        backup.check()?;

        // The host key is no anchor, and never one of them.
        let another =
            || wrong("host_key", "another key than the TLS root's, the approvals CA's, the SSH CA's and the VPN CA's");
        if host_key == *approvals_ca || host_key == *ssh_ca {
            return Err(another());
        }
        // The two certificates have been read as such before this.
        for pem in std::iter::once(tls_root).chain(vpn.map(|vpn| vpn.client_ca.as_str())) {
            anchors_distinct(pem, &backup.host_key).map_err(|_| another())?;
        }
        Ok(backup)
    }

    /// The rules of the members, for a bundle's and for the kept file's.
    fn check(&self) -> std::result::Result<(), FormatError> {
        if !is_dns_name(&self.host) {
            return Err(wrong("host", "a DNS name"));
        }
        if self.port == 0 {
            return Err(wrong("port", PORT));
        }
        if plain(Some(&self.user)).is_err() {
            return Err(wrong("user", "a plain word: no space and no @"));
        }
        let segment = |s: &str| !s.is_empty() && s != "." && s != "..";
        if p_ermit::text::check(&self.path).is_err() || !self.path.split('/').all(segment) {
            return Err(wrong("path", "a relative path of `/`-separated segments, none empty, `.` or `..`"));
        }
        if self.fingerprint().is_none() {
            return Err(wrong("host_key", "an Ed25519 or P-256 key line without a comment"));
        }
        if !(1..=MAX_HOURS).contains(&self.fresh_within_hours) {
            return Err(wrong("fresh_within_hours", "a whole number from 1 to 8760"));
        }
        if self.stale_after_hours <= self.fresh_within_hours || self.stale_after_hours > MAX_HOURS {
            return Err(wrong("stale_after_hours", "above fresh_within_hours and at most 8760"));
        }
        self.retention.as_ref().map_or(Ok(()), Retention::check)
    }

    /// The host key's fingerprint, `SHA256:...`, which a bound key's login is fixed by.
    #[must_use]
    pub fn fingerprint(&self) -> Option<String> {
        let (_, blob) = self.host_key.split_once(' ')?;
        let blob = STANDARD.decode(blob).ok()?;
        // As `Members::key` takes a line.
        HostKey::parse(&blob)?;
        PublicKey::parse(&self.host_key).ok().filter(|key| key.to_string() == self.host_key)?;
        Some(crate::agent::host_key::fingerprint(&blob))
    }
}

const PORT: &str = "a whole number from 1 to 65535";

/// `backup/site.json`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteFile {
    v: u32,
    site: String,
    person: String,
    backup: Backup,
}

/// What pledge keeps: the target, and whose it is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) site: String,
    pub(crate) person: String,
    pub(crate) backup: Backup,
}

/// What pledge keeps; `None` if no setup has kept a target.
///
/// # Errors
///
/// [`Error`] if what lies there is not what pledge wrote, or its directory is not the person's alone.
pub(crate) fn kept(state: &Path) -> Result<Option<Kept>> {
    let Some(file) = crate::kept_file::read::<SiteFile>(state, DIR_NAME, SITE_FILE)? else { return Ok(None) };
    let SiteFile { v, site, person, backup } = file;
    if v != 1 || !is_site_name(&site) || !p_ermit::text::is_login(&person) || backup.check().is_err() {
        let path = state.join(DIR_NAME).join(SITE_FILE);
        return Err(Error::Corrupt { path, problem: "is not what pledge writes".into() });
    }
    Ok(Some(Kept { site, person, backup }))
}

/// Keeps the target of the bundle for `person` at `site`, where it is not kept as it is.
///
/// # Errors
///
/// [`Error`] if the directory is not the person's alone or the file cannot be written.
pub(crate) fn keep(state: &Path, site: &str, person: &str, backup: &Backup) -> Result<()> {
    let new = Kept { site: site.to_owned(), person: person.to_owned(), backup: backup.clone() };
    // What cannot be read is written anew.
    if matches!(kept(state), Ok(Some(held)) if held == new) {
        return Ok(());
    }
    let Kept { site, person, backup } = new;
    crate::kept_file::write(state, DIR_NAME, SITE_FILE, &SiteFile { v: 1, site, person, backup })
}

/// Whether a setup could keep a target: looked at before anything is made. A directory that is there is the person's
/// alone.
///
/// # Errors
///
/// [`Error`] if it is not.
pub(crate) fn can_keep(state: &Path) -> Result<()> {
    let dir = state.join(DIR_NAME);
    match std::fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => check_private(&dir, true),
    }
}

/// `backup.target`: what pledge keeps, with the host key's fingerprint. It asks nothing, makes nothing, writes no
/// record entry and names no file.
///
/// # Errors
///
/// [`Code::NoBackup`] where pledge keeps none; [`Code::Unavailable`] where what lies there is not used.
pub(crate) fn target(shared: &Shared) -> std::result::Result<Value, Code> {
    let unused = |why: &str| {
        eprintln!("pledge: backup.target: {}", crate::outside::bounded(why, 300));
        Code::Unavailable
    };
    let kept = kept(shared.state_dir()).map_err(|e| unused(&e.to_string()))?.ok_or(Code::NoBackup)?;
    let Backup { host, port, user, path, host_key, fresh_within_hours, stale_after_hours, retention } = &kept.backup;
    let fingerprint = kept.backup.fingerprint().ok_or_else(|| unused("the host key has no fingerprint"))?;
    let mut answer = json!({
        "site": kept.site, "person": kept.person,
        "host": host, "port": port, "user": user, "path": path, "host_key": host_key,
        "fresh_within_hours": fresh_within_hours, "stale_after_hours": stale_after_hours,
        "host_key_fingerprint": fingerprint,
    });
    // Left out where the site sets none, never null.
    if let Some(retention) = retention {
        answer["retention"] = retention.to_json();
    }
    Ok(answer)
}
