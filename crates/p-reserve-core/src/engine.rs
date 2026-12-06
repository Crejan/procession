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

/// An opened repository.
///
/// Reading, restoring and the backup of a tree; forget, prune and check join
/// them as the engine behind them is built. A snapshot is named by its id, an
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
    fn backup(&self, tree: &Path, tags: &[String]) -> Result<BackupSummary, EngineError>;
}
