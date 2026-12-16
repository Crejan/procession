//! The verbs that write to a repository: `run` and `reprovision`.
//!
//! Both work without a daemon and follow the rule of the start marker (`p_reserve_core::marker`): before a
//! writing job begins, the markers of jobs that began and never ended are turned into `interrupted` ledger
//! entries, and a marker is written and locked for the life of the job. `run` records every pair after it
//! is done, saving the ledger each time, and ends the marker with the last of them. Exit codes of `run`: 0 every
//! pair stored a clean snapshot, 1 the worst is a snapshot with files that could not be read, 3 some pair did
//! not store one (the outcome is named), 4 usage error. `reprovision` also brings back the instances of the dump
//! sources (`crate::instances`): 0 done, or nothing to decide over a repository that could not be looked at, 3
//! failed, 4 usage error. The password comes from the target's `password_file` only.
//!
//! Both hold the lock of the targets they open (`lock_file`) until they end. A lock not had within `--lock-wait` is
//! the outcome `locked`: `run` records it for the target's pairs, goes on with the others and exits 75 where nothing
//! worse happened; `reprovision` ends with exit 75.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use p_reserve_core::books::Books;
use p_reserve_core::dump::{self, Dump};
use p_reserve_core::engine::BackupSummary;
use p_reserve_core::leave_out;
use p_reserve_core::lock::Locks;
use p_reserve_core::marker::{Job, JobKind};
use p_reserve_core::snapshot::fda::{self, Access};
use p_reserve_core::snapshot::machine::Machine;
use p_reserve_core::snapshot::source;
use p_reserve_core::{Cause, Outcome, Pair, Run};
use serde::Serialize;

use crate::config::{Config, DumpConfig, TargetConfig, default_config, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::instances::{DumpRecord, Provisioned};
use crate::repo::{EXIT_LOCKED, ErrorBody, Failure, HAS_ENGINE, lock, lock_wait, plain};
use crate::site::{Located, Targets};

const SCHEMA_VERSION: u32 = 1;
/// The exit code of a run whose worst pair stored a snapshot with files it could not read.
pub const EXIT_INCOMPLETE: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Run,
    Reprovision,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Verb::Run => "run",
            Verb::Reprovision => "reprovision",
        }
    }

    fn usage(self) -> &'static str {
        match self {
            Verb::Run => {
                "usage: preserve run [--config FILE] [--ledger FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
            Verb::Reprovision => {
                "usage: preserve reprovision <target> [--config FILE] [--ledger FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
        }
    }
}

struct Options {
    config: PathBuf,
    ledger: Option<PathBuf>,
    json: bool,
    lock_wait: Duration,
    target: Option<String>,
}

fn parse(verb: Verb, args: &[&str]) -> Result<Options, String> {
    let mut options =
        Options { config: default_config(), ledger: None, json: false, lock_wait: Duration::ZERO, target: None };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = |what: &str| args.next().copied().ok_or_else(|| format!("{arg} needs {what}"));
        match arg {
            "--config" => options.config = value("a file")?.into(),
            "--ledger" => options.ledger = Some(value("a file")?.into()),
            "--lock-wait" => options.lock_wait = lock_wait(value("seconds")?)?,
            "--format" => {
                options.json = match value("text or json")? {
                    "json" => true,
                    "text" => false,
                    other => return Err(format!("unknown format {}", p_reserve_core::text::shown(other))),
                }
            }
            flag if flag.starts_with("--") => {
                return Err(format!("unknown argument {}", p_reserve_core::text::shown(flag)));
            }
            positional if verb == Verb::Reprovision && options.target.is_none() => {
                options.target = Some(positional.to_owned());
            }
            _ => return Err("wrong number of arguments".to_owned()),
        }
    }
    if verb == Verb::Reprovision && options.target.is_none() {
        return Err("wrong number of arguments".to_owned());
    }
    Ok(options)
}

#[derive(Serialize)]
struct PairRecord<'a> {
    source: &'a str,
    target: &'a str,
    outcome: &'static str,
    added_bytes: u64,
    unreadable: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<&'a str>,
    /// Where the tree was read from: `snapshot` of the helper, or `live`. Only for a pair that stored a snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<&'static str>,
    /// Why the pair failed, where the outcome alone does not say (`no-file-access`, `helper-refused`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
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

/// The configuration and the books (the ledger and the markers) of one writing job's process.
pub(crate) struct Session {
    pub(crate) config: Config,
    pub(crate) books: Books,
}

impl Session {
    /// Load the configuration, make sure the ledger can be written before anything is backed up, and turn the
    /// markers of jobs that never ended into `interrupted` entries.
    pub(crate) fn open(
        config: &std::path::Path,
        from: &Targets,
        ledger: Option<&std::path::Path>,
    ) -> Result<Session, Failure> {
        let config = Config::load_or_empty(config, from)
            .map_err(|e| plain(e.to_string()))?
            .ok_or_else(|| plain(format!("{} does not exist", config.display())))?;
        let books = open_books(&config, ledger)?;
        books.recover().map_err(|e| plain(e.to_string()))?;
        Ok(Session { config, books })
    }

    /// A job of this process; `target` for a prune or a check, which are recorded for their target too.
    pub(crate) fn job(&self, kind: JobKind, pairs: Vec<Pair>, target: Option<&str>) -> Job {
        let started = SystemTime::now();
        let millis = started.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let name = match kind {
            JobKind::Backup => "run",
            JobKind::Prune => "prune",
            JobKind::Check => "check",
            JobKind::Reprovision => "reprovision",
        };
        let target = target.map(str::to_owned);
        Job { id: format!("{name}-{millis}-{}", std::process::id()), kind, pairs, target, started }
    }
}

/// The books of a configuration, with the ledger prepared (`ledger` replaces the configured path). Shared with the
/// daemon, so that every program that runs a job keeps the books one way.
pub(crate) fn open_books(config: &Config, ledger: Option<&std::path::Path>) -> Result<Books, Failure> {
    let path = ledger.map_or_else(|| config.ledger_path(), std::path::Path::to_owned);
    // A Mac's ledger lies in preserve's state directory, which also holds the daemon's socket and the repository
    // password. It is made here, for this user alone, before the books would make it as a directory others can read.
    if let Targets::Site(site) = &config.from
        && let Some(state) = &site.state
        && path.starts_with(state)
    {
        crate::serve::prepare_dir(state).map_err(plain)?;
    }
    let books = Books::new(&path, config.prefix(), config.marker_dir()).map_err(|e| plain(e.to_string()))?;
    books.prepare().map_err(|e| plain(e.to_string()))?;
    Ok(books)
}

/// How one pair ended, for the report.
struct Done {
    pair: Pair,
    run: Run,
    snapshot: Option<String>,
    /// `snapshot` or `live`, for a pair that stored a snapshot.
    read: Option<&'static str>,
    /// The engine's own words, for stderr in text output only.
    detail: Option<String>,
}

/// What a pair that stored a snapshot did.
pub(crate) struct Backed {
    pub(crate) summary: BackupSummary,
    from_snapshot: bool,
    /// Words for stderr: a snapshot that was wanted and not had, or a hold that was not released.
    pub(crate) note: Option<String>,
}

/// A pair that stored no snapshot: how its run ends in the ledger, and the words for stderr.
pub(crate) struct Stopped {
    pub(crate) run: Run,
    detail: String,
}

impl From<Failure> for Stopped {
    fn from(failure: Failure) -> Stopped {
        Stopped { run: Run { cause: failure.cause, ..Run::ended(failure.outcome) }, detail: failure.detail }
    }
}

/// Dump a source and store the dump, tagged with the source's name, under its own path; once it is stored it is
/// removed. A dump that could not be stored stays until the next run removes it.
fn back_up_dump(
    config: &Config,
    name: &str,
    dump: &DumpConfig,
    target: &TargetConfig,
    password: &str,
) -> Result<Backed, Stopped> {
    // Nothing is dumped for a repository that cannot be opened. The engine of this look is dropped: a dump may take
    // long, and what stores it opens the repository again, with a fresh connection and index.
    drop(crate::repo::engine(&config.locate(target)?, password)?);
    let dumped =
        dump::take(&Dump { command: &dump.command, directory: dump.directory, path: &dump.path, guard: &dump.guard })
            .map_err(|why| Failure {
            outcome: Outcome::Failed,
            detail: p_reserve_core::text::for_log(&why.to_string()),
            cause: None,
        })?;
    let engine = crate::repo::engine(&config.locate(target)?, password)?;
    let tags = [name.to_owned()];
    let summary = if dump.directory { engine.backup(&dump.path, &tags) } else { engine.backup_file(&dump.path, &tags) }
        .map_err(Failure::from)?;
    let note = dumped.remove().err().map(|e| format!("the dump is stored and could not be removed: {e}"));
    Ok(Backed { summary, from_snapshot: false, note })
}

/// Back up one source into one target. The repository is opened for this pair alone: an engine's index does not hold
/// what its own backup stored, so a second pair through it would store its blobs again. On a Mac a source on the
/// Data volume is read from a snapshot the root helper mounts and recorded under its own path, and the hold is
/// released when the backup has ended, whatever it was. A Mac's backup without Full Disk Access has gaps the person
/// did not choose: it does not start (a ledger entry `failed`, cause `no-file-access`). A check that cannot tell
/// does not stop it; the caller says so. `run` and the daemon's jobs both come through here.
pub(crate) fn back_up(config: &Config, pair: &Pair, machine: &Machine) -> Result<Backed, Stopped> {
    if machine.access == Some(Access::Missing) {
        let detail = "the backup did not start".to_owned();
        return Err(Stopped { run: Run::failed_because(Cause::NoFileAccess), detail });
    }
    let source = config
        .source(&pair.source)
        .ok_or_else(|| plain(format!("no source called {:?} in the configuration", pair.source)))?;
    let target = config
        .target(&pair.target)
        .ok_or_else(|| plain(format!("no target called {:?} in the configuration", pair.target)))?;
    // Located first: where pledge gives no target, that is why the pair fails.
    let at = config.locate(target)?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    if let Some(dump) = &source.dump {
        return back_up_dump(config, &source.name, dump, target, &password);
    }
    // What a Mac leaves out, read now and refused before anything is opened or stored: a person's file that cannot be
    // used is no reason to take the default list in its place.
    let leave_out = match &config.from {
        Targets::Site(site) => {
            leave_out::list(source.root(), &site.always_left_out(), source.name == crate::config::HOME_SOURCE)
                .map_err(|why| Stopped { run: Run::failed_because(Cause::ExcludesRefused), detail: why.to_string() })?
        }
        Targets::Configured => Vec::new(),
    };
    let engine = crate::repo::engine(&at, &password)?;
    // After the repository is open, so that the snapshot is as fresh as the backup that reads it.
    let (reading, fallback) =
        source::plan(source.root(), source.mode(), &machine.volume, &machine.mounts, &*machine.helper)
            .map_err(|why| Stopped { run: Run::failed_because(why.cause()), detail: why.to_string() })?;
    let mut note = fallback.map(|why| format!("{why}; the tree is read live, as its configuration allows"));
    let stored = engine.backup_as(&reading.tree, source.root(), std::slice::from_ref(&source.name), &leave_out);
    if let Some(hold) = &reading.hold
        && let Err(why) = machine.helper.release(hold)
    {
        note = Some(format!("{why}; the snapshot is released when this run's connection ends"));
    }
    let from_snapshot = reading.from_snapshot();
    Ok(Backed { summary: stored.map_err(Failure::from)?, from_snapshot, note })
}

/// The words for stderr of a pair that stored nothing: what the cause means where it has an explanation, and the
/// detail of the failure.
pub(crate) fn run_words(stopped: &Stopped) -> String {
    match stopped.run.cause.and_then(fda::explain) {
        Some(explained) => format!("{}: {explained}", stopped.detail),
        None => stopped.detail.clone(),
    }
}

/// Run the verb; returns the process exit code.
pub fn run(verb: Verb, args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    run_on(verb, args, &Targets::of_this_system(), Machine::system, out, err)
}

/// [`run`] on a system whose targets come from `from`; `machine` is asked where a backup needs it.
pub(crate) fn run_on(
    verb: Verb,
    args: &[&str],
    from: &Targets,
    machine: fn() -> Machine,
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
    let result = match verb {
        Verb::Run => backups(&options, from, &machine(), out, err),
        Verb::Reprovision => reprovision(&options, from, out, err),
    };
    match result {
        Ok(code) => code,
        Err(failure) => {
            if options.json {
                // the engine's own words are not forwarded to a machine reader: the outcome and the cause are codes
                let _ = emit(out, "error", ErrorBody::of(&failure));
            }
            // A lock's holder is named on stderr in either format, and so is why a reprovision failed: a converge
            // runs it with JSON and stops on it.
            if !options.json || failure.outcome == Outcome::Locked || verb == Verb::Reprovision {
                let _ = writeln!(err, "preserve {}: {}: {}", verb.name(), failure.outcome.name(), failure.detail);
            }
            failure.exit_code()
        }
    }
}

fn backups(
    options: &Options,
    from: &Targets,
    machine: &Machine,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<u8, Failure> {
    if !HAS_ENGINE {
        return Err(plain("this build has no repository engine (built without the engine-rustic feature)"));
    }
    let session = Session::open(&options.config, from, options.ledger.as_deref())?;
    if session.config.pair.is_empty() {
        return Err(plain("the configuration declares no [[pair]]: there is nothing to back up"));
    }
    let pairs: Vec<Pair> = session.config.pair.iter().map(|p| Pair::new(&p.source, &p.target)).collect();
    // Every lock before the first pair, in the order of the files, so that two verbs ask for them in one order. A
    // target whose lock is not had stops its own pairs only.
    let mut targets: Vec<_> =
        session.config.target.iter().filter(|t| pairs.iter().any(|p| p.target == t.name)).collect();
    targets.sort_by_key(|target| &target.lock_file);
    let mut locks = Locks::default();
    let mut unlocked = BTreeMap::new();
    for target in targets {
        if let Err(failure) = lock(&mut locks, target, options.lock_wait, "run") {
            unlocked.insert(target.name.as_str(), failure);
        }
    }
    let job = session.job(JobKind::Backup, pairs.clone(), None);
    let marker = session.books.begin(&job).map_err(|e| plain(e.to_string()))?;
    let mut done = Vec::new();
    if machine.access == Some(Access::Unknown) {
        let _ = writeln!(err, "preserve run: Full Disk Access could not be checked; the run goes on");
    }
    for pair in pairs {
        let stored = match unlocked.get(pair.target.as_str()) {
            Some(failure) => Err(Stopped { run: Run::ended(failure.outcome), detail: failure.detail.clone() }),
            None => back_up(&session.config, &pair, machine),
        };
        let (run, snapshot, read, detail) = match stored {
            Ok(backed) => (
                backed.summary.run(),
                Some(backed.summary.snapshot.clone()),
                Some(if backed.from_snapshot { "snapshot" } else { "live" }),
                backed.note,
            ),
            Err(stopped) => {
                let words = run_words(&stopped);
                (stopped.run, None, None, Some(words))
            }
        };
        // After every pair: a run that dies keeps what it had done, and the marker names the rest.
        session.books.record(pair.clone(), run, SystemTime::now()).map_err(|e| plain(e.to_string()))?;
        done.push(Done { pair, run, snapshot, read, detail });
    }
    marker.end().map_err(|e| plain(e.to_string()))?;
    let worst = Outcome::worst(done.iter().map(|d| d.run.outcome)).unwrap_or(Outcome::Ok);
    let code = match worst {
        Outcome::Ok | Outcome::Deferred => 0,
        Outcome::Incomplete => EXIT_INCOMPLETE,
        // `locked` is the least of the failures: it is the worst only where every pair that stored nothing is locked
        Outcome::Locked => EXIT_LOCKED,
        _ => EXIT_FAILED,
    };
    let io = |e: std::io::Error| plain(format!("cannot write the result: {e}"));
    if options.json {
        #[derive(Serialize)]
        struct Body<'a> {
            outcome: &'static str,
            pairs: Vec<PairRecord<'a>>,
        }
        let pairs = done
            .iter()
            .map(|d| PairRecord {
                source: &d.pair.source,
                target: &d.pair.target,
                outcome: d.run.outcome.name(),
                added_bytes: d.run.added_bytes,
                unreadable: d.run.unreadable,
                snapshot: d.snapshot.as_deref(),
                read: d.read,
                cause: d.run.cause.map(Cause::name),
            })
            .collect();
        emit(out, "run", Body { outcome: worst.name(), pairs }).map_err(io)?;
        for d in done.iter().filter(|d| d.run.outcome == Outcome::Locked) {
            let detail = d.detail.as_deref().unwrap_or_default();
            let _ = writeln!(err, "preserve run: {} -> {}: {detail}", d.pair.source, d.pair.target);
        }
    } else {
        for d in &done {
            let cause = d.run.cause.map_or(String::new(), |cause| format!(" [{}]", cause.name()));
            let read = if d.read == Some("snapshot") { ", read from a snapshot" } else { "" };
            writeln!(
                out,
                "{} -> {}: {}{cause} ({} bytes added, {} files unreadable{read})",
                d.pair.source,
                d.pair.target,
                d.run.outcome.name(),
                d.run.added_bytes,
                d.run.unreadable
            )
            .map_err(io)?;
            if let Some(detail) = &d.detail {
                let _ = writeln!(err, "preserve run: {} -> {}: {detail}", d.pair.source, d.pair.target);
            }
        }
    }
    Ok(code)
}

/// Make the repository of `target` where it is proven absent: `initialised` or `exists`. A failure says with `true`
/// that the location could not be looked at, so that nothing is known of what it holds.
#[cfg(feature = "engine-rustic")]
pub(crate) fn look(at: &Located<'_>, password: &str) -> Result<&'static str, (Failure, bool)> {
    use p_reserve_core::rustic::{Reprovisioned, reprovision, reprovision_sftp};
    let found = match at {
        Located::Site(link) => reprovision_sftp(&crate::repo::link_options(link), password),
        Located::Configured(target) => match &target.sftp {
            Some(sftp) => reprovision_sftp(&crate::repo::sftp_options(sftp), password),
            None => reprovision(&crate::repo::location(target), password),
        },
    };
    match found {
        Ok(Reprovisioned::Initialised) => Ok("initialised"),
        Ok(Reprovisioned::Exists) => Ok("exists"),
        Err(e) => Err((Failure { outcome: e.outcome, detail: e.detail, cause: None }, e.unseen)),
    }
}

#[cfg(not(feature = "engine-rustic"))]
pub(crate) fn look(_at: &Located<'_>, _password: &str) -> Result<&'static str, (Failure, bool)> {
    Err((plain("this build has no repository engine (built without the engine-rustic feature)"), false))
}

/// The repository alone, for the daemon's job: no dump source is restored over a socket.
pub(crate) fn initialise(at: &Located<'_>, password: &str) -> Result<&'static str, Failure> {
    look(at, password).map_err(|(failure, _)| failure)
}

fn reprovision(options: &Options, from: &Targets, out: &mut impl Write, err: &mut impl Write) -> Result<u8, Failure> {
    if !HAS_ENGINE {
        return Err(plain("this build has no repository engine (built without the engine-rustic feature)"));
    }
    let name = options.target.as_deref().unwrap_or_default();
    let session = Session::open(&options.config, from, options.ledger.as_deref())?;
    let target = session.config.target(name).ok_or_else(|| {
        plain(format!("no target called {:?} in the configuration", p_reserve_core::text::shown(name)))
    })?;
    let mut locks = Locks::default();
    lock(&mut locks, target, options.lock_wait, "reprovision")?;
    // Asked here so that a pledge without an answer ends the verb with its code, before the password is looked for.
    session.config.locate(target)?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    // What shows that a tree has backed up, read before the job's marker so that a failure here leaves none.
    let ledger = session.books.load().map_err(|e| plain(e.to_string()))?;
    // The pairs of this target are what a job that dies half-way leaves unknown.
    let pairs: Vec<Pair> = session
        .config
        .pair
        .iter()
        .filter(|p| p.target == target.name)
        .map(|p| Pair::new(&p.source, &p.target))
        .collect();
    let marker =
        session.books.begin(&session.job(JobKind::Reprovision, pairs, None)).map_err(|e| plain(e.to_string()))?;
    let result = crate::instances::provision(&session.config, target, &password, &ledger, err);
    // Reprovision records no run: the marker goes, the ledger is not touched.
    marker.end().map_err(|e| plain(e.to_string()))?;
    let Provisioned { repository, dumps } = result?;
    let io = |e: std::io::Error| plain(format!("cannot write the result: {e}"));
    if options.json {
        #[derive(Serialize)]
        struct Body<'a> {
            target: &'a str,
            repository: &'static str,
            dumps: Vec<DumpRecord<'a>>,
        }
        emit(out, "reprovision", Body { target: &target.name, repository, dumps }).map_err(io)?;
    } else {
        writeln!(out, "{}: {repository}", target.name).map_err(io)?;
        for dump in dumps {
            let seed = if dump.seed { ", seed" } else { "" };
            writeln!(out, "{} -> {}: {}{seed}", dump.source, target.name, dump.state).map_err(io)?;
        }
    }
    Ok(0)
}

/// `run` on a model of a Mac: a volume that is a directory, a helper that mounts a directory of what the files were at
/// the snapshot, and Full Disk Access as the test says. The repository is a real one on the local disk.
#[cfg(all(test, feature = "engine-tests"))]
mod snapshot_tests {
    use std::cell::RefCell;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use p_reserve_core::engine::Engine;
    use p_reserve_core::rustic::{Location, Reprovisioned, RusticEngine, reprovision};
    use p_reserve_core::snapshot::protocol::{Code, Hold};
    use p_reserve_core::snapshot::source::{HelperError, SnapshotHelper};
    use p_reserve_core::textfile::Textfile;

    use super::*;

    const PASSWORD: &str = "pw-for-the-snapshot-test";
    const THEN: &str = "as it was at the snapshot\n";
    const NOW: &str = "as it is now\n";

    /// Mounts a directory that holds `Users/a/<name>/doc.txt` as it was for each of `trees`, unless it is told to
    /// refuse.
    struct Model {
        mounts: PathBuf,
        refuse: Option<HelperError>,
        trees: Vec<String>,
        calls: Rc<RefCell<Vec<String>>>,
    }

    impl SnapshotHelper for Model {
        fn take(&self) -> Result<Hold, HelperError> {
            self.calls.borrow_mut().push("take".to_owned());
            if let Some(why) = &self.refuse {
                return Err(why.clone());
            }
            let mount = self.mounts.join("1");
            fs::create_dir_all(&mount).unwrap();
            for name in &self.trees {
                fs::create_dir_all(mount.join("Users/a").join(name)).unwrap();
                fs::write(mount.join("Users/a").join(name).join("doc.txt"), THEN).unwrap();
            }
            Ok(Hold { number: 1, path: mount.to_string_lossy().into_owned() })
        }

        fn release(&self, hold: &Hold) -> Result<(), HelperError> {
            self.calls.borrow_mut().push(format!("release {}", hold.number));
            Ok(())
        }
    }

    struct World {
        _dir: tempfile::TempDir,
        root: PathBuf,
        volume: PathBuf,
        options: Options,
        names: Vec<String>,
        calls: Rc<RefCell<Vec<String>>>,
    }

    fn write_mode(path: &Path, text: &str, mode: u32) {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    impl World {
        /// `sources`: name and the `snapshot` setting of each source, every one a tree `Users/a` of the volume with
        /// its own name below it; every source is paired with the one target.
        fn new(sources: &[(&str, &str)]) -> World {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let volume = root.join("vol");
            let mut text = format!("ledger = \"{}\"\n\n", root.join("state/ledger.prom").display());
            for (name, mode) in sources {
                let path = volume.join("Users/a").join(name);
                fs::create_dir_all(&path).unwrap();
                fs::write(path.join("doc.txt"), NOW).unwrap();
                text.push_str(&format!(
                    "[[source]]\nname = \"{name}\"\npath = \"{}\"\nsnapshot = \"{mode}\"\n\n",
                    path.display()
                ));
                text.push_str(&format!("[[pair]]\nsource = \"{name}\"\ntarget = \"good\"\n\n"));
            }
            write_mode(&root.join("good.pw"), &format!("{PASSWORD}\n"), 0o600);
            text.push_str(&format!(
                "[[target]]\nname = \"good\"\nrepository = \"{}\"\npassword_file = \"{}\"\n",
                root.join("repo").display(),
                root.join("good.pw").display()
            ));
            let config = root.join("p-reserve.toml");
            write_mode(&config, &text, 0o644);
            let location = Location::local(root.join("repo").to_str().unwrap());
            p_reserve_core::testing::without_a_cache();
            assert_eq!(reprovision(&location, PASSWORD).unwrap(), Reprovisioned::Initialised);
            let options = Options { config, ledger: None, json: true, lock_wait: Duration::ZERO, target: None };
            World {
                _dir: dir,
                root,
                volume,
                options,
                names: sources.iter().map(|(name, _)| (*name).to_owned()).collect(),
                calls: Rc::default(),
            }
        }

        /// A machine whose helper mounts under `run/501`; its mount holds the trees of the sources, as they were, if
        /// `with_trees`.
        fn machine(&self, access: Option<Access>, refuse: Option<HelperError>, with_trees: bool) -> Machine {
            let mounts = self.root.join("run/501");
            let trees = if with_trees { self.names.clone() } else { Vec::new() };
            Machine {
                access,
                helper: Box::new(Model { mounts: mounts.clone(), refuse, trees, calls: Rc::clone(&self.calls) }),
                volume: self.volume.clone(),
                mounts,
            }
        }

        fn run(&self, machine: &Machine) -> (u8, serde_json::Value) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = match backups(&self.options, &Targets::Configured, machine, &mut out, &mut err) {
                Ok(code) => code,
                Err(failure) => panic!("{}: {}", failure.outcome.name(), failure.detail),
            };
            (code, serde_json::from_slice(&out).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out))))
        }

        fn engine(&self) -> RusticEngine {
            let location = Location::local(self.root.join("repo").to_str().unwrap());
            RusticEngine::open(&location, PASSWORD).unwrap()
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    #[test]
    fn a_source_on_the_volume_is_backed_up_from_the_snapshot_under_its_own_path_and_the_hold_is_released() {
        let w = World::new(&[("a", "required")]);
        let machine = w.machine(Some(Access::Granted), None, true);
        let (code, j) = w.run(&machine);
        assert_eq!((code, j["outcome"].as_str()), (0, Some("ok")), "{j}");
        assert_eq!(j["pairs"][0]["read"], "snapshot");
        assert_eq!(w.calls(), ["take", "release 1"]);
        let source = w.volume.join("Users/a/a");
        let snapshots = w.engine().snapshots().unwrap();
        assert_eq!(snapshots[0].paths, [source.to_str().unwrap()], "never the mount's path");
        let into = w.root.join("restored");
        w.engine().restore("latest", source.to_str().unwrap(), &into).unwrap();
        assert_eq!(fs::read_to_string(into.join("doc.txt")).unwrap(), THEN, "what the snapshot held, not what is now");
    }

    #[test]
    fn without_full_disk_access_no_pair_starts_the_helper_is_not_asked_and_the_ledger_names_why() {
        let w = World::new(&[("a", "required"), ("b", "preferred")]);
        let machine = w.machine(Some(Access::Missing), None, true);
        let (code, j) = w.run(&machine);
        assert_eq!((code, j["outcome"].as_str()), (3, Some("failed")), "{j}");
        for pair in j["pairs"].as_array().unwrap() {
            assert_eq!((pair["outcome"].as_str(), pair["cause"].as_str()), (Some("failed"), Some("no-file-access")));
        }
        assert!(w.calls().is_empty(), "no snapshot was taken");
        assert!(w.engine().snapshots().unwrap().is_empty(), "nothing was stored");
        let store = Textfile::new(w.root.join("state/ledger.prom"), p_reserve_core::textfile::DEFAULT_PREFIX).unwrap();
        let entry = *store.load().unwrap().entry(&Pair::new("a", "good")).unwrap();
        assert_eq!((entry.last_outcome, entry.last_cause), (Some(Outcome::Failed), Some(Cause::NoFileAccess)));
    }

    #[test]
    fn where_the_helper_refuses_a_required_source_fails_with_its_code_a_preferred_one_is_read_live_and_a_hold_is_released_when_the_backup_fails()
     {
        let w = World::new(&[("req", "required"), ("pref", "preferred")]);
        let machine = w.machine(Some(Access::Granted), Some(HelperError::Refused(Code::Busy)), true);
        let (code, j) = w.run(&machine);
        let pairs = j["pairs"].as_array().unwrap();
        assert_eq!(
            (pairs[0]["outcome"].as_str(), pairs[0]["cause"].as_str()),
            (Some("failed"), Some("helper-refused"))
        );
        assert_eq!((pairs[1]["outcome"].as_str(), pairs[1]["read"].as_str()), (Some("ok"), Some("live")), "{j}");
        assert_eq!(code, 3);

        // A hold whose mount lacks the tree: the backup fails, and the hold is released all the same.
        let w = World::new(&[("req", "required")]);
        let machine = w.machine(Some(Access::Granted), None, false);
        let (_, j) = w.run(&machine);
        assert_eq!(j["pairs"][0]["outcome"], "failed", "{j}");
        assert_eq!(w.calls(), ["take", "release 1"]);
    }
}
