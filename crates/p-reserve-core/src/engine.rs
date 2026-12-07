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
use std::path::Path;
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

/// What a restore wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RestoreSummary {
    /// Files restored (written or already identical).
    pub files: u64,
    /// Bytes of those files.
    pub bytes: u64,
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
}

impl BackupSummary {
    /// The ledger's word for this backup: a snapshot with unreadable files is `incomplete`, never `ok`.
    pub fn run(&self) -> crate::ledger::Run {
        crate::ledger::Run::stored(self.added_bytes, self.unreadable)
    }
}

/// How many snapshots to keep: the retention policy of a target. A snapshot is kept if any rule keeps it; the
/// rules apply per group of snapshots of one host and path, and the newest snapshot of a group is always kept. A
/// rule that is not set keeps nothing of its own. No rule at all is no policy, and nothing is forgotten without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Retention {
    /// The newest N snapshots.
    pub keep_last: Option<u32>,
    /// The newest snapshot of each of the last N hours, days, weeks, months and years.
    pub keep_hourly: Option<u32>,
    pub keep_daily: Option<u32>,
    pub keep_weekly: Option<u32>,
    pub keep_monthly: Option<u32>,
    pub keep_yearly: Option<u32>,
    /// Every snapshot made within N days of the newest one.
    pub keep_within_days: Option<u32>,
}

impl Retention {
    /// The rules that are set.
    fn rules(&self) -> [Option<u32>; 7] {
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
        self.rules().iter().all(Option::is_none)
    }

    /// Whether a rule is set to 0, which would keep none of what it governs: refused, as a policy that keeps
    /// nothing is not one.
    pub fn has_zero(&self) -> bool {
        self.rules().contains(&Some(0))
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
/// Reading, restoring, the backup of a tree, prune and check. A snapshot is named by its id, an
/// unambiguous prefix of it, or `latest`.
pub trait Engine {
    /// The snapshots, oldest first.
    fn snapshots(&self) -> Result<Vec<Snapshot>, EngineError>;

    /// The direct children of `dir` in `snapshot`. `dir` is absolute within
    /// the snapshot; "/" is its root.
    fn list(&self, snapshot: &str, dir: &str) -> Result<Vec<Node>, EngineError>;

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

    /// Store a snapshot of the directory `tree` (absolute, on this machine) and tag it with `tags`. A later
    /// backup of the same tree reads the latest snapshot of the same host and path as its parent, so only
    /// what changed is stored again. The tree is read and never changed. A file that cannot be read is left
    /// out of the snapshot and counted in `unreadable`; the snapshot is stored all the same.
    ///
    /// The engine's index is that of its opening: it does not hold what a backup stored, so a snapshot made
    /// through an engine is read, and another backup is made, only after the repository is opened again. An
    /// engine that has made a backup refuses another (`failed`).
    fn backup(&self, tree: &Path, tags: &[String]) -> Result<BackupSummary, EngineError> {
        self.backup_as(tree, tree, tags)
    }

    /// As [`Engine::backup`], for a `tree` that is read from another place than the one it is recorded under: the
    /// snapshot holds `recorded_as` as its path, and its parent is the latest snapshot of that path. A snapshot of a
    /// Mac's volume is read from a mount and recorded under the files' own paths. `recorded_as` is absolute and has
    /// no `..`.
    fn backup_as(&self, tree: &Path, recorded_as: &Path, tags: &[String]) -> Result<BackupSummary, EngineError>;

    /// Forget the snapshots the policy does not keep, then prune what no snapshot uses. Refuses an empty policy and a
    /// rule set to 0 (`failed`, nothing changed). With `dry_run` it only says what it would do. Only this program
    /// prunes a repository it writes to: a restic client's prune beside it is the writer's to avoid (SPEC.md).
    fn prune(&self, retention: &Retention, dry_run: bool) -> Result<PruneSummary, EngineError>;

    /// Check the repository's structure, and with `read_subset = Some((n, m))` read back the n-th of m parts of its
    /// data and check it against its hashes (1 <= n <= m); the parts of one m together are the whole repository.
    /// A repository that is not sound is `Ok` with errors in the summary, not an `Err`.
    fn check(&self, read_subset: Option<(u32, u32)>) -> Result<CheckSummary, EngineError>;
}
