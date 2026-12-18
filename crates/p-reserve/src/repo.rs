//! The verbs that read a repository: `snapshots`, `ls`, `restore`.
//!
//! They open the repository themselves: they work without a daemon. On a Mac
//! `ls` and `restore`, which hand out a repository's contents, ask for the
//! device owner's yes before they open it (`crate::owner`); without it they end
//! `not-run`. Exit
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

use p_reserve_core::engine::{Engine, EngineError, Node, NodeKind, RestoreSummary, Snapshot};
use p_reserve_core::lock::{LockError, Locks};
use p_reserve_core::{Cause, Outcome};
use serde::Serialize;

use crate::config::{Config, TargetConfig, default_config, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::owner::{self, Reading};
#[cfg(feature = "engine-rustic")]
use crate::site::Link;
#[cfg(feature = "engine-rustic")]
use crate::site::Login;
use crate::site::{Located, Targets};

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
    let mut options =
        Options { config: default_config(), json: false, lock_wait: Duration::ZERO, to: None, positional: Vec::new() };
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

pub(crate) fn unix(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub(crate) fn rfc3339(time: SystemTime) -> String {
    humantime::format_rfc3339_seconds(SystemTime::UNIX_EPOCH + Duration::from_secs(unix(time))).to_string()
}

/// The most characters of the escaped form shown per field (a path can be 4096 bytes, and an escaped byte is up to six
/// characters). Proposed numbers: a name 1024, a path 8192, a host or a tag 512, an argument echoed 8192.
pub(crate) const NAME_CHARS: usize = 1024;
pub(crate) const PATH_CHARS: usize = 8192;
pub(crate) const HOST_CHARS: usize = 512;
pub(crate) const TAG_CHARS: usize = 512;

/// What is shown of a string from outside: the escape form, cut at a bound, and whether anything was escaped or cut.
pub(crate) struct Shown {
    pub(crate) text: String,
    flagged: bool,
    clipped: bool,
}

impl From<p_reserve_core::text::Clipped> for Shown {
    fn from(c: p_reserve_core::text::Clipped) -> Shown {
        Shown { flagged: c.flagged > 0, clipped: c.clipped, text: c.text }
    }
}

pub(crate) fn show(text: &str, max: usize) -> Shown {
    p_reserve_core::text::escape_clipped(text, max).into()
}

fn show_bytes(bytes: &[u8], max: usize) -> Shown {
    p_reserve_core::text::escape_bytes_clipped(bytes, max).into()
}

impl Shown {
    /// For text output: a cut is marked with an ellipsis.
    pub(crate) fn line(&self) -> String {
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

/// Why a verb did not finish: the outcome, in words for a log, and the cause where the outcome does not say it.
pub(crate) struct Failure {
    pub(crate) outcome: Outcome,
    pub(crate) detail: String,
    pub(crate) cause: Option<Cause>,
}

impl From<EngineError> for Failure {
    fn from(e: EngineError) -> Failure {
        Failure { outcome: e.outcome, detail: e.detail, cause: None }
    }
}

pub(crate) fn plain(detail: impl Into<String>) -> Failure {
    Failure { outcome: Outcome::NotRun, detail: p_reserve_core::text::for_log(&detail.into()), cause: None }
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
        Failure { outcome, detail: e.to_string(), cause: None }
    }
}

/// The body of the `error` record of a verb.
#[derive(Serialize)]
pub(crate) struct ErrorBody {
    outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
}

impl ErrorBody {
    pub(crate) fn of(failure: &Failure) -> ErrorBody {
        ErrorBody { outcome: failure.outcome.name(), cause: failure.cause.map(Cause::name) }
    }
}

/// `verb` writes to the repository of `target`: refused whole, before a lock, a marker or a ledger entry, where this
/// machine is not its writer. A rehearsal or a second instance reads the repository; its backup would become the newest
/// snapshot of the live service's.
pub(crate) fn require_writer(target: &TargetConfig, verb: &str) -> Result<(), Failure> {
    if target.writer {
        return Ok(());
    }
    Err(plain(format!(
        "this instance is not the writer of target {} (writer = false): {verb} is refused",
        p_reserve_core::text::shown(&target.name)
    )))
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

/// The repository of a target, located just before ([`Config::locate`]), opened.
#[cfg(feature = "engine-rustic")]
pub(crate) fn engine(at: &Located<'_>, password: &str) -> Result<Box<OpenedEngine>, Failure> {
    use p_reserve_core::rustic::RusticEngine;
    Ok(Box::new(match at {
        Located::Site(link) => RusticEngine::open_sftp(&link_options(link), password)?,
        Located::Configured(target) => match &target.sftp {
            Some(sftp) => RusticEngine::open_sftp(&sftp_options(sftp), password)?,
            None => RusticEngine::open(&location(target), password)?,
        },
    }))
}

/// As [`engine`], for a backup: where the target has an upload limit and the local hour is inside its window, the
/// engine writes no faster than the limit. Decided here, once, so that a store that runs past the window's edge keeps
/// the decision it began with.
#[cfg(feature = "engine-rustic")]
pub(crate) fn engine_for_backup(at: &Located<'_>, password: &str) -> Result<Box<OpenedEngine>, Failure> {
    use p_reserve_core::rustic::RusticEngine;
    match at {
        Located::Configured(target) if target.sftp.is_some() => {
            let mut options = sftp_options(target.sftp.as_ref().expect("checked"));
            if let Some(bytes) = target.upload_limit_now() {
                options = options.upload_limit(bytes);
            }
            Ok(Box::new(RusticEngine::open_sftp(&options, password)?))
        }
        _ => engine(at, password),
    }
}

#[cfg(not(feature = "engine-rustic"))]
pub(crate) fn engine_for_backup(at: &Located<'_>, password: &str) -> Result<Box<OpenedEngine>, Failure> {
    engine(at, password)
}

/// The connection of the site's target: the host key pledge named, the login by the agent's key.
#[cfg(feature = "engine-rustic")]
pub(crate) fn link_options(link: &Link) -> p_reserve_core::sftp::SftpOptions {
    use p_reserve_core::sftp::SftpOptions;
    let Link { host, port, user, path, known_hosts, login } = link;
    match login {
        Login::Agent(socket) => SftpOptions::through_agent(host, *port, user, path, known_hosts, socket),
        Login::Relay(relay) => {
            SftpOptions::through_relay(host, *port, user, path, known_hosts, std::sync::Arc::clone(relay))
        }
    }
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
pub(crate) fn engine(_at: &Located<'_>, _password: &str) -> Result<Box<OpenedEngine>, Failure> {
    Err(plain("this build has no repository engine (built without the engine-rustic feature)"))
}

/// The device owner's yes before `what` is done in the backups of `targets`, where `reading` needs one: for the verbs
/// that show or write names or bytes of a repository (`ls`, `restore`, `check`, `verify`).
pub(crate) fn consent(what: &str, targets: &[&str], reading: &Reading) -> Result<(), Failure> {
    match reading {
        Reading::Free => Ok(()),
        Reading::Never => Err(plain("this system has no way to ask for the person's yes: contents are not handed out")),
        Reading::Asks(asked) => {
            // SAFETY: `getppid` has no preconditions.
            let parent = p_ermit::peer::program_path(unsafe { libc::getppid() });
            let reason = owner::reason(what, targets, parent.as_deref());
            if owner::wait_for(asked.as_ref(), &reason, owner::DEADLINE) {
                Ok(())
            } else {
                Err(plain("refused: the person's yes was not given, and no repository was opened"))
            }
        }
    }
}

fn open(
    verb: Verb,
    options: &Options,
    from: &Targets,
    reading: &Reading,
    built: bool,
) -> Result<(String, Locks, Box<OpenedEngine>), Failure> {
    let config = Config::load_or_empty(&options.config, from)
        .map_err(|e| plain(e.to_string()))?
        .ok_or_else(|| plain(format!("{} does not exist", options.config.display())))?;
    let name = &options.positional[0];
    let target = config.target(name).ok_or_else(|| plain(format!("no target called {name:?} in the configuration")))?;
    // `snapshots` gives the configuration's paths and no file; a build without an engine can hand out nothing.
    let what = match verb {
        Verb::Snapshots => None,
        Verb::Ls => Some("list files"),
        Verb::Restore => Some("restore files"),
    };
    // Before the password is read and before the lock is taken, so that a person who is slow holds up no backup.
    if let Some(what) = what.filter(|_| built) {
        consent(what, &[name], reading)?;
    }
    let at = config.locate(target)?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    let mut locks = Locks::default();
    lock(&mut locks, target, options.lock_wait, verb.name())?;
    Ok((name.clone(), locks, engine(&at, &password)?))
}

/// Run the verb; returns the process exit code.
pub fn run(verb: Verb, args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    run_on(verb, args, &Targets::of_this_system(), &Reading::of_this_system(), out, err)
}

/// [`run`] on a system whose targets come from `from` and where `reading` is what handing out contents takes.
pub(crate) fn run_on(
    verb: Verb,
    args: &[&str],
    from: &Targets,
    reading: &Reading,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let options = match parse(verb, args) {
        Ok(options) => options,
        Err(message) => {
            let _ = write!(err, "preserve {}: {message}\n{}", verb.name(), verb.usage());
            return EXIT_USAGE;
        }
    };
    match execute(verb, &options, from, reading, HAS_ENGINE, out) {
        Ok(()) => 0,
        Err(failure) => {
            if options.json {
                // the engine's own words are not forwarded to a machine reader: the outcome and the cause are codes
                let _ = emit(out, "error", ErrorBody::of(&failure));
            }
            // a lock's holder is named on stderr in either format
            if !options.json || failure.outcome == Outcome::Locked {
                let _ = writeln!(err, "preserve {}: {}: {}", verb.name(), failure.outcome.name(), failure.detail);
            }
            failure.exit_code()
        }
    }
}

/// `from` is where this system's targets come from, `reading` what it takes to hand out contents, `built` whether
/// this build has an engine at all.
fn execute(
    verb: Verb,
    options: &Options,
    from: &Targets,
    reading: &Reading,
    built: bool,
    out: &mut impl Write,
) -> Result<(), Failure> {
    let io = |e: std::io::Error| plain(format!("cannot write the result: {e}"));
    let (target, _locks, engine) = open(verb, options, from, reading, built)?;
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::owner::fake::Person;

    #[test]
    fn the_command_line_asks_before_it_opens_a_repository_and_only_where_it_hands_out_contents() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("p-reserve.toml");
        // no password file and no repository: whatever passes the question ends at the password
        let text = format!(
            "[[target]]\nname = \"off\"\nrepository = \"{0}/repo\"\npassword_file = \"{0}/pw\"\n",
            dir.path().display()
        );
        std::fs::write(&config, text).unwrap();
        std::fs::set_permissions(&config, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        let person = Arc::new(Person::default());
        let mac = Reading::Asks(Arc::clone(&person) as Arc<dyn owner::Owner>);
        let ended = |verb: Verb, args: &[&str], reading: &Reading| {
            let args = [args, &["--config", config.to_str().unwrap()]].concat();
            let options = parse(verb, &args).unwrap();
            let mut out = Vec::new();
            let failure = execute(verb, &options, &Targets::Configured, reading, true, &mut out).unwrap_err();
            assert!(out.is_empty());
            failure.detail
        };
        let verbs: [(Verb, &[&str]); 2] =
            [(Verb::Ls, &["off", "latest"]), (Verb::Restore, &["off", "latest", "/a", "--to", "/nowhere/out"])];
        for (verb, args) in verbs {
            person.say(Some(false));
            assert!(ended(verb, args, &mac).contains("yes was not given"), "{verb:?}");
            person.say(Some(true));
            assert!(ended(verb, args, &mac).contains("pw"), "{verb:?}: with the yes it goes on");
            assert!(ended(verb, args, &Reading::Never).contains("not handed out"), "{verb:?}");
        }
        assert_eq!(person.prompts(), 4);
        assert!(person.asked.lock().unwrap()[0].starts_with("list files in the backups of off (asked by the program "));
        // the snapshots are the configuration's paths and no file; Linux asks nothing
        assert!(ended(Verb::Snapshots, &["off"], &mac).contains("pw"));
        assert!(ended(Verb::Ls, &["off", "latest"], &Reading::Free).contains("pw"));
        assert_eq!(person.prompts(), 4);
    }
}
