//! A ZFS dataset as the source of a backup on a Linux host (`doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md`,
//! section 4; `crates/p-reserve/SPEC.md`, "On a host: the contract with fundament", `[source.zfs]`).
//!
//! The newest snapshot of the dataset is mounted read-only at `<mount_root>/<dataset>` and read from there, and it is
//! recorded under that path: the path is what a repository groups the snapshots of a source by, so it does not
//! change between runs and it is the path fundament's kit used (`/mnt/restic-snap`), where the first backup after a
//! switch finds its parent. Every snapshot is tagged with the dataset and with `snap:<name>` (the snapshot's own name,
//! after the `@`), which is what the restore test compares a stored file with.
//!
//! Everything that touches ZFS or the mount table is behind [`Zfs`]; [`System`] is the real one, a test builds its own.

use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use p_ermit::spawn::StdioOnly as _;

use crate::leave_out::Matcher;

/// Where the kit mounted a dataset's snapshot, below which `<dataset>` is the mount point.
pub const MOUNT_ROOT: &str = "/mnt/restic-snap";
/// The tag that names the snapshot a copy was read from: `snap:<name>`.
pub const SNAP_TAG: &str = "snap:";
/// A file larger than this is not a sample of a restore test.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
/// The most directory entries looked at to find a sample.
pub const MAX_SCAN_ENTRIES: usize = 20_000;
/// How long a `zfs`, `mount` or `umount` command may take.
const COMMAND_DEADLINE: Duration = Duration::from_secs(60);
/// The most of a command's output that is read; more is a failure, never a shorter list.
const COMMAND_OUTPUT: u64 = 4 * 1024 * 1024;

/// What a source on ZFS asks of the host. Each answer is the words of a failure, for a log line; a command that did
/// not answer is a failure, never "nothing" (a hung `zfs list` once read as "no datasets").
pub trait Zfs {
    /// The newest snapshot of the dataset itself, as `dataset@name`; `None` where it has none.
    ///
    /// # Errors
    /// The command did not answer, or refused.
    fn newest_snapshot(&self, dataset: &str) -> Result<Option<String>, String>;
    /// The datasets directly below `dataset` (not itself, not their own children).
    ///
    /// # Errors
    /// The command did not answer, or refused.
    fn children(&self, dataset: &str) -> Result<Vec<String>, String>;
    /// The mount point of the dataset; `None` where it has none (`none`, `legacy`, `-`).
    ///
    /// # Errors
    /// The command did not answer, or refused.
    fn mountpoint(&self, dataset: &str) -> Result<Option<PathBuf>, String>;
    /// Mount `snapshot` (`dataset@name`) read-only at `at`, a directory that is there.
    ///
    /// # Errors
    /// The mount did not take.
    fn mount(&self, snapshot: &str, at: &Path) -> Result<(), String>;
    /// Unmount what is mounted at `at`.
    ///
    /// # Errors
    /// The unmount did not take (the mount is busy, say).
    fn unmount(&self, at: &Path) -> Result<(), String>;
    /// The mounts at or below `root`, from the mount table.
    ///
    /// # Errors
    /// The table cannot be read.
    fn mounts_below(&self, root: &Path) -> Result<Vec<PathBuf>, String>;
}

/// The real ZFS of a Linux host: the programs at the paths the kit used, and the kernel's mount table.
#[derive(Debug, Clone)]
pub struct System {
    zfs: PathBuf,
    mount: PathBuf,
    umount: PathBuf,
    table: PathBuf,
}

impl Default for System {
    fn default() -> System {
        System::with("/usr/sbin/zfs", "/usr/bin/mount", "/usr/bin/umount", "/proc/mounts")
    }
}

impl System {
    /// The programs and the mount table named: for the real host they are [`System::default`]'s.
    #[must_use]
    pub fn with(
        zfs: impl Into<PathBuf>,
        mount: impl Into<PathBuf>,
        umount: impl Into<PathBuf>,
        table: impl Into<PathBuf>,
    ) -> System {
        System { zfs: zfs.into(), mount: mount.into(), umount: umount.into(), table: table.into() }
    }

    fn zfs_lines(&self, args: &[&str]) -> Result<Vec<String>, String> {
        let (status, out) = run(&self.zfs, args)?;
        if status {
            Ok(out.lines().map(str::to_owned).collect())
        } else {
            Err(format!("zfs {} failed: {}", args.first().copied().unwrap_or(""), crate::text::for_log(out.trim())))
        }
    }
}

impl Zfs for System {
    fn newest_snapshot(&self, dataset: &str) -> Result<Option<String>, String> {
        let lines =
            self.zfs_lines(&["list", "-H", "-t", "snapshot", "-o", "name", "-s", "creation", "-d", "1", dataset])?;
        Ok(lines.into_iter().rfind(|line| line.split_once('@').is_some_and(|(of, _)| of == dataset)))
    }

    fn children(&self, dataset: &str) -> Result<Vec<String>, String> {
        let lines = self.zfs_lines(&["list", "-H", "-o", "name", "-r", "-d", "1", dataset])?;
        Ok(lines.into_iter().filter(|name| name != dataset && name.starts_with(&format!("{dataset}/"))).collect())
    }

    fn mountpoint(&self, dataset: &str) -> Result<Option<PathBuf>, String> {
        let lines = self.zfs_lines(&["get", "-H", "-o", "value", "mountpoint", dataset])?;
        let value = lines.first().map_or("", |line| line.trim());
        Ok((value.starts_with('/')).then(|| PathBuf::from(value)))
    }

    fn mount(&self, snapshot: &str, at: &Path) -> Result<(), String> {
        let at = at.to_str().ok_or("the mount point is not UTF-8")?;
        let (ok, out) = run(&self.mount, &["-t", "zfs", "-o", "ro", snapshot, at])?;
        if ok {
            Ok(())
        } else {
            Err(format!("mount of {} failed: {}", crate::text::shown(snapshot), crate::text::for_log(out.trim())))
        }
    }

    fn unmount(&self, at: &Path) -> Result<(), String> {
        let at = at.to_str().ok_or("the mount point is not UTF-8")?;
        let (ok, out) = run(&self.umount, &[at])?;
        if ok {
            Ok(())
        } else {
            Err(format!("umount of {} failed: {}", crate::text::shown(at), crate::text::for_log(out.trim())))
        }
    }

    fn mounts_below(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
        let table = fs::read(&self.table).map_err(|e| format!("cannot read the mount table: {e}"))?;
        Ok(table
            .split(|&byte| byte == b'\n')
            .filter_map(|line| line.split(|&byte| byte == b' ').nth(1))
            .map(unescape_mount_point)
            .filter(|point| point.starts_with(root))
            .collect())
    }
}

/// A mount table writes a space, a tab, a newline and a backslash in a mount point as `\040`, `\011`, `\012`, `\134`.
fn unescape_mount_point(field: &[u8]) -> PathBuf {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, tail)) = rest.split_first() {
        let octal = (first == b'\\' && tail.len() >= 3 && tail[..3].iter().all(|b| (b'0'..=b'7').contains(b)))
            .then(|| tail[..3].iter().fold(0u32, |n, b| n * 8 + u32::from(b - b'0')))
            .and_then(|n| u8::try_from(n).ok());
        match octal {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[3..];
            }
            None => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    PathBuf::from(std::ffi::OsStr::from_bytes(&bytes))
}

/// Run `program` with `args`, a clean environment and a deadline; whether it exited 0 and the stream that matters, as
/// printed: standard output where it did, standard error where it did not. A reader parses it, so it is never escaped
/// or clipped here (the words of a failure are escaped where they go into a message), and output that is longer than
/// [`COMMAND_OUTPUT`] or not UTF-8 is an error, not a shorter or a changed list.
fn run(program: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let shown = program.display();
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdio_only()
        .spawn()
        .map_err(|e| format!("cannot run {shown}: {e}"))?;
    // Read beside the wait: a command that fills a pipe would otherwise never end.
    let read = |stream: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(stream) = stream {
                let _ = stream.take(COMMAND_OUTPUT + 1).read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = read(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let deadline = Instant::now() + COMMAND_DEADLINE;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("{shown} did not answer in {} s", COMMAND_DEADLINE.as_secs()));
            }
            Err(e) => break Err(format!("cannot wait for {shown}: {e}")),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    let status = status?;
    let bytes = if status.success() { out } else { err };
    if bytes.len() as u64 > COMMAND_OUTPUT {
        return Err(format!("{shown} printed more than {COMMAND_OUTPUT} bytes"));
    }
    let text = if status.success() {
        String::from_utf8(bytes).map_err(|_| format!("{shown} printed text that is not UTF-8"))?
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok((status.success(), text))
}

/// Whether `name` can name a dataset in a configuration: components of letters, digits and `_ . : -` joined by `/`,
/// with no `@` or `#`, and no empty component.
#[must_use]
pub fn is_dataset_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('/').all(|part| {
            !part.is_empty()
                && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
                && part != "."
                && part != ".."
        })
}

/// Where the snapshot of `dataset` is mounted and recorded.
#[must_use]
pub fn read_path(mount_root: &Path, dataset: &str) -> PathBuf {
    mount_root.join(dataset)
}

/// The tags of a copy of `dataset` read from `snapshot` (`dataset@name`).
#[must_use]
pub fn tags(dataset: &str, snapshot: &str) -> Vec<String> {
    let name = snapshot.split_once('@').map_or("", |(_, name)| name);
    vec![dataset.to_owned(), format!("{SNAP_TAG}{name}")]
}

/// A snapshot mounted for as long as this is held; dropping it unmounts and removes the directory. A failure there is
/// said by [`Mounted::leave`] and, where this is dropped without it, left to the next run's release of stale mounts.
pub struct Mounted<'a> {
    zfs: &'a dyn Zfs,
    at: PathBuf,
    mounted: bool,
}

impl<'a> Mounted<'a> {
    /// Mount `snapshot` read-only at `at`, making the directory.
    ///
    /// # Errors
    /// The directory could not be made or the mount did not take.
    pub fn new(zfs: &'a dyn Zfs, snapshot: &str, at: &Path) -> Result<Mounted<'a>, String> {
        // Mounting over a mount would hide it: what an earlier run left mounted and could not be released fails this one.
        if zfs.mounts_below(at)?.iter().any(|point| point == at) {
            return Err(format!(
                "{} is still mounted from an earlier run",
                crate::text::for_log(&at.display().to_string())
            ));
        }
        fs::create_dir_all(at)
            .map_err(|e| format!("cannot make {}: {e}", crate::text::for_log(&at.display().to_string())))?;
        if let Err(why) = zfs.mount(snapshot, at) {
            let _ = fs::remove_dir(at);
            return Err(why);
        }
        Ok(Mounted { zfs, at: at.to_owned(), mounted: true })
    }

    /// The mount point.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.at
    }

    /// Unmount now and say why it did not take; the directory is removed where it did.
    ///
    /// # Errors
    /// The unmount did not take: the snapshot stays mounted until the next run releases it.
    pub fn leave(mut self) -> Result<(), String> {
        self.mounted = false;
        let done = self.zfs.unmount(&self.at);
        if done.is_ok() {
            let _ = fs::remove_dir(&self.at);
        }
        done
    }
}

impl Drop for Mounted<'_> {
    fn drop(&mut self) {
        if self.mounted && self.zfs.unmount(&self.at).is_ok() {
            let _ = fs::remove_dir(&self.at);
        }
    }
}

/// A run that was killed leaves its snapshot mounted: unmount every mount at or below each of `paths` (the mount points
/// of this configuration's own datasets, not the whole mount root: another entry's run may have its snapshot mounted
/// there), deepest first. What could not be (a mount that is in use) is returned as words and stays.
#[must_use]
pub fn release_stale(zfs: &dyn Zfs, paths: &[PathBuf]) -> Vec<String> {
    let mut points = Vec::new();
    let mut notes = Vec::new();
    for path in paths {
        match zfs.mounts_below(path) {
            Ok(found) => points.extend(found),
            Err(why) => notes.push(format!("stale mounts are not released: {why}")),
        }
    }
    points.sort();
    points.dedup();
    points.reverse();
    for point in points {
        match zfs.unmount(&point) {
            Ok(()) => {
                let _ = fs::remove_dir(&point);
            }
            Err(why) => notes.push(why),
        }
    }
    notes
}

/// The directory a snapshot can be read from on this host without mounting it (`<mountpoint>/.zfs/snapshot/<name>`),
/// or `None` where the dataset has no mount point or the snapshot is gone. Nothing there can touch the dataset.
///
/// # Errors
/// `zfs` did not answer: that is no evidence about the dataset.
pub fn snapshot_dir(zfs: &dyn Zfs, dataset: &str, name: &str) -> Result<Option<PathBuf>, String> {
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return Ok(None);
    }
    Ok(zfs
        .mountpoint(dataset)?
        .map(|mountpoint| mountpoint.join(".zfs").join("snapshot").join(name))
        .filter(|dir| dir.is_dir()))
}

/// The first regular file of 1 byte to [`MAX_FILE_BYTES`] below `root`, in the order of the sorted names, looking at
/// no more than [`MAX_SCAN_ENTRIES`] files (a snapshot of homes can hold millions of files). What `leaves_out` names is
/// not picked, and a directory it names is not entered: the backup did not store it.
#[must_use]
pub fn pick_file(root: &Path, leaves_out: &Matcher) -> Option<PathBuf> {
    let mut seen = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let mut names: Vec<_> = entries.filter_map(Result::ok).map(|e| e.file_name()).collect();
        names.sort();
        let mut dirs = Vec::new();
        for name in names {
            let full = dir.join(&name);
            let Ok(meta) = fs::symlink_metadata(&full) else { continue };
            if leaves_out.leaves_out(&full, meta.is_dir()) {
                continue;
            }
            if meta.is_dir() {
                dirs.push(full);
                continue;
            }
            seen += 1;
            if seen > MAX_SCAN_ENTRIES {
                return None;
            }
            if meta.is_file() && meta.len() > 0 && meta.len() <= MAX_FILE_BYTES {
                return Some(full);
            }
        }
        // the files of a directory come before its subdirectories, the subdirectories in name order
        stack.extend(dirs.into_iter().rev());
    }
    None
}

/// `limit` of `names` (sorted), starting where this quarter left off: a fixed prefix would test the same ones for
/// ever, and this keeps no state.
#[must_use]
pub fn quarter_rotation<'a>(names: &[&'a str], limit: usize, year: i32, month: u32) -> Vec<&'a str> {
    if names.len() <= limit {
        return names.to_vec();
    }
    let quarter = i64::from(year) * 4 + i64::from((month.max(1) - 1) / 3);
    let start = usize::try_from(quarter.rem_euclid(names.len() as i64)).unwrap_or(0);
    names.iter().cycle().skip(start).take(limit).copied().collect()
}

/// The path a stored file of a tree recorded as `recorded` has: `recorded` and the file's path below `root`.
#[must_use]
pub fn stored_path(recorded: &Path, root: &Path, file: &Path) -> Option<PathBuf> {
    let relative = file.strip_prefix(root).ok()?;
    (!relative.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir | Component::RootDir)))
        .then(|| recorded.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mount_table_gives_its_points_unescaped_and_only_those_below_the_root() {
        let dir = tempfile::tempdir().expect("dir");
        let table = dir.path().join("mounts");
        fs::write(
            &table,
            "dpool/home@s /mnt/restic-snap/dpool/home zfs ro 0 0\n\
             dpool/a@s /mnt/restic-snap/dpool/a\\040b zfs ro 0 0\n\
             tmpfs /run tmpfs rw 0 0\n\
             x /mnt/restic-snapshots/other zfs ro 0 0\n",
        )
        .expect("table");
        let system = System::with("/nonexistent", "/nonexistent", "/nonexistent", &table);
        let points = system.mounts_below(Path::new(MOUNT_ROOT)).expect("table");
        assert_eq!(points, [PathBuf::from("/mnt/restic-snap/dpool/home"), PathBuf::from("/mnt/restic-snap/dpool/a b")]);
    }

    /// A `zfs` and a `mount` that print what the real ones print: one name to a line, every line ended by a newline.
    /// 120 snapshots are more than the clip of a log line held.
    #[test]
    fn a_zfs_source_is_read_from_the_newest_snapshot_of_a_real_listing() {
        let dir = tempfile::tempdir().expect("dir");
        let (zfs, mount, mounted) = (dir.path().join("zfs"), dir.path().join("mount"), dir.path().join("mounted"));
        p_ermit::spawn::stand_in::write(
            &zfs,
            "#!/bin/sh\n\
             case \"$*\" in\n\
             *snapshot*) i=1; while [ $i -le 120 ]; do printf 'tank/homes@auto-%03d\\n' $i; i=$((i+1)); done ;;\n\
             list*) printf 'tank/homes\\ntank/homes/alice\\ntank/homes/bob\\n' ;;\n\
             get*) printf '/tank/homes\\n' ;;\n\
             esac\n",
            0o700,
        );
        p_ermit::spawn::stand_in::write(
            &mount,
            &format!("#!/bin/sh\nprintf '%s\\n' \"$5\" > {}\n", mounted.display()),
            0o700,
        );
        let system = System::with(&zfs, &mount, "/nonexistent", dir.path().join("mounts"));

        let newest = system.newest_snapshot("tank/homes").expect("list").expect("a snapshot");
        assert_eq!(newest, "tank/homes@auto-120");
        assert_eq!(system.children("tank/homes").expect("list"), ["tank/homes/alice", "tank/homes/bob"]);
        assert_eq!(system.mountpoint("tank/homes").expect("get"), Some(PathBuf::from("/tank/homes")));
        system.mount(&newest, dir.path()).expect("mount");
        assert_eq!(fs::read_to_string(&mounted).expect("what mount was given"), "tank/homes@auto-120\n");
    }
}
