//! The verbs that write to a repository: `run` and `reprovision`.
//!
//! Both work without a daemon and follow the rule of the start marker (`p_reserve_core::marker`): before a
//! writing job begins, the markers of jobs that began and never ended are turned into `interrupted` ledger
//! entries, and a marker is written and locked for the life of the job. `run` records every pair after it
//! is done, saving the ledger each time, and ends the marker with the last of them. Exit codes of `run`: 0 every
//! pair stored a clean snapshot, 1 the worst is a snapshot with files that could not be read, 3 some pair did
//! not store one (the outcome is named), 4 usage error. Of `reprovision`: 0 a repository was made or is there,
//! 3 failed, 4 usage error. The password comes from the target's `password_file` only.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use p_reserve_core::books::Books;
use p_reserve_core::engine::BackupSummary;
use p_reserve_core::marker::{Job, JobKind};
use p_reserve_core::{Outcome, Pair, Run};
use serde::Serialize;

use crate::config::{Config, DEFAULT_CONFIG, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::repo::{Failure, HAS_ENGINE, plain};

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
            Verb::Run => "usage: preserve run [--config FILE] [--ledger FILE] [--format text|json]\n",
            Verb::Reprovision => {
                "usage: preserve reprovision <target> [--config FILE] [--ledger FILE] [--format text|json]\n"
            }
        }
    }
}

struct Options {
    config: PathBuf,
    ledger: Option<PathBuf>,
    json: bool,
    target: Option<String>,
}

fn parse(verb: Verb, args: &[&str]) -> Result<Options, String> {
    let mut options = Options { config: PathBuf::from(DEFAULT_CONFIG), ledger: None, json: false, target: None };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = |what: &str| args.next().copied().ok_or_else(|| format!("{arg} needs {what}"));
        match arg {
            "--config" => options.config = value("a file")?.into(),
            "--ledger" => options.ledger = Some(value("a file")?.into()),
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
    pub(crate) fn open(config: &std::path::Path, ledger: Option<&std::path::Path>) -> Result<Session, Failure> {
        let config = Config::load(config)
            .map_err(|e| plain(e.to_string()))?
            .ok_or_else(|| plain(format!("{} does not exist", config.display())))?;
        let books = open_books(&config, ledger)?;
        books.recover().map_err(|e| plain(e.to_string()))?;
        Ok(Session { config, books })
    }

    pub(crate) fn job(&self, kind: JobKind, pairs: Vec<Pair>) -> Job {
        let started = SystemTime::now();
        let millis = started.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let name = match kind {
            JobKind::Backup => "run",
            JobKind::Prune => "prune",
            JobKind::Check => "check",
            JobKind::Reprovision => "reprovision",
        };
        Job { id: format!("{name}-{millis}-{}", std::process::id()), kind, pairs, started }
    }
}

/// The books of a configuration, with the ledger prepared (`ledger` replaces the configured path). Shared with the
/// daemon, so that every program that runs a job keeps the books one way.
pub(crate) fn open_books(config: &Config, ledger: Option<&std::path::Path>) -> Result<Books, Failure> {
    let path = ledger.unwrap_or_else(|| config.ledger_path());
    let books = Books::new(path, config.prefix(), config.marker_dir()).map_err(|e| plain(e.to_string()))?;
    books.prepare().map_err(|e| plain(e.to_string()))?;
    Ok(books)
}

/// How one pair ended, for the report.
struct Done {
    pair: Pair,
    run: Run,
    snapshot: Option<String>,
    /// The engine's own words, for stderr in text output only.
    detail: Option<String>,
}

/// Back up one source into one target. The repository is opened for this pair alone: an engine's index does not hold
/// what its own backup stored, so a second pair through it would store its blobs again.
pub(crate) fn back_up(config: &Config, pair: &Pair) -> Result<BackupSummary, Failure> {
    let source = config
        .source(&pair.source)
        .ok_or_else(|| plain(format!("no source called {:?} in the configuration", pair.source)))?;
    let target = config
        .target(&pair.target)
        .ok_or_else(|| plain(format!("no target called {:?} in the configuration", pair.target)))?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    let engine = crate::repo::engine(target, &password)?;
    Ok(engine.backup(&source.path, std::slice::from_ref(&source.name))?)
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
    let result = match verb {
        Verb::Run => backups(&options, out, err),
        Verb::Reprovision => reprovision(&options, out),
    };
    match result {
        Ok(code) => code,
        Err(failure) => {
            if options.json {
                #[derive(Serialize)]
                struct Body {
                    outcome: &'static str,
                }
                // the engine's own words are not forwarded to a machine reader: the outcome is the code
                let _ = emit(out, "error", Body { outcome: failure.outcome.name() });
            } else {
                let _ = writeln!(err, "preserve {}: {}: {}", verb.name(), failure.outcome.name(), failure.detail);
            }
            EXIT_FAILED
        }
    }
}

fn backups(options: &Options, out: &mut impl Write, err: &mut impl Write) -> Result<u8, Failure> {
    if !HAS_ENGINE {
        return Err(plain("this build has no repository engine (built without the engine-rustic feature)"));
    }
    let session = Session::open(&options.config, options.ledger.as_deref())?;
    if session.config.pair.is_empty() {
        return Err(plain("the configuration declares no [[pair]]: there is nothing to back up"));
    }
    let pairs: Vec<Pair> = session.config.pair.iter().map(|p| Pair::new(&p.source, &p.target)).collect();
    let job = session.job(JobKind::Backup, pairs.clone());
    let marker = session.books.begin(&job).map_err(|e| plain(e.to_string()))?;
    let mut done = Vec::new();
    for pair in pairs {
        let (run, snapshot, detail) = match back_up(&session.config, &pair) {
            Ok(summary) => (summary.run(), Some(summary.snapshot.clone()), None),
            Err(failure) => (Run::ended(failure.outcome), None, Some(failure.detail)),
        };
        // After every pair: a run that dies keeps what it had done, and the marker names the rest.
        session.books.record(pair.clone(), run, SystemTime::now()).map_err(|e| plain(e.to_string()))?;
        done.push(Done { pair, run, snapshot, detail });
    }
    marker.end().map_err(|e| plain(e.to_string()))?;
    let worst = Outcome::worst(done.iter().map(|d| d.run.outcome)).unwrap_or(Outcome::Ok);
    let code = match worst {
        Outcome::Ok | Outcome::Deferred => 0,
        Outcome::Incomplete => EXIT_INCOMPLETE,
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
            })
            .collect();
        emit(out, "run", Body { outcome: worst.name(), pairs }).map_err(io)?;
    } else {
        for d in &done {
            writeln!(
                out,
                "{} -> {}: {} ({} bytes added, {} files unreadable)",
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

#[cfg(feature = "engine-rustic")]
pub(crate) fn initialise(target: &crate::config::TargetConfig, password: &str) -> Result<&'static str, Failure> {
    use p_reserve_core::rustic::{Location, Reprovisioned, reprovision};
    let location = Location { repository: target.repository.clone(), options: target.options.clone() };
    Ok(match reprovision(&location, password)? {
        Reprovisioned::Initialised => "initialised",
        Reprovisioned::Exists => "exists",
    })
}

#[cfg(not(feature = "engine-rustic"))]
pub(crate) fn initialise(_target: &crate::config::TargetConfig, _password: &str) -> Result<&'static str, Failure> {
    Err(plain("this build has no repository engine (built without the engine-rustic feature)"))
}

fn reprovision(options: &Options, out: &mut impl Write) -> Result<u8, Failure> {
    if !HAS_ENGINE {
        return Err(plain("this build has no repository engine (built without the engine-rustic feature)"));
    }
    let name = options.target.as_deref().unwrap_or_default();
    let session = Session::open(&options.config, options.ledger.as_deref())?;
    let target = session.config.target(name).ok_or_else(|| {
        plain(format!("no target called {:?} in the configuration", p_reserve_core::text::shown(name)))
    })?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    // The pairs of this target are what a job that dies half-way leaves unknown.
    let pairs: Vec<Pair> = session
        .config
        .pair
        .iter()
        .filter(|p| p.target == target.name)
        .map(|p| Pair::new(&p.source, &p.target))
        .collect();
    let marker = session.books.begin(&session.job(JobKind::Reprovision, pairs)).map_err(|e| plain(e.to_string()))?;
    let result = initialise(target, &password);
    // Reprovision records no run: the marker goes, the ledger is not touched.
    marker.end().map_err(|e| plain(e.to_string()))?;
    let state = result?;
    let io = |e: std::io::Error| plain(format!("cannot write the result: {e}"));
    if options.json {
        #[derive(Serialize)]
        struct Body<'a> {
            target: &'a str,
            result: &'static str,
        }
        emit(out, "reprovision", Body { target: &target.name, result: state }).map_err(io)?;
    } else {
        writeln!(out, "{}: {state}", target.name).map_err(io)?;
    }
    Ok(0)
}
