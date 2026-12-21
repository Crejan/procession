//! The log: one line for every request, when it ended and what became of it, and one for every service's entry.
//! Never the parameters of the action, never a claim, never a `detail`: only
//! the names of host and service, the person, the request's hash and a code.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use p_act::{DocumentHash, Timestamp};

/// One request's end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub at: Timestamp,
    pub host: String,
    pub service: String,
    /// `None` when the request was refused before a person was known.
    pub person: Option<String>,
    /// The request's hash; `None` for an entry about a delegation, not a request.
    pub request: Option<DocumentHash>,
    /// The delegation an entry is about (a withdrawal an honest pledge would not send), if it is about one.
    pub delegation: Option<String>,
    /// The hash of the document of the service's entry this is about, if it is about one.
    pub entry: Option<DocumentHash>,
    /// `approval-returned`, `declined`, `expired`, `cancelled`, or `refused:<code>`; of a service's entry `entry-kept`,
    /// `entry-refused:<code>` or `entry-dropped:<code>`. The broker never writes "approved": that word is the service's
    /// to say.
    pub result: String,
}

/// Where the log goes.
pub trait LogSink: Send {
    fn write(&mut self, entry: &LogEntry);
}

/// A JSON line per entry, appended to a file.
#[derive(Debug)]
pub struct FileLog(File);

impl FileLog {
    /// Open the log for appending, making it mode 0600 where it is not there. A file that is there must be a regular
    /// file of root or the running user that its group and others have no permission on: the log says who asks for
    /// what, and the broker makes no `umask` call, so it does not rely on the unit's. The refusal names the file and
    /// the remedy.
    pub fn open(path: &Path) -> std::io::Result<FileLog> {
        let file = OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
        closed_to_others(&file, path)?;
        Ok(FileLog(file))
    }

    /// What [`FileLog::open`] would refuse, with nothing made or written: a file that is there is opened for
    /// appending, checked and closed; for one that is not, its directory must be there. Whether it can be made there
    /// is not looked at.
    pub fn check(path: &Path) -> std::io::Result<()> {
        match OpenOptions::new().append(true).open(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
                if std::fs::metadata(dir)?.is_dir() { Ok(()) } else { Err(std::io::ErrorKind::NotADirectory.into()) }
            }
            other => other.and_then(|file| closed_to_others(&file, path)),
        }
    }
}

/// The open file is a regular file of root or the running user, with no permission for its group or for others.
fn closed_to_others(file: &File, path: &Path) -> std::io::Result<()> {
    p_ermit::settings::check_open_secret(file, &path.display().to_string(), false)
        .map_err(|why| std::io::Error::new(std::io::ErrorKind::PermissionDenied, why.to_string()))
}

/// The entry as it is written: one JSON object and a newline.
fn line(e: &LogEntry) -> String {
    let mut object = serde_json::json!({
        "at": e.at.to_string(), "host": e.host, "service": e.service, "person": e.person,
        "request": e.request.map(|h| h.to_string()), "delegation": e.delegation, "result": e.result,
    });
    if let Some(entry) = e.entry {
        object["entry"] = entry.to_string().into();
    }
    format!("{object}\n")
}

impl LogSink for FileLog {
    fn write(&mut self, e: &LogEntry) {
        // A log that cannot be written must not stop the broker: say so on standard error.
        if let Err(err) = self.0.write_all(line(e).as_bytes()) {
            eprintln!("page: cannot write the log: {err}");
        }
    }
}

/// The same lines on standard error, for a journal to keep. An entry starts with `{`; what the broker says to the
/// operator starts with `page:`. Written whole in one call; a failure is not said anywhere.
#[derive(Debug, Default)]
pub struct StderrLog;

impl LogSink for StderrLog {
    fn write(&mut self, e: &LogEntry) {
        let _ = std::io::stderr().lock().write_all(line(e).as_bytes());
    }
}

/// Entries kept in memory, for tests.
#[derive(Debug, Clone, Default)]
pub struct MemoryLog(pub Arc<Mutex<Vec<LogEntry>>>);

impl LogSink for MemoryLog {
    fn write(&mut self, entry: &LogEntry) {
        if let Ok(mut v) = self.0.lock() {
            v.push(entry.clone());
        }
    }
}

impl MemoryLog {
    #[must_use]
    pub fn entries(&self) -> Vec<LogEntry> {
        self.0.lock().map(|v| v.clone()).unwrap_or_default()
    }
}
