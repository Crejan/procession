//! A JSON file pledge keeps in a directory of its own in the state directory (`vpn/`, `backup/`): exactly 0600 in a
//! directory that is the person's alone, written atomically and synced. A file that is not as pledge wrote it is not
//! used.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::paths::{check_private, ensure_private_dir};
use crate::vpn_key::{put, read as bytes_of};

/// Each of these files is far below this.
const MAX_BYTES: usize = 16 * 1024;

/// The file `name` of the directory `dir` under `state`; `None` if the directory or the file is not there.
///
/// # Errors
///
/// [`Error`] if the directory is not the person's alone, or the file is not one pledge writes.
pub(crate) fn read<T: for<'de> Deserialize<'de>>(state: &Path, dir: &str, name: &str) -> Result<Option<T>> {
    let dir = state.join(dir);
    let there = |path: &Path| match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::io(format!("examining {}", path.display()))(e)),
    };
    if !there(&dir)? {
        return Ok(None);
    }
    check_private(&dir, true)?;
    let path = dir.join(name);
    if !there(&path)? {
        return Ok(None);
    }
    let bytes = bytes_of(&path, MAX_BYTES)?;
    p_ermit::json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| Error::Corrupt { path, problem: format!("is not what pledge writes: {e}") })
}

/// Writes the file, making the directory where it is not there.
///
/// # Errors
///
/// [`Error`] if the directory is not the person's alone or the file cannot be written.
pub(crate) fn write<T: Serialize>(state: &Path, dir: &str, name: &str, content: &T) -> Result<()> {
    let dir = state.join(dir);
    ensure_private_dir(&dir)?;
    let path = dir.join(name);
    let mut bytes = serde_json::to_vec_pretty(content).map_err(|e| Error::Refused(e.to_string()))?;
    bytes.push(b'\n');
    let temp = path.with_extension("json.new");
    put(&temp, &path, &bytes).inspect_err(|_| drop(fs::remove_file(&temp)))?;
    fs::File::open(&dir).and_then(|dir| dir.sync_all()).map_err(Error::io(format!("writing {}", path.display())))
}
