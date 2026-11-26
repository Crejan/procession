//! A bound Unix socket given to a group: mode 0600, the group, mode 0660, and a last look at the file. The bind, what
//! is removed before it and what is cleaned up after a refusal stay with the caller.

use std::fmt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::Path;

/// A step of [`give_to_group`] that is done, for a caller that watches the modes between steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The socket is 0600.
    Private,
    /// The socket has the group and is 0660; the last look follows.
    Group,
}

/// What the last look saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub socket: bool,
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
}

/// The step of [`give_to_group`] that failed.
#[derive(Debug)]
pub enum GiveError {
    /// Mode 0600 could not be set.
    Private(std::io::Error),
    /// The group could not be set.
    Group(std::io::Error),
    /// Mode 0660 could not be set.
    Mode(std::io::Error),
    /// The file could not be looked at again.
    Look(std::io::Error),
    /// The last look saw something else than a socket of this process's uid, of the group, mode 0660.
    Differs(Seen),
}

impl fmt::Display for GiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Private(e) => write!(f, "cannot make it 0600: {e}"),
            Self::Group(e) => write!(f, "cannot set the group: {e}"),
            Self::Mode(e) => write!(f, "cannot set the mode: {e}"),
            Self::Look(e) => write!(f, "cannot look at it again: {e}"),
            Self::Differs(s) => {
                write!(f, "on the last look socket {}, uid {}, group {}, mode {:04o}", s.socket, s.uid, s.gid, s.mode)
            }
        }
    }
}

impl std::error::Error for GiveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Private(e) | Self::Group(e) | Self::Mode(e) | Self::Look(e) => Some(e),
            Self::Differs(_) => None,
        }
    }
}

/// Gives the socket at `path` to group `gid`: mode 0600, group `gid`, mode 0660, then a last look at the file itself
/// (not through a link), which must be a socket of this process's uid, of group `gid`, mode 0660. `watch` is called
/// after each step. The process must be in group `gid` or privileged.
///
/// # Errors
/// The step that failed, or what the last look saw when it differs.
pub fn give_to_group(path: &Path, gid: u32, watch: &mut dyn FnMut(Step)) -> Result<(), GiveError> {
    let mode = |m| std::fs::set_permissions(path, std::fs::Permissions::from_mode(m));
    mode(0o600).map_err(GiveError::Private)?;
    watch(Step::Private);
    std::os::unix::fs::chown(path, None, Some(gid)).map_err(GiveError::Group)?;
    mode(0o660).map_err(GiveError::Mode)?;
    watch(Step::Group);
    let m = std::fs::symlink_metadata(path).map_err(GiveError::Look)?;
    let seen = Seen { socket: m.file_type().is_socket(), uid: m.uid(), gid: m.gid(), mode: m.mode() & 0o7777 };
    if seen == (Seen { socket: true, uid: crate::peer::own_uid(), gid, mode: 0o660 }) {
        return Ok(());
    }
    Err(GiveError::Differs(seen))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory with a path short enough for a Unix socket: the first of these that takes one.
    fn socket_dir() -> tempfile::TempDir {
        ["/tmp/claude", "/tmp"]
            .into_iter()
            .map(std::path::PathBuf::from)
            .chain([std::env::temp_dir()])
            .find_map(|d| tempfile::Builder::new().prefix("pe").tempdir_in(d).ok())
            .unwrap()
    }

    #[test]
    fn the_socket_ends_with_the_group_and_mode_asked_for_and_anything_else_is_refused() {
        let dir = socket_dir();
        let sock = dir.path().join("s");
        let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let own_gid = crate::peer::own_gid();
        let mut steps = Vec::new();
        give_to_group(&sock, own_gid, &mut |s| steps.push((s, std::fs::metadata(&sock).unwrap().mode() & 0o7777)))
            .unwrap();
        assert_eq!(steps, [(Step::Private, 0o600), (Step::Group, 0o660)]);
        let m = std::fs::symlink_metadata(&sock).unwrap();
        assert_eq!((m.file_type().is_socket(), m.gid(), m.mode() & 0o7777), (true, own_gid, 0o660));

        // A file that is not a socket is refused on the last look.
        let file = dir.path().join("f");
        std::fs::write(&file, "").unwrap();
        assert!(matches!(
            give_to_group(&file, own_gid, &mut |_| {}),
            Err(GiveError::Differs(Seen { socket: false, .. }))
        ));
    }
}
