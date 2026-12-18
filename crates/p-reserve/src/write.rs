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
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use p_reserve_core::books::Books;
use p_reserve_core::dump::{self, Dump};
use p_reserve_core::engine::BackupSummary;
use p_reserve_core::leave_out;
use p_reserve_core::lock::Locks;
use p_reserve_core::marker::{Job, JobKind};
use p_reserve_core::snapshot::fda::{self, Access};
use p_reserve_core::snapshot::machine::Machine;
use p_reserve_core::snapshot::source;
use p_reserve_core::zfs::{self, Mounted};
use p_reserve_core::{Cause, Outcome, Pair, Run};
use serde::Serialize;

use crate::config::{Config, DumpConfig, TargetConfig, ZfsConfig, default_config, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::instances::{DumpRecord, Provisioned};
use crate::repo::{EXIT_LOCKED, ErrorBody, Failure, HAS_ENGINE, lock, lock_wait, plain};
use crate::site::{Located, Targets};

const SCHEMA_VERSION: u32 = 1;
/// How long a run keeps its hands off a group lock between two datasets.
const GROUP_YIELD: Duration = Duration::from_secs(2);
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
    let engine = crate::repo::engine_for_backup(&config.locate(target)?, password)?;
    let tags = [name.to_owned()];
    let summary = if dump.directory { engine.backup(&dump.path, &tags) } else { engine.backup_file(&dump.path, &tags) }
        .map_err(Failure::from)?;
    let note = dumped.remove().err().map(|e| format!("the dump is stored and could not be removed: {e}"));
    Ok(Backed { summary, from_snapshot: false, note })
}

/// The datasets directly below the dataset sources of this run that no dataset source of the file names, and whether
/// every listing answered. Each is said on stderr. A listing that did not answer is a failure of the run, not nothing.
fn undeclared_children(
    config: &Config,
    done: &[Done],
    zfs: &dyn zfs::Zfs,
    err: &mut impl Write,
) -> (Vec<String>, bool) {
    let declared: Vec<&str> = config.source.iter().filter_map(|s| s.zfs.as_ref()).map(|z| z.dataset.as_str()).collect();
    let mut listed = true;
    let mut found = Vec::new();
    for dataset in done.iter().filter_map(|d| config.source(&d.pair.source)).filter_map(|s| s.zfs.as_ref()) {
        match zfs.children(&dataset.dataset) {
            Ok(children) => {
                for child in children.into_iter().filter(|child| !declared.contains(&child.as_str())) {
                    let shown = p_reserve_core::text::for_log(&child);
                    let _ = writeln!(
                        err,
                        "preserve run: {shown}: a dataset below {} that no source of the file names",
                        dataset.dataset
                    );
                    found.push(child);
                }
            }
            Err(why) => {
                listed = false;
                let _ =
                    writeln!(err, "preserve run: the datasets below {} could not be listed: {why}", dataset.dataset);
            }
        }
    }
    found.sort();
    found.dedup();
    (found, listed)
}

/// Back up one dataset from its newest snapshot, mounted read-only at its own path and recorded under it, tagged with
/// the dataset and with `snap:<name>`. The group lock, where there is one, is held from the choice of the snapshot to
/// its unmount, so that whatever else works on the same snapshots (`zfs_send`) waits for this dataset only. A command
/// of ZFS that does not answer, a dataset with no snapshot, a mount that did not take and a store past its `deadline`
/// fail the pair, and the snapshot is unmounted all the same.
///
/// With a `deadline` the store runs in a child process of its own (`preserve __store`, [`store_child`]) in a process
/// group, which is killed at the deadline: the engine runs in this process and cannot be stopped from outside, and the
/// ssh of an SFTP target is a grandchild that must go with it. `child` is the program that is started for it, and
/// `clock` is the time the deadline is measured on (a test moves its own).
pub(crate) fn back_up_dataset(
    config: &Config,
    pair: &Pair,
    machine: &Machine,
    wait: Duration,
    child: &Path,
    clock: &dyn Fn() -> Instant,
) -> Result<Backed, Stopped> {
    let failed = |detail: String| Stopped::from(Failure { outcome: Outcome::Failed, detail, cause: None });
    let (source, dataset) = config
        .source(&pair.source)
        .and_then(|source| source.zfs.as_ref().map(|dataset| (source, dataset)))
        .ok_or_else(|| plain(format!("no dataset source called {:?} in the configuration", pair.source)))?;
    let target = config
        .target(&pair.target)
        .ok_or_else(|| plain(format!("no target called {:?} in the configuration", pair.target)))?;
    // Located first: where pledge gives no target, that is why the pair fails.
    let at = config.locate(target)?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    let mut group = Locks::default();
    if let Some(file) = &dataset.group_lock {
        let holder = format!("preserve run pid {}", std::process::id());
        group.take(file, wait, &holder).map_err(|e| Stopped::from(Failure::from(e)))?;
    }
    let snapshot = match machine.zfs.newest_snapshot(&dataset.dataset) {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return Err(failed(format!("{} has no snapshot", dataset.dataset))),
        Err(why) => return Err(failed(why)),
    };
    let mounted = Mounted::new(&*machine.zfs, &snapshot, &dataset.read_path()).map_err(failed)?;
    // The file of the snapshot that is read, so that what is left out is what that snapshot's owner wrote there. One that
    // cannot be used fails the pair and stores nothing.
    let stored = match leave_out::host_list(mounted.path()) {
        Err(why) => {
            Err(Failure { outcome: Outcome::Failed, detail: why.to_string(), cause: Some(Cause::ExcludesRefused) })
        }
        Ok(patterns) => match (dataset.deadline, &config.loaded_from) {
            (Some(seconds), Some(file)) => {
                let deadline = Duration::from_secs(seconds);
                store_in_child(child, file, &source.name, &target.name, &snapshot, deadline, clock)
            }
            _ => crate::repo::engine_for_backup(&at, &password).and_then(|engine| {
                let tags = zfs::tags(&dataset.dataset, &snapshot);
                engine.backup_as(mounted.path(), &dataset.read_path(), &tags, &patterns).map_err(Failure::from)
            }),
        },
    };
    let note = mounted.leave().err().map(|why| format!("{why}; the snapshot is unmounted by the next run"));
    drop(group);
    Ok(Backed { summary: stored?, from_snapshot: true, note })
}

/// The internal verb `preserve __store <config> <source> <target>`, started by a run under a deadline and by nothing
/// else: it stores what is mounted at the dataset's path and says what it stored as one JSON line on its standard
/// output. It is no part of the contract. It refuses to run at a terminal and without the snapshot's name on its
/// standard input, which a person typing it has no reason to give.
pub(crate) fn store_child(args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    // SAFETY: `isatty` takes a descriptor number and reads nothing through a pointer.
    if unsafe { libc::isatty(0) } == 1 {
        let _ = writeln!(err, "preserve __store: this is not a verb to type; a run starts it");
        return EXIT_USAGE;
    }
    let [config, source, target] = args else {
        let _ = writeln!(err, "preserve __store: wrong number of arguments");
        return EXIT_USAGE;
    };
    let mut snapshot = String::new();
    let _ = std::io::stdin().lock().take(4096).read_to_string(&mut snapshot);
    let snapshot = snapshot.trim();
    let stored = (|| -> Result<BackupSummary, Failure> {
        if !HAS_ENGINE {
            return Err(plain("this build has no repository engine (built without the engine-rustic feature)"));
        }
        let config = Config::load_or_empty(Path::new(config), &Targets::of_this_system())
            .map_err(|e| plain(e.to_string()))?
            .ok_or_else(|| plain("the configuration does not exist"))?;
        let dataset = config
            .source(source)
            .and_then(|s| s.zfs.as_ref())
            .ok_or_else(|| plain(format!("no dataset source called {:?}", p_reserve_core::text::shown(source))))?;
        if snapshot.split_once('@').is_none_or(|(of, name)| of != dataset.dataset || name.is_empty()) {
            return Err(plain("the snapshot named on standard input is not one of the dataset"));
        }
        let (_, at, password) = crate::maintain::target_of(&config, target)?;
        let patterns = leave_out::host_list(&dataset.read_path()).map_err(|why| Failure {
            outcome: Outcome::Failed,
            detail: why.to_string(),
            cause: Some(Cause::ExcludesRefused),
        })?;
        let engine = crate::repo::engine_for_backup(&at, &password)?;
        let tags = zfs::tags(&dataset.dataset, snapshot);
        Ok(engine.backup_as(&dataset.read_path(), &dataset.read_path(), &tags, &patterns)?)
    })();
    let io = |e: std::io::Error| {
        let _ = writeln!(std::io::stderr(), "preserve __store: cannot write the result: {e}");
    };
    match stored {
        Ok(summary) => {
            if let Err(e) =
                serde_json::to_writer(&mut *out, &summary).map_err(std::io::Error::from).and_then(|()| writeln!(out))
            {
                io(e);
                return EXIT_FAILED;
            }
            0
        }
        Err(failure) => {
            #[derive(Serialize)]
            struct Refused<'a> {
                outcome: &'static str,
                detail: &'a str,
            }
            let body = Refused { outcome: failure.outcome.name(), detail: &failure.detail };
            if let Err(e) =
                serde_json::to_writer(&mut *out, &body).map_err(std::io::Error::from).and_then(|()| writeln!(out))
            {
                io(e);
            }
            EXIT_FAILED
        }
    }
}

/// What the child of [`back_up_dataset`] said of a store.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Told {
    Stored(BackupSummary),
    Refused { outcome: Outcome, detail: String },
}

/// The clock a store's deadline is measured on: the real one. A test passes a clock of its own in its place.
pub(crate) fn real_time() -> Instant {
    Instant::now()
}

/// The program the child is started as: this one.
pub(crate) fn store_program() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/proc/self/exe"))
}

/// Run the store in a child of its own process group until `deadline`, then kill the group. A child that ends in time
/// says what it stored on its standard output.
fn store_in_child(
    child: &Path,
    config: &Path,
    source: &str,
    target: &str,
    snapshot: &str,
    deadline: Duration,
    clock: &dyn Fn() -> Instant,
) -> Result<BackupSummary, Failure> {
    use p_ermit::spawn::StdioOnly as _;
    let failed = |detail: String| Failure { outcome: Outcome::Failed, detail, cause: None };
    let mut started = Command::new(child)
        .args(["__store"])
        .arg(config)
        .args([source, target])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .process_group(0)
        .stdio_only()
        .spawn()
        .map_err(|e| failed(format!("cannot start the store: {e}")))?;
    let group = started.id() as libc::pid_t;
    if let Some(mut stdin) = started.stdin.take() {
        // The child reads one line; a child that has gone is found by its wait.
        let _ = writeln!(stdin, "{snapshot}");
    }
    let said = started.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.take(1 << 20).read_to_string(&mut text);
            text
        })
    });
    let until = clock() + deadline;
    let status = loop {
        match started.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if clock() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // SAFETY: `killpg` takes the number of the group this call started and no pointer.
                unsafe { libc::killpg(group, libc::SIGKILL) };
                let _ = started.kill();
                let _ = started.wait();
                break None;
            }
        }
    };
    // The group is gone with the child that was its leader, whatever the way it ended in: what it started goes too.
    // SAFETY: as above.
    unsafe { libc::killpg(group, libc::SIGKILL) };
    let text = said.and_then(|reader| reader.join().ok()).unwrap_or_default();
    let Some(status) = status else {
        return Err(failed(format!("deadline: the store was stopped after {} s", deadline.as_secs())));
    };
    match serde_json::from_str::<Told>(text.lines().last().unwrap_or_default()) {
        Ok(Told::Stored(summary)) if status.success() => Ok(summary),
        Ok(Told::Refused { outcome, detail }) => {
            Err(Failure { outcome, detail: p_reserve_core::text::for_log(&detail), cause: None })
        }
        _ => Err(failed(format!("the store ended without saying what it stored ({status})"))),
    }
}

/// Back up one source into one target. The repository is opened for this pair alone: an engine's index does not hold
/// what its own backup stored, so a second pair through it would store its blobs again. On a Mac a source on the
/// Data volume is read from a snapshot the root helper mounts and recorded under its own path, and the hold is
/// released when the backup has ended, whatever it was. A Mac's backup without Full Disk Access has gaps the person
/// did not choose: it does not start (a ledger entry `failed`, cause `no-file-access`). A check that cannot tell
/// does not stop it; the caller says so. `run` and the daemon's jobs both come through here.
pub(crate) fn back_up(config: &Config, pair: &Pair, machine: &Machine) -> Result<Backed, Stopped> {
    back_up_waiting(config, pair, machine, Duration::ZERO)
}

/// [`back_up`], waiting up to `wait` for the group lock of a dataset.
pub(crate) fn back_up_waiting(
    config: &Config,
    pair: &Pair,
    machine: &Machine,
    wait: Duration,
) -> Result<Backed, Stopped> {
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
    crate::repo::require_writer(target, "run")?;
    // Located first: where pledge gives no target, that is why the pair fails.
    let at = config.locate(target)?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    if let Some(dump) = &source.dump {
        return back_up_dump(config, &source.name, dump, target, &password);
    }
    if source.zfs.is_some() {
        return back_up_dataset(config, pair, machine, wait, &store_program(), &real_time);
    }
    // What a Mac leaves out, read now and refused before anything is opened or stored: a person's file that cannot be
    // used is no reason to take the default list in its place.
    let leave_out = match &config.from {
        Targets::Site(site) => leave_out::list(source.root(), &site.always_left_out(), site.excludes_file().as_deref())
            .map_err(|why| Stopped { run: Run::failed_because(Cause::ExcludesRefused), detail: why.to_string() })?,
        // A host leaves out what `.backup_excludes` in the root of the source names, and nothing else.
        Targets::Configured => leave_out::host_list(source.root())
            .map_err(|why| Stopped { run: Run::failed_because(Cause::ExcludesRefused), detail: why.to_string() })?,
    };
    let engine = crate::repo::engine_for_backup(&at, &password)?;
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
    // A target this machine does not write refuses the whole run, before a lock, a marker or a ledger entry: a run that
    // went on with the others would hide the mistake, and the refused pairs could not be told from pairs that failed.
    for target in session.config.target.iter().filter(|t| pairs.iter().any(|p| p.target == t.name)) {
        crate::repo::require_writer(target, "run")?;
    }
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
    // A run that was killed leaves its snapshot mounted: they are released before the first pair, as the kit did.
    let own: Vec<PathBuf> =
        session.config.source.iter().filter_map(|s| s.zfs.as_ref()).map(ZfsConfig::read_path).collect();
    for note in zfs::release_stale(&*machine.zfs, &own) {
        let _ = writeln!(err, "preserve run: {note}");
    }
    let mut group_busy: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut yielded = false;
    for pair in pairs {
        let group_lock =
            session.config.source(&pair.source).and_then(|s| s.zfs.as_ref()).and_then(|z| z.group_lock.clone());
        if yielded && group_lock.is_some() {
            // The group lock was just given up: its other taker is woken and takes it.
            std::thread::sleep(GROUP_YIELD);
        }
        // After one dataset did not get the group lock within the wait, the others of its file try once.
        let wait = if group_lock.as_ref().is_some_and(|file| group_busy.contains_key(file)) {
            Duration::ZERO
        } else {
            options.lock_wait
        };
        let stored = match unlocked.get(pair.target.as_str()) {
            Some(failure) => Err(Stopped { run: Run::ended(failure.outcome), detail: failure.detail.clone() }),
            None => back_up_waiting(&session.config, &pair, machine, wait),
        };
        yielded = group_lock.is_some();
        if let (Err(stopped), Some(file)) = (&stored, &group_lock)
            && stopped.run.outcome == Outcome::Locked
        {
            group_busy.entry(file.clone()).or_insert_with(|| stopped.detail.clone());
        }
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
    // After every declared source is backed up: a dataset below one that no source names has no pair, so no alert
    // would ever name the gap.
    let (undeclared, listed) = undeclared_children(&session.config, &done, &*machine.zfs, err);
    let mut worst = Outcome::worst(done.iter().map(|d| d.run.outcome)).unwrap_or(Outcome::Ok);
    if (!undeclared.is_empty() || !listed) && worst.severity() < Outcome::Failed.severity() {
        worst = Outcome::Failed;
    }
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
            /// Datasets below a dataset source that no source of the file names.
            #[serde(skip_serializing_if = "Vec::is_empty")]
            undeclared: Vec<String>,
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
        emit(out, "run", Body { outcome: worst.name(), pairs, undeclared }).map_err(io)?;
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

/// Make the repository of `target` where it is proven absent: `initialised` or `exists`; where the machine is not the
/// target's writer (`writer = false`) none is made, and a repository proven absent is `absent`. A failure says with
/// `true` that the location could not be looked at, so that nothing is known of what it holds.
#[cfg(feature = "engine-rustic")]
pub(crate) fn look(at: &Located<'_>, password: &str) -> Result<&'static str, (Failure, bool)> {
    use p_reserve_core::rustic::{Reprovisioned, find, find_sftp, reprovision, reprovision_sftp};
    let found = match at {
        Located::Site(link) => reprovision_sftp(&crate::repo::link_options(link), password),
        Located::Configured(target) => match (&target.sftp, target.writer) {
            (Some(sftp), true) => reprovision_sftp(&crate::repo::sftp_options(sftp), password),
            (Some(sftp), false) => find_sftp(&crate::repo::sftp_options(sftp), password),
            (None, true) => reprovision(&crate::repo::location(target), password),
            (None, false) => find(&crate::repo::location(target), password),
        },
    };
    match found {
        Ok(Reprovisioned::Initialised) => Ok("initialised"),
        Ok(Reprovisioned::Exists) => Ok("exists"),
        Ok(Reprovisioned::Absent) => Ok("absent"),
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
                zfs: Box::new(zfs::System::default()),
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

/// `run`, `verify` and the deadline on a model of ZFS: snapshots are directories, a mount copies one to the mount
/// point, an unmount removes it, and the repository is a real one on the local disk. What only a host with ZFS shows
/// (the real commands, a real mount, the device id of a fresh mount) is in the SPEC's "Risks, and what is known".
#[cfg(all(test, feature = "engine-tests", not(target_os = "macos")))]
mod zfs_tests {
    use std::cell::RefCell;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;

    use crate::guard::until;
    use p_reserve_core::engine::Engine;
    use p_reserve_core::rustic::{Location, Reprovisioned, RusticEngine, reprovision};
    use p_reserve_core::zfs::Zfs;

    use super::*;
    use crate::config::Config;
    use crate::maintain::{Tested, rotated, verify_pair};

    const PASSWORD: &str = "pw-for-the-zfs-test";

    fn write_mode(path: &Path, text: &str, mode: u32) {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Datasets with their snapshots (directories below `pool`, oldest first), and the table of what is mounted.
    struct Model {
        pool: PathBuf,
        live: PathBuf,
        snapshots: Vec<(String, Vec<String>)>,
        mounted: RefCell<Vec<PathBuf>>,
        calls: Rc<RefCell<Vec<String>>>,
        /// A mount point that cannot be unmounted: it is in use.
        busy: Option<PathBuf>,
        /// Datasets below the others, as `zfs list -r -d 1` shows them.
        children: Vec<String>,
        listing_fails: bool,
    }

    impl Zfs for Model {
        fn newest_snapshot(&self, dataset: &str) -> Result<Option<String>, String> {
            let snapshots = self.snapshots.iter().find(|(name, _)| name == dataset).map(|(_, all)| all);
            Ok(snapshots.and_then(|all| all.last()).map(|name| format!("{dataset}@{name}")))
        }

        fn children(&self, dataset: &str) -> Result<Vec<String>, String> {
            if self.listing_fails {
                return Err("zfs list failed: no answer".to_owned());
            }
            Ok(self
                .children
                .iter()
                .filter(|name| name.rsplit_once('/').is_some_and(|(of, _)| of == dataset))
                .cloned()
                .collect())
        }

        fn mountpoint(&self, dataset: &str) -> Result<Option<PathBuf>, String> {
            Ok(Some(self.live.join(dataset)))
        }

        fn mount(&self, snapshot: &str, at: &Path) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("mount {snapshot}"));
            let (dataset, name) = snapshot.split_once('@').unwrap();
            copy_dir(&self.pool.join(dataset).join(name), at);
            self.mounted.borrow_mut().push(at.to_owned());
            Ok(())
        }

        fn unmount(&self, at: &Path) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("unmount {}", at.file_name().unwrap().to_string_lossy()));
            if self.busy.as_deref() == Some(at) {
                return Err(format!("umount of {} failed: busy", at.display()));
            }
            self.mounted.borrow_mut().retain(|point| point != at);
            let _ = fs::remove_dir_all(at);
            Ok(())
        }

        fn mounts_below(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
            Ok(self.mounted.borrow().iter().filter(|point| point.starts_with(root)).cloned().collect())
        }
    }

    struct World {
        _dir: tempfile::TempDir,
        root: PathBuf,
        config: PathBuf,
        snap: PathBuf,
        calls: Rc<RefCell<Vec<String>>>,
    }

    impl World {
        /// `datasets`: each has a snapshot `old` (a file `data.txt` that says so) and a snapshot `new` (a file that
        /// says `new`, and a second, larger one), a live mount point with the snapshot's directory under `.zfs`, and a
        /// source and a pair of its own to the target `good`. `extra` is added to every `[source.zfs]` table, and
        /// `more` to the file.
        fn new(datasets: &[&str], extra: &str, more: &str) -> World {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let snap = root.join("snap");
            let mut text = format!("ledger = \"{}\"\n{more}\n", root.join("state/ledger.prom").display());
            for dataset in datasets {
                let name = dataset.replace('/', "-");
                for (snapshot, content) in [("old", "old\n"), ("new", "new\n")] {
                    for base in [
                        root.join("pool").join(dataset).join(snapshot),
                        root.join("live").join(dataset).join(".zfs/snapshot").join(snapshot),
                    ] {
                        fs::create_dir_all(base.join("d")).unwrap();
                        fs::write(base.join("data.txt"), content).unwrap();
                        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
                        let big: Vec<u8> = (0..200_000)
                            .map(|_| {
                                x ^= x << 13;
                                x ^= x >> 7;
                                x ^= x << 17;
                                (x >> 24) as u8
                            })
                            .collect();
                        fs::write(base.join("d/big.bin"), big).unwrap();
                    }
                }
                text.push_str(&format!(
                    "[[source]]\nname = \"{name}\"\n[source.zfs]\ndataset = \"{dataset}\"\nmount_root = \"{}\"\n{extra}\n\
                     [[pair]]\nsource = \"{name}\"\ntarget = \"good\"\n\n",
                    snap.display()
                ));
            }
            write_mode(&root.join("good.pw"), &format!("{PASSWORD}\n"), 0o600);
            text.push_str(&format!(
                "[[target]]\nname = \"good\"\nrepository = \"{}\"\npassword_file = \"{}\"\n",
                root.join("repo").display(),
                root.join("good.pw").display()
            ));
            let config = root.join("p-reserve.toml");
            write_mode(&config, &text, 0o644);
            p_reserve_core::testing::without_a_cache();
            let location = Location::local(root.join("repo").to_str().unwrap());
            assert_eq!(reprovision(&location, PASSWORD).unwrap(), Reprovisioned::Initialised);
            World { _dir: dir, root, config, snap, calls: Rc::default() }
        }

        fn zfs(&self, datasets: &[&str], busy: Option<PathBuf>) -> Model {
            Model {
                pool: self.root.join("pool"),
                live: self.root.join("live"),
                snapshots: datasets
                    .iter()
                    .map(|d| ((*d).to_owned(), vec!["old".to_owned(), "new".to_owned()]))
                    .collect(),
                mounted: RefCell::default(),
                calls: Rc::clone(&self.calls),
                busy,
                children: Vec::new(),
                listing_fails: false,
            }
        }

        fn machine(&self, zfs: Model) -> Machine {
            let mounts = self.root.join("run");
            Machine {
                access: None,
                helper: Box::new(p_reserve_core::snapshot::source::Lazy::new(|| {
                    Err(p_reserve_core::snapshot::source::HelperError::Unreachable("no helper".to_owned()))
                })),
                volume: self.root.join("vol"),
                mounts,
                zfs: Box::new(zfs),
            }
        }

        fn options(&self, lock_wait: Duration) -> Options {
            Options { config: self.config.clone(), ledger: None, json: true, lock_wait, target: None }
        }

        fn run(&self, machine: &Machine, lock_wait: Duration) -> (u8, serde_json::Value, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = match backups(&self.options(lock_wait), &Targets::Configured, machine, &mut out, &mut err) {
                Ok(code) => code,
                Err(failure) => panic!("{}: {}", failure.outcome.name(), failure.detail),
            };
            let json =
                serde_json::from_slice(&out).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out)));
            (code, json, String::from_utf8_lossy(&err).into_owned())
        }

        fn engine(&self) -> RusticEngine {
            RusticEngine::open(&Location::local(self.root.join("repo").to_str().unwrap()), PASSWORD).unwrap()
        }

        fn config(&self) -> Config {
            Config::load_or_empty(&self.config, &Targets::Configured).unwrap().unwrap()
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    #[test]
    fn a_dataset_is_stored_from_its_newest_snapshot_under_the_kits_path_and_tags_and_its_mount_is_released() {
        let w = World::new(&["dpool/home"], "", "");
        let (code, j, _) = w.run(&w.machine(w.zfs(&["dpool/home"], None)), Duration::ZERO);
        assert_eq!(
            (code, j["outcome"].as_str(), j["pairs"][0]["read"].as_str()),
            (0, Some("ok"), Some("snapshot")),
            "{j}"
        );
        assert_eq!(w.calls(), ["mount dpool/home@new", "unmount home"]);
        let stored = w.engine().snapshots().unwrap();
        let recorded = w.snap.join("dpool/home");
        assert_eq!(stored[0].paths, [recorded.to_str().unwrap()], "the path the kit recorded, never another");
        assert_eq!(stored[0].tags, ["dpool/home", "snap:new"]);
        let into = w.root.join("restored");
        w.engine().restore("latest", recorded.to_str().unwrap(), &into).unwrap();
        assert_eq!(
            fs::read_to_string(into.join("data.txt")).unwrap(),
            "new\n",
            "the newest snapshot, not an older one"
        );
        assert!(!recorded.exists(), "the mount point is gone with the mount");
    }

    #[test]
    fn a_snapshot_left_mounted_by_a_killed_run_is_released_first_and_one_that_stays_busy_fails_its_pair() {
        let w = World::new(&["dpool/home"], "", "");
        let model = w.zfs(&["dpool/home"], None);
        let at = w.snap.join("dpool/home");
        fs::create_dir_all(&at).unwrap();
        model.mounted.borrow_mut().push(at.clone());
        let (code, j, _) = w.run(&w.machine(model), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str()), (0, Some("ok")), "{j}");
        assert_eq!(w.calls(), ["unmount home", "mount dpool/home@new", "unmount home"]);

        let w = World::new(&["dpool/home"], "", "");
        let model = w.zfs(&["dpool/home"], Some(w.snap.join("dpool/home")));
        fs::create_dir_all(at_of(&w)).unwrap();
        model.mounted.borrow_mut().push(at_of(&w));
        let (code, j, err) = w.run(&w.machine(model), Duration::ZERO);
        assert_eq!((code, j["pairs"][0]["outcome"].as_str()), (3, Some("failed")), "{j}");
        assert!(err.contains("busy"), "{err}");
        assert!(w.engine().snapshots().unwrap().is_empty(), "nothing was stored over a mount that hides another");
    }

    fn at_of(w: &World) -> PathBuf {
        w.snap.join("dpool/home")
    }

    #[test]
    fn a_group_lock_that_is_held_ends_the_run_with_75_names_the_holder_and_the_later_datasets_wait_no_longer() {
        let lock = |w: &World| w.root.join("group.lock");
        let w = World::new(&["dpool/a", "dpool/b"], "group_lock = \"@LOCK@\"", "");
        let text = fs::read_to_string(&w.config).unwrap().replace("@LOCK@", lock(&w).to_str().unwrap());
        write_mode(&w.config, &text, 0o644);
        let mut holder = Locks::default();
        holder.take(&lock(&w), Duration::ZERO, "zfs_send pid 4242").unwrap();
        let began = Instant::now();
        let (code, j, err) = w.run(&w.machine(w.zfs(&["dpool/a", "dpool/b"], None)), Duration::from_secs(3));
        assert_eq!((code, j["outcome"].as_str()), (75, Some("locked")), "{j}");
        for pair in j["pairs"].as_array().unwrap() {
            assert_eq!(pair["outcome"], "locked", "{j}");
        }
        assert!(err.contains("zfs_send pid 4242"), "the holder is named: {err}");
        assert!(began.elapsed() < Duration::from_secs(7), "the second dataset did not wait the whole wait again");
        assert!(w.calls().is_empty(), "nothing was mounted without the lock");
        drop(holder);
        let (code, j, _) = w.run(&w.machine(w.zfs(&["dpool/a", "dpool/b"], None)), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str()), (0, Some("ok")), "the lock is free again: {j}");
    }

    #[test]
    fn a_store_past_its_deadline_fails_its_pair_ends_every_process_of_its_group_and_releases_the_mount() {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        let w = World::new(&["dpool/home"], "deadline = 1", "");
        let pids = w.root.join("pids");
        let stub = w.root.join("hangs.sh");
        write_mode(&stub, &format!("#!/bin/sh\nsleep 600 &\necho $! > {}\nexec sleep 600\n", pids.display()), 0o755);
        let pair = Pair::new("dpool-home", "good");
        // The deadline is measured on a clock of the test's own: it stands still until the stub has recorded the
        // process it started, and from then on every reading is two seconds later than the one before, so that the
        // deadline of one second is passed whenever the store looks, and no machine is too slow for the stub to have
        // got that far in time.
        let armed = AtomicBool::new(false);
        let passed = AtomicU64::new(0);
        let base = Instant::now();
        let clock = || {
            if armed.load(Ordering::SeqCst) {
                passed.fetch_add(2, Ordering::SeqCst);
            }
            base + Duration::from_secs(passed.load(Ordering::SeqCst))
        };
        let (stopped, grandchild) = std::thread::scope(|scope| {
            let recorded = scope.spawn(|| {
                let grandchild: u32 = until("the stub's record of the process it started", || {
                    fs::read_to_string(&pids).ok().and_then(|text| text.trim().parse().ok())
                });
                armed.store(true, Ordering::SeqCst);
                grandchild
            });
            let stopped = back_up_dataset(
                &w.config(),
                &pair,
                &w.machine(w.zfs(&["dpool/home"], None)),
                Duration::ZERO,
                &stub,
                &clock,
            );
            // A store that ends by itself never moves the clock: the thread would wait on, and the guard names it.
            (stopped, recorded.join().unwrap())
        });
        let stopped = match stopped {
            Err(stopped) => stopped,
            Ok(_) => panic!("a store that never ends was stored"),
        };
        assert_eq!(
            (stopped.run.outcome, stopped.detail.contains("deadline")),
            (Outcome::Failed, true),
            "{}",
            stopped.detail
        );
        assert_eq!(w.calls(), ["mount dpool/home@new", "unmount home"]);
        // The kill is a signal: the process is gone when the kernel has done with it, which no call here waits for.
        until("the process the child started is gone with it", || {
            let alive = fs::read_to_string(format!("/proc/{grandchild}/stat")).is_ok_and(|stat| !stat.contains(") Z "));
            (!alive).then_some(())
        });
    }

    #[test]
    fn a_dataset_below_a_source_that_no_source_names_is_named_after_every_declared_source_is_backed_up_and_fails_the_run()
     {
        let w = World::new(&["dpool/home", "dpool/home/kept"], "", "");
        let mut model = w.zfs(&["dpool/home", "dpool/home/kept"], None);
        model.children = vec!["dpool/home/kept".to_owned(), "dpool/home/new".to_owned()];
        let (code, j, err) = w.run(&w.machine(model), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str()), (3, Some("failed")), "{j}");
        assert_eq!(j["undeclared"], serde_json::json!(["dpool/home/new"]));
        for pair in j["pairs"].as_array().unwrap() {
            assert_eq!(pair["outcome"], "ok", "the declared sources were backed up first: {j}");
        }
        assert!(err.contains("dpool/home/new") && !err.contains("dpool/home/kept"), "{err}");

        // a listing that does not answer is no "nothing": the run fails and says which
        let mut model = w.zfs(&["dpool/home", "dpool/home/kept"], None);
        model.listing_fails = true;
        let (code, j, err) = w.run(&w.machine(model), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str()), (3, Some("failed")), "{j}");
        assert!(err.contains("could not be listed"), "{err}");

        let (code, j, _) = w.run(&w.machine(w.zfs(&["dpool/home", "dpool/home/kept"], None)), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str(), j.get("undeclared")), (0, Some("ok"), None), "{j}");
    }

    #[test]
    fn what_the_store_child_says_is_what_the_run_records_and_a_refusal_keeps_its_outcome() {
        let w = World::new(&["dpool/home"], "deadline = 30", "");
        let pair = Pair::new("dpool-home", "good");
        let said = |body: &str, exit: u8| {
            let stub = w.root.join("says.sh");
            write_mode(&stub, &format!("#!/bin/sh\ncat > /dev/null\necho '{body}'\nexit {exit}\n"), 0o755);
            back_up_dataset(
                &w.config(),
                &pair,
                &w.machine(w.zfs(&["dpool/home"], None)),
                Duration::ZERO,
                &stub,
                &real_time,
            )
        };
        let stored = said(r#"{"snapshot":"abc","added_bytes":5,"unreadable":2,"files":9}"#, 0).ok().unwrap();
        assert_eq!(
            (stored.summary.snapshot.as_str(), stored.summary.unreadable, stored.from_snapshot),
            ("abc", 2, true)
        );
        let refused = said(r#"{"outcome":"wrong-password","detail":"no"}"#, 3).err().unwrap();
        assert_eq!(refused.run.outcome, Outcome::WrongPassword);
        let silent = said("not json", 0).err().unwrap();
        assert_eq!(silent.run.outcome, Outcome::Failed);
        assert_eq!(w.calls().iter().filter(|c| c.starts_with("unmount")).count(), 3, "every mount was released");
    }

    #[test]
    fn the_restore_test_of_a_dataset_reads_a_file_of_the_snapshot_it_was_read_from_and_the_datasets_rotate_by_quarter()
    {
        let names = ["dpool/a", "dpool/b", "dpool/c"];
        let w = World::new(&names, "", "");
        let (code, j, _) = w.run(&w.machine(w.zfs(&names, None)), Duration::ZERO);
        assert_eq!(code, 0, "{j}");
        let config = w.config();
        let zfs = w.zfs(&names, None);
        let open = || Ok(Arc::new(w.engine()) as Arc<crate::repo::OpenedEngine>);
        let mut err = Vec::new();
        let pair = Pair::new("dpool-a", "good");
        let tested = verify_pair(&config, &pair, 0, &zfs, &open, &mut err);
        assert!(matches!(tested, Tested::Verified { .. }), "a copy that is what its snapshot holds");
        // The snapshot it was read from is gone from this host: nothing to compare with, which is no pass.
        fs::remove_dir_all(w.root.join("live/dpool/a/.zfs/snapshot/new")).unwrap();
        assert!(matches!(verify_pair(&config, &pair, 0, &zfs, &open, &mut err), Tested::Skipped(..)));
        // A snapshot that is not what was stored fails.
        let pair = Pair::new("dpool-b", "good");
        fs::write(w.root.join("live/dpool/b/.zfs/snapshot/new/d/big.bin"), b"changed").unwrap();
        fs::write(w.root.join("live/dpool/b/.zfs/snapshot/new/data.txt"), b"changed\n").unwrap();
        assert!(matches!(verify_pair(&config, &pair, 0, &zfs, &open, &mut err), Tested::Failed(..)));
        // One dataset of three per quarter, and every dataset within three quarters.
        let all: Vec<Pair> = config.pair.iter().map(|p| Pair::new(&p.source, &p.target)).collect();
        let day = |year: u64, month: u64| (year - 1970) * 365 * 86_400 + (month - 1) * 30 * 86_400 + 40 * 86_400;
        let mut seen = std::collections::BTreeSet::new();
        for quarter in 0..3 {
            let chosen = rotated(&config, all.clone(), day(2026, 1 + 3 * quarter));
            assert_eq!(chosen.len(), 1);
            seen.insert(chosen[0].source.clone());
        }
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn a_datasets_excludes_file_is_the_one_in_the_snapshot_read_and_the_restore_test_picks_nothing_it_names() {
        let w = World::new(&["dpool/x"], "", "");
        let in_snapshot = w.root.join("pool/dpool/x/new/.backup_excludes");
        let in_live = w.root.join("live/dpool/x/.zfs/snapshot/new/.backup_excludes");
        for file in [&in_snapshot, &in_live] {
            write_mode(file, ".backup_excludes\ndata.txt\n", 0o644);
        }
        let (code, j, _) = w.run(&w.machine(w.zfs(&["dpool/x"], None)), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str()), (0, Some("ok")), "{j}");
        let recorded = w.snap.join("dpool/x");
        let names: Vec<String> = w
            .engine()
            .list("latest", recorded.to_str().unwrap())
            .unwrap()
            .iter()
            .map(|node| String::from_utf8_lossy(&node.name).into_owned())
            .collect();
        assert_eq!(names, ["d"], "what the file names was stored");
        // the file the test picks is one that was stored: the first of the files the excludes leave
        let config = w.config();
        let zfs = w.zfs(&["dpool/x"], None);
        let open = || Ok(Arc::new(w.engine()) as Arc<crate::repo::OpenedEngine>);
        let tested = verify_pair(&config, &Pair::new("dpool-x", "good"), 0, &zfs, &open, &mut Vec::new());
        assert!(
            matches!(&tested, Tested::Verified { path, .. } if path == "d/big.bin"),
            "the test did not pick the one file left"
        );

        // a file that others can write fails the backup and the test alike, and the mount is released
        fs::set_permissions(&in_snapshot, fs::Permissions::from_mode(0o666)).unwrap();
        fs::set_permissions(&in_live, fs::Permissions::from_mode(0o666)).unwrap();
        let (code, j, _) = w.run(&w.machine(w.zfs(&["dpool/x"], None)), Duration::ZERO);
        assert_eq!(
            (code, j["pairs"][0]["outcome"].as_str(), j["pairs"][0]["cause"].as_str()),
            (3, Some("failed"), Some("excludes-refused")),
            "{j}"
        );
        assert_eq!(w.engine().snapshots().unwrap().len(), 1, "a refused file stored a snapshot");
        assert_eq!(w.calls().last().map(String::as_str), Some("unmount x"));
        let tested = verify_pair(&config, &Pair::new("dpool-x", "good"), 0, &zfs, &open, &mut Vec::new());
        assert!(matches!(&tested, Tested::Failed(_, cause, _) if cause.name() == "excludes-refused"));
    }

    #[test]
    fn a_backup_of_a_dataset_after_a_restic_backup_of_it_has_that_one_as_its_parent() {
        if std::process::Command::new("restic").arg("version").output().is_err() {
            assert!(std::env::var_os("PRESERVE_TESTS_STRICT").is_none(), "SKIPPED in strict mode: no restic");
            eprintln!("SKIPPED: no `restic` binary on the path; this test did not run");
            return;
        }
        let w = World::new(&["dpool/home"], "", "");
        // restic writes the repository the kit wrote: it is initialised again, by restic, in place of preserve's
        fs::remove_dir_all(w.root.join("repo")).unwrap();
        let restic = |args: &[&str]| {
            let out = std::process::Command::new("restic")
                .args(["--quiet", "--no-cache", "-r"])
                .arg(w.root.join("repo"))
                .args(args)
                .env("RESTIC_PASSWORD", PASSWORD)
                .output()
                .unwrap();
            assert!(out.status.success(), "restic {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        restic(&["init"]);
        // the kit's run: the newest snapshot mounted at the kit's path (here under the test's mount root)
        let at = w.snap.join("dpool/home");
        copy_dir(&w.root.join("pool/dpool/home/new"), &at);
        restic(&["backup", at.to_str().unwrap(), "--tag", "dpool/home", "--tag", "snap:new"]);
        fs::remove_dir_all(&at).unwrap();
        let listed = |json: String| serde_json::from_str::<Vec<serde_json::Value>>(&json).unwrap();
        let first = listed(restic(&["snapshots", "--json"]))[0]["id"].as_str().unwrap().to_owned();
        let (code, j, _) = w.run(&w.machine(w.zfs(&["dpool/home"], None)), Duration::ZERO);
        assert_eq!((code, j["outcome"].as_str()), (0, Some("ok")), "{j}");
        let all = listed(restic(&["snapshots", "--json"]));
        assert_eq!(all.len(), 2);
        let second = all.iter().find(|s| s["id"] != first.as_str()).unwrap();
        assert_eq!(second["parent"], first.as_str(), "the first backup after a switch finds its parent: {second}");
        restic(&["check"]);
    }
}
