//! The restore test. Of a tree: one file of the latest snapshot of the source, read back out of the repository and
//! compared by SHA-256 with the file it was taken from ([`verify_source`]). Of a dump source, which has nothing live to
//! compare with: the latest dump restored and the source's own command run on it ([`verify_dump`]).
//!
//! A tree is read live, so the file a snapshot holds may have changed since. A file whose size or modification time
//! no longer match the snapshot's is not compared (a difference there would prove nothing): the next candidate is
//! tried, and if none can be compared the answer is [`Verdict::Skipped`], which is never a pass. A file that matches
//! in size and time, and not in content, is [`Verdict::Failed`]. The content is read out of the snapshot into a
//! hash, never onto a disk, so the test leaves nothing behind and needs no scratch space.

use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::dump::remove_whatever_is_at;
use crate::engine::{Engine, EngineError, Node, NodeKind};
use crate::instance::{fresh_directory, latest_of, restore_dump, step};
use crate::leave_out;
use crate::ledger::Cause;
use crate::maintenance::MaintenanceCause;
use crate::outcome::Outcome;

/// A file larger than this is not a sample: the proof is one file that reads quickly, not a large one.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
/// The most directory entries looked at to find candidates, so that a huge tree does not make the test long.
pub const MAX_SCAN_ENTRIES: usize = 20_000;
/// The most candidates kept, and the most of them compared before the test gives up.
const MAX_CANDIDATES: usize = 1_000;
const MAX_TRIES: usize = 20;

/// How a restore test ended for one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// A file of the snapshot came back as it is in the source, or a dump came back and its command ended well on it.
    Verified {
        snapshot: String,
        /// The file, relative to the source's directory; for a dump, the path it is stored under.
        path: String,
        bytes: u64,
    },
    /// Nothing could be compared. Not a pass: nothing was proved.
    Skipped(MaintenanceCause, &'static str),
    /// The test found a fault or could not read the snapshot back. The words may name a file of the snapshot; the
    /// cause names none.
    Failed(MaintenanceCause, String),
}

/// `Write` into a hash, counting.
struct Hashing {
    hash: Sha256,
    bytes: u64,
}

impl Write for Hashing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.hash.update(buf);
        self.bytes += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The SHA-256 of a regular file, and whether it was the same size and time before and after it was read.
fn hash_file(path: &Path, before: &std::fs::Metadata) -> std::io::Result<Option<[u8; 32]>> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let after = file.metadata()?;
    Ok((after.len() == before.len() && after.modified()? == before.modified()?).then(|| hash.finalize().into()))
}

/// A file of the snapshot that could be a sample: its path from the source's directory, and what the snapshot says
/// about it.
struct Candidate {
    relative: Vec<u8>,
    node: Node,
}

/// Walk the snapshot under `base` in sorted order and collect regular files of a sample's size, within the budget.
fn candidates(engine: &dyn Engine, snapshot: &str, base: &str) -> Result<Vec<Candidate>, EngineError> {
    let mut found = Vec::new();
    let mut scanned = 0;
    let mut pending = vec![(base.to_owned(), Vec::<u8>::new())];
    while let Some((dir, relative)) = pending.pop() {
        let mut children = engine.list(snapshot, &dir)?;
        children.sort_by(|a, b| a.name.cmp(&b.name));
        // the stack pops the last first: push in reverse so that the walk is in name order
        for node in children.into_iter().rev() {
            scanned += 1;
            if scanned > MAX_SCAN_ENTRIES {
                return Ok(found);
            }
            // a name that is not UTF-8 cannot be asked of the engine by path: left out
            let Ok(name) = std::str::from_utf8(&node.name) else { continue };
            if name.is_empty() || name.contains('/') {
                continue;
            }
            let mut path = relative.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(&node.name);
            match node.kind {
                NodeKind::Dir => pending.push((format!("{}/{}", dir.trim_end_matches('/'), name), path)),
                NodeKind::File
                    if node.size > 0
                        && node.size <= MAX_FILE_BYTES
                        && node.mtime.is_some()
                        && found.len() < MAX_CANDIDATES =>
                {
                    found.push(Candidate { relative: path, node });
                }
                _ => {}
            }
        }
    }
    Ok(found)
}

/// Test the restore of the latest snapshot that holds `source_dir` and is tagged `source_name`.
///
/// `seed` picks where among the candidates the test starts, so that repeated tests, given a seed that changes (the
/// day, say), sample different files. The tree is read and never changed.
///
/// # Errors
/// Only if the snapshots cannot be listed. A snapshot that cannot be read back is `Failed`, not an error.
pub fn verify_source(
    engine: &dyn Engine,
    source_name: &str,
    source_dir: &Path,
    seed: u64,
) -> Result<Verdict, EngineError> {
    let Some(dir_text) = source_dir.to_str() else {
        let cause = MaintenanceCause::failure(Outcome::NotRun, None);
        return Ok(Verdict::Failed(cause, "the source's path is not UTF-8".to_owned()));
    };
    let snapshots = engine.snapshots()?;
    let Some(latest) = snapshots
        .iter()
        .rev()
        .find(|s| s.tags.iter().any(|t| t == source_name) && s.paths.iter().any(|p| p == dir_text))
    else {
        return Ok(Verdict::Failed(
            MaintenanceCause::NO_SNAPSHOT,
            "the target holds no snapshot of the source".to_owned(),
        ));
    };
    let candidates = match candidates(engine, &latest.id, dir_text) {
        Ok(candidates) => candidates,
        Err(e) => {
            let words = format!("the snapshot cannot be read: {}", e.detail);
            return Ok(Verdict::Failed(MaintenanceCause::UNREADABLE, words));
        }
    };
    if candidates.is_empty() {
        let words = "the snapshot holds no regular file of a size to compare";
        return Ok(Verdict::Skipped(MaintenanceCause::NOTHING_TO_COMPARE, words));
    }
    let start = (seed % candidates.len() as u64) as usize;
    for step in 0..candidates.len().min(MAX_TRIES) {
        let candidate = &candidates[(start + step) % candidates.len()];
        let relative = PathBuf::from(std::ffi::OsStr::from_bytes(&candidate.relative));
        let live = source_dir.join(&relative);
        let Ok(before) = std::fs::symlink_metadata(&live) else { continue };
        let unchanged = before.is_file()
            && before.len() == candidate.node.size
            && before.modified().ok().zip(candidate.node.mtime).is_some_and(|(a, b): (SystemTime, SystemTime)| a == b);
        if !unchanged {
            continue;
        }
        // a file that cannot be read, or that changed while it was read, is no sample
        let Ok(Some(source_hash)) = hash_file(&live, &before) else { continue };
        let Some(snapshot_path) = relative.to_str().map(|r| format!("{}/{r}", dir_text.trim_end_matches('/'))) else {
            continue;
        };
        let mut restored = Hashing { hash: Sha256::new(), bytes: 0 };
        if let Err(e) = engine.dump(&latest.id, &snapshot_path, &mut restored) {
            let words = format!("the file cannot be read back: {}", e.detail);
            return Ok(Verdict::Failed(MaintenanceCause::UNREADABLE, words));
        }
        let restored_hash: [u8; 32] = restored.hash.finalize().into();
        let shown = relative.display().to_string();
        return Ok(if restored.bytes == candidate.node.size && restored_hash == source_hash {
            Verdict::Verified { snapshot: latest.id.clone(), path: shown, bytes: restored.bytes }
        } else {
            let words = format!("the file {} is not what the snapshot holds (checksum mismatch)", shown);
            Verdict::Failed(MaintenanceCause::MISMATCH, words)
        });
    }
    Ok(Verdict::Skipped(MaintenanceCause::SOURCE_CHANGED, "every file tried had changed since the snapshot"))
}

/// Test the restore of the newest snapshot of a dataset: one file of the snapshot the copy was read from
/// ([`crate::zfs`]: the one named by its `snap:` tag, read where ZFS shows it under `.zfs/snapshot`) is read back out of
/// the repository and compared by SHA-256 with it. A snapshot is not changed, so a difference is a fault of the copy.
/// Nothing is written: the content goes into a hash, as a tree's does.
///
/// # Errors
/// Only if the snapshots cannot be listed. Everything after that is a verdict.
pub fn verify_zfs(
    engine: &dyn Engine,
    zfs: &dyn crate::zfs::Zfs,
    dataset: &str,
    mount_root: &Path,
) -> Result<Verdict, EngineError> {
    use crate::zfs::{SNAP_TAG, pick_file, read_path, snapshot_dir, stored_path};
    let recorded = read_path(mount_root, dataset);
    let Some(recorded_text) = recorded.to_str() else {
        let cause = MaintenanceCause::failure(Outcome::NotRun, None);
        return Ok(Verdict::Failed(cause, "the dataset's mount path is not UTF-8".to_owned()));
    };
    let snapshots = engine.snapshots()?;
    let Some(latest) = snapshots
        .iter()
        .rev()
        .find(|s| s.tags.iter().any(|t| t == dataset) && s.paths.iter().any(|p| p == recorded_text))
    else {
        let words = "the target holds no snapshot of the dataset".to_owned();
        return Ok(Verdict::Failed(MaintenanceCause::NO_SNAPSHOT, words));
    };
    let Some(name) = latest.tags.iter().find_map(|t| t.strip_prefix(SNAP_TAG)) else {
        let words = "backed up before the repository recorded which snapshot it read";
        return Ok(Verdict::Skipped(MaintenanceCause::NOTHING_TO_COMPARE, words));
    };
    // A query that did not answer is not evidence about the dataset.
    let dir = match snapshot_dir(zfs, dataset, name) {
        Ok(Some(dir)) => dir,
        Ok(None) => {
            let words = "the snapshot it was read from is gone from this host";
            return Ok(Verdict::Skipped(MaintenanceCause::SOURCE_CHANGED, words));
        }
        Err(why) => return Ok(Verdict::Failed(MaintenanceCause::failure(Outcome::Failed, None), why)),
    };
    // What the backup left out is not picked: the file of that backup, read from the snapshot it read. A file that cannot be
    // used failed the backup, and fails this test the same way.
    let refused = |why: String| {
        Ok(Verdict::Failed(MaintenanceCause::failure(Outcome::Failed, Some(Cause::ExcludesRefused)), why))
    };
    let patterns = match leave_out::host_list(&dir) {
        Ok(patterns) => patterns,
        Err(why) => return refused(why.to_string()),
    };
    let Ok(leaves_out) = leave_out::Matcher::new(&dir, &patterns) else {
        return refused(format!("{} cannot be used: a pattern cannot be read", leave_out::FILE_NAME));
    };
    let Some(file) = pick_file(&dir, &leaves_out) else {
        return Ok(Verdict::Skipped(
            MaintenanceCause::NOTHING_TO_COMPARE,
            "the snapshot holds no file within the scan budget",
        ));
    };
    let hashed = std::fs::symlink_metadata(&file).and_then(|before| hash_file(&file, &before));
    let source_hash = match hashed {
        Ok(Some(hash)) => hash,
        Ok(None) => {
            return Ok(Verdict::Skipped(MaintenanceCause::SOURCE_CHANGED, "the file picked changed while it was read"));
        }
        Err(e) => {
            let words = format!("the file picked cannot be read: {e}");
            return Ok(Verdict::Failed(MaintenanceCause::UNREADABLE, words));
        }
    };
    let relative = file.strip_prefix(&dir).unwrap_or(&file).display().to_string();
    let Some(stored) = stored_path(&recorded, &dir, &file).and_then(|p| p.to_str().map(str::to_owned)) else {
        return Ok(Verdict::Failed(
            MaintenanceCause::UNREADABLE,
            "the file picked has no path in the snapshot".to_owned(),
        ));
    };
    let mut restored = Hashing { hash: Sha256::new(), bytes: 0 };
    if let Err(e) = engine.dump(&latest.id, &stored, &mut restored) {
        let words = format!("the file cannot be read back: {}", e.detail);
        return Ok(Verdict::Failed(MaintenanceCause::UNREADABLE, words));
    }
    let restored_hash: [u8; 32] = restored.hash.finalize().into();
    Ok(if restored_hash == source_hash {
        Verdict::Verified { snapshot: latest.id.clone(), path: relative, bytes: restored.bytes }
    } else {
        let words = format!("the file {relative} is not what the snapshot holds (checksum mismatch)");
        Verdict::Failed(MaintenanceCause::MISMATCH, words)
    })
}

/// The word in a dump's `verify` command that stands for the restored dump's path.
const PATH_WORD: &str = "{path}";

/// Test the restore of the latest dump tagged `source_name`: it is restored into `scratch` (removed first, made 0700,
/// removed afterwards) and `command` is run with [`PATH_WORD`] in each of its words replaced by the restored dump's
/// path. Only the command's exit 0 is a pass; its standard output is discarded (a listing of a database is long and
/// says nothing more than the exit), its standard error is this process's.
///
/// The second value is a note where `scratch`, with a copy of the service's data, could not be removed.
///
/// # Errors
/// Only if the snapshots cannot be listed. Everything after that is `Failed`.
pub fn verify_dump(
    engine: &dyn Engine,
    source_name: &str,
    command: &[String],
    scratch: &Path,
) -> Result<(Verdict, Option<String>), EngineError> {
    let snapshots = engine.snapshots()?;
    let Some(latest) = latest_of(&snapshots, source_name) else {
        let words = "the target holds no snapshot of the source".to_owned();
        return Ok((Verdict::Failed(MaintenanceCause::NO_SNAPSHOT, words), None));
    };
    let attempt = || -> Result<Verdict, String> {
        fresh_directory(scratch).map_err(|e| format!("cannot clear and make the scratch directory: {e}"))?;
        let (restored, summary) = restore_dump(engine, latest, scratch).map_err(|e| e.to_string())?;
        let restored = restored.to_str().ok_or("the restored dump's path is not UTF-8")?;
        let words: Vec<String> = command.iter().map(|word| word.replace(PATH_WORD, restored)).collect();
        step("verify", &words, None, Stdio::null()).map_err(|e| e.to_string())?;
        // one path, or the dump would not have been restored
        let path = latest.paths.concat();
        Ok(Verdict::Verified { snapshot: latest.id.clone(), path, bytes: summary.bytes })
    };
    let verdict =
        attempt().unwrap_or_else(|words| Verdict::Failed(MaintenanceCause::failure(Outcome::Failed, None), words));
    let left = remove_whatever_is_at(scratch)
        .err()
        .map(|e| format!("the scratch directory, with a copy of the dump, could not be removed: {e}"));
    Ok((verdict, left))
}

/// Which part of the data a check reads on `unix_secs`: the n-th of `groups`, moving on every 30 days, so that
/// `groups` checks 30 days apart read the whole repository and a fixed part is not read for ever. `None` for no
/// groups: only the structure is checked.
pub fn check_part(groups: u32, unix_secs: u64) -> Option<(u32, u32)> {
    (groups > 0).then(|| (((unix_secs / (30 * 86_400)) % u64::from(groups)) as u32 + 1, groups))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_of_a_check_moves_every_thirty_days_and_covers_all_parts() {
        assert_eq!(check_part(0, 12345), None);
        let day = 86_400;
        assert_eq!(check_part(4, 0), Some((1, 4)));
        assert_eq!(check_part(4, 29 * day), Some((1, 4)));
        let seen: std::collections::BTreeSet<u32> = (0..4).map(|i| check_part(4, i * 30 * day).unwrap().0).collect();
        assert_eq!(seen, (1..=4).collect());
        assert_eq!(check_part(4, 4 * 30 * day), Some((1, 4)));
    }
}
