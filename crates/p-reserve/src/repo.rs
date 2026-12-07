//! The verbs that read a repository: `snapshots`, `ls`, `restore`.
//!
//! They open the repository themselves: they work without a daemon. Exit
//! codes: 0 done; 3 failed (the outcome is named on stderr, or in the JSON
//! `error` object); 4 usage error; 75 the target's lock was not had (the
//! holder is named on stderr). The password comes from the target's
//! `password_file`, never from an argument or the environment.
//!
//! Here too, for every verb of the command line that opens a repository: the
//! lock of a target (`lock_file`, `--lock-wait`; `p_reserve_core::lock`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use p_reserve_core::Outcome;
use p_reserve_core::engine::{Engine, EngineError, Node, NodeKind, RestoreSummary, Snapshot};
use p_reserve_core::lock::{LockError, Locks};
use serde::Serialize;

use crate::config::{Config, DEFAULT_CONFIG, TargetConfig, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};

const SCHEMA_VERSION: u32 = 1;
/// The exit code of a verb that did not get a target's lock (`EX_TEMPFAIL`, which fundament's units read).
pub const EXIT_LOCKED: u8 = 75;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Snapshots,
    Ls,
    Restore,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Verb::Snapshots => "snapshots",
            Verb::Ls => "ls",
            Verb::Restore => "restore",
        }
    }

    fn usage(self) -> &'static str {
        match self {
            Verb::Snapshots => {
                "usage: preserve snapshots <target> [--config FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
            Verb::Ls => {
                "usage: preserve ls <target> <snapshot> [path] [--config FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
            Verb::Restore => {
                "usage: preserve restore <target> <snapshot> <path> --to <absolute destination> [--config FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
        }
    }
}

struct Options {
    config: PathBuf,
    json: bool,
    lock_wait: Duration,
    to: Option<PathBuf>,
    positional: Vec<String>,
}

fn parse(verb: Verb, args: &[&str]) -> Result<Options, String> {
    let mut options = Options {
        config: PathBuf::from(DEFAULT_CONFIG),
        json: false,
        lock_wait: Duration::ZERO,
        to: None,
        positional: Vec::new(),
    };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = |what: &str| args.next().copied().ok_or_else(|| format!("{arg} needs {what}"));
        match arg {
            "--config" => options.config = value("a file")?.into(),
            "--lock-wait" => options.lock_wait = lock_wait(value("seconds")?)?,
            "--format" => {
                options.json = match value("text or json")? {
                    "json" => true,
                    "text" => false,
                    other => return Err(format!("unknown format {}", p_reserve_core::text::shown(other))),
                }
            }
            "--to" if verb == Verb::Restore => options.to = Some(value("a destination")?.into()),
            flag if flag.starts_with("--") => {
                return Err(format!("unknown argument {}", p_reserve_core::text::shown(flag)));
            }
            positional => options.positional.push(positional.to_owned()),
        }
    }
    let (min, max) = match verb {
        Verb::Snapshots => (1, 1),
        Verb::Ls => (2, 3),
        Verb::Restore => (3, 3),
    };
    if !(min..=max).contains(&options.positional.len()) {
        return Err("wrong number of arguments".to_owned());
    }
    if verb == Verb::Restore && options.to.is_none() {
        return Err("restore needs --to".to_owned());
    }
    Ok(options)
}

fn unix(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn rfc3339(time: SystemTime) -> String {
    humantime::format_rfc3339_seconds(SystemTime::UNIX_EPOCH + Duration::from_secs(unix(time))).to_string()
}

/// The most characters of the escaped form shown per field (a path can be 4096 bytes, and an escaped byte is up to six
/// characters). Proposed numbers: a name 1024, a path 8192, a host or a tag 512, an argument echoed 8192.
const NAME_CHARS: usize = 1024;
const PATH_CHARS: usize = 8192;
const HOST_CHARS: usize = 512;
const TAG_CHARS: usize = 512;

/// What is shown of a string from outside: the escape form, cut at a bound, and whether anything was escaped or cut.
struct Shown {
    text: String,
    flagged: bool,
    clipped: bool,
}

impl From<p_reserve_core::text::Clipped> for Shown {
    fn from(c: p_reserve_core::text::Clipped) -> Shown {
        Shown { flagged: c.flagged > 0, clipped: c.clipped, text: c.text }
    }
}

fn show(text: &str, max: usize) -> Shown {
    p_reserve_core::text::escape_clipped(text, max).into()
}

fn show_bytes(bytes: &[u8], max: usize) -> Shown {
    p_reserve_core::text::escape_bytes_clipped(bytes, max).into()
}

impl Shown {
    /// For text output: a cut is marked with an ellipsis.
    fn line(&self) -> String {
        if self.clipped { format!("{}…", self.text) } else { self.text.clone() }
    }
}

/// A snapshot as written to JSON. `escaped` is true if any of host, paths or tags held a character the rule refuses;
/// `clipped` if any was cut at its bound.
#[derive(Serialize)]
pub(crate) struct SnapshotRecord<'a> {
    id: &'a str,
    time: u64,
    host: String,
    paths: Vec<String>,
    tags: Vec<String>,
    escaped: bool,
    clipped: bool,
}

/// A directory entry as written to JSON: `name` is the escape form of the name's bytes, `escaped` says whether anything
/// was escaped and `clipped` whether the name was cut.
#[derive(Serialize)]
pub(crate) struct NodeRecord {
    name: String,
    kind: NodeKind,
    size: u64,
    mtime: Option<u64>,
    escaped: bool,
    clipped: bool,
}

#[derive(Serialize)]
struct Envelope<'a, T: Serialize> {
    schema_version: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    body: T,
    #[serde(skip)]
    _marker: std::marker::PhantomData<&'a ()>,
}

fn emit<T: Serialize>(out: &mut impl Write, kind: &'static str, body: T) -> std::io::Result<()> {
    serde_json::to_writer(
        &mut *out,
        &Envelope { schema_version: SCHEMA_VERSION, kind, body, _marker: std::marker::PhantomData },
    )?;
    writeln!(out)
}

/// Why a verb did not finish: the outcome, in words for a log.
pub(crate) struct Failure {
    pub(crate) outcome: Outcome,
    pub(crate) detail: String,
}

impl From<EngineError> for Failure {
    fn from(e: EngineError) -> Failure {
        Failure { outcome: e.outcome, detail: e.detail }
    }
}

pub(crate) fn plain(detail: impl Into<String>) -> Failure {
    Failure { outcome: Outcome::NotRun, detail: p_reserve_core::text::for_log(&detail.into()) }
}

impl Failure {
    /// The process exit code of a verb that ended here.
    pub(crate) fn exit_code(&self) -> u8 {
        if self.outcome == Outcome::Locked { EXIT_LOCKED } else { EXIT_FAILED }
    }
}

impl From<LockError> for Failure {
    fn from(e: LockError) -> Failure {
        let outcome = if matches!(e, LockError::Busy { .. }) { Outcome::Locked } else { Outcome::NotRun };
        // what comes from outside is escaped in the error already
        Failure { outcome, detail: e.to_string() }
    }
}

/// The value of `--lock-wait`.
pub(crate) fn lock_wait(text: &str) -> Result<Duration, String> {
    text.parse().map(Duration::from_secs).map_err(|_| "--lock-wait needs a whole number of seconds".to_owned())
}

/// Take the lock of `target`, if it has a `lock_file`, and keep it as long as `locks` lives. Every verb of the command
/// line that opens a repository comes through here before it does; the daemon's jobs do not.
pub(crate) fn lock(locks: &mut Locks, target: &TargetConfig, wait: Duration, verb: &str) -> Result<(), Failure> {
    if let Some(path) = &target.lock_file {
        locks.take(path, wait, &format!("preserve {verb} pid {}", std::process::id()))?;
    }
    Ok(())
}

/// An opened repository that the daemon can share between its threads.
pub(crate) type OpenedEngine = dyn Engine + Send + Sync;

/// Whether this build can read a repository at all.
pub const HAS_ENGINE: bool = cfg!(feature = "engine-rustic");

#[cfg(feature = "engine-rustic")]
pub(crate) fn engine(target: &crate::config::TargetConfig, password: &str) -> Result<Box<OpenedEngine>, Failure> {
    use p_reserve_core::rustic::RusticEngine;
    Ok(Box::new(match &target.sftp {
        Some(sftp) => RusticEngine::open_sftp(&sftp_options(sftp), password)?,
        None => RusticEngine::open(&location(target), password)?,
    }))
}

/// Where the backend of a target that is not `[target.sftp]` is.
#[cfg(feature = "engine-rustic")]
pub(crate) fn location(target: &crate::config::TargetConfig) -> p_reserve_core::rustic::Location {
    p_reserve_core::rustic::Location { repository: target.backend().to_owned(), options: target.options.clone() }
}

/// The connection of a `[target.sftp]`: the pinned file and the key file, no agent.
#[cfg(feature = "engine-rustic")]
pub(crate) fn sftp_options(sftp: &crate::config::SftpConfig) -> p_reserve_core::sftp::SftpOptions {
    p_reserve_core::sftp::SftpOptions::new(
        &sftp.host,
        sftp.port,
        &sftp.user,
        &sftp.path,
        &sftp.known_hosts,
        &sftp.identity,
    )
}

#[cfg(not(feature = "engine-rustic"))]
pub(crate) fn engine(_target: &crate::config::TargetConfig, _password: &str) -> Result<Box<OpenedEngine>, Failure> {
    Err(plain("this build has no repository engine (built without the engine-rustic feature)"))
}

fn open(verb: Verb, options: &Options) -> Result<(String, Locks, Box<OpenedEngine>), Failure> {
    let config = Config::load(&options.config)
        .map_err(|e| plain(e.to_string()))?
        .ok_or_else(|| plain(format!("{} does not exist", options.config.display())))?;
    let name = &options.positional[0];
    let target = config.target(name).ok_or_else(|| plain(format!("no target called {name:?} in the configuration")))?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    let mut locks = Locks::default();
    lock(&mut locks, target, options.lock_wait, verb.name())?;
    Ok((name.clone(), locks, engine(target, &password)?))
}

/// Run the verb; returns the process exit code.
pub fn run(verb: Verb, args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    let options = match parse(verb, args) {
        Ok(options) => options,
        Err(message) => {
            let _ = write!(err, "preserve {}: {message}\n{}", verb.name(), verb.usage());
            return EXIT_USAGE;
        }
    };
    match execute(verb, &options, out) {
        Ok(()) => 0,
        Err(failure) => {
            if options.json {
                #[derive(Serialize)]
                struct Body {
                    outcome: &'static str,
                }
                // the engine's own words are not forwarded to a machine reader: the outcome is the code
                let _ = emit(out, "error", Body { outcome: failure.outcome.name() });
            }
            // a lock's holder is named on stderr in either format
            if !options.json || failure.outcome == Outcome::Locked {
                let _ = writeln!(err, "preserve {}: {}: {}", verb.name(), failure.outcome.name(), failure.detail);
            }
            failure.exit_code()
        }
    }
}

fn execute(verb: Verb, options: &Options, out: &mut impl Write) -> Result<(), Failure> {
    let io = |e: std::io::Error| plain(format!("cannot write the result: {e}"));
    let (target, _locks, engine) = open(verb, options)?;
    match verb {
        Verb::Snapshots => {
            let snapshots = engine.snapshots()?;
            if options.json {
                #[derive(Serialize)]
                struct Body<'a> {
                    target: &'a str,
                    snapshots: Vec<SnapshotRecord<'a>>,
                }
                let records = snapshots.iter().map(snapshot_record).collect();
                emit(out, "snapshots", Body { target: &target, snapshots: records }).map_err(io)
            } else {
                snapshots
                    .iter()
                    .try_for_each(|s| {
                        let paths: Vec<String> = s.paths.iter().map(|p| show(p, PATH_CHARS).line()).collect();
                        writeln!(
                            out,
                            "{}  {}  {}  {}",
                            &s.id[..s.id.len().min(8)],
                            rfc3339(s.time),
                            show(&s.host, HOST_CHARS).line(),
                            paths.join(",")
                        )
                    })
                    .map_err(io)
            }
        }
        Verb::Ls => {
            let path = options.positional.get(2).map_or("/", String::as_str);
            let nodes = engine.list(&options.positional[1], path)?;
            if options.json {
                #[derive(Serialize)]
                struct Body<'a> {
                    target: &'a str,
                    snapshot: String,
                    path: String,
                    entries: Vec<NodeRecord>,
                }
                let entries = nodes.iter().map(node_record).collect();
                let body = Body {
                    target: &target,
                    snapshot: show(&options.positional[1], 128).line(),
                    path: show(path, PATH_CHARS).line(),
                    entries,
                };
                emit(out, "ls", body).map_err(io)
            } else {
                nodes
                    .iter()
                    .try_for_each(|n| {
                        let mark = match n.kind {
                            NodeKind::Dir => "/",
                            NodeKind::Symlink => "@",
                            _ => "",
                        };
                        writeln!(out, "{:>12}  {}{mark}", n.size, show_bytes(&n.name, NAME_CHARS).line())
                    })
                    .map_err(io)
            }
        }
        Verb::Restore => {
            let destination = options.to.as_deref().unwrap_or(Path::new(""));
            let summary: RestoreSummary =
                engine.restore(&options.positional[1], &options.positional[2], destination)?;
            if options.json {
                #[derive(Serialize)]
                struct Body<'a> {
                    target: &'a str,
                    destination: String,
                    #[serde(flatten)]
                    summary: RestoreSummary,
                }
                emit(out, "restore", Body { target: &target, destination: shown_path(destination), summary })
                    .map_err(io)
            } else {
                writeln!(
                    out,
                    "restored {} files, {} bytes, to {}",
                    summary.files,
                    summary.bytes,
                    shown_path(destination)
                )
                .map_err(io)
            }
        }
    }
}

fn shown_path(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    show_bytes(path.as_os_str().as_bytes(), PATH_CHARS).line()
}

pub(crate) fn snapshot_record(s: &Snapshot) -> SnapshotRecord<'_> {
    let host = show(&s.host, HOST_CHARS);
    let paths: Vec<Shown> = s.paths.iter().map(|p| show(p, PATH_CHARS)).collect();
    let tags: Vec<Shown> = s.tags.iter().map(|t| show(t, TAG_CHARS)).collect();
    let all = || std::iter::once(&host).chain(&paths).chain(&tags);
    let (escaped, clipped) = (all().any(|x| x.flagged), all().any(|x| x.clipped));
    SnapshotRecord {
        id: &s.id,
        time: unix(s.time),
        host: host.text.clone(),
        paths: paths.iter().map(|x| x.text.clone()).collect(),
        tags: tags.iter().map(|x| x.text.clone()).collect(),
        escaped,
        clipped,
    }
}

pub(crate) fn node_record(n: &Node) -> NodeRecord {
    let name = show_bytes(&n.name, NAME_CHARS);
    NodeRecord {
        name: name.text,
        kind: n.kind,
        size: n.size,
        mtime: n.mtime.map(unix),
        escaped: name.flagged,
        clipped: name.clipped,
    }
}
