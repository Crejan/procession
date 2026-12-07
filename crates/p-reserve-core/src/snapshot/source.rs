//! Where a source is read from: its own place, or a mount of a snapshot (`adr/mac-snapshots-through-a-root-helper.md`,
//! point 15). A source on the Data volume is read from a hold's mount and recorded under its own path on the volume,
//! never under the mount's; a source elsewhere is read live. Where the helper cannot be reached or refuses, a source
//! is read live only where its configuration allows it, and otherwise the run fails with the helper's code as the cause.

use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use super::protocol::{Code, Hold};
use crate::ledger::Cause;

/// Why there is no hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperError {
    /// The helper is not there or did not answer: the words are for a log line.
    Unreachable(String),
    /// The helper answered with a code.
    Refused(Code),
}

impl HelperError {
    /// The ledger's cause for a run that fails of this.
    #[must_use]
    pub fn cause(&self) -> Cause {
        match self {
            HelperError::Unreachable(_) => Cause::HelperUnreachable,
            HelperError::Refused(Code::HelperNeedsFullDiskAccess) => Cause::HelperNeedsFullDiskAccess,
            HelperError::Refused(_) => Cause::HelperRefused,
        }
    }
}

impl std::fmt::Display for HelperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HelperError::Unreachable(why) => write!(f, "the snapshot helper is not reachable: {why}"),
            HelperError::Refused(code) => write!(f, "the snapshot helper refused: {}", code.name()),
        }
    }
}

/// The helper, as preserve uses it: on a Mac over XPC (`client`), in a test a model.
pub trait SnapshotHelper {
    /// Takes a snapshot of the Data volume and mounts it for this user.
    ///
    /// # Errors
    ///
    /// Why there is no hold.
    fn take(&self) -> Result<Hold, HelperError>;
    /// Releases a hold.
    ///
    /// # Errors
    ///
    /// Why it could not be: the snapshot stays until the connection ends, which releases it.
    fn release(&self, hold: &Hold) -> Result<(), HelperError>;
}

/// What a source's configuration allows (`snapshot` of a `[[source]]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// A snapshot or no run: the default on a Mac.
    #[default]
    Required,
    /// A snapshot where there is one, otherwise the live tree.
    Preferred,
    /// The live tree always: the default where there is no helper.
    Never,
}

impl Mode {
    /// What a source that sets nothing gets: a snapshot on a Mac, where the helper is, and the live tree elsewhere.
    #[must_use]
    pub fn here() -> Mode {
        if cfg!(target_os = "macos") { Mode::Required } else { Mode::Never }
    }
}

/// A helper that is connected when the first snapshot is asked for, and never if none is: a run whose sources are all
/// off the volume, or all `never`, starts no helper.
pub struct Lazy {
    connect: Box<dyn Fn() -> Result<Box<dyn SnapshotHelper>, HelperError>>,
    connected: std::cell::OnceCell<Result<Box<dyn SnapshotHelper>, HelperError>>,
}

impl Lazy {
    #[must_use]
    pub fn new(connect: impl Fn() -> Result<Box<dyn SnapshotHelper>, HelperError> + 'static) -> Lazy {
        Lazy { connect: Box::new(connect), connected: std::cell::OnceCell::new() }
    }

    fn helper(&self) -> Result<&dyn SnapshotHelper, HelperError> {
        self.connected.get_or_init(|| (self.connect)()).as_ref().map(|helper| &**helper).map_err(Clone::clone)
    }
}

impl SnapshotHelper for Lazy {
    fn take(&self) -> Result<Hold, HelperError> {
        self.helper()?.take()
    }

    fn release(&self, hold: &Hold) -> Result<(), HelperError> {
        self.helper()?.release(hold)
    }
}

/// Where one source is read from, and what is to be released when it is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The tree to read.
    pub tree: PathBuf,
    /// The hold the tree is in, if it is a snapshot's.
    pub hold: Option<Hold>,
}

impl Reading {
    /// The tree is a snapshot's.
    #[must_use]
    pub fn from_snapshot(&self) -> bool {
        self.hold.is_some()
    }
}

/// Whether `source` is on the file system `volume` is the root of, by the device they have. A firmlinked path of a
/// Mac (`/Users`, `/Applications`) reports the Data volume's device, so it is on it.
#[must_use]
pub fn on_volume(source: &Path, volume: &Path) -> bool {
    match (std::fs::metadata(source), std::fs::metadata(volume)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

/// The path of `source` inside a mount of the volume: the mount, then the source's path relative to the volume's
/// root. A path that already goes through the volume's own name (`/System/Volumes/Data/Users`) is relative to it.
/// `None` for a path with `..` in it or that is not absolute.
#[must_use]
pub fn inside_mount(mount: &Path, volume: &Path, source: &Path) -> Option<PathBuf> {
    if !source.is_absolute() || source.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return None;
    }
    let relative = source.strip_prefix(volume).or_else(|_| source.strip_prefix("/")).ok()?;
    Some(mount.join(relative))
}

/// What a source's reading is: a hold's mount where the source is on the volume and the mode asks for one, and the
/// live tree otherwise. The hold is released by the caller when the source has been backed up.
///
/// # Errors
///
/// The ledger's cause for a source that must not be read live and has no snapshot: the helper's.
pub fn plan(
    source: &Path,
    mode: Mode,
    volume: &Path,
    mounts: &Path,
    helper: &dyn SnapshotHelper,
) -> Result<(Reading, Option<HelperError>), HelperError> {
    let live = || Reading { tree: source.to_path_buf(), hold: None };
    if mode == Mode::Never || !on_volume(source, volume) {
        return Ok((live(), None));
    }
    let held = helper.take().and_then(|hold| {
        let inside = Path::new(&hold.path)
            .starts_with(mounts)
            .then(|| inside_mount(Path::new(&hold.path), volume, source))
            .flatten();
        match inside {
            Some(tree) => Ok(Reading { tree, hold: Some(hold) }),
            None => {
                // A mount the helper named outside its directory is not trusted, and is let go.
                let _ = helper.release(&hold);
                Err(HelperError::Unreachable("the helper named a mount outside its own directory".to_owned()))
            }
        }
    });
    match held {
        Ok(reading) => Ok((reading, None)),
        Err(why) if mode == Mode::Preferred => Ok((live(), Some(why))),
        Err(why) => Err(why),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A helper that mounts "snapshots" as a copy of a directory it was given, or refuses with an error.
    struct Model {
        mount: PathBuf,
        error: Option<HelperError>,
        calls: RefCell<Vec<String>>,
    }

    impl SnapshotHelper for Model {
        fn take(&self) -> Result<Hold, HelperError> {
            self.calls.borrow_mut().push("take".to_owned());
            self.error
                .clone()
                .map_or_else(|| Ok(Hold { number: 1, path: self.mount.to_string_lossy().into_owned() }), Err)
        }

        fn release(&self, hold: &Hold) -> Result<(), HelperError> {
            self.calls.borrow_mut().push(format!("release {}", hold.number));
            Ok(())
        }
    }

    fn model(mount: &Path, error: Option<HelperError>) -> Model {
        Model { mount: mount.to_path_buf(), error, calls: RefCell::default() }
    }

    #[test]
    fn a_source_on_the_volume_is_read_from_the_mount_under_its_own_path_on_the_volume() {
        let dir = tempfile::tempdir().expect("dir");
        let (volume, mounts) = (dir.path().join("volume"), dir.path().join("run"));
        let mount = mounts.join("501").join("1");
        std::fs::create_dir_all(volume.join("Users/a")).expect("volume");
        let helper = model(&mount, None);
        let (reading, note) = plan(&volume.join("Users/a"), Mode::Required, &volume, &mounts, &helper).expect("plan");
        // The volume's own name in the source is the volume's root, as the firmlink makes it.
        assert_eq!((reading.tree.clone(), note), (mount.join("Users/a"), None));
        assert!(reading.from_snapshot());
        assert_eq!(
            inside_mount(&mount, Path::new("/System/Volumes/Data"), Path::new("/Users/a")),
            Some(mount.join("Users/a"))
        );
        assert_eq!(
            inside_mount(&mount, Path::new("/System/Volumes/Data"), Path::new("/System/Volumes/Data/Users/a")),
            Some(mount.join("Users/a"))
        );
        assert_eq!(inside_mount(&mount, &volume, Path::new("/Users/../etc")), None);
    }

    #[test]
    fn a_source_off_the_volume_or_set_to_never_is_read_live_and_the_helper_is_not_asked() {
        let dir = tempfile::tempdir().expect("dir");
        let helper = model(&dir.path().join("run/501/1"), None);
        // `/proc` is another file system than the temporary directory on a Linux guest; on a Mac this test is about
        // `never` alone.
        let (reading, _) = plan(dir.path(), Mode::Never, dir.path(), dir.path(), &helper).expect("plan");
        assert_eq!((reading.tree, reading.hold), (dir.path().to_path_buf(), None));
        let nowhere = dir.path().join("not-there");
        let (reading, _) = plan(&nowhere, Mode::Required, dir.path(), dir.path(), &helper).expect("plan");
        assert!(!reading.from_snapshot());
        assert!(helper.calls.borrow().is_empty());
    }

    #[test]
    fn where_the_helper_fails_a_required_source_fails_with_its_code_and_a_preferred_one_is_read_live_and_says_so() {
        let dir = tempfile::tempdir().expect("dir");
        let mounts = dir.path().join("run");
        for (error, cause) in [
            (HelperError::Unreachable("down".to_owned()), Cause::HelperUnreachable),
            (HelperError::Refused(Code::Busy), Cause::HelperRefused),
            (HelperError::Refused(Code::HelperNeedsFullDiskAccess), Cause::HelperNeedsFullDiskAccess),
        ] {
            let helper = model(&mounts.join("1"), Some(error.clone()));
            let refused = plan(dir.path(), Mode::Required, dir.path(), &mounts, &helper).expect_err("fails");
            assert_eq!(refused.cause(), cause);
            let (reading, note) = plan(dir.path(), Mode::Preferred, dir.path(), &mounts, &helper).expect("live");
            assert_eq!((reading.from_snapshot(), note), (false, Some(error)));
        }
    }

    #[test]
    fn a_mount_the_helper_names_outside_its_own_directory_is_not_read_and_is_released() {
        let dir = tempfile::tempdir().expect("dir");
        let helper = model(Path::new("/etc"), None);
        let refused =
            plan(dir.path(), Mode::Required, dir.path(), &dir.path().join("run"), &helper).expect_err("outside");
        assert_eq!(refused.cause(), Cause::HelperUnreachable);
        assert_eq!(*helper.calls.borrow(), ["take", "release 1"]);
    }
}
