//! The instance a dump source belongs to: whether it is fresh, and how a fresh one gets its data.
//!
//! The rules (SPEC, "On a host: the contract with fundament"): an instance is fresh when its guard file is not there.
//! A fresh one with a snapshot of its source gets the latest restored into `staging` (removed first, made 0700), then
//! `stop` runs, then `load` with `staging` as its last argument, then the guard is made and `staging` removed. One
//! with nothing to restore bootstraps: the guard is made. The guard is made only at the end of one of these two, so
//! that anything that fails leaves the instance fresh and the next try starts over.
//!
//! What decides that there is nothing to restore is the caller's: a repository that could not be looked at is never
//! an empty one.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use p_ermit::spawn::StdioOnly as _;

use crate::dump::{make_private, remove_whatever_is_at};
use crate::engine::{BrowseError, Engine, EngineError, NodeKind, RestoreSummary, Snapshot};
use crate::outcome::Outcome;

/// What a restore into an instance needs. All paths are absolute.
#[derive(Debug, Clone, Copy)]
pub struct Restore<'a> {
    pub staging: &'a Path,
    /// Run before the load, where it is declared.
    pub stop: Option<&'a [String]>,
    /// Gets `staging` as its last argument.
    pub load: &'a [String],
    pub guard: &'a Path,
}

/// Why an instance is as fresh as it was. No text carries a path or an argument.
#[derive(Debug, thiserror::Error)]
pub enum InstanceError {
    #[error("cannot look at the guard file: {0}")]
    Look(io::Error),
    #[error("what is at the guard file's path is not a regular file")]
    NotAFile,
    #[error("cannot make the guard file: {0}")]
    Guard(io::Error),
    #[error("cannot clear and make the staging directory: {0}")]
    Staging(io::Error),
    #[error("the snapshot is not one dump: it does not hold exactly one file or directory under its path")]
    NotADump,
    #[error("the dump could not be restored: {}", .0.detail)]
    Restore(EngineError),
    #[error("cannot start the {0} command: {1}")]
    Start(&'static str, io::Error),
    #[error("the {0} command failed ({1})")]
    Step(&'static str, ExitStatus),
}

impl InstanceError {
    pub fn outcome(&self) -> Outcome {
        match self {
            InstanceError::Restore(error) => error.outcome,
            _ => Outcome::Failed,
        }
    }
}

/// Whether the instance is fresh: nothing is at `guard`. A guard that cannot be looked at, or is no regular file, is
/// neither fresh nor not.
pub fn is_fresh(guard: &Path) -> Result<bool, InstanceError> {
    match fs::metadata(guard) {
        Ok(meta) if meta.is_file() => Ok(false),
        Ok(_) => Err(InstanceError::NotAFile),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(InstanceError::Look(e)),
    }
}

/// The latest snapshot of the dump source `name`, by its tag; `snapshots` is oldest first, as an engine lists them.
pub fn latest_of<'a>(snapshots: &'a [Snapshot], name: &str) -> Option<&'a Snapshot> {
    snapshots.iter().rev().find(|snapshot| snapshot.tags.iter().any(|tag| tag == name))
}

/// Make the guard file: this instance holds its data, or has none to get. 0600, since `run` locks it and whoever can
/// open a file can lock it.
pub fn make_guard(guard: &Path) -> Result<(), InstanceError> {
    prepare_guard(guard)?;
    let file = OpenOptions::new().append(true).create(true).mode(0o600).open(guard);
    file.map(drop).map_err(InstanceError::Guard)
}

/// The guard's directory, made where it is not there.
fn prepare_guard(guard: &Path) -> Result<(), InstanceError> {
    match guard.parent() {
        Some(parent) => make_private(parent).map_err(InstanceError::Guard),
        None => Ok(()),
    }
}

/// Restore `snapshot` of a dump into a fresh instance and make its guard. The engine is taken and closed once the dump
/// is on the disk: a load may take long, and the repository is not needed for it. A dump that is a directory is
/// restored as the contents of `staging`; one that is a file, as a file of its own name in `staging`.
///
/// Where this fails after the staging directory was made, it stays with what it holds, for a person to look at, until
/// the next try removes it. A `staging` that cannot be removed after a load is a note, not a failure: the instance
/// has its data.
pub fn restore(
    engine: Box<dyn Engine + '_>,
    snapshot: &Snapshot,
    how: &Restore<'_>,
) -> Result<Option<String>, InstanceError> {
    // Before anything is stopped or loaded: a guard that cannot be made would leave a loaded instance fresh.
    prepare_guard(how.guard)?;
    fresh_directory(how.staging).map_err(InstanceError::Staging)?;
    restore_dump(&*engine, snapshot, how.staging)?;
    drop(engine);
    if let Some(stop) = how.stop {
        step("stop", stop, None, io::stderr().into())?;
    }
    step("load", how.load, Some(how.staging), io::stderr().into())?;
    make_guard(how.guard)?;
    let left = remove_whatever_is_at(how.staging).err();
    Ok(left.map(|e| format!("the instance is loaded and the staging directory could not be removed: {e}")))
}

/// Remove what is at `dir` (a link, never what it points to) and make it anew, 0700.
pub(crate) fn fresh_directory(dir: &Path) -> io::Result<()> {
    remove_whatever_is_at(dir)?;
    if let Some(parent) = dir.parent() {
        make_private(parent)?;
    }
    DirBuilder::new().mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Restore the dump of `snapshot` into the empty directory `into`: a directory as its contents, a file as a file of its
/// own name in it. Returns where the dump then is. The dump is what the snapshot holds under its one path, which is the
/// path as the engine recorded it (symlinks resolved), not necessarily as the configuration has it now.
pub(crate) fn restore_dump(
    engine: &dyn Engine,
    snapshot: &Snapshot,
    into: &Path,
) -> Result<(PathBuf, RestoreSummary), InstanceError> {
    let [recorded] = snapshot.paths.as_slice() else { return Err(InstanceError::NotADump) };
    let recorded_path = PathBuf::from(recorded);
    let (Some(parent), Some(name)) = (recorded_path.parent(), recorded_path.file_name()) else {
        return Err(InstanceError::NotADump);
    };
    let nodes = engine.directory(&snapshot.id, parent.as_os_str().as_encoded_bytes()).map_err(|e| match e {
        BrowseError::NotFound => InstanceError::NotADump,
        BrowseError::Failed(error) => InstanceError::Restore(error),
    })?;
    let destination = match nodes.iter().find(|node| node.name == name.as_encoded_bytes()).map(|node| node.kind) {
        Some(NodeKind::Dir) => into.to_owned(),
        Some(NodeKind::File) => into.join(name),
        _ => return Err(InstanceError::NotADump),
    };
    let summary = engine.restore(&snapshot.id, recorded, &destination).map_err(InstanceError::Restore)?;
    Ok((destination, summary))
}

/// Run a declared command: an argument list, never a shell line, in this process's environment and umask. `stdout` is
/// never this process's: preserve's standard output is its report.
pub(crate) fn step(
    what: &'static str,
    command: &[String],
    last: Option<&Path>,
    stdout: Stdio,
) -> Result<(), InstanceError> {
    let [program, arguments @ ..] = command else {
        return Err(InstanceError::Start(what, io::Error::new(ErrorKind::InvalidInput, "no command")));
    };
    let mut child = Command::new(program);
    child.args(arguments).args(last).stdin(Stdio::null()).stdout(stdout);
    let status = child.stdio_only().status().map_err(|e| InstanceError::Start(what, e))?;
    if status.success() { Ok(()) } else { Err(InstanceError::Step(what, status)) }
}

#[cfg(test)]
mod tests {
    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    #[test]
    fn an_instance_is_fresh_only_where_nothing_is_at_its_guard_and_the_guard_is_its_owners_alone() {
        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("restore/chat.initialized");
        assert!(is_fresh(&guard).unwrap());
        crate::umask::with(0o022, || make_guard(&guard)).unwrap();
        assert!(!is_fresh(&guard).unwrap());
        assert_eq!(fs::metadata(&guard).unwrap().permissions().mode() & 0o777, 0o600);
        // a directory there is not a guard, and not a fresh instance to restore over either
        fs::remove_file(&guard).unwrap();
        fs::create_dir(&guard).unwrap();
        assert!(matches!(is_fresh(&guard), Err(InstanceError::NotAFile)));
        // below a file nothing can be looked at
        let below = dir.path().join("file/guard");
        fs::write(dir.path().join("file"), "").unwrap();
        assert!(matches!(is_fresh(&below), Err(InstanceError::Look(_))));
    }

    #[test]
    fn the_latest_snapshot_of_a_source_is_found_by_its_tag_among_the_others() {
        let snapshot = |id: &str, tag: &str| Snapshot {
            id: id.to_owned(),
            time: std::time::SystemTime::UNIX_EPOCH,
            host: "h".to_owned(),
            paths: vec!["/d".to_owned()],
            tags: vec![tag.to_owned()],
            unreadable: None,
            files: None,
            bytes: None,
        };
        let all = [snapshot("old", "chat"), snapshot("new", "chat"), snapshot("newest", "booking")];
        assert_eq!(latest_of(&all, "chat").map(|s| s.id.as_str()), Some("new"));
        assert_eq!(latest_of(&all, "cha"), None);
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("report");
        let leak = Leak::new();
        let command = ["/bin/sh".to_owned(), "-c".to_owned(), leak.script(&report)];
        step("restore", &command, None, Stdio::null()).unwrap();
        assert_free(&report, "a declared command");
    }
}
