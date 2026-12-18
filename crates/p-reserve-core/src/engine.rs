//! The seam to the repository.
//!
//! A front end never talks to a backup program. It asks an [`Engine`], which
//! is opened once and then answers many questions: the cost of opening a
//! repository (connecting, loading its index) is paid per session, not per
//! question. That is the point of holding it behind a trait object in a
//! long-running process rather than spawning a tool per call.
//!
//! The engine on `rustic_core` is [`crate::rustic::RusticEngine`]; see
//! `crates/p-reserve/SPEC.md`.

use std::io::Write;
use std::path::{Component, Path};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::outcome::Outcome;

/// A snapshot in the repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub time: SystemTime,
    pub host: String,
    pub paths: Vec<String>,
    pub tags: Vec<String>,
    /// Files and directories that could not be read, where the snapshot says how many. `None` is "not known", never
    /// zero: the repository's format records a count only when it is above zero, and another program none at all.
    pub unreadable: Option<u64>,
    /// Files and bytes of the tree the snapshot took in, from the summary the engine wrote into it. `None` is "not
    /// known": a snapshot of another program may have no summary.
    pub files: Option<u64>,
    pub bytes: Option<u64>,
}

/// What a directory entry in a snapshot is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NodeKind {
    File,
    Dir,
    Symlink,
    Other,
}

/// One entry of a directory in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    /// The name as the bytes the source file system held. Show it through `text::escape_bytes`, never lossily.
    pub name: Vec<u8>,
    pub kind: NodeKind,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

/// An operation that did not produce its answer: the named outcome, and the
/// engine's own words for a log or an error line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineError {
    pub outcome: Outcome,
    pub detail: String,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.outcome, self.detail)
    }
}

impl std::error::Error for EngineError {}

/// Why a question about what a snapshot holds has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseError {
    /// No such snapshot, or nothing of the asked kind at that path of it.
    NotFound,
    /// The repository did not give it.
    Failed(EngineError),
}

/// A piece of a file of a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice {
    /// The bytes from the asked offset, shorter than asked where the file ends.
    pub bytes: Vec<u8>,
    /// The size of the whole file.
    pub size: u64,
}

/// What a restore wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RestoreSummary {
    /// Files restored (written or already identical).
    pub files: u64,
    /// Bytes of those files.
    pub bytes: u64,
}

/// Why a restore may not write to a destination.
#[derive(Debug, thiserror::Error)]
pub enum DestinationError {
    #[error("the destination must be an absolute path without `..`")]
    NotAbsolute,
    #[error("the destination exists")]
    Exists,
    #[error("the destination directory is not empty")]
    NotEmpty,
    #[error("cannot look at the destination: {0}")]
    Unseen(std::io::Error),
}

/// A destination is absolute, and either does not exist or is an empty directory: a restore never overwrites or
/// deletes anything. The one check of every restore, the command line's and the daemon's.
pub fn check_destination(destination: &Path) -> Result<(), DestinationError> {
    if !destination.is_absolute() || destination.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(DestinationError::NotAbsolute);
    }
    match std::fs::symlink_metadata(destination) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(DestinationError::Unseen(e)),
        Ok(meta) if meta.is_dir() => match std::fs::read_dir(destination).map(|mut entries| entries.next()) {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(DestinationError::NotEmpty),
            Err(e) => Err(DestinationError::Unseen(e)),
        },
        Ok(_) => Err(DestinationError::Exists),
    }
}

/// Where a restore that can still be given up stands when it asks whether to go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStep {
    /// It is working out what to write; asked again and again. Directories may have been made by now.
    Planning,
    /// Asked once, before the first byte of a file is written: after a yes it runs to its end.
    Writing,
}

/// What a backup stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSummary {
    /// The id of the snapshot that was stored.
    pub snapshot: String,
    /// Bytes the backup added to the repository (data and trees, before packing).
    pub added_bytes: u64,
    /// Files and directories of the tree that could not be read and are not in the snapshot.
    pub unreadable: u64,
    /// Files the snapshot holds.
    pub files: u64,
    /// Bytes of those files, as the engine's summary counts them (what the tree held, not what was added).
    #[serde(default)]
    pub bytes: u64,
}

impl BackupSummary {
    /// The ledger's word for this backup: a snapshot with unreadable files is `incomplete`, never `ok`.
    pub fn run(&self) -> crate::ledger::Run {
        crate::ledger::Run::stored(self.added_bytes, self.unreadable).holding(self.files, self.bytes)
    }
}

/// What one retention rule keeps: the newest N snapshots of its kind (N at least 1), or every one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Count(u32),
    /// Every snapshot of the rule's kind (restic's word; rustic's -1). In a file: `"unlimited"`.
    Unlimited,
}

impl serde::Serialize for Keep {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Keep::Count(n) => serializer.serialize_u32(*n),
            Keep::Unlimited => serializer.serialize_str("unlimited"),
        }
    }
}

impl<'de> Deserialize<'de> for Keep {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Keep, D::Error> {
        struct Words;
        impl serde::de::Visitor<'_> for Words {
            type Value = Keep;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a number of at least 1, or \"unlimited\"")
            }
            fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<Keep, E> {
                u32::try_from(n).map(Keep::Count).map_err(|_| E::custom("a number that is too large"))
            }
            fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<Keep, E> {
                u64::try_from(n).map_err(|_| E::custom("a number of at least 1")).and_then(|n| self.visit_u64(n))
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Keep, E> {
                (text == "unlimited").then_some(Keep::Unlimited).ok_or_else(|| E::custom("not \"unlimited\""))
            }
        }
        deserializer.deserialize_any(Words)
    }
}

/// A span of time as restic writes it for `--keep-within`: years, months, days and hours, in this order, each at most
/// once, at least one, and not all of them 0 (`"30d"`, `"1y6m"`, `"2d12h"`). Years and months are calendar years and
/// months counted back from the newest snapshot of a group. In a file it is that text and nothing else: no space, no
/// upper case, no decimal, no `w`, no bare number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Within {
    pub years: u32,
    pub months: u32,
    pub days: u32,
    pub hours: u32,
}

impl Within {
    /// The largest number each unit takes, so that the span stays one the engine's calendar can count back.
    const MOST: [u32; 4] = [9_999, 99_999, 999_999, 99_999_999];
}

impl std::str::FromStr for Within {
    type Err = String;

    fn from_str(text: &str) -> Result<Within, String> {
        let wrong = || {
            format!(
                "{text:?} is not a duration of the form 1y6m10d12h (units y, m, d and h, in this order, each at most \
                 once, at least one, not all 0)"
            )
        };
        let (mut rest, mut next, mut found) = (text, 0, [0u32; 4]);
        while !rest.is_empty() {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let (number, tail) = rest.split_at(digits);
            let unit = tail.bytes().next().ok_or_else(wrong)?;
            let at = ['y', 'm', 'd', 'h'][next..].iter().position(|u| *u as u8 == unit).ok_or_else(wrong)? + next;
            let number: u32 = number.parse().map_err(|_| wrong())?;
            if number > Within::MOST[at] {
                return Err(format!("{text:?}: a number that is too large"));
            }
            found[at] = number;
            next = at + 1;
            rest = &tail[1..];
        }
        if text.is_empty() || found == [0; 4] {
            return Err(wrong());
        }
        Ok(Within { years: found[0], months: found[1], days: found[2], hours: found[3] })
    }
}

impl<'de> Deserialize<'de> for Within {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Within, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl std::fmt::Display for Within {
    /// The text the parser takes: units in order, a unit that is 0 left out.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (number, unit) in [(self.years, 'y'), (self.months, 'm'), (self.days, 'd'), (self.hours, 'h')] {
            if number > 0 {
                write!(f, "{number}{unit}")?;
            }
        }
        Ok(())
    }
}

impl Serialize for Within {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// How many snapshots to keep: the retention policy of a target. A snapshot is kept if any rule keeps it; the
/// rules apply per group of snapshots of one host and path, and the newest snapshot of a group is always kept. A
/// rule that is not set keeps nothing of its own. No rule at all is no policy, and nothing is forgotten without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Retention {
    /// The newest N snapshots.
    pub keep_last: Option<Keep>,
    /// The newest snapshot of each of the last N hours, days, weeks, months and years.
    pub keep_hourly: Option<Keep>,
    pub keep_daily: Option<Keep>,
    pub keep_weekly: Option<Keep>,
    pub keep_monthly: Option<Keep>,
    pub keep_yearly: Option<Keep>,
    /// Every snapshot made within N days of the newest one.
    pub keep_within_days: Option<Keep>,
    /// Every snapshot made within this span of the newest one. A policy has this or `keep_within_days`, not both.
    pub keep_within: Option<Within>,
}

impl Retention {
    /// The count rules that are set.
    fn rules(&self) -> [Option<Keep>; 7] {
        [
            self.keep_last,
            self.keep_hourly,
            self.keep_daily,
            self.keep_weekly,
            self.keep_monthly,
            self.keep_yearly,
            self.keep_within_days,
        ]
    }

    /// Whether no rule is set.
    pub fn is_empty(&self) -> bool {
        self.rules().iter().all(Option::is_none) && self.keep_within.is_none()
    }

    /// Whether a rule is set to 0, which would keep none of what it governs: refused, as a policy that keeps
    /// nothing is not one.
    pub fn has_zero(&self) -> bool {
        self.rules().contains(&Some(Keep::Count(0)))
    }

    /// Whether the span of time is written twice, in days and in a duration: refused, as one of the two would have to win.
    pub fn has_two_withins(&self) -> bool {
        self.keep_within.is_some() && self.keep_within_days.is_some()
    }
}

/// What bounds the work of a prune beside what it keeps. Nothing set is the engine's own bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PruneLimits {
    /// The most bytes of packs one prune repacks; what is left is repacked by a later prune.
    pub max_repack: Option<u64>,
}

/// A size in bytes as restic reads `--max-repack-size`: digits with an optional suffix `k`, `m`, `g` or `t` in either
/// case (powers of 1024), at least 1. A decimal, `GiB`, a percentage, 0 and `"unlimited"` are not sizes.
///
/// # Errors
///
/// The reason the text is not one.
pub fn parse_size(text: &str) -> Result<u64, String> {
    let wrong = || format!("{text:?} is not a size of the form 50G (digits, then k, m, g or t, at least 1)");
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (number, suffix) = text.split_at(digits);
    let power = match suffix {
        "" => 0,
        "k" | "K" => 1,
        "m" | "M" => 2,
        "g" | "G" => 3,
        "t" | "T" => 4,
        _ => return Err(wrong()),
    };
    let number: u64 = number.parse().map_err(|_| wrong())?;
    match number.checked_mul(1024u64.pow(power)) {
        Some(0) => Err(wrong()),
        Some(bytes) => Ok(bytes),
        None => Err(format!("{text:?}: a size that is too large")),
    }
}

/// What a prune did, or with `dry_run` would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PruneSummary {
    /// The ids of the snapshots the policy forgets, oldest first.
    pub forgotten: Vec<String>,
    /// How many snapshots the policy keeps.
    pub kept: u64,
    /// Bytes of data that no snapshot uses any more and the prune removes or marks for removal. A repository
    /// deletes in two steps: what a prune marks is removed by a later one, after a day.
    pub reclaimable_bytes: u64,
    /// Nothing was changed: the answer to a dry run.
    pub dry_run: bool,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSummary {
    /// Findings that mean the repository is not sound, in the engine's words.
    pub errors: Vec<String>,
    /// Findings that do not touch its integrity.
    pub warnings: Vec<String>,
    /// The part of the data that was read back, `(n, m)` for the n-th of m; `None` if only the structure was checked.
    pub read_subset: Option<(u32, u32)>,
}

impl CheckSummary {
    /// Whether the repository is sound as far as the check went: no error. A warning does not change that.
    pub fn sound(&self) -> bool {
        self.errors.is_empty()
    }
}

/// An opened repository.
///
/// Reading, restoring, the backup of a tree or of one file, prune and check. A snapshot is named by its id, an
/// unambiguous prefix of it, or `latest`.
pub trait Engine {
    /// The snapshots, oldest first.
    fn snapshots(&self) -> Result<Vec<Snapshot>, EngineError>;

    /// The direct children of `dir` in `snapshot`. `dir` is absolute within
    /// the snapshot; "/" is its root.
    fn list(&self, snapshot: &str, dir: &str) -> Result<Vec<Node>, EngineError>;

    /// The full id of the one snapshot that `snapshot` names (`latest`, an id or a prefix of one).
    fn resolve(&self, snapshot: &str) -> Result<String, BrowseError>;

    /// The direct children of the directory at `path` of the snapshot with the full id `id`. `path` is the names'
    /// bytes joined with `/` (empty or `/` is the root), so that a name that is not UTF-8 is reached too.
    fn directory(&self, id: &str, path: &[u8]) -> Result<Vec<Node>, BrowseError>;

    /// At most `length` bytes from `offset` of the regular file at `path` (as in [`Engine::directory`]) of the
    /// snapshot with the full id `id`.
    fn read_at(&self, id: &str, path: &[u8], offset: u64, length: usize) -> Result<Slice, BrowseError>;

    /// Whether the repository's index is no longer the one this engine loaded, or that cannot be told. An engine
    /// that is stale lists a newer snapshot and cannot read its data; opening the repository again can.
    fn stale(&self) -> bool;

    /// The content of the file `path` of `snapshot`, written to `out`.
    /// Returns the number of bytes written. `path` must be a regular file.
    fn dump(&self, snapshot: &str, path: &str, out: &mut dyn Write) -> Result<u64, EngineError>;

    /// Restore `path` of `snapshot` to `destination` on this machine.
    ///
    /// A directory is restored as the contents of `destination` (which must
    /// not exist or be an empty directory); a file is restored as the file
    /// `destination` (which must not exist). `destination` must be absolute.
    /// Nothing existing is overwritten or deleted.
    fn restore(&self, snapshot: &str, path: &str, destination: &Path) -> Result<RestoreSummary, EngineError>;

    /// As [`Engine::restore`], of the snapshot with the full id `id` and a `path` that is the names' bytes (as in
    /// [`Engine::directory`]), so that every name a listing gives is reached. `go_on` gives it up by saying no (see
    /// [`RestoreStep`]), and once it has said no says no from then on; the answer is then `None`, and what was made
    /// so far stays.
    fn restore_while(
        &self,
        id: &str,
        path: &[u8],
        destination: &Path,
        go_on: &dyn Fn(RestoreStep) -> bool,
    ) -> Result<Option<RestoreSummary>, EngineError>;

    /// Store a snapshot of the directory `tree` (absolute, on this machine) and tag it with `tags`. A later
    /// backup of the same tree reads the latest snapshot of the same host and path as its parent, so only
    /// what changed is stored again. The tree is read and never changed. A file that cannot be read is left
    /// out of the snapshot and counted in `unreadable`; the snapshot is stored all the same.
    ///
    /// The engine's index is that of its opening: it does not hold what a backup stored, so a snapshot made
    /// through an engine is read, and another backup is made, only after the repository is opened again. An
    /// engine that has made a backup refuses another (`failed`).
    fn backup(&self, tree: &Path, tags: &[String]) -> Result<BackupSummary, EngineError> {
        self.backup_as(tree, tree, tags, &[])
    }

    /// As [`Engine::backup`], for a `tree` that is read from another place than the one it is recorded under: the
    /// snapshot holds `recorded_as` as its path, and its parent is the latest snapshot of that path. A snapshot of a
    /// Mac's volume is read from a mount and recorded under the files' own paths. `recorded_as` is absolute and has
    /// no `..`.
    ///
    /// `leave_out` are patterns of what the snapshot does not hold, in the form of restic's `--exclude` (see
    /// [`crate::leave_out`]): `*` and `?` within a name, `**` across directories; a pattern that does not start with `/`
    /// matches at any depth below `tree`, one that starts with `/` names a path from `tree`'s root. A directory that
    /// matches is left out with all it holds. A pattern the engine cannot read is a `failed` backup that stores nothing.
    fn backup_as(
        &self,
        tree: &Path,
        recorded_as: &Path,
        tags: &[String],
        leave_out: &[String],
    ) -> Result<BackupSummary, EngineError>;

    /// As [`Engine::backup`], for one regular file in place of a tree: a dump that is a file. It is recorded under its
    /// own path.
    fn backup_file(&self, file: &Path, tags: &[String]) -> Result<BackupSummary, EngineError>;

    /// Forget the snapshots the policy does not keep, then prune what no snapshot uses. Refuses an empty policy, a
    /// rule set to 0 and a span written in days and as a duration (`failed`, nothing changed). With `dry_run` it only says what it would do. Only this program
    /// prunes a repository it writes to: a restic client's prune beside it is the writer's to avoid (SPEC.md).
    fn prune(&self, retention: &Retention, limits: &PruneLimits, dry_run: bool) -> Result<PruneSummary, EngineError>;

    /// Check the repository's structure, and with `read_subset = Some((n, m))` read back the n-th of m parts of its
    /// data and check it against its hashes (1 <= n <= m); the parts of one m together are the whole repository.
    /// A repository that is not sound is `Ok` with errors in the summary, not an `Err`.
    fn check(&self, read_subset: Option<(u32, u32)>) -> Result<CheckSummary, EngineError>;
}
