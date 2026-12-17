//! The ledger: the on-disk record of what a tool changed, kept so that a later process can put it
//! back when the writer died. One ledger is a directory the caller names, holding `plan.json` and,
//! once every entry is handled, the marker `restored`. A value entry is on disk before its knob is
//! written and completed after; restore decides by the live value, so an entry whose change never
//! happened is harmless. A child entry is written right after the spawn and names the process by
//! pid and start time.
//!
//! Whoever writes or restores holds the [`Lock`]; [`read`] needs none and changes nothing. The lock
//! file is closed to every account but its owner (mode 0600), because `flock` also works on a
//! read-only descriptor and any account that could open it could hold the lock and block a restore.
//! A ledger records the boot it was written in: after another boot the knobs hold values of that
//! boot's own, so such a ledger is treated as gone and nothing of it is written back.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::change::{Applied, Change};
use crate::sys::{self, Knobs};

/// The version of `plan.json` this code writes and reads.
pub const SCHEMA_VERSION: u32 = 1;

const PLAN: &str = "plan.json";
const MARKER: &str = "restored";
const LOCK: &str = "lock";

/// Why a ledger or its lock could not be used.
#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    /// Another process holds the lock.
    #[error("another process holds {}", .0.display())]
    Busy(PathBuf),
    /// A file or directory could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path that failed.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// `plan.json` is not what this version reads: malformed, another schema version, or an entry
    /// of a kind it does not know. Nothing of such a ledger is restored.
    #[error("{}: {detail}", path.display())]
    Format {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        detail: String,
    },
    /// The ledger could have been written by someone other than root or the running user.
    #[error("{}: not trusted: {why}", path.display())]
    Untrusted {
        /// The file or directory.
        path: PathBuf,
        /// Why.
        why: String,
    },
    /// The ledger is restored and takes no further entry.
    #[error("{}: the ledger is restored", .0.display())]
    Closed(PathBuf),
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> LedgerError + '_ {
    move |source| LedgerError::Io { path: path.to_path_buf(), source }
}

/// The exclusive lock of a ledger directory: a `flock` on `<dir>/lock` (mode 0600), held while
/// this lives and released by the kernel when its process dies.
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

impl Lock {
    /// Takes the lock without waiting, after [`check_dir`] of `dir`. A lock file of another mode
    /// is set to 0600.
    ///
    /// # Errors
    /// [`LedgerError::Busy`] when another holder has it; [`LedgerError::Untrusted`] when `dir` is
    /// not trusted; [`LedgerError::Io`] when the file cannot be opened (a symlink included).
    pub fn take(dir: &Path) -> Result<Self, LedgerError> {
        check_dir(dir)?;
        let path = dir.join(LOCK);
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&path)
            .map_err(io_at(&path))?;
        file.set_permissions(fs::Permissions::from_mode(0o600)).map_err(io_at(&path))?;
        // SAFETY: `flock` on a descriptor this function owns, with constant flags.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(Self { _file: file });
        }
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::WouldBlock { Err(LedgerError::Busy(path)) } else { Err(io_at(&path)(e)) }
    }
}

/// How far an entry is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Recorded; the change may or may not have happened.
    Planned,
    /// The change happened and its read-back is recorded.
    Applied,
    /// Put back, or found as it was before.
    Restored,
    /// Left alone or not brought back: the knob stands at `live`, not at the recorded value.
    Skipped {
        /// The value found.
        live: String,
    },
    /// The thread, IRQ or child no longer exists.
    Gone,
    /// Putting it back failed; a later restore tries again.
    Failed {
        /// The OS error.
        errno: i32,
    },
}

impl State {
    /// Still to be restored.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Planned | Self::Applied | Self::Failed { .. })
    }
}

/// What an entry records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// A value that was changed.
    Value {
        /// `from` is the value before the first write, `to` the one asked for last.
        change: Change,
        /// The value read back after the last write; absent while the entry is planned.
        applied: Option<String>,
        /// The start time of the thread the change names, which tells it from a later one with
        /// the same id.
        subject_start: Option<u64>,
    },
    /// A process that was started.
    Child {
        /// Its pid.
        pid: i32,
        /// Its start time, which tells it from a later process with the same pid.
        start_time: u64,
        /// Its name, for the reader only.
        comm: String,
        /// How it is stopped.
        stop: Stop,
    },
}

/// How a child is stopped: `signal`, then `SIGKILL` if it still runs after the grace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    /// The first signal, such as `SIGTERM`.
    pub signal: i32,
    /// How long the child gets to end after it, in milliseconds.
    pub grace_ms: u64,
}

/// One entry of a ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its number; entries are restored from the highest down.
    pub seq: u32,
    /// How far it is.
    pub state: State,
    /// What it records.
    #[serde(flatten)]
    pub kind: Kind,
}

/// The process that wrote a ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Writer {
    /// Its pid.
    pub pid: u32,
    /// Its start time, when it could be read.
    pub start_time: Option<u64>,
}

/// A ledger as it is on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The caller's name for this ledger.
    pub id: String,
    /// The tool that wrote it, such as `probe jitter`.
    pub tool: String,
    /// The process that wrote it.
    pub writer: Writer,
    /// When it was created, in seconds since the epoch.
    pub started_at: u64,
    /// The boot it was written in (`/proc/sys/kernel/random/boot_id`); absent when it could not be
    /// read, or in a ledger of an earlier build, which is then not judged by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    /// The entries in the order they were made.
    pub entries: Vec<Entry>,
    /// The marker `restored` exists: every entry was handled.
    #[serde(skip)]
    pub restored: bool,
}

impl Plan {
    /// The writer still runs, so the ledger is in use and not left behind.
    pub fn writer_alive(&self, k: &mut dyn Knobs) -> bool {
        if self.other_boot(k) {
            return false;
        }
        let Ok(pid) = i32::try_from(self.writer.pid) else { return false };
        self.writer.start_time.is_some_and(|start| k.start_time(pid).is_ok_and(|live| live == start))
    }

    /// The ledger was written in another boot than this one: its pids, start times and IRQ values
    /// mean nothing now. A ledger or a host without a readable boot id is not judged.
    pub fn other_boot(&self, k: &mut dyn Knobs) -> bool {
        match (&self.boot_id, k.boot_id()) {
            (Some(written), Ok(now)) => *written != now,
            _ => false,
        }
    }
}

/// Owned by root or the running user, and writable by nobody else.
fn trusted(path: &Path, meta: &Metadata) -> Result<(), LedgerError> {
    let untrusted = |why: String| Err(LedgerError::Untrusted { path: path.to_path_buf(), why });
    // SAFETY: geteuid has no preconditions.
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != 0 && meta.uid() != euid {
        return untrusted(format!("owned by uid {}", meta.uid()));
    }
    if meta.mode() & 0o022 != 0 {
        return untrusted(format!("mode {:04o}", meta.mode() & 0o7777));
    }
    Ok(())
}

/// A directory that holds ledgers, or a ledger: a directory (no symlink), owned by root or the
/// running user, and writable by nobody else.
///
/// # Errors
/// [`LedgerError::Untrusted`] when it is not; [`LedgerError::Io`] when it cannot be read.
pub fn check_dir(dir: &Path) -> Result<(), LedgerError> {
    let meta = fs::symlink_metadata(dir).map_err(io_at(dir))?;
    if !meta.is_dir() {
        return Err(LedgerError::Untrusted { path: dir.to_path_buf(), why: "not a directory".into() });
    }
    trusted(dir, &meta)
}

/// Reads the ledger in `dir` and changes nothing.
///
/// # Errors
/// When the directory or `plan.json` cannot be read, is not trusted, or is not a plan of this
/// version.
pub fn read(dir: &Path) -> Result<Plan, LedgerError> {
    check_dir(dir)?;
    let path = dir.join(PLAN);
    let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path).map_err(io_at(&path))?;
    let meta = file.metadata().map_err(io_at(&path))?;
    if !meta.is_file() {
        return Err(LedgerError::Untrusted { path, why: "not a regular file".into() });
    }
    trusted(&path, &meta)?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(io_at(&path))?;
    let format = |detail: String| LedgerError::Format { path: path.clone(), detail };
    let mut plan: Plan = serde_json::from_str(&text).map_err(|e| format(e.to_string()))?;
    if plan.schema_version != SCHEMA_VERSION {
        return Err(format(format!("schema version {}, this code reads {SCHEMA_VERSION}", plan.schema_version)));
    }
    plan.restored = fs::symlink_metadata(dir.join(MARKER)).is_ok();
    Ok(plan)
}

/// Creates `path` with mode 0644 whatever the umask, writes `content` and syncs it.
fn write_synced(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o644)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o644))?;
    file.write_all(content)?;
    file.sync_all()
}

/// What one [`Ledger::restore`] handled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restore {
    /// The entries it handled, in the order it handled them, with their new state.
    pub handled: Vec<Entry>,
    /// The ledger is of another boot: its entries were marked gone and nothing was written back.
    pub other_boot: bool,
}

impl Restore {
    /// Every handled entry is back or gone; nothing was skipped or failed.
    #[must_use]
    pub fn clean(&self) -> bool {
        self.handled.iter().all(|e| matches!(e.state, State::Restored | State::Gone))
    }
}

/// A ledger open for writing and restoring, under the [`Lock`].
#[derive(Debug)]
pub struct Ledger<'l> {
    dir: PathBuf,
    plan: Plan,
    _lock: &'l Lock,
}

impl<'l> Ledger<'l> {
    /// Creates the directory `dir` (its parent exists) and an empty ledger in it, synced.
    ///
    /// # Errors
    /// When `dir` exists or the ledger cannot be written.
    pub fn create(dir: &Path, lock: &'l Lock, id: &str, tool: &str, k: &mut dyn Knobs) -> Result<Self, LedgerError> {
        DirBuilder::new().mode(0o755).create(dir).map_err(io_at(dir))?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).map_err(io_at(dir))?;
        let pid = std::process::id();
        let plan = Plan {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            tool: tool.into(),
            writer: Writer { pid, start_time: i32::try_from(pid).ok().and_then(|p| k.start_time(p).ok()) },
            started_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            boot_id: k.boot_id().ok(),
            entries: Vec::new(),
            restored: false,
        };
        let ledger = Self { dir: dir.to_path_buf(), plan, _lock: lock };
        ledger.save()?;
        Ok(ledger)
    }

    /// Opens the ledger in `dir`, for instance one a dead process left.
    ///
    /// # Errors
    /// As [`read`].
    pub fn open(dir: &Path, lock: &'l Lock) -> Result<Self, LedgerError> {
        Ok(Self { dir: dir.to_path_buf(), plan: read(dir)?, _lock: lock })
    }

    /// The ledger as it stands.
    #[must_use]
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Replaces `plan.json` and syncs the file and the directory.
    fn save(&self) -> Result<(), LedgerError> {
        let path = self.dir.join(PLAN);
        let tmp = self.dir.join("plan.json.tmp");
        let text = serde_json::to_vec_pretty(&self.plan).map_err(|e| io_at(&path)(io::Error::other(e)))?;
        write_synced(&tmp, &text).map_err(io_at(&tmp))?;
        fs::rename(&tmp, &path).map_err(io_at(&path))?;
        self.sync_dir()
    }

    fn sync_dir(&self) -> Result<(), LedgerError> {
        File::open(&self.dir).and_then(|d| d.sync_all()).map_err(io_at(&self.dir))
    }

    fn next_seq(&self) -> u32 {
        self.plan.entries.last().map_or(0, |e| e.seq + 1)
    }

    /// The open value entry of the knob `change` writes, for the same thread.
    fn entry_of(&self, change: &Change, start: Option<u64>) -> Option<usize> {
        self.plan.entries.iter().position(|e| {
            matches!(e.state, State::Planned | State::Applied)
                && matches!(&e.kind, Kind::Value { change: c, subject_start, .. }
                    if *subject_start == start && c.then(change).is_some())
        })
    }

    /// Puts `change` on disk as planned: a new entry, or the entry `known` of the same knob with
    /// its first `from` kept.
    fn record(&mut self, change: &Change, start: Option<u64>, known: Option<usize>) -> Result<usize, LedgerError> {
        let i = match known {
            Some(i) => {
                let e = &mut self.plan.entries[i];
                if let Kind::Value { change: c, applied, .. } = &mut e.kind {
                    *c = c.then(change).unwrap_or_else(|| change.clone());
                    *applied = None;
                }
                e.state = State::Planned;
                i
            }
            None => {
                let kind = Kind::Value { change: change.clone(), applied: None, subject_start: start };
                self.plan.entries.push(Entry { seq: self.next_seq(), state: State::Planned, kind });
                self.plan.entries.len() - 1
            }
        };
        self.save()?;
        Ok(i)
    }

    /// Records `change`, applies it while the live value is its `from`, and completes the entry
    /// with the value read back. A knob written before keeps its one entry and its first `from`.
    /// A change that was not written leaves no entry.
    ///
    /// # Errors
    /// When the ledger cannot be written. Before the change nothing was touched; after it the
    /// entry is on disk as planned, which restore handles.
    pub fn apply(&mut self, change: &Change, k: &mut dyn Knobs) -> Result<Applied, LedgerError> {
        if self.plan.restored {
            return Err(LedgerError::Closed(self.dir.clone()));
        }
        let start = match change.tid().map(|tid| k.start_time(tid)).transpose() {
            Ok(start) => start,
            Err(e) => return Ok(Applied::failed(&e)),
        };
        let known = self.entry_of(change, start);
        if known.is_some() {
            // Checked before the entry is touched, which a new write would turn into a planned one.
            match change.live(k) {
                Ok(live) if live == change.from_text() => {}
                Ok(live) => return Ok(Applied::Skipped { live }),
                Err(e) => return Ok(Applied::failed(&e)),
            }
        }
        let before = known.map(|i| self.plan.entries[i].clone());
        let i = self.record(change, start, known)?;
        let outcome = change.apply(k);
        match (&outcome, before) {
            (Applied::Done { read_back }, _) => {
                let e = &mut self.plan.entries[i];
                if let Kind::Value { applied, .. } = &mut e.kind {
                    *applied = Some(read_back.clone());
                }
                e.state = State::Applied;
            }
            // A failed read-back may follow a write: the entry stays planned.
            (Applied::Failed { .. }, _) => {}
            (_, Some(before)) => self.plan.entries[i] = before,
            (_, None) => {
                self.plan.entries.remove(i);
            }
        }
        self.save()?;
        Ok(outcome)
    }

    /// Records a child right after the caller spawned it, synced. `false`: the child had already
    /// ended and nothing was recorded.
    ///
    /// # Errors
    /// When the child's start time cannot be read, so it could not be told from a later process,
    /// or the ledger cannot be written. The child is then the caller's to stop.
    pub fn child(&mut self, pid: i32, comm: &str, stop: Stop, k: &mut dyn Knobs) -> Result<bool, LedgerError> {
        if self.plan.restored {
            return Err(LedgerError::Closed(self.dir.clone()));
        }
        let start_time = match k.start_time(pid) {
            Ok(start) => start,
            Err(e) if sys::is_gone(&e) => return Ok(false),
            Err(source) => return Err(LedgerError::Io { path: format!("pid {pid}").into(), source }),
        };
        let kind = Kind::Child { pid, start_time, comm: comm.into(), stop };
        self.plan.entries.push(Entry { seq: self.next_seq(), state: State::Applied, kind });
        self.save()?;
        Ok(true)
    }

    /// Stops the children, then puts the values back, both last to first. A child is signalled
    /// only while its pid still has the recorded start time. A value is written back only while
    /// the live value is the one read back after the last write (for a planned entry, whose write
    /// may not have happened: the one it asked for, `to`); otherwise the entry is skipped with the
    /// live value. With `force` such an entry is written too, also in a ledger restored before.
    /// When no entry is left open the ledger is marked restored, and a later restore without
    /// `force` does nothing. A ledger of another boot ([`Plan::other_boot`]) writes nothing: its
    /// open entries are marked gone, `force` or not.
    ///
    /// # Errors
    /// When the ledger cannot be written. Every entry is handled all the same, and the first
    /// error is returned after the last; an entry whose state could not be saved is still open on
    /// disk, which a later restore finds as it stands (a value already back reads as restored),
    /// and the ledger is not marked restored.
    pub fn restore(&mut self, k: &mut dyn Knobs, force: bool) -> Result<Restore, LedgerError> {
        let mut out = Restore::default();
        if self.plan.restored && !force {
            return Ok(out);
        }
        out.other_boot = self.plan.other_boot(k);
        let mut failed = None;
        for children in [true, false] {
            for i in (0..self.plan.entries.len()).rev() {
                let e = &self.plan.entries[i];
                let due = e.state.is_open() || force && matches!(e.state, State::Skipped { .. });
                if !due || matches!(e.kind, Kind::Child { .. }) != children {
                    continue;
                }
                let state = match &e.kind {
                    _ if out.other_boot => State::Gone,
                    Kind::Value { change, applied, subject_start } => {
                        restore_value(change, applied.as_deref(), *subject_start, k, force)
                    }
                    Kind::Child { pid, start_time, stop, .. } => {
                        stop_child(*pid, *start_time, stop, k).unwrap_or_else(|e| state_of(&e))
                    }
                };
                self.plan.entries[i].state = state;
                if let Err(e) = self.save() {
                    failed.get_or_insert(e);
                }
                out.handled.push(self.plan.entries[i].clone());
            }
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if !self.plan.entries.iter().any(|e| e.state.is_open()) {
            let marker = self.dir.join(MARKER);
            write_synced(&marker, b"").map_err(io_at(&marker))?;
            self.sync_dir()?;
            self.plan.restored = true;
        }
        Ok(out)
    }
}

/// How long a child gets to disappear after `SIGKILL`.
const KILL_WAIT: Duration = Duration::from_secs(2);

/// Whether `pid` is still the process that started at `start`.
fn runs(pid: i32, start: u64, k: &mut dyn Knobs) -> io::Result<bool> {
    match k.start_time(pid) {
        Ok(live) => Ok(live == start),
        Err(e) if sys::is_gone(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

fn ended_within(pid: i32, start: u64, k: &mut dyn Knobs, wait: Duration) -> io::Result<bool> {
    let begun = Instant::now();
    loop {
        if !runs(pid, start, k)? {
            return Ok(true);
        }
        let left = wait.saturating_sub(begun.elapsed());
        if left.is_zero() {
            return Ok(false);
        }
        std::thread::sleep(left.min(Duration::from_millis(10)));
    }
}

/// `Gone` when the child had ended or its pid is another process now, `Restored` when a signal
/// ended it.
fn stop_child(pid: i32, start: u64, stop: &Stop, k: &mut dyn Knobs) -> io::Result<State> {
    if !runs(pid, start, k)? {
        return Ok(State::Gone);
    }
    for (signal, wait) in [(stop.signal, Duration::from_millis(stop.grace_ms)), (libc::SIGKILL, KILL_WAIT)] {
        k.signal(pid, signal)?;
        if ended_within(pid, start, k, wait)? {
            return Ok(State::Restored);
        }
    }
    Ok(State::Failed { errno: libc::ETIMEDOUT })
}

fn state_of(e: &io::Error) -> State {
    match Applied::failed(e) {
        Applied::Failed { errno } => State::Failed { errno },
        _ => State::Gone,
    }
}

fn restore_value(
    change: &Change,
    applied: Option<&str>,
    subject_start: Option<u64>,
    k: &mut dyn Knobs,
    force: bool,
) -> State {
    // An entry that was recorded and never completed may or may not have been written: what the
    // probe could have left is the value it asked for.
    let left = applied.map_or_else(|| change.to_text(), str::to_string);
    if let Some(tid) = change.tid() {
        match k.start_time(tid) {
            Ok(start) if Some(start) == subject_start => {}
            // Another thread carries the id now.
            Ok(_) => return State::Gone,
            Err(e) => return state_of(&e),
        }
    }
    let live = match change.live(k) {
        Ok(live) => live,
        Err(e) => return state_of(&e),
    };
    let from = change.from_text();
    if live == from {
        return State::Restored;
    }
    if !force && left != live {
        return State::Skipped { live };
    }
    match change.revert().apply_unchecked(k) {
        Applied::Done { read_back } if read_back == from => State::Restored,
        Applied::Done { read_back } => State::Skipped { live: read_back },
        Applied::Skipped { live } => State::Skipped { live },
        Applied::Gone => State::Gone,
        Applied::Refused { errno } | Applied::Failed { errno } => State::Failed { errno },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpuset::CpuSet;
    use crate::sys::{FakeIface, FakeIrq, FakeKnobs, FakeTask};

    /// A temporary directory the ledger trusts whatever the umask of the account is.
    fn tmpdir() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o755)).unwrap();
        tmp
    }

    fn set(s: &str) -> CpuSet {
        s.parse().unwrap()
    }

    /// Thread 7 on 0-3 and IRQs 30 and 31 on 0-3.
    fn host() -> FakeKnobs {
        let mut k = FakeKnobs::default();
        k.tasks.insert(7, FakeTask::new(100, set("0-3")));
        k.irqs.insert(30, FakeIrq { affinity: set("0-3"), managed: false });
        k.irqs.insert(31, FakeIrq { affinity: set("0-3"), managed: false });
        k
    }

    fn pin_thread() -> Change {
        Change::SetAffinity { tid: 7, from: set("0-3"), to: set("2") }
    }

    fn pin_irq(irq: u32, from: &str, to: &str) -> Change {
        Change::SetIrqAffinity { irq, from: set(from), to: set(to) }
    }

    fn states(plan: &Plan) -> Vec<State> {
        plan.entries.iter().map(|e| e.state.clone()).collect()
    }

    #[test]
    fn an_entry_whose_writer_died_before_the_change_is_restored_without_a_write() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let mut k = host();
        {
            let lock = Lock::take(tmp.path()).unwrap();
            let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
            ledger.record(&pin_thread(), Some(100), None).unwrap();
        }
        assert_eq!(states(&read(&dir).unwrap()), [State::Planned]);

        let lock = Lock::take(tmp.path()).unwrap();
        let mut ledger = Ledger::open(&dir, &lock).unwrap();
        let restore = ledger.restore(&mut k, false).unwrap();
        assert!(restore.clean());
        assert_eq!(k.log, [] as [&str; 0]);
        assert!(read(&dir).unwrap().restored);
    }

    #[test]
    fn a_ledger_whose_writer_died_after_the_change_is_restored_by_a_later_process() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let mut k = host();
        {
            let lock = Lock::take(tmp.path()).unwrap();
            let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
            assert_eq!(ledger.apply(&pin_thread(), &mut k).unwrap(), Applied::Done { read_back: "2".into() });
            // Died between the write and the completion of the entry.
            ledger.record(&pin_irq(30, "0-3", "2"), None, None).unwrap();
            k.irqs.get_mut(&30).unwrap().affinity = set("2");
        }
        let plan = read(&dir).unwrap();
        assert_eq!(states(&plan), [State::Applied, State::Planned]);
        assert!(!plan.restored);

        let lock = Lock::take(tmp.path()).unwrap();
        let mut ledger = Ledger::open(&dir, &lock).unwrap();
        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert_eq!(k.tasks[&7].affinity, set("0-3"));
        assert_eq!(k.irqs[&30].affinity, set("0-3"));
        assert_eq!(states(&read(&dir).unwrap()), [State::Restored, State::Restored]);
    }

    #[test]
    fn an_interface_change_is_on_disk_before_the_write_and_a_replaced_interface_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = FakeKnobs::default();
        k.ifaces.insert("lan0".into(), FakeIface { up: false, ..FakeIface::new(5) });
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        let (ifname, ifindex) = ("lan0".to_string(), 5);
        let changes = [
            Change::SetLinkUp { ifname: ifname.clone(), ifindex, from: false, to: true },
            Change::SetRing { ifname: ifname.clone(), ifindex, from: (512, 512), to: (256, 256) },
            Change::SetCoalesce { ifname: ifname.clone(), ifindex, from: 0, to: 50 },
        ];
        for c in &changes {
            assert!(matches!(ledger.apply(c, &mut k).unwrap(), Applied::Done { .. }));
        }
        // Every knob was written after its entry was saved: a writer that died here leaves them all.
        assert_eq!(states(&read(&dir).unwrap()), [State::Applied, State::Applied, State::Applied]);
        assert_eq!(k.log, ["set_link_up lan0 true", "set_ring lan0 256 256", "set_rx_usecs lan0 50"]);
        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert_eq!(k.ifaces["lan0"], FakeIface { up: false, ..FakeIface::new(5) });

        // A replaced interface (another index) is not written: its entry is Gone.
        let dir = tmp.path().join("b");
        let mut ledger = Ledger::create(&dir, &lock, "b", "test", &mut k).unwrap();
        ledger.apply(&changes[1], &mut k).unwrap();
        k.ifaces.get_mut("lan0").unwrap().index = 9;
        let writes = k.log.len();
        assert_eq!(
            states(&{
                ledger.restore(&mut k, false).unwrap();
                read(&dir).unwrap()
            }),
            [State::Gone]
        );
        assert_eq!(k.log.len(), writes);
    }

    #[test]
    fn a_value_someone_else_changed_is_skipped_and_reported_and_a_forced_restore_writes_it() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_irq(30, "0-3", "2"), &mut k).unwrap();
        k.irqs.get_mut(&30).unwrap().affinity = set("1");

        let restore = ledger.restore(&mut k, false).unwrap();
        assert!(!restore.clean());
        assert_eq!(restore.handled[0].state, State::Skipped { live: "1".into() });
        assert_eq!(k.irqs[&30].affinity, set("1"));
        // The ledger is closed all the same.
        assert!(read(&dir).unwrap().restored);

        assert!(ledger.restore(&mut k, true).unwrap().clean());
        assert_eq!(k.irqs[&30].affinity, set("0-3"));
    }

    #[test]
    fn a_value_the_system_cut_down_is_still_restored() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        k.tasks.get_mut(&7).unwrap().cgroup = Some(set("0-3"));
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        let asked = Change::SetAffinity { tid: 7, from: set("0-3"), to: set("2-5") };
        assert_eq!(ledger.apply(&asked, &mut k).unwrap(), Applied::Done { read_back: "2-3".into() });

        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert_eq!(k.tasks[&7].affinity, set("0-3"));
    }

    #[test]
    fn values_go_back_last_to_first_and_a_knob_written_twice_goes_back_to_its_first_value() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_irq(30, "0-3", "2"), &mut k).unwrap();
        ledger.apply(&pin_irq(31, "0-3", "2"), &mut k).unwrap();
        ledger.apply(&pin_irq(30, "2", "3"), &mut k).unwrap();
        assert_eq!(ledger.plan().entries.len(), 2);

        k.log.clear();
        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert_eq!(k.log, ["set_irq_affinity 31 0-3", "set_irq_affinity 30 0-3"]);
    }

    #[test]
    fn a_thread_id_another_thread_carries_now_is_not_written() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_thread(), &mut k).unwrap();
        k.tasks.insert(7, FakeTask::new(999, set("2")));

        k.log.clear();
        let restore = ledger.restore(&mut k, true).unwrap();
        assert_eq!(restore.handled[0].state, State::Gone);
        assert_eq!(k.log, [] as [&str; 0]);
    }

    #[test]
    fn a_restored_ledger_restores_nothing_twice_and_takes_no_entry() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_thread(), &mut k).unwrap();
        ledger.restore(&mut k, false).unwrap();

        // Someone sets the old probe value again; a second restore must not touch it.
        k.tasks.get_mut(&7).unwrap().affinity = set("2");
        k.log.clear();
        let mut again = Ledger::open(&dir, &lock).unwrap();
        assert_eq!(again.restore(&mut k, false).unwrap(), Restore::default());
        assert_eq!(again.restore(&mut k, true).unwrap(), Restore::default());
        assert_eq!(k.log, [] as [&str; 0]);
        assert!(matches!(again.apply(&pin_irq(30, "0-3", "2"), &mut k), Err(LedgerError::Closed(_))));
    }

    #[test]
    fn a_change_that_was_not_written_leaves_no_entry_to_restore() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        // The caller's `from` is stale: someone else's value stands.
        k.irqs.get_mut(&30).unwrap().affinity = set("1");
        assert_eq!(ledger.apply(&pin_irq(30, "0-3", "2"), &mut k).unwrap(), Applied::Skipped { live: "1".into() });
        assert_eq!(read(&dir).unwrap().entries, []);
        k.irqs.get_mut(&31).unwrap().managed = true;
        assert_eq!(ledger.apply(&pin_irq(31, "0-3", "2"), &mut k).unwrap(), Applied::Refused { errno: libc::EIO });
        assert_eq!(read(&dir).unwrap().entries, []);
    }

    const TERM: Stop = Stop { signal: libc::SIGTERM, grace_ms: 0 };

    #[test]
    fn children_are_stopped_before_values_are_restored_also_by_a_later_process() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let mut k = host();
        k.tasks.insert(40, FakeTask::new(500, set("0-3")));
        {
            let lock = Lock::take(tmp.path()).unwrap();
            let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
            ledger.apply(&pin_irq(30, "0-3", "2"), &mut k).unwrap();
            assert!(ledger.child(40, "hog", TERM, &mut k).unwrap());
            ledger.apply(&pin_thread(), &mut k).unwrap();
        }
        k.log.clear();
        let lock = Lock::take(tmp.path()).unwrap();
        let mut ledger = Ledger::open(&dir, &lock).unwrap();
        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert_eq!(k.log, ["signal 40 15", "set_affinity 7 0-3", "set_irq_affinity 30 0-3"]);
    }

    #[test]
    fn a_pid_another_process_carries_now_is_not_signalled() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        k.tasks.insert(40, FakeTask::new(500, set("0-3")));
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.child(40, "hog", TERM, &mut k).unwrap();
        k.tasks.insert(40, FakeTask::new(999, set("0-3")));

        let restore = ledger.restore(&mut k, true).unwrap();
        assert_eq!(restore.handled[0].state, State::Gone);
        assert_eq!(k.log, [] as [&str; 0]);
        assert!(k.tasks.contains_key(&40));
    }

    #[test]
    fn a_child_that_outlives_its_signal_is_killed() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        k.tasks.insert(40, FakeTask { ignores_signals: true, ..FakeTask::new(500, set("0-3")) });
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.child(40, "hog", TERM, &mut k).unwrap();

        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert_eq!(k.log, ["signal 40 15", "signal 40 9"]);
    }

    #[test]
    fn a_second_holder_of_the_lock_is_refused() {
        let tmp = tmpdir();
        let first = Lock::take(tmp.path()).unwrap();
        assert!(matches!(Lock::take(tmp.path()), Err(LedgerError::Busy(_))));
        drop(first);
        Lock::take(tmp.path()).unwrap();
    }

    #[test]
    fn the_ledger_lock_is_closed_to_other_accounts() {
        let tmp = tmpdir();
        let mode = |p: &Path| fs::metadata(p).unwrap().mode() & 0o777;
        let lock = tmp.path().join(LOCK);
        drop(Lock::take(tmp.path()).unwrap());
        assert_eq!(mode(&lock), 0o600, "a new lock");
        // A lock an earlier build made is corrected.
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o644)).unwrap();
        drop(Lock::take(tmp.path()).unwrap());
        assert_eq!(mode(&lock), 0o600, "an existing lock");
    }

    #[test]
    fn a_restore_handles_every_entry_when_a_ledger_write_fails() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_irq(30, "0-3", "2"), &mut k).unwrap();
        ledger.apply(&pin_irq(31, "0-3", "2"), &mut k).unwrap();
        // A directory where the ledger writes its temporary file: every save fails.
        fs::create_dir(dir.join("plan.json.tmp")).unwrap();

        assert!(matches!(ledger.restore(&mut k, false), Err(LedgerError::Io { .. })));
        assert_eq!(k.irqs[&30].affinity, set("0-3"));
        assert_eq!(k.irqs[&31].affinity, set("0-3"));
        assert!(!dir.join(MARKER).exists(), "a ledger that could not be saved is not marked restored");

        // The next restore finds both values back and closes the ledger.
        fs::remove_dir(dir.join("plan.json.tmp")).unwrap();
        assert!(ledger.restore(&mut k, false).unwrap().clean());
        assert!(read(&dir).unwrap().restored);
    }

    #[test]
    fn a_planned_entry_is_written_back_only_over_the_value_it_planned() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        // Recorded, and the writer died before or after the write: the knob may hold `from`, `to`,
        // or what someone else set since.
        ledger.record(&pin_irq(30, "0-3", "2"), None, None).unwrap();
        k.irqs.get_mut(&30).unwrap().affinity = set("1");

        let restore = ledger.restore(&mut k, false).unwrap();
        assert_eq!(restore.handled[0].state, State::Skipped { live: "1".into() });
        assert_eq!(k.irqs[&30].affinity, set("1"));
        assert_eq!(k.log, [] as [&str; 0]);

        assert!(ledger.restore(&mut k, true).unwrap().clean());
        assert_eq!(k.irqs[&30].affinity, set("0-3"));
    }

    #[test]
    fn a_ledger_of_another_boot_is_not_restored() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        k.boot = "boot-1".into();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_irq(30, "0-3", "2"), &mut k).unwrap();
        ledger.apply(&pin_thread(), &mut k).unwrap();
        assert!(!read(&dir).unwrap().other_boot(&mut k));

        // The host rebooted; the same numbers now mean other things.
        k.boot = "boot-2".into();
        k.log.clear();
        let mut ledger = Ledger::open(&dir, &lock).unwrap();
        assert!(ledger.plan().other_boot(&mut k));
        for force in [false, true] {
            let restore = ledger.restore(&mut k, force).unwrap();
            assert!(restore.other_boot);
            assert_eq!(k.log, [] as [&str; 0], "nothing written, force {force}");
        }
        assert_eq!(k.irqs[&30].affinity, set("2"));
        assert_eq!(k.tasks[&7].affinity, set("2"));
        assert_eq!(states(&read(&dir).unwrap()), [State::Gone, State::Gone]);
    }

    #[test]
    fn a_ledger_with_an_entry_of_an_unknown_kind_is_refused_and_stays_unrestored() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        let mut ledger = Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        ledger.apply(&pin_thread(), &mut k).unwrap();
        let plan = dir.join(PLAN);
        let text = fs::read_to_string(&plan).unwrap();
        assert!(text.contains(r#""kind": "value""#));
        fs::write(&plan, text.replace(r#""kind": "value""#, r#""kind": "action""#)).unwrap();

        assert!(matches!(Ledger::open(&dir, &lock), Err(LedgerError::Format { .. })));
        assert!(!dir.join(MARKER).exists());
    }

    #[test]
    fn a_ledger_others_can_write_is_not_read() {
        let tmp = tmpdir();
        let dir = tmp.path().join("a");
        let lock = Lock::take(tmp.path()).unwrap();
        let mut k = host();
        Ledger::create(&dir, &lock, "a", "test", &mut k).unwrap();
        fs::set_permissions(dir.join(PLAN), fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(read(&dir), Err(LedgerError::Untrusted { .. })));
    }
}
