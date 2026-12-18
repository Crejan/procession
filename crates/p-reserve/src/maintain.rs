//! The verbs that keep a repository in order: `prune`, `check` and `verify`.
//!
//! Like the others they work without a daemon and read the password only from the target's `password_file`.
//!
//! On a Mac `check` and `verify` can show names from a repository (a finding of a damaged one, the file read back), so
//! they ask for the device owner's yes before they open one, as `ls` does (`crate::owner`). `prune` shows no name and
//! asks nothing.
//!
//! - `prune <target> [--dry-run]` forgets the snapshots the target's `[target.retention]` does not keep, then
//!   prunes what no snapshot uses. A target without a policy is refused: nothing is forgotten without one. It is a
//!   writing job: a start marker with the target's pairs is written first and ends with the job, and the markers of
//!   jobs that never ended become `interrupted` entries before it starts (`p_reserve_core::marker`). A dry run
//!   writes nothing and takes no marker. Exit 0 done, 3 failed, 4 usage.
//! - `check <target>` checks the structure of the repository and, where `[target.check] read_groups = N` is set,
//!   reads back one of N parts of its data, the next part 30 days later. Same marker. Exit 0 sound, 3 not sound or
//!   failed, 4 usage. A warning is shown and does not change the exit code.
//! - `verify [--register FILE] [--ledger FILE]` is the restore test of every declared pair. Of a tree: one file of the
//!   latest snapshot of the source is read back out of the target and compared by SHA-256 with the file in the source;
//!   nothing is written, to the repository or to a disk. Of a dump source: the latest dump is restored into
//!   `dump.scratch` and `dump.verify` run on it (`p_reserve_core::verify`). Exit 0 every pair verified, 1 a pair could
//!   not be tested (nothing proved), 3 a pair failed or the register's line or the ledger could not be written, 4
//!   usage. `--register` appends the run's one line to fundament's restore-test register
//!   (`p_reserve_core::register`).
//!
//! Each records in the ledger how it ended for its target (`p_reserve_core::maintenance`: a result and a cause of a
//! fixed list, never the engine's words), as the daemon's jobs do, so that `health` shows a failure until the same job
//! ends well; no pair's freshness is moved. Nothing is recorded by a dry run, or by a verb that ended before it had
//! its target to look at (a usage error, no yes, a lock not had). The judging of a result is here for both.
//!
//! Each holds the lock of the targets it opens (`lock_file`) from before it opens them until it ends; `verify` takes
//! all of them before its first pair. A lock not had within `--lock-wait` ends the verb: outcome `locked`, exit 75.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use p_reserve_core::books::Books;
use p_reserve_core::engine::CheckSummary;
use p_reserve_core::ledger::is_name;
use p_reserve_core::lock::Locks;
use p_reserve_core::maintenance::{Maintenance, MaintenanceCause, MaintenanceResult};
use p_reserve_core::marker::JobKind;
use p_reserve_core::register;
use p_reserve_core::textfile::{self, CheckResult};
use p_reserve_core::verify::{Verdict, check_part, verify_dump, verify_source, verify_zfs};
use p_reserve_core::zfs::{self, Zfs};
use p_reserve_core::{Cause, Outcome, Pair};
use serde::Serialize;

use crate::config::{Config, TargetConfig, default_config, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::owner::Reading;
use crate::repo::{ErrorBody, Failure, HAS_ENGINE, OpenedEngine, consent, lock, lock_wait, plain};
use crate::site::{self, Located, Targets};
use crate::write::Session;

const SCHEMA_VERSION: u32 = 1;
/// The exit code of a `verify` in which no pair failed and some could not be compared.
pub const EXIT_NOT_PROVED: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Prune,
    Check,
    Verify,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Verb::Prune => "prune",
            Verb::Check => "check",
            Verb::Verify => "verify",
        }
    }

    fn usage(self) -> &'static str {
        match self {
            Verb::Prune => {
                "usage: preserve prune <target> [--dry-run] [--config FILE] [--ledger FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
            Verb::Check => {
                "usage: preserve check <target> [--metrics FILE --backup NAME] [--config FILE] [--ledger FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
            Verb::Verify => {
                "usage: preserve verify [--register FILE] [--config FILE] [--ledger FILE] [--lock-wait SECONDS] [--format text|json]\n"
            }
        }
    }
}

struct Options {
    config: PathBuf,
    ledger: Option<PathBuf>,
    register: Option<PathBuf>,
    metrics: Option<PathBuf>,
    backup: Option<String>,
    json: bool,
    dry_run: bool,
    lock_wait: Duration,
    target: Option<String>,
}

fn parse(verb: Verb, args: &[&str]) -> Result<Options, String> {
    let mut options = Options {
        config: default_config(),
        ledger: None,
        register: None,
        metrics: None,
        backup: None,
        json: false,
        dry_run: false,
        lock_wait: Duration::ZERO,
        target: None,
    };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = |what: &str| args.next().copied().ok_or_else(|| format!("{arg} needs {what}"));
        match arg {
            "--config" => options.config = value("a file")?.into(),
            "--lock-wait" => options.lock_wait = lock_wait(value("seconds")?)?,
            "--ledger" => options.ledger = Some(value("a file")?.into()),
            "--dry-run" if verb == Verb::Prune => options.dry_run = true,
            "--register" if verb == Verb::Verify => options.register = Some(value("a file")?.into()),
            "--metrics" if verb == Verb::Check => options.metrics = Some(value("a file")?.into()),
            "--backup" if verb == Verb::Check => {
                let name = value("a name")?;
                if !is_name(name) {
                    return Err(format!(
                        "{} is not a plain word [a-z0-9][a-z0-9._-]{{0,63}}",
                        p_reserve_core::text::shown(name)
                    ));
                }
                options.backup = Some(name.to_owned());
            }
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
            positional if verb != Verb::Verify && options.target.is_none() => {
                options.target = Some(positional.to_owned());
            }
            _ => return Err("wrong number of arguments".to_owned()),
        }
    }
    if verb != Verb::Verify && options.target.is_none() {
        return Err("wrong number of arguments".to_owned());
    }
    if options.metrics.is_some() != options.backup.is_some() {
        return Err("--metrics and --backup go together".to_owned());
    }
    Ok(options)
}

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    schema_version: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    body: T,
}

fn emit<T: Serialize>(out: &mut impl Write, kind: &'static str, body: T) -> std::io::Result<()> {
    serde_json::to_writer(&mut *out, &Envelope { schema_version: SCHEMA_VERSION, kind, body })?;
    writeln!(out)
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Run the verb; returns the process exit code.
pub fn run(verb: Verb, args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    run_on(verb, args, &Targets::of_this_system(), &Reading::of_this_system(), &zfs::System::default(), out, err)
}

/// [`run`] on a system whose targets come from `from` and where `reading` is what showing names of a repository takes
/// and `zfs` is what a dataset's restore test asks of the host.
pub(crate) fn run_on(
    verb: Verb,
    args: &[&str],
    from: &Targets,
    reading: &Reading,
    zfs: &dyn Zfs,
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
    let result = if !HAS_ENGINE {
        Err(plain("this build has no repository engine (built without the engine-rustic feature)"))
    } else {
        match verb {
            Verb::Prune => prune(&options, from, out),
            Verb::Check => check(&options, from, reading, out, err),
            Verb::Verify => verify(&options, from, reading, zfs, out, err),
        }
    };
    match result {
        Ok(code) => code,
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

/// The target `name` of the configuration, located, and its password.
pub(crate) fn target_of<'a>(
    config: &'a Config,
    name: &str,
) -> Result<(&'a TargetConfig, Located<'a>, String), Failure> {
    let target = config.target(name).ok_or_else(|| {
        plain(format!("no target called {:?} in the configuration", p_reserve_core::text::shown(name)))
    })?;
    let at = config.locate(target)?;
    let password = read_secret(&target.password_file).map_err(|e| plain(e.to_string()))?;
    Ok((target, at, password))
}

/// How a job that failed so is recorded.
pub(crate) type Judged = (MaintenanceResult, Option<MaintenanceCause>);

pub(crate) fn failed(failure: &Failure) -> Judged {
    (MaintenanceResult::Failed, Some(MaintenanceCause::failure(failure.outcome, failure.cause)))
}

/// What a check says of its target.
pub(crate) fn judged_check(result: &Result<CheckSummary, Failure>) -> Judged {
    match result {
        Ok(summary) if summary.sound() => (MaintenanceResult::Ok, None),
        Ok(_) => (MaintenanceResult::Failed, Some(MaintenanceCause::NOT_SOUND)),
        Err(failure) => failed(failure),
    }
}

/// What the restore tests of one target's pairs say of it: failed where one failed, else skipped where one could prove
/// nothing, with the first such pair's cause.
pub(crate) fn judged_tests<'a>(tests: impl IntoIterator<Item = &'a Tested>) -> Judged {
    let mut skipped = None;
    for tested in tests {
        match tested {
            Tested::Failed(_, cause, _) => return (MaintenanceResult::Failed, Some(*cause)),
            Tested::Skipped(cause, _) => skipped = skipped.or(Some(*cause)),
            Tested::Verified { .. } => {}
        }
    }
    match skipped {
        Some(cause) => (MaintenanceResult::Skipped, Some(cause)),
        None => (MaintenanceResult::Ok, None),
    }
}

/// Record in the ledger how a verb's job ended for `target`.
fn note(books: &Books, target: &str, task: Maintenance, (result, cause): Judged) -> Result<(), Failure> {
    books.maintained(target, task, result, cause, SystemTime::now()).map(drop).map_err(|e| plain(e.to_string()))
}

/// The pairs of `target` that the configuration declares: what a job on it that dies half-way leaves unknown.
pub(crate) fn pairs_of(config: &Config, target: &str) -> Vec<Pair> {
    config.pair.iter().filter(|p| p.target == target).map(|p| Pair::new(&p.source, &p.target)).collect()
}

/// The pairs a restore test takes: a tree or a dump every time, and of the datasets (`[source.zfs]`) as many as
/// `verify_datasets` says (1 where left out), the ones this quarter's turn has come to. The rotation keeps no state:
/// it is the quarter of `now` that moves it.
pub(crate) fn rotated(config: &Config, pairs: Vec<Pair>, now: u64) -> Vec<Pair> {
    let dataset_of = |pair: &Pair| config.source(&pair.source).and_then(|s| s.zfs.as_ref()).map(|z| z.dataset.as_str());
    let mut datasets: Vec<&str> = pairs.iter().filter_map(dataset_of).collect();
    datasets.sort_unstable();
    datasets.dedup();
    let limit = config.verify_datasets.unwrap_or(1).max(1) as usize;
    let date = register::local_date(now).unwrap_or_default();
    let mut parts = date.split('-').map(|part| part.parse::<i64>().unwrap_or(0));
    let (year, month) = (parts.next().unwrap_or(0), parts.next().unwrap_or(1));
    let chosen =
        zfs::quarter_rotation(&datasets, limit, i32::try_from(year).unwrap_or(0), u32::try_from(month).unwrap_or(1));
    pairs.iter().filter(|pair| dataset_of(pair).is_none_or(|dataset| chosen.contains(&dataset))).cloned().collect()
}

fn io(e: std::io::Error) -> Failure {
    plain(format!("cannot write the result: {e}"))
}

fn prune(options: &Options, from: &Targets, out: &mut impl Write) -> Result<u8, Failure> {
    let name = options.target.as_deref().unwrap_or_default();
    let session = Session::open(&options.config, from, options.ledger.as_deref())?;
    let declared = session.config.target(name);
    if let Some(target) = declared {
        crate::repo::require_writer(target, "prune")?;
    }
    if let Some(target) = declared
        && target.retention.is_none()
    {
        let table = if *from == Targets::Configured { "target.retention" } else { "site.retention" };
        return Err(plain(format!("target {} declares no [{table}]: nothing is forgotten without one", target.name)));
    }
    // a dry run records nothing, not even that it failed
    let unopened = |failure: Failure| {
        if !options.dry_run && declared.is_some() {
            note(&session.books, name, Maintenance::Prune, failed(&failure))?;
        }
        Err::<(), Failure>(failure)
    };
    let (target, at, password) = match target_of(&session.config, name) {
        Ok(found) => found,
        Err(failure) => return unopened(failure).map(|()| EXIT_FAILED),
    };
    let policy = match session.config.from.retention_of(target) {
        Ok(Some(keeping)) => keeping.retention.policy(),
        Ok(None) => return Err(plain("the target declares no retention")),
        Err(failure) => return unopened(failure).map(|()| EXIT_FAILED),
    };
    let mut locks = Locks::default();
    lock(&mut locks, target, options.lock_wait, "prune")?;
    let engine = match crate::repo::engine(&at, &password) {
        Ok(engine) => engine,
        Err(failure) => return unopened(failure).map(|()| EXIT_FAILED),
    };
    // a dry run writes nothing, so it has no job to begin
    let marker = if options.dry_run {
        None
    } else {
        let job = session.job(JobKind::Prune, pairs_of(&session.config, &target.name), Some(&target.name));
        Some(session.books.begin(&job).map_err(|e| plain(e.to_string()))?)
    };
    let result = engine.prune(&policy, &crate::config::prune_limits(target), options.dry_run).map_err(Failure::from);
    if let Some(marker) = marker {
        let judged = result.as_ref().map_or_else(failed, |_| (MaintenanceResult::Ok, None));
        // a marker that stays says the job's result is not in the ledger
        note(&session.books, &target.name, Maintenance::Prune, judged)?;
        marker.end().map_err(|e| plain(e.to_string()))?;
    }
    let summary = result?;
    if options.json {
        #[derive(Serialize)]
        struct Body<'a> {
            target: &'a str,
            dry_run: bool,
            forgotten: &'a [String],
            kept: u64,
            reclaimable_bytes: u64,
        }
        let body = Body {
            target: &target.name,
            dry_run: summary.dry_run,
            forgotten: &summary.forgotten,
            kept: summary.kept,
            reclaimable_bytes: summary.reclaimable_bytes,
        };
        emit(out, "prune", body).map_err(io)?;
    } else if summary.dry_run {
        writeln!(out, "{}: would forget {} snapshots and keep {}", target.name, summary.forgotten.len(), summary.kept)
            .map_err(io)?;
        for id in &summary.forgotten {
            writeln!(out, "  {id}").map_err(io)?;
        }
    } else {
        writeln!(
            out,
            "{}: forgot {} snapshots, kept {}, {} bytes no snapshot uses any more",
            target.name,
            summary.forgotten.len(),
            summary.kept,
            summary.reclaimable_bytes
        )
        .map_err(io)?;
    }
    Ok(0)
}

fn check(
    options: &Options,
    from: &Targets,
    reading: &Reading,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<u8, Failure> {
    let name = options.target.as_deref().unwrap_or_default();
    let session = Session::open(&options.config, from, options.ledger.as_deref())?;
    // Before pledge is asked, the password is read and the lock is taken; an unknown target asks nobody.
    let declared = session.config.target(name).is_some();
    if declared {
        consent("check files", &[name], reading)?;
    }
    // a check that could not begin is a failed one for whoever reads the metrics, with one error
    let mut unopened = |failure: Failure, began: Option<Instant>| {
        if declared {
            note(&session.books, name, Maintenance::Check, failed(&failure))?;
            let took = began.map_or(Duration::ZERO, |began| began.elapsed());
            if let Err(why) = publish(options, &session.config, name, took, false, 1) {
                let _ = writeln!(err, "preserve check: the metrics are not written: {why}");
            }
        }
        Err::<u8, Failure>(failure)
    };
    let (target, at, password) = match target_of(&session.config, name) {
        Ok(found) => found,
        Err(failure) => return unopened(failure, None),
    };
    let mut locks = Locks::default();
    lock(&mut locks, target, options.lock_wait, "check")?;
    let began = Instant::now();
    let part = check_part(target.check.and_then(|c| c.read_groups).unwrap_or(0), unix_now());
    let engine = match crate::repo::engine(&at, &password) {
        Ok(engine) => engine,
        Err(failure) => return unopened(failure, Some(began)),
    };
    let job = session.job(JobKind::Check, pairs_of(&session.config, &target.name), Some(&target.name));
    let marker = session.books.begin(&job).map_err(|e| plain(e.to_string()))?;
    let result = engine.check(part).map_err(Failure::from);
    note(&session.books, &target.name, Maintenance::Check, judged_check(&result))?;
    marker.end().map_err(|e| plain(e.to_string()))?;
    let (sound, errors) = match &result {
        Ok(summary) => (summary.sound(), summary.errors.len() as u64),
        Err(_) => (false, 1),
    };
    let unpublished = publish(options, &session.config, &target.name, began.elapsed(), sound, errors).err();
    let summary = result?;
    if options.json {
        #[derive(Serialize)]
        struct Body<'a> {
            target: &'a str,
            sound: bool,
            errors: usize,
            warnings: usize,
            read_subset: Option<(u32, u32)>,
        }
        let body = Body {
            target: &target.name,
            sound: summary.sound(),
            errors: summary.errors.len(),
            warnings: summary.warnings.len(),
            read_subset: summary.read_subset,
        };
        emit(out, "check", body).map_err(io)?;
    } else {
        let read = match summary.read_subset {
            Some((n, m)) => format!("data read: part {n} of {m}"),
            None => "structure only".to_owned(),
        };
        let state = if summary.sound() { "sound" } else { "NOT sound" };
        writeln!(
            out,
            "{}: {state} ({read}, {} errors, {} warnings)",
            target.name,
            summary.errors.len(),
            summary.warnings.len()
        )
        .map_err(io)?;
        for line in summary.errors.iter().chain(&summary.warnings) {
            let _ = writeln!(err, "preserve check: {}: {line}", target.name);
        }
    }
    if let Some(why) = &unpublished {
        let _ = writeln!(err, "preserve check: the metrics are not written: {why}");
    }
    Ok(if summary.sound() && unpublished.is_none() { 0 } else { EXIT_FAILED })
}

/// Write the four families of `check --metrics`, where the options ask for them: the check of `target` ended now
/// and took `took`. A file that cannot be written is the answer (its path is not in it).
fn publish(
    options: &Options,
    config: &Config,
    target: &str,
    took: Duration,
    sound: bool,
    errors: u64,
) -> Result<(), String> {
    let (Some(file), Some(backup)) = (&options.metrics, &options.backup) else {
        return Ok(());
    };
    let result = CheckResult { ended: SystemTime::now(), took, sound, errors };
    textfile::write_check(file, config.prefix(), backup, target, &result).map_err(|e| e.to_string())
}

/// How the restore test of one pair ended.
pub(crate) enum Tested {
    Verified {
        snapshot: String,
        path: String,
        bytes: u64,
    },
    Skipped(MaintenanceCause, &'static str),
    /// The words, which may name a file of the snapshot; the cause, which names none; the ledger cause, where pledge
    /// gave no target.
    Failed(String, MaintenanceCause, Option<Cause>),
}

/// The restore test of `pair`, its target opened by `open`. `err` gets what is left behind of a dump.
pub(crate) fn verify_pair(
    config: &Config,
    pair: &Pair,
    seed: u64,
    zfs: &dyn Zfs,
    open: &dyn Fn() -> Result<Arc<OpenedEngine>, Failure>,
    err: &mut dyn Write,
) -> Tested {
    let mut attempt = || -> Result<Verdict, Failure> {
        let source = config
            .source(&pair.source)
            .ok_or_else(|| plain(format!("no source called {:?} in the configuration", pair.source)))?;
        // A dataset is compared with the snapshot it was read from, which is still there until sanoid takes it.
        if let Some(dataset) = &source.zfs {
            return Ok(verify_zfs(open()?.as_ref(), zfs, &dataset.dataset, &dataset.mount_root)?);
        }
        // A dump is gone once it is stored: there is nothing live to compare with, so its own command reads it.
        let Some(dump) = &source.dump else {
            return Ok(verify_source(open()?.as_ref(), &source.name, source.root(), seed)?);
        };
        let (Some(command), Some(scratch)) = (&dump.verify, &dump.scratch) else {
            let words = "the source declares no dump.verify and dump.scratch";
            return Ok(Verdict::Skipped(MaintenanceCause::NO_TEST, words));
        };
        let (verdict, left) = verify_dump(open()?.as_ref(), &source.name, command, scratch)?;
        if let Some(note) = left {
            let _ = writeln!(err, "preserve verify: {}: {note}", source.name);
        }
        Ok(verdict)
    };
    match attempt() {
        Ok(Verdict::Verified { snapshot, path, bytes }) => Tested::Verified { snapshot, path, bytes },
        Ok(Verdict::Skipped(cause, words)) => Tested::Skipped(cause, words),
        Ok(Verdict::Failed(cause, words)) => Tested::Failed(words, cause, None),
        Err(failure) => Tested::Failed(
            format!("{}: {}", failure.outcome.name(), failure.detail),
            MaintenanceCause::failure(failure.outcome, failure.cause),
            failure.cause,
        ),
    }
}

/// The seed of a restore test: one that changes by the day, so that the next test samples another file.
pub(crate) fn seed() -> u64 {
    unix_now() / 86_400
}

/// Append the line of this run to the restore-test register.
fn record(file: &Path, config: &Config, done: &[(Pair, Tested)], took: Duration) -> Result<(), String> {
    let mut run = register::Run { seconds: took.as_secs(), ..register::Run::default() };
    for (pair, tested) in done {
        match config.source(&pair.source).map(|source| source.dump.is_some()) {
            Some(true) => run.dumps = true,
            _ => run.trees = true,
        }
        if !run.targets.contains(&pair.target.as_str()) {
            run.targets.push(&pair.target);
        }
        match tested {
            Tested::Verified { .. } => run.verified += 1,
            Tested::Skipped(..) => run.skipped += 1,
            Tested::Failed(reason, ..) => run.failed.push((&pair.source, reason)),
        }
    }
    let date = register::local_date(unix_now()).ok_or("the local date cannot be told")?;
    register::append(file, &run.line(&date)).map_err(|e| e.to_string())
}

fn verify(
    options: &Options,
    from: &Targets,
    reading: &Reading,
    zfs: &dyn Zfs,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<u8, Failure> {
    let config = Config::load_or_empty(&options.config, from)
        .map_err(|e| plain(e.to_string()))?
        .ok_or_else(|| plain(format!("{} does not exist", options.config.display())))?;
    if config.pair.is_empty() {
        return Err(plain("the configuration declares no [[pair]]: there is nothing to verify"));
    }
    // one yes for the run, for every target it opens, before the first lock; a run without it is no restore test and
    // writes no line into the register
    let named: std::collections::BTreeSet<&str> = config.pair.iter().map(|p| p.target.as_str()).collect();
    consent("read back a file", &named.into_iter().collect::<Vec<_>>(), reading)?;
    // the person's answer is no part of the time the test takes
    let began = Instant::now();
    // every lock before the first pair, in the order of the files, so that two verbs ask for them in one order
    let mut targets: Vec<_> = config.pair.iter().filter_map(|p| config.target(&p.target)).collect();
    targets.sort_by_key(|target| &target.lock_file);
    let mut locks = Locks::default();
    for target in targets {
        lock(&mut locks, target, options.lock_wait, "verify")?;
    }
    // A site without an answer ends the verb with pledge's code, before any pair.
    let books = || crate::write::open_books(&config, options.ledger.as_deref());
    if *from != Targets::Configured
        && let Some(target) = config.target(site::NAME)
        && let Err(failure) = config.locate(target)
    {
        note(&books()?, site::NAME, Maintenance::Verify, failed(&failure))?;
        return Err(failure);
    }
    let seed = seed();
    let pairs: Vec<Pair> = config.pair.iter().map(|p| Pair::new(&p.source, &p.target)).collect();
    let done: Vec<(Pair, Tested)> = rotated(&config, pairs, unix_now())
        .into_iter()
        .map(|pair| {
            let open = || {
                let (_, at, password) = target_of(&config, &pair.target)?;
                crate::repo::engine(&at, &password).map(Arc::from)
            };
            let result = verify_pair(&config, &pair, seed, zfs, &open, err);
            (pair, result)
        })
        .collect();
    let any_failed = done.iter().any(|(_, r)| matches!(r, Tested::Failed(..)));
    let unproved = done.iter().any(|(_, r)| matches!(r, Tested::Skipped(..)));
    // before the report: a reader of the report that goes away does not lose the line
    let unrecorded = options.register.as_deref().and_then(|file| record(file, &config, &done, began.elapsed()).err());
    if let Some(why) = &unrecorded {
        let _ = writeln!(err, "preserve verify: the register's line is not written: {why}");
    }
    // a test that could not be written down is still reported; its exit code says that the ledger does not have it
    let targets: std::collections::BTreeSet<&str> = done.iter().map(|(pair, _)| pair.target.as_str()).collect();
    let unnoted = books().and_then(|books| {
        targets.iter().try_for_each(|target| {
            let tests = done.iter().filter(|(pair, _)| pair.target == *target).map(|(_, tested)| tested);
            note(&books, target, Maintenance::Verify, judged_tests(tests))
        })
    });
    if let Err(failure) = &unnoted {
        let _ = writeln!(err, "preserve verify: the result is not in the ledger: {}", failure.detail);
    }
    let code = if any_failed || unrecorded.is_some() || unnoted.is_err() {
        EXIT_FAILED
    } else if unproved {
        EXIT_NOT_PROVED
    } else {
        0
    };
    if options.json {
        #[derive(Serialize)]
        struct PairRecord<'a> {
            source: &'a str,
            target: &'a str,
            result: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            snapshot: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            path: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            bytes: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            reason: Option<&'static str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            cause: Option<&'static str>,
        }
        #[derive(Serialize)]
        struct Body<'a> {
            result: &'static str,
            pairs: Vec<PairRecord<'a>>,
        }
        let pairs = done
            .iter()
            .map(|(pair, r)| {
                let mut record = PairRecord {
                    source: &pair.source,
                    target: &pair.target,
                    result: "failed",
                    snapshot: None,
                    path: None,
                    bytes: None,
                    reason: None,
                    cause: None,
                };
                match r {
                    Tested::Verified { snapshot, path, bytes } => {
                        record.result = "verified";
                        record.snapshot = Some(snapshot);
                        record.path = Some(path);
                        record.bytes = Some(*bytes);
                    }
                    Tested::Skipped(_, reason) => {
                        record.result = "skipped";
                        record.reason = Some(reason);
                    }
                    // the engine's own words are not forwarded to a machine reader
                    Tested::Failed(_, _, cause) => record.cause = cause.map(Cause::name),
                }
                record
            })
            .collect();
        let result = if any_failed {
            "failed"
        } else if unproved {
            "skipped"
        } else {
            "verified"
        };
        emit(out, "verify", Body { result, pairs }).map_err(io)?;
    } else {
        for (pair, r) in &done {
            let head = format!("{} -> {}", pair.source, pair.target);
            match r {
                Tested::Verified { snapshot, path, bytes } => writeln!(
                    out,
                    "{head}: verified ({}, {bytes} bytes, snapshot {})",
                    p_reserve_core::text::shown(path),
                    &snapshot[..snapshot.len().min(8)]
                ),
                Tested::Skipped(_, reason) => writeln!(out, "{head}: skipped ({reason})"),
                Tested::Failed(reason, ..) => {
                    let _ = writeln!(err, "preserve verify: {head}: {reason}");
                    writeln!(out, "{head}: failed")
                }
            }
            .map_err(io)?;
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::owner::Owner;
    use crate::owner::fake::Person;
    use crate::site::model::{Model, answer};

    #[test]
    fn check_and_verify_ask_on_a_mac() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("p-reserve.toml");
        let text = format!(
            "ledger = \"{0}/ledger.prom\"\n[[source]]\nname = \"home\"\npath = \"{0}\"\n\
             [[pair]]\nsource = \"home\"\ntarget = \"site\"\n",
            dir.path().display()
        );
        std::fs::write(&config, text).unwrap();
        std::fs::set_permissions(&config, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        // a Mac that was not set up: whatever passes the question asks pledge and ends at the missing password
        let pledge = Model::new(Ok(answer()));
        let from = pledge.mac(&dir.path().join("state"), Path::new("/run/agent.sock"));
        let person = Arc::new(Person::default());
        let mac = Reading::Asks(Arc::clone(&person) as Arc<dyn Owner>);
        let register = dir.path().join("register");
        let ended = |verb: Verb, args: &[&str], reading: &Reading| {
            let args = [args, &["--config", config.to_str().unwrap()]].concat();
            let options = parse(verb, &args).unwrap();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let result = match verb {
                Verb::Check => check(&options, &from, reading, &mut out, &mut err),
                _ => verify(&options, &from, reading, &zfs::System::default(), &mut out, &mut err),
            };
            assert!(out.is_empty());
            result.unwrap_err().detail
        };
        let verbs: [(Verb, &[&str]); 2] =
            [(Verb::Check, &["site"]), (Verb::Verify, &["--register", register.to_str().unwrap()])];
        for (verb, args) in verbs {
            let asked = pledge.asked();
            person.say(Some(false));
            assert!(ended(verb, args, &mac).contains("yes was not given"), "{verb:?}");
            assert!(ended(verb, args, &Reading::Never).contains("not handed out"), "{verb:?}");
            assert_eq!(pledge.asked(), asked, "{verb:?}: without the yes nothing of the target is looked up");
            person.say(Some(true));
            assert!(ended(verb, args, &mac).contains("no repository password"), "{verb:?}: with the yes it goes on");
            assert!(pledge.asked() > asked, "{verb:?}");
        }
        assert!(!register.exists(), "a run without the yes is no restore test");
        let asked = person.asked.lock().unwrap();
        assert_eq!(asked.len(), 4, "one question a run");
        assert!(asked[0].starts_with("check files in the backups of site (asked by the program "), "{}", asked[0]);
        assert!(asked[2].starts_with("read back a file in the backups of site (asked by the program "), "{}", asked[2]);
    }
}
