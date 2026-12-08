//! Where a test makes the directory of its sockets: one the daemon's own check accepts, whatever the system and the
//! umask that made the directories above it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use p_ermit::peer::own_uid;
use p_layer::server::check_socket_dir;

/// A new directory with a path short enough for a Unix socket, mode 0700 whatever the umask; removed when dropped.
/// It is made under the first of /tmp/claude (the one place where some sandboxes allow a socket), /tmp and the system's
/// temporary directory under which it passes [`check_socket_dir`]. The first of them can be there with a mode the
/// daemon refuses (made under umask 002 it is group-writable), and is then passed over.
///
/// # Panics
/// None of them takes such a directory. The message names each, its mode and why it was passed over.
pub fn make(prefix: &str) -> tempfile::TempDir {
    let mut passed_over = Vec::new();
    for base in [PathBuf::from("/tmp/claude"), PathBuf::from("/tmp"), std::env::temp_dir()] {
        let mode = match fs::metadata(&base) {
            Ok(meta) => format!("mode {:04o}", meta.permissions().mode() & 0o7777),
            Err(e) => format!("no mode: {e}"),
        };
        let why = match tempfile::Builder::new().prefix(prefix).tempdir_in(&base) {
            Err(e) => e.to_string(),
            Ok(dir) if dir.path().as_os_str().len() > 80 => "its path is too long for a socket below it".to_owned(),
            Ok(dir) => {
                fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
                match check_socket_dir(dir.path(), own_uid()) {
                    Ok(()) => return dir,
                    Err(e) => e.to_string(),
                }
            }
        };
        passed_over.push(format!("{} ({mode}): {why}", base.display()));
    }
    panic!("no directory for a test's sockets that the daemon accepts: {}", passed_over.join("; "));
}
