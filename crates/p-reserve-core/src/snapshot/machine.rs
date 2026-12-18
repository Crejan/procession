//! What a run asks of the machine it runs on, in one place: whether Full Disk Access is held, the helper, the volume and
//! the directory of this user's mounts. [`Machine::system`] is the real one; a test builds its own.

use std::path::PathBuf;

use super::fda::Access;
use super::protocol::DATA_VOLUME;
#[cfg(not(target_os = "macos"))]
use super::source::HelperError;
use super::source::{Lazy, SnapshotHelper};

/// The machine.
pub struct Machine {
    /// Full Disk Access as it was found before the run; `None` where there is no such thing to check (not a Mac).
    pub access: Option<Access>,
    /// The snapshot helper, connected only when a source needs a snapshot.
    pub helper: Box<dyn SnapshotHelper>,
    /// The volume snapshots are taken of.
    pub volume: PathBuf,
    /// Where the helper mounts for this user: nothing else is read as a mount.
    pub mounts: PathBuf,
    /// ZFS and its mounts, for a source that is a dataset (`[source.zfs]`, Linux only).
    pub zfs: Box<dyn crate::zfs::Zfs>,
}

/// The helper of a system that has none.
#[cfg(not(target_os = "macos"))]
struct Absent;

#[cfg(not(target_os = "macos"))]
impl SnapshotHelper for Absent {
    fn take(&self) -> Result<super::protocol::Hold, HelperError> {
        Err(HelperError::Unreachable("there is no snapshot helper on this system".to_owned()))
    }

    fn release(&self, _hold: &super::protocol::Hold) -> Result<(), HelperError> {
        Ok(())
    }
}

impl Machine {
    /// The machine this process runs on. On a Mac: the check of Full Disk Access, made now, and the helper over XPC. On
    /// another system: no check, no helper, which no source asks for unless its configuration says `required`.
    #[must_use]
    pub fn system() -> Machine {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: `geteuid` has no arguments and cannot fail.
            let user = unsafe { libc::geteuid() };
            Machine {
                access: Some(super::fda::check(&super::fda::system_probe())),
                helper: Box::new(Lazy::new(|| {
                    super::client::Helper::connect().map(|helper| Box::new(helper) as Box<dyn SnapshotHelper>)
                })),
                volume: DATA_VOLUME.into(),
                mounts: PathBuf::from(super::protocol::RUN_DIR).join(user.to_string()),
                zfs: Box::new(crate::zfs::System::default()),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Machine {
                access: None,
                helper: Box::new(Lazy::new(|| Ok(Box::new(Absent) as Box<dyn SnapshotHelper>))),
                volume: DATA_VOLUME.into(),
                mounts: PathBuf::from(super::protocol::RUN_DIR),
                zfs: Box::new(crate::zfs::System::default()),
            }
        }
    }
}
