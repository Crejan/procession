//! `/etc/p-reserve.toml`, on a Mac `p-reserve.toml` in preserve's state directory ([`default_config`]): a file a person
//! writes by hand. Every key optional, an absent file is all defaults.
//!
//! Strictness is that of the JSON settings files (README, Conventions): a
//! regular file, owned by root or the running user, no group or other write
//! bit, an unknown key refused, a key given twice refused (the TOML parser
//! does that), a size limit, and error texts that carry no value from the
//! file. Secrets are never in it: a path to a 0600 file, or the key store.
//!
//! The checks are p-ermit's (`p_ermit::settings`: `read_toml_optional` for this file,
//! `read_secret_checked` for a password file), not copies.
//!
//! Provisional: the keys below are what `preserve health`, `snapshots`, `ls`, `restore`, `run` and `reprovision`
//! need; `[schedule]` is what `preserve serve` keeps a schedule by. A target names its repository by `repository`,
//! or, on an SFTP server with a pinned host key, by `[target.sftp]`.
//!
//! Where targets come from the site ([`Targets::Site`], a Mac), a `[[target]]` is refused: the one target is `site`,
//! and `[site]` holds what the file may say of it, its retention and its check. A `[source.dump]` is refused there
//! too: its commands would run with what macOS grants preserve (the record
//! `on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use p_reserve_core::engine::{Keep, PruneLimits, Retention, Within, parse_size};
use p_reserve_core::platform::{can_ask, reachable, server_reachable};
use p_reserve_core::schedule::Policy;
use p_reserve_core::snapshot::source::Mode;
use p_reserve_core::textfile::DEFAULT_PREFIX;
use p_reserve_core::{Pair, Thresholds};
use serde::{Deserialize, Serialize};

use crate::repo::Failure;
use crate::site::{self, Located, Site, Targets};

pub const DEFAULT_CONFIG: &str = "/etc/p-reserve.toml";
pub const DEFAULT_LEDGER: &str = "/var/lib/p-reserve/ledger.prom";
/// On a Mac the two lie in preserve's state directory instead, under these names: there preserve is a person's own, and
/// the package's launch agent starts its daemon with no option.
const STATE_CONFIG: &str = "p-reserve.toml";
const STATE_LEDGER: &str = "ledger.prom";

/// The configuration read where `--config` names none.
pub(crate) fn default_config() -> PathBuf {
    site::state_of_this_system().map_or_else(|| PathBuf::from(DEFAULT_CONFIG), |state| state.join(STATE_CONFIG))
}

/// The limits when the file names none. Provisional, and they assume a daily
/// schedule: fresh within 26 hours, stale after 72 hours, one hour of grace
/// for a pair that never succeeded. A pair on another schedule sets its own.
pub const DEFAULT_LIMITS: Thresholds = Thresholds {
    fresh_within: Duration::from_secs(26 * 3600),
    stale_after: Duration::from_secs(72 * 3600),
    first_run_grace: Duration::from_secs(3600),
};

/// The source a Mac declares where its file declares none: the person's home.
pub(crate) const HOME_SOURCE: &str = "home";

/// How often a pair is due when `[schedule]` does not say.
const DEFAULT_EVERY: Duration = Duration::from_secs(24 * 3600);
/// The shortest `every`: the daemon looks once a minute.
const SHORTEST_EVERY: Duration = Duration::from_secs(60);

/// What a Mac's person may set of the schedule (`doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md`, point 2).
/// `every` lies between [`EVERY_MIN`] and [`EVERY_MAX`], `max_age` between `every` and the site's `fresh_within`,
/// `idle_for` between nothing and [`IDLE_FOR_MAX`].
pub(crate) const EVERY_MIN: Duration = Duration::from_secs(15 * 60);
pub(crate) const EVERY_MAX: Duration = Duration::from_secs(24 * 3600);
pub(crate) const IDLE_FOR_MAX: Duration = Duration::from_secs(30 * 60);
/// The most a retention rule keeps by count that a person may set.
pub(crate) const KEEP_MAX: u32 = 100_000;

#[derive(Debug, Default, Deserialize, PartialEq, Eq, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub ledger: Option<PathBuf>,
    pub metric_prefix: Option<String>,
    pub freshness: FreshnessConfig,
    /// The declared (source, target) pairs. Without any, `health` reports
    /// every pair the ledger has.
    pub pair: Vec<PairConfig>,
    /// The repositories `snapshots`, `ls`, `restore`, `run` and `reprovision` use.
    pub target: Vec<TargetConfig>,
    /// The trees and dumps `run` backs up.
    pub source: Vec<SourceConfig>,
    /// Where the start markers of writing jobs are kept; by default `markers` next to the ledger.
    pub marker_dir: Option<PathBuf>,
    /// How many datasets (`[source.zfs]`) a `verify` tests; the others wait for another quarter. 1 where left out.
    pub verify_datasets: Option<u32>,
    /// The schedule `preserve serve` keeps for the declared pairs. Without this table it keeps none.
    pub schedule: Option<ScheduleConfig>,
    /// `[site]`, on a Mac only.
    pub site: Option<SiteConfig>,
    /// Where the targets come from: not a key of the file, but the system it was loaded on.
    #[serde(skip)]
    pub from: Targets,
    /// On a Mac: whether the file has a `[site.retention]`, which a retention the site sets does not leave in use.
    #[serde(skip)]
    pub(crate) own_site_retention: bool,
    /// The file this was read from: the child that stores a dataset under a deadline reads it again.
    #[serde(skip)]
    pub(crate) loaded_from: Option<PathBuf>,
    /// On a Mac: whether the file declares its own `[[source]]`, which the person's choices do not replace.
    #[serde(skip)]
    pub(crate) sources_in_file: bool,
    /// On a Mac: whether the file has a `[schedule]`, which the person's choices do not replace.
    #[serde(skip)]
    pub(crate) schedule_in_file: bool,
}

/// `[site]`: what the configuration says of the site's target. Where its repository is, and everything that reaches it,
/// is pledge's answer and preserve's own.
#[derive(Debug, Default, Deserialize, PartialEq, Eq, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct SiteConfig {
    pub retention: Option<RetentionConfig>,
    pub check: Option<CheckConfig>,
}

/// The schedule and its gates. A gate that is not named is not asked.
#[derive(Debug, Default, Deserialize, PartialEq, Eq, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct ScheduleConfig {
    /// A pair is due this long after its last snapshot (by default a day).
    pub every: Option<String>,
    /// Past this age a quiet moment is no longer waited for (by default twice `every`).
    pub max_age: Option<String>,
    /// The quiet moment: no input for this long.
    pub idle_for: Option<String>,
    /// Run only on external power.
    pub external_power: bool,
    /// Run only with a network.
    pub network: bool,
    /// Run only when the target answers.
    pub reachable: bool,
}

/// What is backed up, named as a source is named in the ledger: a tree (`path`) or a dump (`dump`), one of the two.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct SourceConfig {
    pub name: String,
    /// An absolute path of a directory on this machine.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// Whether it is read from a snapshot (`required`, `preferred`, `never`). Left out: `required` on a Mac, where the
    /// root helper takes snapshots, and `never` on any other system. Only a source on a Mac's Data volume is ever read
    /// from one.
    #[serde(default)]
    pub snapshot: Option<Mode>,
    /// `[source.dump]`: what a command writes, in place of a tree. It takes no `snapshot`.
    #[serde(default)]
    pub dump: Option<DumpConfig>,
    /// `[source.zfs]`: a dataset of a Linux host, read from its newest snapshot. It takes no `snapshot`.
    #[serde(default)]
    pub zfs: Option<ZfsConfig>,
}

/// `[source.zfs]` (`p_reserve_core::zfs`): one dataset, read from its newest snapshot mounted read-only at
/// `<mount_root>/<dataset>`, where it is also recorded. Children of the dataset are sources of their own.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct ZfsConfig {
    pub dataset: String,
    /// Below it each dataset is mounted; `/mnt/restic-snap` where left out, which is the kit's, so that a repository
    /// the kit wrote has its parent.
    #[serde(default = "mount_root")]
    pub mount_root: PathBuf,
    /// The lock file shared with whatever else works on the same snapshots (`zfs_send`), held for one dataset at a
    /// time. Without it no group lock is taken.
    #[serde(default)]
    pub group_lock: Option<PathBuf>,
    /// Whole seconds the backup of this dataset may take; without it none.
    #[serde(default)]
    pub deadline: Option<u64>,
}

fn mount_root() -> PathBuf {
    PathBuf::from(p_reserve_core::zfs::MOUNT_ROOT)
}

impl ZfsConfig {
    fn check(&self) -> Result<(), String> {
        if !p_reserve_core::zfs::is_dataset_name(&self.dataset) {
            return Err(
                "zfs.dataset is a dataset's name: parts of letters, digits and `_ . : -` joined by `/`".to_owned()
            );
        }
        if !is_plain_absolute(&self.mount_root) || self.mount_root.parent().is_none() {
            return Err("zfs.mount_root is an absolute path without `..`, and not `/`".to_owned());
        }
        if self.group_lock.as_deref().is_some_and(|file| !is_plain_absolute(file)) {
            return Err("zfs.group_lock is an absolute path without `..`".to_owned());
        }
        if self.deadline == Some(0) {
            return Err("zfs.deadline is at least a second; leave it out for none".to_owned());
        }
        Ok(())
    }

    /// Where the snapshot is mounted, and the path it is recorded under.
    pub fn read_path(&self) -> PathBuf {
        p_reserve_core::zfs::read_path(&self.mount_root, &self.dataset)
    }
}

/// `[source.dump]` (`p_reserve_core::dump`). Commands are argument lists, run as the user preserve runs as; the file's
/// owner and mode rules are what holds them. `stop`, `load` and `staging` are for `reprovision`
/// (`p_reserve_core::instance`), `verify` and `scratch` for `verify` (`p_reserve_core::verify`).
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct DumpConfig {
    pub command: Vec<String>,
    /// `true`: the command gets `path` as its last argument and makes that directory. `false`, and left out: its
    /// standard output is the dump.
    #[serde(default)]
    pub directory: bool,
    /// Where the dump is written, and the path it is stored under.
    pub path: PathBuf,
    /// Without this file nothing is dumped.
    pub guard: PathBuf,
    #[serde(default)]
    pub stop: Option<Vec<String>>,
    #[serde(default)]
    pub load: Option<Vec<String>>,
    #[serde(default)]
    pub staging: Option<PathBuf>,
    #[serde(default)]
    pub verify: Option<Vec<String>>,
    #[serde(default)]
    pub scratch: Option<PathBuf>,
}

impl DumpConfig {
    fn check(&self) -> Result<(), String> {
        for (key, command) in [
            ("command", Some(&self.command)),
            ("stop", self.stop.as_ref()),
            ("load", self.load.as_ref()),
            ("verify", self.verify.as_ref()),
        ] {
            if command.is_some_and(|words| words.first().is_none_or(String::is_empty)) {
                return Err(format!("dump.{key} is a list that begins with a program"));
            }
        }
        for (key, path) in [
            ("path", Some(&self.path)),
            ("guard", Some(&self.guard)),
            ("staging", self.staging.as_ref()),
            ("scratch", self.scratch.as_ref()),
        ] {
            if path.is_some_and(|path| !is_plain_absolute(path)) {
                return Err(format!("dump.{key} is an absolute path without `..`"));
            }
        }
        // What is at `path` is removed before and after a dump, what is at `staging` and `scratch` before and after a
        // restore.
        for (key, path) in
            [("path", Some(&self.path)), ("staging", self.staging.as_ref()), ("scratch", self.scratch.as_ref())]
        {
            if path.is_some_and(|path| path.parent().is_none_or(|parent| parent.parent().is_none())) {
                return Err(format!("dump.{key} lies in a directory below `/`"));
            }
        }
        if self.guard.starts_with(&self.path) {
            return Err("dump.guard is not at or inside dump.path, which is removed".to_owned());
        }
        Ok(())
    }
}

fn is_plain_absolute(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|c| c == std::path::Component::ParentDir)
}

impl SourceConfig {
    /// The path this source is stored under: the tree, or the dump. A configuration that loaded has one of the two.
    pub fn root(&self) -> &Path {
        match (&self.dump, &self.path) {
            (Some(dump), _) => &dump.path,
            (None, Some(path)) => path,
            (None, None) => Path::new(""),
        }
    }

    /// How this source is read, with the default of this system where the configuration says nothing.
    pub fn mode(&self) -> Mode {
        self.snapshot.unwrap_or_else(Mode::here)
    }
}

/// A repository. The password is never here: `password_file` names a file of
/// mode 0600 that holds it. Where it is: `repository` (with `options`), or `sftp`; never both and never neither.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    pub name: String,
    /// A local path, or `opendal:sftp`, `rest:https://...`.
    #[serde(default)]
    pub repository: Option<String>,
    pub password_file: PathBuf,
    /// The file every verb that opens this repository holds a lock on while it runs; without it no lock is taken.
    #[serde(default)]
    pub lock_file: Option<PathBuf>,
    /// The backend's options (for `opendal:sftp`: `endpoint`, `root`, `user`,
    /// `key`, `known_hosts_strategy`).
    #[serde(default)]
    pub options: std::collections::BTreeMap<String, String>,
    /// A repository on an SFTP server, reached with a pinned host key and a key file.
    #[serde(default)]
    pub sftp: Option<SftpConfig>,
    /// What `prune` keeps; without it `prune` of this target is refused.
    #[serde(default)]
    pub retention: Option<RetentionConfig>,
    /// How `check` reads this repository back; without it `check` looks at the structure only.
    #[serde(default)]
    pub check: Option<CheckConfig>,
    /// What bounds the work of `prune`, beside what it keeps; without it the engine's own bounds stand.
    #[serde(default)]
    pub prune: Option<PruneConfig>,
    /// The most KiB a second a backup uploads to this target inside `upload_limit_hours`; with it, both or neither.
    #[serde(default)]
    pub upload_limit_kib: Option<u64>,
    /// `"<start>-<end>"`: the whole hours of the local day (`0 <= start < end <= 24`) in which the limit holds.
    #[serde(default)]
    pub upload_limit_hours: Option<String>,
    /// Whether this machine is the writer of the repository (the default). Where it is not, `run` and `prune` are
    /// refused, and `reprovision` restores but makes no repository.
    #[serde(default = "is_writer")]
    pub writer: bool,
}

fn is_writer() -> bool {
    true
}

/// The hours of the local day an upload limit holds in, from `upload_limit_hours`: `start <= hour < end`.
fn limit_window(text: &str) -> Result<(u32, u32), String> {
    let refused = || "upload_limit_hours is \"<start>-<end>\", whole hours with 0 <= start < end <= 24".to_owned();
    let (start, end) = text.split_once('-').ok_or_else(refused)?;
    let whole = |part: &str| {
        (!part.is_empty() && part.len() <= 2 && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    match (whole(start), whole(end)) {
        (Some(start), Some(end)) if start < end && end <= 24 => Ok((start, end)),
        _ => Err(refused()),
    }
}

/// The hour of the local day, 0 to 23.
#[cfg(feature = "engine-rustic")]
fn local_hour() -> u32 {
    let time = unsafe { libc::time(std::ptr::null_mut()) };
    // SAFETY: `tm` is plain data that `localtime_r` fills; `time` is a value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return 0;
    }
    u32::try_from(tm.tm_hour).unwrap_or(0)
}

/// `[target.sftp]`: a repository on an SFTP server, opened through `p_reserve_core::sftp::SftpBackend`. Every key but
/// `port` is required. The values are judged when the repository is opened (`p_reserve_core::sftp::ssh_arguments`), which
/// refuses with the key's name.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct SftpConfig {
    /// The host name or address, as the pinned file names it.
    pub host: String,
    /// 22 when left out.
    #[serde(default = "ssh_port")]
    pub port: u16,
    pub user: String,
    /// The repository's directory on the server; a relative one is below the login directory.
    pub path: String,
    /// The pinned `known_hosts` file: the only host keys that are trusted.
    pub known_hosts: PathBuf,
    /// The private key file.
    pub identity: PathBuf,
}

fn ssh_port() -> u16 {
    22
}

impl TargetConfig {
    /// The bytes a second a backup to this target may upload at `hour` of the local day: the limit where the hour is
    /// inside `upload_limit_hours`, else none. A configuration that loaded has both keys or neither.
    #[cfg(any(feature = "engine-rustic", test))]
    pub fn upload_limit_at(&self, hour: u32) -> Option<u64> {
        let (start, end) = limit_window(self.upload_limit_hours.as_deref()?).ok()?;
        (start <= hour && hour < end).then(|| self.upload_limit_kib.map(|kib| kib.saturating_mul(1024)))?
    }

    /// [`TargetConfig::upload_limit_at`] for the hour it is now.
    #[cfg(feature = "engine-rustic")]
    pub fn upload_limit_now(&self) -> Option<u64> {
        self.upload_limit_at(local_hour())
    }

    /// The `repository` of a target that is not `[target.sftp]`; a configuration that loaded has one of the two.
    pub fn backend(&self) -> &str {
        self.repository.as_deref().unwrap_or_default()
    }

    /// Whether the schedule's target gate knows what to ask about this target.
    fn can_ask(&self) -> bool {
        self.sftp.is_some() || can_ask(self.backend(), self.options.get("endpoint").map(String::as_str))
    }

    /// Whether the target answers (`p_reserve_core::platform::reachable`); for `[target.sftp]`, whether its server
    /// takes a TCP connection on its port.
    pub fn reachable(&self) -> Option<bool> {
        match &self.sftp {
            Some(sftp) => server_reachable(&sftp.host, sftp.port),
            None => reachable(self.backend(), self.options.get("endpoint").map(String::as_str)),
        }
    }
}

/// The retention policy of a target: how many snapshots of each tree to keep, by the rules of
/// `p_reserve_core::engine::Retention`. At least one rule, none of them 0.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_last: Option<Keep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_hourly: Option<Keep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_daily: Option<Keep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_weekly: Option<Keep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_monthly: Option<Keep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_yearly: Option<Keep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_within_days: Option<Keep>,
    /// The same as `keep_within_days` as a duration (`"30d"`, `"1y6m"`); not both.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_within: Option<Within>,
}

/// The retention a prune keeps by, and whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keeping {
    pub retention: RetentionConfig,
    /// Whether the site sets it, in the bundle: then it binds, and the file's `[site.retention]` is not used.
    pub by_site: bool,
}

/// What a Mac keeps where neither the site nor the file sets a retention: Atticus' preset Standard, 48 hourly, 14 daily,
/// 12 weekly and every monthly one.
pub const STANDARD_RETENTION: RetentionConfig = RetentionConfig {
    keep_last: None,
    keep_hourly: Some(Keep::Count(48)),
    keep_daily: Some(Keep::Count(14)),
    keep_weekly: Some(Keep::Count(12)),
    keep_monthly: Some(Keep::Unlimited),
    keep_yearly: None,
    keep_within_days: None,
    keep_within: None,
};

impl RetentionConfig {
    /// Whether it sets at least one rule, and none of them to 0.
    pub(crate) fn sound(&self) -> bool {
        let policy = self.policy();
        !policy.is_empty() && !policy.has_zero() && !policy.has_two_withins()
    }

    pub fn policy(&self) -> Retention {
        Retention {
            keep_last: self.keep_last,
            keep_hourly: self.keep_hourly,
            keep_daily: self.keep_daily,
            keep_weekly: self.keep_weekly,
            keep_monthly: self.keep_monthly,
            keep_yearly: self.keep_yearly,
            keep_within_days: self.keep_within_days,
            keep_within: self.keep_within,
        }
    }
}

/// The rules of a retention and a check, wherever they are written.
fn check_keeping(retention: Option<&RetentionConfig>, check: Option<&CheckConfig>) -> Result<(), String> {
    if retention.is_some_and(|retention| !retention.sound()) {
        return Err("a target's retention sets at least one rule, none of them to 0, and not both keep_within and keep_within_days".to_owned());
    }
    if check.is_some_and(|check| check.read_groups == Some(0)) {
        return Err("check.read_groups is at least 1".to_owned());
    }
    Ok(())
}

/// `[target.prune]`: what bounds the work of a prune. Not on a Mac's `[site]`: the site's bundle does not carry it.
#[derive(Debug, Default, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(default, deny_unknown_fields)]
pub struct PruneConfig {
    /// The most a prune repacks, as restic's `--max-repack-size` says it: `"50G"`, digits with an optional k, m, g or t.
    pub max_repack: Option<RepackSize>,
}

impl PruneConfig {
    pub fn limits(&self) -> PruneLimits {
        PruneLimits { max_repack: self.max_repack.map(|size| size.0) }
    }
}

/// The limits of the prune of a target, as the file sets them.
pub fn prune_limits(target: &TargetConfig) -> PruneLimits {
    target.prune.map(|prune| prune.limits()).unwrap_or_default()
}

/// A size in bytes, read from a string (`"50G"`) or a whole number of bytes.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct RepackSize(pub u64);

impl<'de> Deserialize<'de> for RepackSize {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<RepackSize, D::Error> {
        struct Words;
        impl serde::de::Visitor<'_> for Words {
            type Value = RepackSize;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a size such as \"50G\": digits with an optional k, m, g or t, at least 1")
            }
            fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<RepackSize, E> {
                self.visit_str(&n.to_string())
            }
            fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<RepackSize, E> {
                self.visit_str(&n.to_string())
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<RepackSize, E> {
                parse_size(text).map(RepackSize).map_err(E::custom)
            }
        }
        deserializer.deserialize_any(Words)
    }
}

/// How a check of a target reads data back: `read_groups = N` splits the data into N parts and each check reads one,
/// the next part 30 days after the last, so N checks 30 days apart read all of it.
#[derive(Debug, Default, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(default, deny_unknown_fields)]
pub struct CheckConfig {
    pub read_groups: Option<u32>,
}

/// Limits as text (`"90m"`, `"3days"`); a key left out takes the default.
#[derive(Debug, Default, Deserialize, PartialEq, Eq, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct FreshnessConfig {
    pub fresh_within: Option<String>,
    pub stale_after: Option<String>,
    pub first_run_grace: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct PairConfig {
    pub source: String,
    pub target: String,
    /// This pair's own limits; a key left out takes the file's `[freshness]`,
    /// then the default.
    #[serde(default)]
    pub freshness: FreshnessConfig,
}

/// Why the configuration or a password file was refused. Never holds a value from the file (a refused name is the one
/// exception, by the designer's rule).
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file failed p-ermit's checks or its parsing.
    #[error("{0}")]
    File(#[from] p_ermit::settings::SettingsError),
    #[error("{0}: {1}")]
    Invalid(String, String),
}

/// The password in the file at `path`: p-ermit's secret checks (a regular file, owned by root or the running user, no
/// permission for group or others), at most 4 KiB, UTF-8; one trailing newline is dropped; not empty.
pub fn read_secret(path: &Path) -> Result<String, ConfigError> {
    let bytes = p_ermit::settings::read_secret_checked(path, 4096)?;
    let shown = path.display().to_string();
    let mut text = String::from_utf8(bytes)
        .map_err(|_| ConfigError::Invalid(shown.clone(), "the file is not UTF-8".to_owned()))?;
    if text.ends_with('\n') {
        text.pop();
    }
    if text.is_empty() {
        return Err(ConfigError::Invalid(shown, "the password file is empty".to_owned()));
    }
    Ok(text)
}

pub use p_reserve_core::ledger::{NAME_RULE, is_name};

/// `Ok` for a name in the class; otherwise the refusal, with the name (cut and
/// made printable: it is the one value from the file an error may carry) and
/// the rule.
pub fn check_name(what: &str, name: &str) -> Result<(), String> {
    if is_name(name) {
        return Ok(());
    }
    let shown = p_ermit::text::escape_clipped(name, 64).text;
    Err(format!("the {what} name {shown:?} is not allowed: a name is {NAME_RULE}"))
}

fn duration(key: &str, text: &str) -> Result<Duration, String> {
    humantime::parse_duration(text)
        .map_err(|_| format!("freshness.{key} is not a duration such as \"90m\" or \"3days\""))
}

/// `own` over `base` over `default`, per key, validated.
fn limits(own: &FreshnessConfig, base: &FreshnessConfig) -> Result<Thresholds, String> {
    let pick = |key: &str, own: &Option<String>, base: &Option<String>, default: Duration| match own
        .as_ref()
        .or(base.as_ref())
    {
        None => Ok(default),
        Some(text) => duration(key, text),
    };
    let limits = Thresholds {
        fresh_within: pick("fresh_within", &own.fresh_within, &base.fresh_within, DEFAULT_LIMITS.fresh_within)?,
        stale_after: pick("stale_after", &own.stale_after, &base.stale_after, DEFAULT_LIMITS.stale_after)?,
        first_run_grace: pick(
            "first_run_grace",
            &own.first_run_grace,
            &base.first_run_grace,
            DEFAULT_LIMITS.first_run_grace,
        )?,
    };
    if limits.fresh_within > limits.stale_after {
        return Err("freshness.fresh_within is longer than freshness.stale_after".to_owned());
    }
    Ok(limits)
}

impl Config {
    /// The file at `path`, checked (see the module) for a system whose targets come from `from`; `None` if there is
    /// none.
    pub(crate) fn load(path: &Path, from: &Targets) -> Result<Option<Config>, ConfigError> {
        let Some(config) = p_ermit::settings::read_toml_optional::<Config>(path)? else { return Ok(None) };
        config.taken(path, from).map(Some)
    }

    /// The configuration the daemon serves by: the file `--config` `named`, or else the one at `otherwise`. A file that
    /// is not there is an error, but for the default one on a Mac: the launch agent starts the daemon before the person
    /// has written any, and there it reads as an empty file.
    pub(crate) fn for_daemon(named: Option<&Path>, otherwise: &Path, from: &Targets) -> Result<Config, String> {
        let path = named.unwrap_or(otherwise);
        match Config::load(path, from).map_err(|e| e.to_string())? {
            Some(config) => Ok(config),
            None if named.is_none() && matches!(from, Targets::Site(_)) => {
                Config::default().taken(path, from).map_err(|e| e.to_string())
            }
            None => Err(format!("{} does not exist", path.display())),
        }
    }

    /// As [`Config::load`], but the default file of a Mac that is not there reads as an empty one, as for the daemon:
    /// the defaults of a Mac then apply.
    pub(crate) fn load_or_empty(path: &Path, from: &Targets) -> Result<Option<Config>, ConfigError> {
        match Config::load(path, from)? {
            None if path == default_config() && matches!(from, Targets::Site(_)) => {
                Config::default().taken(path, from).map(Some)
            }
            found => Ok(found),
        }
    }

    /// What was read from `path`, checked and with the target the system adds, and on a Mac what the file leaves
    /// to the defaults of a Mac (`crates/p-reserve/SPEC.md`, "A Mac without a settings file").
    fn taken(mut self, path: &Path, from: &Targets) -> Result<Config, ConfigError> {
        let invalid = |problem| ConfigError::Invalid(path.display().to_string(), problem);
        self.from = from.clone();
        self.loaded_from = Some(path.to_owned());
        self.check_origin().map_err(invalid)?;
        self.sources_in_file = !self.source.is_empty();
        self.schedule_in_file = self.schedule.is_some();
        if let Targets::Site(site) = from {
            self.add_mac_defaults(site);
        }
        self.check().map_err(invalid)?;
        if let Targets::Site(site) = from {
            let kept = self.site.take().unwrap_or_default();
            self.own_site_retention = kept.retention.is_some();
            self.target.push(TargetConfig {
                name: site::NAME.to_owned(),
                repository: None,
                password_file: site.password_file(),
                lock_file: None,
                options: Default::default(),
                sftp: None,
                // the site's, where the bundle carries one, is read from pledge's answer when a prune starts
                retention: kept.retention.or(Some(STANDARD_RETENTION)),
                check: kept.check,
                prune: None,
                upload_limit_kib: None,
                upload_limit_hours: None,
                writer: true,
            });
        }
        Ok(self)
    }

    /// Each default of a Mac applies where the file does not declare its own part of it: the source `home` and its pair
    /// where it declares no `[[source]]`, the schedule where it has no `[schedule]`.
    fn add_mac_defaults(&mut self, site: &Site) {
        if self.source.is_empty()
            && let Some(home) = &site.home
        {
            self.source.push(SourceConfig {
                name: HOME_SOURCE.to_owned(),
                path: Some(home.clone()),
                snapshot: Some(Mode::Required),
                dump: None,
                zfs: None,
            });
            self.pair.push(PairConfig {
                source: HOME_SOURCE.to_owned(),
                target: site::NAME.to_owned(),
                freshness: FreshnessConfig::default(),
            });
        }
        if self.schedule.is_none() {
            // A run waits for three quiet minutes from 45 minutes after the last snapshot and is forced from 90; the
            // network and the target hold it either way, power is not asked.
            self.schedule = Some(ScheduleConfig {
                every: Some("45m".to_owned()),
                max_age: Some("90m".to_owned()),
                idle_for: Some("3m".to_owned()),
                external_power: false,
                network: true,
                reachable: true,
            });
        }
    }

    /// What the file may say about targets on this system.
    fn check_origin(&self) -> Result<(), String> {
        match &self.from {
            Targets::Configured if self.site.is_some() => {
                Err("`[site]` is for a Mac, where the target comes from the site".to_owned())
            }
            Targets::Configured => Ok(()),
            Targets::Site(_) if !self.target.is_empty() => {
                Err("`[[target]]` is refused on a Mac: here a target comes from the site (its name is `site`)"
                    .to_owned())
            }
            Targets::Site(_) if self.source.iter().any(|source| source.dump.is_some()) => {
                Err("`[source.dump]` is refused on a Mac: here a source is a snapshot (`path`)".to_owned())
            }
            Targets::Site(_) if self.source.iter().any(|source| source.zfs.is_some()) => {
                Err("`[source.zfs]` is refused on a Mac: here a source is a snapshot (`path`)".to_owned())
            }
            Targets::Site(_) if self.pair.iter().any(|pair| pair.target != site::NAME) => {
                Err("a pair's target on a Mac is `site`, the site's".to_owned())
            }
            Targets::Site(_)
                if std::iter::once(&self.freshness)
                    .chain(self.pair.iter().map(|pair| &pair.freshness))
                    .any(|own| own.fresh_within.is_some() || own.stale_after.is_some()) =>
            {
                Err("`fresh_within` and `stale_after` are refused on a Mac: here the site states them".to_owned())
            }
            Targets::Site(_) => {
                let kept = self.site.as_ref();
                check_keeping(kept.and_then(|s| s.retention.as_ref()), kept.and_then(|s| s.check.as_ref()))
            }
        }
    }

    /// `target`, one of this configuration's, as it can be opened now. For the site's target pledge is asked.
    pub(crate) fn locate<'a>(&self, target: &'a TargetConfig) -> Result<Located<'a>, Failure> {
        self.from.locate(target)
    }

    /// Whether the target called `name` answers, for the schedule's gate; `None` where it cannot be told.
    pub(crate) fn reachable(&self, name: &str) -> Option<bool> {
        self.from.reachable(self.target(name)?)
    }

    /// Everything that can be checked without the ledger.
    fn check(&self) -> Result<(), String> {
        self.default_limits()?;
        self.declared()?;
        let mut seen = std::collections::BTreeSet::new();
        for target in &self.target {
            check_name("target", &target.name)?;
            if !seen.insert(&target.name) {
                return Err("two targets have the same name".to_owned());
            }
            if target.repository.is_some() == target.sftp.is_some() {
                return Err("a target has `repository` or `[target.sftp]`, one of the two".to_owned());
            }
            // an empty `repository` would be the working directory of whoever runs the verb
            if target.repository.as_deref() == Some("") {
                return Err("a target's `repository` is not empty".to_owned());
            }
            if target.sftp.is_some() && !target.options.is_empty() {
                return Err("`options` belong to `repository`; a `[target.sftp]` target has none".to_owned());
            }
            if target.lock_file.as_ref().is_some_and(|file| !file.is_absolute()) {
                return Err("a target's lock_file is an absolute path".to_owned());
            }
            if target.upload_limit_kib.is_some() != target.upload_limit_hours.is_some() {
                return Err("`upload_limit_kib` and `upload_limit_hours` come together, or neither".to_owned());
            }
            if target.upload_limit_kib == Some(0) {
                return Err("upload_limit_kib is at least 1; leave the limit out for none".to_owned());
            }
            if let Some(hours) = &target.upload_limit_hours {
                limit_window(hours)?;
                if target.sftp.is_none() {
                    return Err(
                        "an upload limit is for a `[target.sftp]` target, which is the one preserve limits".to_owned()
                    );
                }
            }
            check_keeping(target.retention.as_ref(), target.check.as_ref())?;
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut dumps: Vec<&Path> = Vec::new();
        let mut datasets: Vec<(&str, &Path)> = Vec::new();
        if self.verify_datasets == Some(0) {
            return Err("verify_datasets is at least 1".to_owned());
        }
        for source in &self.source {
            check_name("source", &source.name)?;
            if !seen.insert(&source.name) {
                return Err("two sources have the same name".to_owned());
            }
            if usize::from(source.path.is_some())
                + usize::from(source.dump.is_some())
                + usize::from(source.zfs.is_some())
                != 1
            {
                return Err("a source has `path`, `[source.dump]` or `[source.zfs]`, one of the three".to_owned());
            }
            if source.path.as_deref().is_some_and(|path| !is_plain_absolute(path)) {
                return Err("a source's path is absolute and has no `..`".to_owned());
            }
            if let Some(zfs) = &source.zfs {
                if source.snapshot.is_some() {
                    return Err("a dataset source takes no `snapshot` key".to_owned());
                }
                zfs.check()?;
                if datasets.iter().any(|(dataset, _)| *dataset == zfs.dataset.as_str()) {
                    return Err("two sources name the same dataset".to_owned());
                }
                // A run releases every mount below the root it knows: two roots, one inside the other, would release
                // each other's.
                if datasets.iter().any(|(_, other)| *other != zfs.mount_root.as_path()) {
                    return Err("every zfs.mount_root of a configuration is the same directory".to_owned());
                }
                datasets.push((zfs.dataset.as_str(), zfs.mount_root.as_path()));
                if let Some(lock) = &zfs.group_lock
                    && self.target.iter().any(|target| target.lock_file.as_ref() == Some(lock))
                {
                    return Err("a zfs.group_lock is not a target's lock_file: one program holds each lock file once"
                        .to_owned());
                }
            }
            if let Some(dump) = &source.dump {
                if source.snapshot.is_some() {
                    return Err("a dump source takes no `snapshot` key".to_owned());
                }
                dump.check()?;
                // Each removes what is at its path.
                if dumps.iter().any(|other| other.starts_with(&dump.path) || dump.path.starts_with(other)) {
                    return Err("two dump sources have paths that are not apart".to_owned());
                }
                dumps.push(&dump.path);
            }
        }
        // A guard that is removed with a staging or scratch directory makes its instance fresh, and the next
        // reprovision restores over it.
        let tables = || self.source.iter().filter_map(|source| source.dump.as_ref());
        for removed in tables().flat_map(|dump| dump.staging.iter().chain(&dump.scratch)) {
            if tables().any(|dump| dump.guard.starts_with(removed)) {
                return Err(
                    "no dump.guard is at or inside a dump.staging or dump.scratch, which are removed".to_owned()
                );
            }
        }
        // A restore test removes what is at its scratch: never a dump that waits to be stored, never what a restore
        // into an instance has put into its staging.
        for scratch in tables().filter_map(|dump| dump.scratch.as_ref()) {
            let mut others = tables().flat_map(|dump| std::iter::once(&dump.path).chain(&dump.staging));
            if others.any(|other| other.starts_with(scratch) || scratch.starts_with(other)) {
                return Err("every dump.scratch is apart from every dump.path and dump.staging".to_owned());
            }
        }
        if self.marker_dir.as_ref().is_some_and(|dir| !dir.is_absolute()) {
            return Err("marker_dir is an absolute path".to_owned());
        }
        self.policy()?;
        Ok(())
    }

    /// The schedule, with its defaults filled in; `None` without a `[schedule]`.
    pub fn policy(&self) -> Result<Option<Policy>, String> {
        let Some(schedule) = &self.schedule else { return Ok(None) };
        let read = |key: &str, text: &Option<String>| {
            text.as_deref()
                .map(|text| {
                    humantime::parse_duration(text)
                        .map_err(|_| format!("schedule.{key} is not a duration such as \"90m\" or \"3days\""))
                })
                .transpose()
        };
        let every = read("every", &schedule.every)?.unwrap_or(DEFAULT_EVERY);
        if every < SHORTEST_EVERY {
            return Err("schedule.every is at least a minute".to_owned());
        }
        let max_age = read("max_age", &schedule.max_age)?.unwrap_or(every.saturating_mul(2));
        if max_age < every {
            return Err("schedule.max_age is shorter than schedule.every".to_owned());
        }
        let idle_for = read("idle_for", &schedule.idle_for)?;
        if idle_for.is_some_and(|d| d.is_zero()) {
            return Err("schedule.idle_for is longer than nothing; leave it out to wait for no quiet moment".to_owned());
        }
        if schedule.reachable && self.from == Targets::Configured {
            // A gate that could never get an answer would hold every run for good.
            for pair in &self.pair {
                if let Some(target) = self.target(&pair.target)
                    && !target.can_ask()
                {
                    return Err(
                        "schedule.reachable cannot ask about a pair's target: only a directory, `[target.sftp]`, \
                                `opendal:sftp` with an `endpoint`, or a `rest:` URL"
                            .to_owned(),
                    );
                }
            }
        }
        Ok(Some(Policy {
            every,
            max_age,
            idle_for,
            external_power: schedule.external_power,
            network: schedule.network,
            reachable: schedule.reachable,
        }))
    }

    /// The source called `name`.
    pub fn source(&self, name: &str) -> Option<&SourceConfig> {
        self.source.iter().find(|s| s.name == name)
    }

    /// The directory of the start markers: `marker_dir`, or `markers` next to the ledger.
    pub fn marker_dir(&self) -> PathBuf {
        self.marker_dir.clone().unwrap_or_else(|| self.ledger_path().parent().unwrap_or(Path::new(".")).join("markers"))
    }

    /// The target called `name`.
    pub fn target(&self, name: &str) -> Option<&TargetConfig> {
        self.target.iter().find(|t| t.name == name)
    }

    /// `ledger`, or the system's place for it.
    pub fn ledger_path(&self) -> PathBuf {
        if let Some(ledger) = &self.ledger {
            return ledger.clone();
        }
        match &self.from {
            Targets::Site(site) => site.state.as_ref().map(|state| state.join(STATE_LEDGER)),
            Targets::Configured => None,
        }
        .unwrap_or_else(|| PathBuf::from(DEFAULT_LEDGER))
    }

    pub fn prefix(&self) -> &str {
        self.metric_prefix.as_deref().unwrap_or(DEFAULT_PREFIX)
    }

    /// The limits of a pair that sets none of its own.
    pub fn default_limits(&self) -> Result<Thresholds, String> {
        limits(&FreshnessConfig::default(), &self.freshness)
    }

    /// The declared pairs, each with its limits.
    pub fn declared(&self) -> Result<Vec<(Pair, Thresholds)>, String> {
        self.pair
            .iter()
            .map(|p| {
                check_name("source", &p.source)?;
                check_name("target", &p.target)?;
                Ok((Pair::new(&p.source, &p.target), limits(&p.freshness, &self.freshness)?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use p_ermit::settings::SettingsError;
    use p_ermit::testing::RefusingPort;

    use super::*;
    use crate::site::model::{Model, answer};
    use crate::site::{Answer, Without};

    fn write(dir: &Path, text: &str, mode: u32) -> PathBuf {
        let path = dir.join("p-reserve.toml");
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn every_key_is_optional_and_a_missing_file_is_none() {
        assert_eq!(toml::from_str::<Config>("").unwrap(), Config::default());
        assert_eq!(Config::default().default_limits().unwrap(), DEFAULT_LIMITS);
        assert!(Config::load(Path::new("/nonexistent/p-reserve.toml"), &Targets::Configured).unwrap().is_none());
    }

    #[test]
    fn on_a_mac_the_daemon_starts_before_a_configuration_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let mac = Model::new(Ok(answer())).mac(&dir.path().join("state"), Path::new("/run/agent.sock"));
        let absent = dir.path().join("p-reserve.toml");
        let config = Config::for_daemon(None, &absent, &mac).unwrap();
        assert!(config.target("site").is_some() && config.declared().unwrap().is_empty());
        // a file that was named is meant, and a host has no launch agent that starts before its configuration
        assert!(Config::for_daemon(Some(&absent), &absent, &mac).is_err());
        assert!(Config::for_daemon(None, &absent, &Targets::Configured).is_err());
        // a default file that is there and refused is not read as empty
        std::fs::write(&absent, "[[target]]\n").unwrap();
        assert!(Config::for_daemon(None, &absent, &mac).is_err());
    }

    #[test]
    fn a_macs_ledger_lies_in_a_state_directory_that_is_the_persons_alone() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let mac = Model::new(Ok(answer())).mac(&state, Path::new("/run/agent.sock"));
        let config = Config::for_daemon(None, &dir.path().join("absent"), &mac).unwrap();
        crate::write::open_books(&config, None).ok().unwrap();
        assert!(state.join("ledger.prom").is_file());
        assert_eq!(std::fs::metadata(&state).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(Config::default().ledger_path(), Path::new(DEFAULT_LEDGER));
    }

    #[test]
    fn keys_parse_and_a_pair_may_set_its_own_limits() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            dir.path(),
            "ledger = \"/x/l.prom\"\n[freshness]\nfresh_within = \"90m\"\n\
             [[pair]]\nsource = \"a\"\ntarget = \"b\"\n\
             [[pair]]\nsource = \"w\"\ntarget = \"b\"\n[pair.freshness]\nfresh_within = \"8days\"\nstale_after = \"14days\"\n",
            0o644,
        );
        let config = Config::load(&path, &Targets::Configured).unwrap().unwrap();
        let declared = config.declared().unwrap();
        assert_eq!(declared[0].0, Pair::new("a", "b"));
        assert_eq!(declared[0].1.fresh_within, Duration::from_secs(5400));
        assert_eq!(declared[0].1.stale_after, DEFAULT_LIMITS.stale_after);
        assert_eq!(declared[1].1.fresh_within, Duration::from_secs(8 * 86_400));
        assert_eq!(declared[1].1.stale_after, Duration::from_secs(14 * 86_400));
    }

    #[test]
    fn a_file_others_can_write_or_a_stranger_owns_is_refused_before_it_is_parsed() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [0o664, 0o646, 0o666, 0o620, 0o602] {
            let path = write(dir.path(), "x = [", mode);
            assert!(
                matches!(
                    Config::load(&path, &Targets::Configured),
                    Err(ConfigError::File(SettingsError::WritableByOthers { .. }))
                ),
                "{mode:o}"
            );
        }
        // the owner check is p-ermit's; a file of this user's passes it
        for mode in [0o600, 0o644, 0o400] {
            let path = write(dir.path(), "", mode);
            assert!(Config::load(&path, &Targets::Configured).unwrap().is_some(), "{mode:o}");
        }
    }

    #[test]
    fn unknown_and_doubled_keys_a_directory_and_a_big_file_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        for text in [
            "lederg = 1",
            "[freshness]\nfresh = 1",
            "ledger = \"a\"\nledger = \"b\"",
            "[[pair]]\nsource = \"a\"\ntarget = \"b\"\nx = 1",
        ] {
            let path = write(dir.path(), text, 0o600);
            assert!(
                matches!(Config::load(&path, &Targets::Configured), Err(ConfigError::File(SettingsError::Invalid(_)))),
                "{text}"
            );
        }
        assert!(matches!(
            Config::load(dir.path(), &Targets::Configured),
            Err(ConfigError::File(SettingsError::NotARegularFile(_)))
        ));
        let big = write(dir.path(), &"#".repeat(p_ermit::settings::DEFAULT_MAX_BYTES as usize + 1), 0o600);
        assert!(matches!(Config::load(&big, &Targets::Configured), Err(ConfigError::File(SettingsError::TooLarge(_)))));
    }

    #[test]
    fn an_upload_limit_is_both_keys_on_an_sftp_target_and_holds_in_the_hours_from_the_first_up_to_but_not_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        let sftp = "[target.sftp]\nhost = \"h\"\nuser = \"u\"\npath = \"p\"\nknown_hosts = \"/k\"\nidentity = \"/i\"\n";
        let file = |keys: &str| format!("[[target]]\nname = \"t\"\npassword_file = \"/p\"\n{keys}{sftp}");
        let ok = load(&file("upload_limit_kib = 512\nupload_limit_hours = \"8-22\"\n")).unwrap().unwrap();
        let target = ok.target("t").unwrap();
        let at = |hour| target.upload_limit_at(hour);
        assert_eq!((at(7), at(8), at(21), at(22), at(0)), (None, Some(524_288), Some(524_288), None, None));
        assert_eq!(load(&file("")).unwrap().unwrap().target("t").unwrap().upload_limit_at(12), None);
        assert!(
            load(&file("upload_limit_kib = 1\nupload_limit_hours = \"0-24\"\n"))
                .unwrap()
                .unwrap()
                .target("t")
                .unwrap()
                .upload_limit_at(23)
                .is_some()
        );
        for refused in [
            file("upload_limit_kib = 512\n"),
            file("upload_limit_hours = \"8-22\"\n"),
            file("upload_limit_kib = 0\nupload_limit_hours = \"8-22\"\n"),
            file("upload_limit_kib = 1\nupload_limit_hours = \"22-8\"\n"),
            file("upload_limit_kib = 1\nupload_limit_hours = \"8-8\"\n"),
            file("upload_limit_kib = 1\nupload_limit_hours = \"8-25\"\n"),
            file("upload_limit_kib = 1\nupload_limit_hours = \"8 - 22\"\n"),
            file("upload_limit_kib = 1\nupload_limit_hours = \"\"\n"),
            file("upload_limit_kib = 1\nupload_limit_hours = \"-22\"\n"),
            // a backend that preserve does not write itself would not obey it
            "[[target]]\nname = \"t\"\npassword_file = \"/p\"\nrepository = \"/r\"\nupload_limit_kib = 1\n\
             upload_limit_hours = \"8-22\"\n"
                .to_owned(),
        ] {
            assert!(load(&refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_dataset_source_is_one_dataset_with_the_kits_mount_root_and_what_could_hold_another_program_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        let file = |zfs: &str, more: &str| {
            format!(
                "[[source]]\nname = \"home\"\n[source.zfs]\n{zfs}\n{more}\n\
                 [[target]]\nname = \"t\"\nrepository = \"/r\"\npassword_file = \"/p\"\nlock_file = \"/run/t.lock\"\n"
            )
        };
        let ok = load(&file("dataset = \"dpool/home\"\ngroup_lock = \"/run/g.lock\"\ndeadline = 3600", ""))
            .unwrap()
            .unwrap();
        let zfs = ok.source("home").unwrap().zfs.as_ref().unwrap();
        assert_eq!(
            zfs.read_path(),
            Path::new("/mnt/restic-snap/dpool/home"),
            "the kit's path, where a parent is found"
        );
        for refused in [
            file("dataset = \"dpool/home@snap\"", ""),
            file("dataset = \"dpool//home\"", ""),
            file("dataset = \"dpool/home\"\nmount_root = \"/\"", ""),
            file("dataset = \"dpool/home\"\nmount_root = \"/mnt/../x\"", ""),
            file("dataset = \"dpool/home\"\ndeadline = 0", ""),
            file("dataset = \"dpool/home\"\ngroup_lock = \"/run/t.lock\"", ""),
            file("dataset = \"dpool/home\"", "snapshot = \"never\""),
            file("dataset = \"dpool/home\"", "[source.dump]\ncommand = [\"x\"]\npath = \"/a/b\"\nguard = \"/c/d\""),
            format!(
                "{}[[source]]\nname = \"other\"\n[source.zfs]\ndataset = \"dpool/home\"",
                file("dataset = \"dpool/home\"", "")
            ),
            format!(
                "{}[[source]]\nname = \"other\"\n[source.zfs]\ndataset = \"dpool/x\"\nmount_root = \"/mnt/other\"",
                file("dataset = \"dpool/home\"", "")
            ),
            format!("verify_datasets = 0\n{}", file("dataset = \"dpool/home\"", "")),
        ] {
            assert!(load(&refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn error_texts_carry_no_value_from_the_file_except_a_refused_name() {
        let dir = tempfile::tempdir().unwrap();
        let secret = "hunter2-SECRET";
        for text in [
            format!("ledger = 5\nmetric_prefix = {secret}"),
            format!("metric_prefix = 7\nledger = [\"{secret}\"]"),
            format!("[freshness]\nfresh_within = \"{secret}\""),
            format!("[[pair]]\nsource = \"a\"\ntarget = \"b\"\nfresh = \"{secret}\""),
            format!("[[target]]\nname = \"a\"\nrepository = \"{secret}\"\npassword_file = 5"),
        ] {
            let path = write(dir.path(), &text, 0o600);
            let err = Config::load(&path, &Targets::Configured).unwrap_err().to_string();
            assert!(!err.contains(secret), "{err}");
        }
        // a key's name may appear (it tells a person which to remove); a value never does
        let path = write(dir.path(), &format!("ledger = \"{secret}\"\nmetric_prefix = 3"), 0o600);
        assert!(!Config::load(&path, &Targets::Configured).unwrap_err().to_string().contains(secret));
        // the one exception, by the designer's rule: a refused name is shown, with the rule
        let path = write(dir.path(), "[[pair]]\nsource = \"Home\"\ntarget = \"b\"\n", 0o600);
        let err = Config::load(&path, &Targets::Configured).unwrap_err().to_string();
        assert!(err.contains("\"Home\"") && err.contains(NAME_RULE), "{err}");
    }

    #[test]
    fn sources_are_named_by_the_rule_and_are_absolute_directories_and_the_marker_directory_defaults_to_the_ledgers() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        let ok = load("ledger = \"/x/l.prom\"\n[[source]]\nname = \"home\"\npath = \"/Users/a\"\n").unwrap().unwrap();
        assert_eq!(ok.source("home").unwrap().root(), Path::new("/Users/a"));
        assert_eq!(ok.marker_dir(), Path::new("/x/markers"));
        assert_eq!(Config::default().marker_dir(), Path::new("/var/lib/p-reserve/markers"));
        let set = load("marker_dir = \"/m\"").unwrap().unwrap();
        assert_eq!(set.marker_dir(), Path::new("/m"));
        for bad in [
            "[[source]]\nname = \"Home\"\npath = \"/a\"",
            "[[source]]\nname = \"h\"\npath = \"relative\"",
            "[[source]]\nname = \"h\"\npath = \"/a/../b\"",
            "[[source]]\nname = \"h\"\npath = \"/a\"\n[[source]]\nname = \"h\"\npath = \"/b\"",
            "[[source]]\nname = \"h\"\npath = \"/a\"\nextra = 1",
            "marker_dir = \"relative\"",
            "[[target]]\nname = \"t\"\nrepository = \"/r\"\npassword_file = \"/p\"\nlock_file = \"run/x.lock\"",
        ] {
            assert!(load(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_hosts_file_with_a_whole_dump_table_loads_and_a_source_is_a_tree_or_a_dump_that_can_be_run() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        // the keys fundament renders, as the SPEC shows them
        let dump = "[[source]]\nname = \"chat\"\n[source.dump]\ncommand = [\"fundament-zulip-dump\"]\ndirectory = true\n\
                    path = \"/var/lib/fundament/dumps/chat.dump\"\n\
                    guard = \"/var/lib/fundament/restore/chat.initialized\"\nstop = [\"fundament-zulip-guard\"]\n\
                    load = [\"fundament-zulip-load\"]\nstaging = \"/var/lib/fundament/restore/chat.staging\"\n\
                    verify = [\"pg_restore\", \"--list\", \"{path}/zulip-backup/database\"]\n\
                    scratch = \"/var/lib/fundament/restore/chat.verify\"\n";
        let config = load(dump).unwrap().unwrap();
        let source = config.source("chat").unwrap();
        assert_eq!(source.root(), Path::new("/var/lib/fundament/dumps/chat.dump"));
        assert!(source.dump.as_ref().unwrap().directory);
        let command = "command = [\"fundament-zulip-dump\"]";
        let path = "path = \"/var/lib/fundament/dumps/chat.dump\"";
        for bad in [
            "[[source]]\nname = \"chat\"\n".to_owned(),
            dump.replace("[source.dump]", "path = \"/srv\"\n[source.dump]"),
            dump.replace("[source.dump]", "snapshot = \"never\"\n[source.dump]"),
            dump.replace(command, "command = \"fundament-zulip-dump\""),
            dump.replace(command, "command = []"),
            dump.replace("guard = ", "# guard = "),
            dump.replace(path, "path = \"dumps/chat.dump\""),
            dump.replace(path, "path = \"/chat.dump\""),
            dump.replace(path, "path = \"/var/lib/fundament/restore\""),
            dump.replace("restore/chat.staging\"", "restore\""),
            dump.replace("\"/var/lib/fundament/restore/chat.staging\"", "\"/var\""),
            // what a restore test removes: not a directory of `/`, not around a guard, not a dump or a staging
            dump.replace("\"/var/lib/fundament/restore/chat.verify\"", "\"/var\""),
            dump.replace("restore/chat.verify\"", "restore/chat.initialized\""),
            dump.replace("restore/chat.verify\"", "dumps/chat.dump/verify\""),
            dump.replace("restore/chat.verify\"", "restore/chat.staging\""),
            format!("{dump}{}", dump.replace("name = \"chat\"", "name = \"other\"")),
        ] {
            assert!(load(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_schedule_has_defaults_every_gate_off_and_refuses_what_could_never_run() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        assert_eq!(load("").unwrap().unwrap().policy().unwrap(), None);
        let plain = load("[schedule]\n").unwrap().unwrap().policy().unwrap().unwrap();
        assert_eq!((plain.every, plain.max_age), (DEFAULT_EVERY, 2 * DEFAULT_EVERY));
        assert_eq!((plain.idle_for, plain.external_power, plain.network, plain.reachable), (None, false, false, false));
        let target = |repository: &str| {
            format!(
                "[schedule]\nreachable = true\n[[pair]]\nsource = \"a\"\ntarget = \"t\"\n\
                 [[target]]\nname = \"t\"\nrepository = \"{repository}\"\npassword_file = \"/p\"\n"
            )
        };
        assert!(load(&target("/srv/repo")).is_ok());
        assert!(load(&target("rclone:remote:x")).is_err());
        for bad in [
            "[schedule]\nevery = \"soon\"",
            "[schedule]\nevery = \"5s\"",
            "[schedule]\nevery = \"2days\"\nmax_age = \"1day\"",
            "[schedule]\nidle_for = \"0s\"",
            "[schedule]\non_battery = true",
        ] {
            assert!(load(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_duration_and_a_size_are_read_as_restic_reads_them_and_what_restic_would_misread_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        let target =
            |keys: &str| format!("[[target]]\nname = \"t\"\npassword_file = \"/p\"\nrepository = \"/r\"\n{keys}");
        let within = |text: &str| load(&target(&format!("[target.retention]\nkeep_within = {text}\n")));
        let kept = within("\"1y2m30d12h\"").unwrap().unwrap().target("t").unwrap().retention.unwrap();
        assert_eq!(kept.keep_within, Some(Within { years: 1, months: 2, days: 30, hours: 12 }));
        assert_eq!(
            within("\"7d\"")
                .unwrap()
                .unwrap()
                .target("t")
                .unwrap()
                .retention
                .unwrap()
                .policy()
                .keep_within
                .unwrap()
                .days,
            7
        );
        // restic takes "3h7d" as 7d3h, "1d2d" as 2d and " 7d" as 7d, and "0d" as no rule: each is a typo here
        for bad in [
            "\"3h7d\"",
            "\"1d2d\"",
            "\" 7d\"",
            "\"0d\"",
            "\"0y0d\"",
            "\"\"",
            "\"1.5d\"",
            "\"30\"",
            "\"1D\"",
            "\"1w\"",
            "\"unlimited\"",
            "30",
        ] {
            assert!(within(bad).is_err(), "{bad}");
        }
        // one rule written twice, and a rule of 0, are refused
        assert!(load(&target("[target.retention]\nkeep_within = \"7d\"\nkeep_within_days = 7\n")).is_err());
        assert!(load(&target("[target.retention]\nkeep_within_days = 0\n")).is_err());

        let max = |text: &str| load(&target(&format!("[target.prune]\nmax_repack = {text}\n")));
        let limit = |text: &str| prune_limits(max(text).unwrap().unwrap().target("t").unwrap()).max_repack;
        assert_eq!(
            (limit("\"50G\""), limit("\"50g\""), limit("\"64k\""), limit("1048576")),
            (Some(50 << 30), Some(50 << 30), Some(64 << 10), Some(1 << 20))
        );
        assert_eq!(prune_limits(load(&target("")).unwrap().unwrap().target("t").unwrap()).max_repack, None);
        for bad in ["\"1.5G\"", "\"50GiB\"", "\"10%\"", "\"0\"", "0", "\"unlimited\"", "\"\"", "\"-1\""] {
            assert!(max(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_target_names_its_repository_one_way_and_the_target_gate_asks_an_sftp_server_at_its_port() {
        let dir = tempfile::tempdir().unwrap();
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &Targets::Configured);
        let target = "[[target]]\nname = \"t\"\npassword_file = \"/p\"\n";
        let sftp = |port: u16| {
            format!(
                "[target.sftp]\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\npath = \"chat\"\n\
                 known_hosts = \"/k\"\nidentity = \"/i\"\n"
            )
        };
        for bad in [
            target.to_owned(),
            format!("{target}repository = \"\"\n"),
            format!("{target}repository = \"/r\"\n{}", sftp(22)),
            format!("{target}options = {{ key = \"/k\" }}\n{}", sftp(22)),
            format!("{target}{}", sftp(22).replace("user = \"u\"\n", "")),
            format!("{target}{}agent_socket = \"/a\"\n", sftp(22)),
        ] {
            assert!(load(&bad).is_err(), "{bad}");
        }
        let unnamed = load(&format!("{target}{}", sftp(22).replace("port = 22\n", ""))).unwrap().unwrap();
        assert_eq!(unnamed.target("t").unwrap().sftp.as_ref().unwrap().port, 22);
        // A gate that could not ask would hold every run: it asks the server at the port the table names.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let text =
            format!("[schedule]\nreachable = true\n[[pair]]\nsource = \"a\"\ntarget = \"t\"\n{target}{}", sftp(port));
        let config = load(&text).unwrap().unwrap();
        assert_eq!(config.target("t").unwrap().reachable(), Some(true));
        let nobody = RefusingPort::new().unwrap();
        let closed = nobody.port();
        let config = load(&text.replace(&format!("port = {port}\n"), &format!("port = {closed}\n"))).unwrap().unwrap();
        assert_eq!(config.target("t").unwrap().reachable(), Some(false));
    }

    #[test]
    fn mac_configuration_names_no_target() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let mac = Model::new(Ok(answer())).mac(&state, Path::new("/run/agent.sock"));
        let load = |text: &str, from: &Targets| Config::load(&write(dir.path(), text, 0o600), from);
        let source = "[[source]]\nname = \"home\"\npath = \"/Users/a\"\n";
        let pair = "[[pair]]\nsource = \"home\"\ntarget = \"site\"\n";
        let local = "[[target]]\nname = \"site\"\nrepository = \"/Volumes/x\"\npassword_file = \"/p\"\n";
        let sftp = "[[target]]\nname = \"t\"\npassword_file = \"/p\"\n[target.sftp]\nhost = \"h\"\nuser = \"u\"\n\
                    path = \"r\"\nknown_hosts = \"/k\"\nidentity = \"/i\"\n";
        for bad in [local, sftp] {
            let refused = load(&format!("{source}{pair}{bad}"), &mac).unwrap_err().to_string();
            assert!(refused.contains("comes from the site"), "{refused}");
        }
        for bad in ["[[pair]]\nsource = \"home\"\ntarget = \"disk\"\n", "[site]\nrepository = \"/x\"\n"] {
            assert!(load(&format!("{source}{bad}"), &mac).is_err(), "{bad}");
        }
        assert!(load("[site.retention]\nkeep_daily = 0\n", &mac).is_err());

        // the one target is the site's: nothing of where it is, its password at preserve's own place
        let kept = "[schedule]\nreachable = true\n[site.retention]\nkeep_daily = 7\n[site.check]\nread_groups = 4\n";
        let config = load(&format!("{source}{pair}{kept}"), &mac).unwrap().unwrap();
        assert!(config.policy().unwrap().unwrap().reachable);
        let [site] = config.target.as_slice() else { panic!("{:?}", config.target) };
        assert_eq!((site.name.as_str(), &site.password_file), ("site", &state.join("repository-password")));
        assert!(site.repository.is_none() && site.sftp.is_none() && site.options.is_empty());
        assert_eq!(site.retention.unwrap().keep_daily, Some(Keep::Count(7)));
        assert_eq!(site.check.unwrap().read_groups, Some(4));

        // nor does it say when the last backup is too old: the site does
        let limit = "[freshness]\nfresh_within = \"2days\"\n";
        let own = format!("{pair}[pair.freshness]\nstale_after = \"9days\"\n");
        for bad in [format!("{source}{pair}{limit}"), format!("{source}{own}")] {
            assert!(load(&bad, &mac).unwrap_err().to_string().contains("the site states them"), "{bad}");
        }
        assert!(load("[freshness]\nfirst_run_grace = \"2h\"\n", &mac).is_ok());

        // Linux is as it was
        assert!(load(&format!("{source}{local}"), &Targets::Configured).is_ok());
        assert!(load("[site]\n", &Targets::Configured).is_err());
    }

    #[test]
    fn mac_configuration_names_no_dump_source() {
        let dir = tempfile::tempdir().unwrap();
        let mac = Model::new(Ok(answer())).mac(&dir.path().join("state"), Path::new("/run/agent.sock"));
        let load = |from: &Targets, text: &str| Config::load(&write(dir.path(), text, 0o600), from);
        // a dump source that loads on a host, paired or not
        let dump = "[[source]]\nname = \"db\"\n[source.dump]\ncommand = [\"/usr/bin/pg_dumpall\"]\n\
                    path = \"/var/backup/db.sql\"\nguard = \"/var/lib/db/PG_VERSION\"\n";
        assert!(load(&Targets::Configured, dump).is_ok());
        let refused = load(&mac, dump).unwrap_err().to_string();
        assert!(refused.contains("a source is a snapshot"), "{refused}");
    }

    #[test]
    fn a_mac_without_a_settings_file_backs_up_the_persons_home() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("Users/kim");
        let state = home.join("Library/Application Support/p-reserve");
        let mac = Model::new(Ok(answer())).mac_at(Some(&home), &state, Path::new("/run/agent.sock"));
        // `write` makes dir/p-reserve.toml: the file that is not there is another
        let absent = dir.path().join("none.toml");

        // no file: the home with a snapshot, its pair to the site, a schedule that runs by itself, and a retention
        let config = Config::for_daemon(None, &absent, &mac).unwrap();
        let source = config.source("home").unwrap();
        assert_eq!((source.root(), source.mode()), (home.as_path(), Mode::Required));
        assert_eq!(config.declared().unwrap()[0].0, Pair::new("home", "site"));
        let policy = config.policy().unwrap().unwrap();
        let minutes = |n: u64| Duration::from_secs(n * 60);
        assert_eq!((policy.every, policy.max_age, policy.idle_for), (minutes(45), minutes(90), Some(minutes(3))));
        assert!(policy.network && policy.reachable && !policy.external_power);
        assert_eq!(config.target("site").unwrap().retention, Some(STANDARD_RETENTION));

        // each default gives way to what the file declares of its own part, and to nothing else
        let load = |text: &str| Config::load(&write(dir.path(), text, 0o600), &mac).unwrap().unwrap();
        let own = load(
            "[[source]]\nname = \"docs\"\npath = \"/Users/kim/Documents\"\n[[pair]]\nsource = \"docs\"\ntarget = \"site\"\n\
             [schedule]\nevery = \"2h\"\n[site.retention]\nkeep_daily = 7\nkeep_monthly = \"unlimited\"\n",
        );
        assert!(own.source("home").is_none() && own.pair.len() == 1, "a file that declares a source has no home");
        assert_eq!(own.policy().unwrap().unwrap().every, Duration::from_secs(2 * 3600));
        let kept = own.target("site").unwrap().retention.unwrap();
        assert_eq!(
            (kept.keep_daily, kept.keep_monthly, kept.keep_hourly),
            (Some(Keep::Count(7)), Some(Keep::Unlimited), None)
        );
        assert!(Config::load(&write(dir.path(), "[site.retention]\nkeep_daily = \"forever\"\n", 0o600), &mac).is_err());

        // and where the user database names no home there is none to back up
        let homeless = Model::new(Ok(answer())).mac(&state, Path::new("/run/agent.sock"));
        assert!(Config::for_daemon(None, &absent, &homeless).unwrap().source("home").is_none());
        // a host is not a Mac: nothing of this is there
        assert!(Config::load(&write(dir.path(), "", 0o600), &Targets::Configured).unwrap().unwrap().source.is_empty());
    }

    #[test]
    fn on_a_mac_the_target_gate_asks_the_server_that_pledge_names_now() {
        let dir = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let pledge = Model::new(Ok(Answer { port, ..answer() }));
        let mac = pledge.mac(&dir.path().join("state"), Path::new("/run/agent.sock"));
        let config = Config::load(&write(dir.path(), "", 0o600), &mac).unwrap().unwrap();
        assert_eq!(config.reachable("site"), Some(true));
        let nobody = RefusingPort::new().unwrap();
        let closed = nobody.port();
        pledge.says(Ok(Answer { port: closed, ..answer() }));
        assert_eq!(config.reachable("site"), Some(false));
        pledge.says(Err(Without::NoBackup));
        assert_eq!(config.reachable("site"), None, "without an answer it cannot be told, and the gate waits");
        assert_eq!(pledge.asked(), 3, "no value is kept");
    }

    #[test]
    fn the_name_class_has_its_edges_where_the_rule_says() {
        let long = |n: usize| format!("a{}", "b".repeat(n - 1));
        for good in ["a", "0", "home", "off-site.1", "db_main", "a.b", "9x", "a-", "a.", &long(64)] {
            assert!(is_name(good), "{good}");
        }
        for bad in [
            "",
            &long(65),
            ".hidden",
            "-lead",
            "_lead",
            ".",
            "..",
            "a/b",
            "/home",
            "Home",
            "hOme",
            "a b",
            "é",
            "a@b",
            "a:b",
            "a+b",
            "a\nb",
            "tank/home",
        ] {
            assert!(!is_name(bad), "{bad:?}");
            assert!(check_name("source", bad).unwrap_err().contains(NAME_RULE), "{bad:?}");
        }
    }

    #[test]
    fn bad_durations_inverted_limits_and_names_that_do_not_belong_in_the_ledger_are_errors() {
        let bad: Config = toml::from_str("[freshness]\nfresh_within = \"soon\"").unwrap();
        assert!(bad.default_limits().unwrap_err().contains("fresh_within"));
        let inverted: Config = toml::from_str("[freshness]\nfresh_within = \"3d\"\nstale_after = \"1d\"").unwrap();
        assert!(inverted.default_limits().is_err());
    }
}
