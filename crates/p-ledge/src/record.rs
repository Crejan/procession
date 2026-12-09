//! The record (`SPEC.md` section 6, `adr/record-is-a-chain-of-raw-lines.md`): a file of JSON
//! lines, each entry carrying the hash of the line before it.
//!
//! The hash of an entry is SHA-256 over the bytes of its line as they are in
//! the file, without the `\n`; nothing is re-serialised. `pledge serve` holds
//! an exclusive lock on the file and is its only writer. An entry is flushed
//! (`fdatasync`) before the signature it describes is handed over.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use p_act::Timestamp;
use ring::digest;
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::shared::event_entry;

/// How long entries are kept: a year.
pub const KEEP_SECONDS: i64 = 365 * 24 * 3600;

/// `sha256:<hex>` of `bytes`.
#[must_use]
pub fn hash_line(bytes: &[u8]) -> String {
    let mut text = String::from("sha256:");
    for byte in digest::digest(&digest::SHA256, bytes).as_ref() {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// What opening the record found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// Bytes of an unfinished last line that were cut off.
    pub repaired_bytes: Option<u64>,
    /// Entries removed from the start for being older than a year.
    pub trimmed: Option<Trimmed>,
}

/// Entries removed from the start.
#[derive(Debug, PartialEq, Eq)]
pub struct Trimmed {
    /// How many.
    pub count: u64,
    /// The `seq` of the last one removed.
    pub through_seq: u64,
    /// The `time` of the last one removed.
    pub through_time: String,
}

impl Trimmed {
    /// The members of the `trimmed` event.
    #[must_use]
    pub fn members(&self) -> Value {
        json!({"count": self.count, "through_seq": self.through_seq, "through_time": self.through_time})
    }
}

/// The end of the chain: what the next entry follows.
#[derive(Clone, Default)]
struct Tip {
    seq: u64,
    hash: Option<String>,
}

impl Tip {
    /// The last of the whole lines in `bytes`.
    fn of(bytes: &[u8]) -> Self {
        let mut lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
        lines.pop(); // after the final newline, or an unfinished line
        lines.last().map_or_else(Self::default, |last| Self {
            seq: field(last, "seq").and_then(|v| v.as_u64()).unwrap_or(lines.len() as u64),
            hash: Some(hash_line(last)),
        })
    }

    /// The line of `entry` as the next one, newline and all; from then on it is the last.
    fn line(&mut self, now: Timestamp, entry: Value) -> Result<Vec<u8>> {
        let Value::Object(mut members) = entry else {
            return Err(Error::Refused("a record entry is an object".into()));
        };
        members.insert("schema_version".into(), 1.into());
        members.insert("seq".into(), (self.seq + 1).into());
        // The time is the clock's, as it said (read under the lock that orders entries, `Shared::append`): never changed here.
        // What orders the record is `seq` and `prev`; a time earlier than the entry before is reported by `read_and_verify`
        // as a clock notice, not as a break.
        members.insert("time".into(), now.to_string().into());
        members.insert("prev".into(), self.hash.clone().map_or(Value::Null, Value::String));
        let mut line = serde_json::to_vec(&Value::Object(members)).map_err(|e| Error::Refused(e.to_string()))?;
        *self = Self { seq: self.seq + 1, hash: Some(hash_line(&line)) };
        line.push(b'\n');
        Ok(line)
    }
}

/// The record, open for appending.
pub struct Record {
    path: PathBuf,
    file: Box<dyn Sink>,
    tip: Tip,
}

/// Where entries are written: a file, or in a test something that fails.
trait Sink: Send {
    /// Writes `bytes` and flushes them to disk.
    fn write_durably(&mut self, bytes: &[u8]) -> std::io::Result<()>;
}

impl Sink for File {
    fn write_durably(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.write_all(bytes)?;
        self.sync_data()
    }
}

/// How long opening waits for the lock before it says another `pledge serve` has it.
///
/// A lock (`flock`) belongs to the open file, not to a process: a child started
/// with `fork` (every `ssh-keygen` pledge runs) holds it too until it execs, and
/// so does one started just before a stop. Waiting a moment lets those go; a real
/// second `pledge serve` holds it for as long as it runs and is refused after the wait.
pub const LOCK_WAIT: Duration = Duration::from_secs(2);

/// What a failed `flock` means.
#[derive(Debug, PartialEq, Eq)]
enum LockFailure {
    /// Somebody holds it (`EWOULDBLOCK`): worth waiting for.
    Held,
    /// A signal came in: try again at once.
    Interrupted,
    /// Anything else (`ENOLCK`, `EOPNOTSUPP`, ...): this will not go away by waiting.
    Unsupported,
}

fn classify(errno: Option<i32>) -> LockFailure {
    match errno {
        Some(e) if e == libc::EWOULDBLOCK || e == libc::EAGAIN => LockFailure::Held,
        Some(libc::EINTR) => LockFailure::Interrupted,
        _ => LockFailure::Unsupported,
    }
}

fn lock(file: &File, path: &Path, until: Instant) -> Result<()> {
    loop {
        // SAFETY: the descriptor is open for the lifetime of `file`.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        match classify(error.raw_os_error()) {
            LockFailure::Interrupted => {}
            LockFailure::Held => {
                if Instant::now() >= until {
                    return Err(Error::Locked(path.to_owned()));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            LockFailure::Unsupported => {
                return Err(Error::Io {
                    context: format!(
                        "the file system of {} does not support the lock (flock) that keeps a second pledge serve out of the record; put the state directory on a local file system",
                        path.display()
                    ),
                    source: error,
                });
            }
        }
    }
}

/// Whether `path` now names the file open as `file`.
fn is_at(file: &File, path: &Path) -> Result<bool> {
    match (file.metadata(), fs::metadata(path)) {
        (Ok(open), Ok(named)) => Ok((open.dev(), open.ino()) == (named.dev(), named.ino())),
        (Ok(_), Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        (Err(e), _) | (_, Err(e)) => Err(Error::io(format!("looking at {}", path.display()))(e)),
    }
}

/// Opens (creating it) and locks the file at `path`. A trim puts a new file there; the lock counts only on the file
/// that is there, so another one is let go and `path` opened again, all within `wait`.
fn open_locked(path: &Path, wait: Duration) -> Result<File> {
    let until = Instant::now() + wait;
    loop {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)
            .map_err(Error::io(format!("opening {}", path.display())))?;
        lock(&file, path, until)?;
        if is_at(&file, path)? {
            return Ok(file);
        }
        if Instant::now() >= until {
            return Err(Error::Locked(path.to_owned()));
        }
    }
}

fn field(line: &[u8], name: &str) -> Option<Value> {
    p_ermit::json::from_slice::<Map<String, Value>>(line).ok()?.remove(name)
}

/// The entries at the start of `bytes` that are older than a year before `now`, and how many bytes they are.
fn old_entries(bytes: &[u8], now: Timestamp) -> Option<(Trimmed, usize)> {
    let lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
    let cutoff = now.unix() - KEEP_SECONDS;
    let old = lines
        .iter()
        .take_while(|line| {
            field(line, "time")
                .and_then(|t| t.as_str().and_then(|t| t.parse::<Timestamp>().ok()))
                .is_some_and(|t| t.unix() < cutoff)
        })
        .count();
    let last_removed = lines[old.checked_sub(1)?];
    let trimmed = Trimmed {
        count: old as u64,
        through_seq: field(last_removed, "seq").and_then(|v| v.as_u64()).unwrap_or(0),
        through_time: field(last_removed, "time").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
    };
    Some((trimmed, lines[..old].iter().map(|line| line.len() + 1).sum()))
}

/// If the record at `path`, whose content is `bytes`, has an unfinished last line or, at its start, entries older than
/// a year before `now`: puts a new file in its place that holds neither, the rest byte for byte, and after it the
/// entries `repaired` and `trimmed`, which follow `tip` and move it. On an error the record and `tip` are as they were.
///
/// The new file is locked, whole and synced before the rename, the directory after it: whatever a crash leaves at `path`
/// is the old file or a new one that says what it does not hold.
fn rewrite(path: &Path, bytes: &[u8], tip: &mut Tip, now: Timestamp, wait: Duration) -> Result<Option<(Opened, File)>> {
    let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let cut = (bytes.len() - end) as u64;
    let old = old_entries(&bytes[..end], now);
    if cut == 0 && old.is_none() {
        return Ok(None);
    }
    let (trimmed, start) = old.map_or((None, 0), |(trimmed, len)| (Some(trimmed), len));
    let opened = Opened { repaired_bytes: (cut > 0).then_some(cut), trimmed };
    let (mut content, mut after) = (bytes[start..end].to_vec(), tip.clone());
    if let Some(bytes) = opened.repaired_bytes {
        content.extend(after.line(now, event_entry("repaired", json!({"dropped_bytes": bytes})))?);
    }
    if let Some(trimmed) = &opened.trimmed {
        content.extend(after.line(now, event_entry("trimmed", trimmed.members()))?);
    }
    let temp = path.with_extension("jsonl.new");
    // Locked before the rename, so that no second pledge serve can take the new file first.
    let mut out = open_locked(&temp, wait)?;
    out.set_len(0)
        .and_then(|()| out.write_all(&content))
        .and_then(|()| out.sync_all())
        .map_err(Error::io("writing the record anew"))?;
    fs::rename(&temp, path).map_err(Error::io("writing the record anew"))?;
    // The rename made durable before anything is appended to the new file; best effort, it is the record already.
    if let Some(dir) = path.parent() {
        let _ = File::open(dir).and_then(|dir| dir.sync_all());
    }
    *tip = after;
    Ok(Some((opened, out)))
}

impl Record {
    /// Opens (creating it, mode 0600) and locks the record at `path`; cuts
    /// off an unfinished last line; removes entries older than a year before
    /// `now` from the start; the next entry follows the last one, kept or
    /// removed. What was cut off and removed the record then says itself, in
    /// the entries `repaired` and `trimmed`: the caller appends neither.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`] if another process holds it, [`Error::Io`].
    pub fn open(path: &Path, now: Timestamp) -> Result<(Self, Opened)> {
        Self::open_waiting(path, now, LOCK_WAIT)
    }

    /// As [`open`](Self::open), waiting at most `wait` for the lock.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open).
    pub fn open_waiting(path: &Path, now: Timestamp, wait: Duration) -> Result<(Self, Opened)> {
        let mut file = open_locked(path, wait)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(Error::io(format!("reading {}", path.display())))?;
        // The last line counts also where it is removed.
        let mut tip = Tip::of(&bytes);
        let mut opened = Opened::default();
        if let Some((done, new)) = rewrite(path, &bytes, &mut tip, now, wait)? {
            (opened, file) = (done, new);
        }
        Ok((Self { path: path.to_owned(), file: Box::new(file), tip }, opened))
    }

    /// Removes entries older than a year before `now` from the start, and cuts off what an append that failed left at
    /// the end, as [`open`](Self::open) does. The entries kept stay as they are and the next one follows the last.
    ///
    /// # Errors
    ///
    /// [`Error::Io`]; the record is then as it was.
    pub fn trim(&mut self, now: Timestamp) -> Result<Option<Trimmed>> {
        let bytes = fs::read(&self.path).map_err(Error::io(format!("reading {}", self.path.display())))?;
        let Some((done, file)) = rewrite(&self.path, &bytes, &mut self.tip, now, LOCK_WAIT)? else { return Ok(None) };
        self.file = Box::new(file);
        Ok(done.trimmed)
    }

    /// A record whose writes always fail, to test what happens then.
    #[cfg(test)]
    pub(crate) fn failing() -> Self {
        struct Broken;
        impl Sink for Broken {
            fn write_durably(&mut self, _: &[u8]) -> std::io::Result<()> {
                Err(std::io::Error::other("disk full"))
            }
        }
        Self { path: PathBuf::from("/nonexistent"), file: Box::new(Broken), tip: Tip::default() }
    }

    /// From now on entries are written and not flushed, for a test that judges time and not the disk.
    #[cfg(test)]
    pub(crate) fn unflushed(&mut self) {
        struct Unflushed(File);
        impl Sink for Unflushed {
            fn write_durably(&mut self, bytes: &[u8]) -> std::io::Result<()> {
                self.0.write_all(bytes)
            }
        }
        let file = fs::OpenOptions::new().append(true).open(&self.path).expect("the record");
        self.file = Box::new(Unflushed(file));
    }

    /// From now on, an entry of `type` `request` (the ending of a request) is written only when `gate` lets it pass.
    #[cfg(test)]
    pub(crate) fn gate_requests(&mut self, gate: crate::testing::Gate) {
        struct Gated(Box<dyn Sink>, crate::testing::Gate);
        impl Sink for Gated {
            fn write_durably(&mut self, bytes: &[u8]) -> std::io::Result<()> {
                if bytes.windows(16).any(|w| w == b"\"type\":\"request\"") {
                    self.1.pass();
                }
                self.0.write_durably(bytes)
            }
        }
        let inner = std::mem::replace(&mut self.file, Self::failing().file);
        self.file = Box::new(Gated(inner, gate));
    }

    /// Appends one entry and flushes it to disk. `entry` holds the members
    /// of its `type` (and the type itself as `type`); `schema_version`,
    /// `seq`, `time` and `prev` are added here.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the entry could not be written and flushed. Nothing
    /// may then be signed for it.
    pub fn append(&mut self, now: Timestamp, entry: Value) -> Result<()> {
        self.append_line(now, entry).map(|_| ())
    }

    /// [`Record::append`], and the line as it was written (with its `\n`).
    ///
    /// # Errors
    ///
    /// As [`Record::append`].
    pub fn append_line(&mut self, now: Timestamp, entry: Value) -> Result<Vec<u8>> {
        let mut tip = self.tip.clone();
        let line = tip.line(now, entry)?;
        self.file.write_durably(&line).map_err(Error::io(format!("writing {}", self.path.display())))?;
        self.tip = tip;
        Ok(line)
    }

    /// The `seq` of the last entry written; 0 where there is none.
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        self.tip.seq
    }
}

/// A place where the chain does not hold.
#[derive(Debug, PartialEq, Eq)]
pub struct Break {
    /// The 1-based line.
    pub line: usize,
    /// What is wrong with it.
    pub problem: String,
}

/// What reading the record found.
#[derive(Debug, Default)]
pub struct Report {
    /// The entries that are valid JSON objects, in order.
    pub entries: Vec<Value>,
    /// Where the chain does not hold.
    pub breaks: Vec<Break>,
    /// `Some(seq)` if earlier entries were removed (the first `seq` is above 1).
    pub starts_at: Option<u64>,
    /// Entries whose time is earlier than the entry before: the clock went back. Not a break (the order is `seq` and
    /// `prev`), only a notice.
    pub clock_back: Vec<ClockBack>,
}

/// An entry written after the clock went back.
#[derive(Debug, PartialEq, Eq)]
pub struct ClockBack {
    /// The 1-based line.
    pub line: usize,
    /// The entry's `seq`.
    pub seq: u64,
    /// By how many seconds its time is earlier than the entry before.
    pub seconds: i64,
}

/// Reads and verifies the record without needing `pledge serve`. Reading goes
/// on after a break so that one break does not hide the rest. An unfinished
/// last line is ignored.
///
/// # Errors
///
/// [`Error::Io`] if the file cannot be read.
pub fn read_and_verify(path: &Path) -> Result<Report> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(Error::io(format!("reading {}", path.display()))(e)),
    };
    let mut report = Report::default();
    let mut previous: Option<(u64, String, Option<Timestamp>)> = None;
    let mut lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
    lines.pop(); // empty, or an unfinished line
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let mut note = |problem: &str| report.breaks.push(Break { line: number, problem: problem.to_owned() });
        let members = match p_ermit::json::parse_slice(line) {
            Ok(Value::Object(members)) => members,
            // A repeated key is read back as a failure, never as its first or its last value.
            Err(e @ p_ermit::json::JsonError::DuplicateKey { .. }) => {
                note(&e.to_string());
                previous = None;
                continue;
            }
            _ => {
                note("not a JSON object");
                previous = None;
                continue;
            }
        };
        let seq = members.get("seq").and_then(Value::as_u64);
        let time = members.get("time").and_then(Value::as_str).and_then(|t| t.parse::<Timestamp>().ok());
        let prev = members.get("prev");
        match (&previous, seq) {
            (None, Some(seq)) if report.entries.is_empty() => {
                if seq > 1 {
                    report.starts_at = Some(seq);
                }
            }
            (Some((last_seq, last_hash, last_time)), Some(seq)) => {
                if seq != last_seq + 1 {
                    note("seq does not follow the one before");
                }
                if prev.and_then(Value::as_str) != Some(last_hash.as_str()) {
                    note("prev does not match the hash of the line before");
                }
                if let (Some(then), Some(now)) = (last_time, time)
                    && now < *then
                {
                    report.clock_back.push(ClockBack { line: number, seq, seconds: then.unix() - now.unix() });
                }
            }
            (_, None) => note("no seq"),
            (None, Some(_)) => note("follows a line that could not be read"),
        }
        previous = seq.map(|seq| (seq, hash_line(line), time));
        report.entries.push(Value::Object(members));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::TestDir;

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_unix(secs).expect("time")
    }

    const NOW: i64 = 1_800_000_000;

    fn entries(path: &Path) -> Report {
        read_and_verify(path).expect("reads")
    }

    fn events(report: &Report) -> Vec<&str> {
        report.entries.iter().map(|e| e["event"].as_str().unwrap_or("")).collect()
    }

    #[test]
    fn entries_form_a_chain_over_their_own_bytes() {
        let dir = TestDir::new("record-chain");
        let path = dir.path().join("record.jsonl");
        let (mut record, opened) = Record::open(&path, at(NOW)).expect("open");
        assert_eq!(opened, Opened::default());
        record.append(at(NOW), json!({"type":"event","event":"started"})).expect("append");
        record.append(at(NOW + 1), json!({"type":"signing-request","result":"approved"})).expect("append");
        let text = fs::read_to_string(&path).expect("read");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let first: Value = serde_json::from_str(lines[0]).expect("json");
        let second: Value = serde_json::from_str(lines[1]).expect("json");
        assert_eq!((first["seq"].as_u64(), first["prev"].is_null()), (Some(1), true));
        assert_eq!(second["prev"], hash_line(lines[0].as_bytes()));
        assert_eq!(second["time"], at(NOW + 1).to_string());
        assert_eq!(second["schema_version"], 1);
        let report = entries(&path);
        assert!(report.breaks.is_empty(), "{:?}", report.breaks);
        assert_eq!(report.entries.len(), 2);
        assert_eq!(report.starts_at, None);
    }

    #[test]
    fn a_changed_removed_or_swapped_line_breaks_the_chain() {
        let dir = TestDir::new("record-break");
        let path = dir.path().join("record.jsonl");
        let (mut record, _) = Record::open(&path, at(NOW)).expect("open");
        for i in 0..4 {
            record.append(at(NOW + i), json!({"type":"event","n":i})).expect("append");
        }
        drop(record);
        let text = fs::read_to_string(&path).expect("read");
        let lines: Vec<&str> = text.lines().collect();
        let write = |lines: &[String]| {
            fs::write(&path, lines.join("\n") + "\n").expect("write");
            entries(&path).breaks
        };
        let mut changed: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
        changed[1] = changed[1].replace("\"n\":1", "\"n\":9");
        assert_eq!(write(&changed).iter().map(|b| b.line).collect::<Vec<_>>(), [3], "the line after a changed one");
        let mut removed: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
        removed.remove(1);
        assert!(!write(&removed).is_empty());
        let mut swapped: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
        swapped.swap(1, 2);
        assert!(!write(&swapped).is_empty());
        let mut garbage: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
        garbage[2] = "not json".into();
        let breaks = write(&garbage);
        assert!(breaks.iter().any(|b| b.line == 3 && b.problem == "not a JSON object"));
        assert!(breaks.iter().any(|b| b.line == 4), "reading goes on after a break");
    }

    #[test]
    fn a_second_writer_is_refused_and_reopening_continues_the_chain() {
        let dir = TestDir::new("record-lock");
        let path = dir.path().join("record.jsonl");
        let (mut record, _) = Record::open(&path, at(NOW)).expect("open");
        record.append(at(NOW), json!({"type":"event"})).expect("append");
        assert!(matches!(Record::open_waiting(&path, at(NOW), std::time::Duration::ZERO), Err(Error::Locked(_))));
        drop(record);
        let (mut again, _) = Record::open(&path, at(NOW)).expect("reopen");
        again.append(at(NOW + 5), json!({"type":"event"})).expect("append");
        let report = entries(&path);
        assert!(report.breaks.is_empty());
        assert_eq!(report.entries[1]["seq"], 2);
    }

    #[test]
    fn an_unfinished_last_line_is_cut_off_and_reported() {
        let dir = TestDir::new("record-torn");
        let path = dir.path().join("record.jsonl");
        let (mut record, _) = Record::open(&path, at(NOW)).expect("open");
        record.append(at(NOW), json!({"type":"event"})).expect("append");
        drop(record);
        let mut file = OpenOptions::new().append(true).open(&path).expect("open");
        file.write_all(b"{\"seq\":2,\"tim").expect("write");
        drop(file);
        assert!(entries(&path).breaks.is_empty(), "a reader ignores it");
        let (mut record, opened) = Record::open(&path, at(NOW)).expect("open");
        assert_eq!(opened.repaired_bytes, Some(13));
        record.append(at(NOW + 1), json!({"type":"event","event":"after"})).expect("append");
        let report = entries(&path);
        assert!(report.breaks.is_empty(), "{:?}", report.breaks);
        assert_eq!(events(&report), ["", "repaired", "after"]);
        assert_eq!(report.entries[1]["dropped_bytes"], 13);
    }

    #[test]
    fn entries_older_than_a_year_go_from_the_start_without_rehashing() {
        let dir = TestDir::new("record-trim");
        let path = dir.path().join("record.jsonl");
        let (mut record, _) = Record::open(&path, at(NOW - 2 * KEEP_SECONDS)).expect("open");
        record.append(at(NOW - 2 * KEEP_SECONDS), json!({"type":"event"})).expect("append");
        record.append(at(NOW - KEEP_SECONDS - 10), json!({"type":"event"})).expect("append");
        record.append(at(NOW - 100), json!({"type":"event"})).expect("append");
        record.append(at(NOW - 50), json!({"type":"event"})).expect("append");
        drop(record);
        let before: Vec<String> = fs::read_to_string(&path).expect("read").lines().map(str::to_owned).collect();
        let (mut record, opened) = Record::open(&path, at(NOW)).expect("open");
        assert_eq!(
            opened.trimmed,
            Some(Trimmed { count: 2, through_seq: 2, through_time: at(NOW - KEEP_SECONDS - 10).to_string() })
        );
        let after: Vec<String> = fs::read_to_string(&path).expect("read").lines().map(str::to_owned).collect();
        assert_eq!(after[..2], before[2..], "the lines kept are the lines they were");
        record.append(at(NOW), json!({"type":"event","event":"after"})).expect("append");
        let report = entries(&path);
        assert!(report.breaks.is_empty(), "{:?}", report.breaks);
        assert_eq!(report.starts_at, Some(3));
        assert_eq!(events(&report), ["", "", "trimmed", "after"]);
        assert!(
            matches!(Record::open_waiting(&path, at(NOW), std::time::Duration::ZERO), Err(Error::Locked(_))),
            "the new file is locked"
        );
    }

    #[test]
    fn a_trim_while_serving_removes_old_entries_and_the_next_entry_follows_in_the_new_file() {
        let rig = crate::testing::Rig::new([]);
        {
            let mut record = rig.shared.record.lock().expect("lock");
            for time in [NOW - 2 * KEEP_SECONDS, NOW - KEEP_SECONDS - 10, NOW - 100] {
                record.append(at(time), json!({"type":"event"})).expect("append");
            }
        }
        rig.shared.trim_record();
        rig.shared.event("after", json!({}));
        let report = entries(&rig.dir.path().join("record.jsonl"));
        assert!(report.breaks.is_empty(), "{:?}", report.breaks);
        assert_eq!(report.starts_at, Some(3));
        let events: Vec<&Value> = report.entries.iter().map(|e| &e["event"]).collect();
        assert_eq!(events, [&Value::Null, &json!("trimmed"), &json!("after")]);
        assert_eq!((&report.entries[1]["count"], &report.entries[1]["through_seq"]), (&json!(2), &json!(2)));
    }

    /// How many descriptors of this process are open on the file `(dev, ino)`, counting only files that still have a
    /// name (`unlinked` false) or only files that have none (`unlinked` true). Every test of the process has its files
    /// open here, and the file system gives a number that is free again to the next file made: a file of another test
    /// can have the number of one that was unlinked. A file with a name is never the unlinked one.
    ///
    /// The descriptors are looked at by their number (`fstat`), not through `/dev/fd/<n>`: macOS gives the device of
    /// `/dev/fd` there.
    #[allow(clippy::useless_conversion)] // `st_dev` is 32 bits wide on macOS
    fn descriptors_on((dev, ino): (u64, u64), unlinked: bool) -> usize {
        fs::read_dir("/dev/fd")
            .expect("descriptors")
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<libc::c_int>().ok())
            .filter(|fd| {
                let mut stat: libc::stat = unsafe { std::mem::zeroed() };
                // SAFETY: `fstat` writes the `stat` it is given; a number that is no descriptor (the directory just
                // read, or one closed since) makes it fail.
                let seen = unsafe { libc::fstat(*fd, &mut stat) } == 0;
                seen && (stat.st_mode & libc::S_IFMT) == libc::S_IFREG
                    && (u64::try_from(stat.st_dev).ok(), u64::try_from(stat.st_ino).ok()) == (Some(dev), Some(ino))
                    && (stat.st_nlink == 0) == unlinked
            })
            .count()
    }

    #[test]
    fn a_second_serve_never_writes_to_an_unlinked_record() {
        const WAIT: Duration = Duration::from_secs(60);
        let dir = TestDir::new("record-unlinked");
        let path = dir.path().join("record.jsonl");
        let (mut first, _) = Record::open(&path, at(NOW)).expect("open");
        first.append(at(NOW), json!({"type":"event","event":"old"})).expect("append");
        let at_path = || fs::metadata(&path).map(|meta| (meta.dev(), meta.ino())).expect("the record");
        let old = at_path();
        std::thread::scope(|scope| {
            let second = scope.spawn(|| Record::open_waiting(&path, at(NOW), WAIT).expect("open after the first").0);
            let until = Instant::now() + WAIT;
            while descriptors_on(old, false) < 2 {
                assert!(Instant::now() < until, "the second opens the record as it is before the trim");
                std::thread::yield_now();
            }
            let later = at(NOW + KEEP_SECONDS + 1);
            first.trim(later).expect("trim").expect("the old entry is removed");
            first.append(later, json!({"type":"event","event":"first"})).expect("append");
            drop(first);
            let mut second = second.join().expect("the second");
            assert_eq!(
                (descriptors_on(old, true), descriptors_on(at_path(), false)),
                (0, 1),
                "the file open is at the path"
            );
            second.append(later, json!({"type":"event","event":"second"})).expect("append");
        });
        let report = entries(&path);
        assert!(report.breaks.is_empty(), "{:?}", report.breaks);
        assert_eq!(events(&report), ["trimmed", "first", "second"]);
    }

    #[test]
    fn a_start_that_removes_every_entry_still_says_that_entries_were_removed() {
        let dir = TestDir::new("record-all-old");
        let path = dir.path().join("record.jsonl");
        let (mut record, _) = Record::open(&path, at(NOW - 2 * KEEP_SECONDS)).expect("open");
        for _ in 0..2 {
            record.append(at(NOW - 2 * KEEP_SECONDS), json!({"type":"event"})).expect("append");
        }
        drop(record);
        let last = fs::read_to_string(&path).expect("read").lines().last().map(|line| hash_line(line.as_bytes()));
        let (mut record, opened) = Record::open(&path, at(NOW)).expect("open");
        assert_eq!(opened.trimmed.map(|t| (t.count, t.through_seq)), Some((2, 2)));
        record.append(at(NOW), json!({"type":"event","event":"started"})).expect("append");
        let report = entries(&path);
        assert!(report.breaks.is_empty(), "{:?}", report.breaks);
        assert_eq!((report.starts_at, events(&report)), (Some(3), vec!["trimmed", "started"]));
        assert_eq!(report.entries[0]["prev"].as_str(), last.as_deref());
    }

    /// A record of `old` entries older than a year before `NOW`, `kept` that are not, and an unfinished last line if
    /// `torn`.
    fn lay(path: &Path, old: usize, kept: usize, torn: bool) {
        let long_ago = NOW - 2 * KEEP_SECONDS;
        let (mut record, _) = Record::open(path, at(long_ago)).expect("open");
        for i in 0..old + kept {
            let time = if i < old { long_ago } else { NOW - 100 };
            record.append(at(time), json!({"type":"event","event":"entry"})).expect("append");
        }
        if torn {
            tear(path);
        }
    }

    /// What a write that ended in the middle of a line leaves.
    fn tear(path: &Path) {
        OpenOptions::new().append(true).open(path).expect("open").write_all(b"{\"seq\":9,\"tim").expect("write");
    }

    #[test]
    fn a_crash_after_the_record_was_opened_leaves_it_saying_what_is_gone() {
        for (old, kept, torn, starts_at, expected) in [
            (2, 0, false, Some(3), vec!["trimmed"]),
            (2, 0, true, Some(3), vec!["repaired", "trimmed"]),
            (2, 1, true, Some(3), vec!["entry", "repaired", "trimmed"]),
            (0, 1, true, None, vec!["entry", "repaired"]),
            (0, 0, true, None, vec!["repaired"]),
        ] {
            let dir = TestDir::new("record-crash");
            let path = dir.path().join("record.jsonl");
            let what = format!("{old} old, {kept} kept, torn: {torn}");
            // Crashes: nothing is appended after the record was opened. The second start finds nothing to say.
            let said = || {
                drop(Record::open(&path, at(NOW)).expect("open"));
                let report = entries(&path);
                assert!(report.breaks.is_empty(), "{what}: {:?}", report.breaks);
                assert_eq!((report.starts_at, events(&report)), (starts_at, expected.clone()), "{what}");
                fs::read(&path).expect("read")
            };
            lay(&path, old, kept, torn);
            // What a crash before the rename leaves: never in the new file.
            fs::write(path.with_extension("jsonl.new"), "x".repeat(4096)).expect("write");
            let first = said();
            assert_eq!(said(), first, "{what}");
            let (mut record, _) = Record::open(&path, at(NOW)).expect("open");
            record.append(at(NOW), json!({"type":"event","event":"after"})).expect("append");
            let report = entries(&path);
            assert!(report.breaks.is_empty(), "{what}: {:?}", report.breaks);
            assert_eq!(report.entries.last().expect("entry")["seq"], old + expected.len() + 1, "{what}");
        }
    }

    #[test]
    fn a_crash_after_a_trim_while_serving_leaves_the_record_saying_what_is_gone() {
        for (torn, expected) in [(false, vec!["trimmed"]), (true, vec!["repaired", "trimmed"])] {
            let dir = TestDir::new("record-crash-trim");
            let path = dir.path().join("record.jsonl");
            lay(&path, 0, 2, false);
            let (mut record, _) = Record::open(&path, at(NOW)).expect("open");
            if torn {
                tear(&path); // an append that failed
            }
            record.trim(at(NOW + KEEP_SECONDS)).expect("trim").expect("removed");
            drop(record);
            let (_, opened) = Record::open(&path, at(NOW + KEEP_SECONDS)).expect("open");
            assert_eq!(opened, Opened::default(), "the next start finds nothing to say");
            let report = entries(&path);
            assert!(report.breaks.is_empty(), "{:?}", report.breaks);
            assert_eq!((report.starts_at, events(&report)), (Some(3), expected));
            assert_eq!(report.entries.last().expect("entry")["count"], 2);
        }
    }

    #[test]
    fn a_new_file_that_cannot_be_written_or_put_in_place_leaves_the_record_as_it_was() {
        use std::os::unix::fs::PermissionsExt as _;
        type Fault = fn(&Path);
        let faults: [(&str, Fault, Fault); 2] = [
            ("the write", |temp| fs::create_dir(temp).expect("mkdir"), |temp| fs::remove_dir(temp).expect("rmdir")),
            ("the rename", |temp| fs::write(temp, "").expect("write"), |_| {}),
        ];
        for (what, break_it, mend) in faults {
            let dir = TestDir::new("record-fault");
            let path = dir.path().join("record.jsonl");
            let temp = path.with_extension("jsonl.new");
            let mode = |mode| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).expect("chmod");
            // Whether `act` fails while nothing can be put into the directory, and leaves the record as it was.
            let fails = |act: &mut dyn FnMut() -> Result<()>| {
                let before = fs::read(&path).expect("read");
                break_it(&temp);
                mode(0o500);
                let done = act();
                mode(0o700);
                mend(&temp);
                matches!(done, Err(Error::Io { .. })) && fs::read(&path).expect("read") == before
            };
            lay(&path, 2, 1, true);
            assert!(fails(&mut || Record::open(&path, at(NOW)).map(drop)), "{what}, at the start");
            let (mut record, _) = Record::open(&path, at(NOW)).expect("open");
            let later = at(NOW + KEEP_SECONDS + 1);
            assert!(fails(&mut || record.trim(later).map(drop)), "{what}, while serving");
            // It goes on where it was, and the next trim is whole.
            record.append(later, json!({"type":"event","event":"after"})).expect("append");
            assert_eq!(entries(&path).breaks, vec![], "{what}");
            record.trim(later).expect("trim").expect("removed");
            let report = entries(&path);
            assert_eq!((report.breaks, report.starts_at), (vec![], Some(6)), "{what}");
        }
    }

    #[test]
    fn an_entry_of_opening_the_record_does_not_say_that_pledge_was_up() {
        let mut rig = crate::testing::Rig::new([]);
        let path = rig.dir.path().join("record.jsonl");
        rig.shared.append(json!({"type":"received","request_hash":"h"})).expect("append");
        let received = rig.record()[0]["time"].clone();
        tear(&path);
        // A start that came no further than opening the record, then one that settles.
        *rig.shared.record.lock().expect("lock") = Record::failing();
        drop(Record::open(&path, at(NOW + 50)).expect("open"));
        rig.restart();
        let record = rig.record();
        assert_eq!(record[1]["event"], "repaired");
        assert_eq!((&record[2]["result"], &record[2]["last_entry_before_start"]), (&json!("lost"), &received));
        assert_ne!(record[1]["time"], received);
    }

    #[test]
    fn only_a_held_lock_is_worth_waiting_for() {
        assert_eq!(classify(Some(libc::EWOULDBLOCK)), LockFailure::Held);
        assert_eq!(classify(Some(libc::EAGAIN)), LockFailure::Held);
        assert_eq!(classify(Some(libc::EINTR)), LockFailure::Interrupted);
        for errno in [libc::ENOLCK, libc::EOPNOTSUPP, libc::EBADF, libc::EINVAL] {
            assert_eq!(classify(Some(errno)), LockFailure::Unsupported, "{errno}");
        }
        assert_eq!(classify(None), LockFailure::Unsupported);
    }

    #[test]
    fn a_missing_record_reads_as_empty() {
        let dir = TestDir::new("record-none");
        let report = entries(&dir.path().join("none.jsonl"));
        assert!(report.entries.is_empty() && report.breaks.is_empty());
    }
}
