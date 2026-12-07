//! `preserve health`: the freshness of every pair; the exit code is the worst
//! level (0 ok, 1 warnings, 2 critical). 3: the ledger or the configuration
//! could not be read. 4: a usage error.
//!
//! It reads the ledger file and nothing else: it works without a daemon.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use p_reserve_core::Level;
use p_reserve_core::health::{Health, Reason, TargetHealth, assess};
use p_reserve_core::textfile::Textfile;
use serde::Serialize;

use crate::config::{Config, DEFAULT_CONFIG};
use crate::site::Limits;

pub const EXIT_FAILED: u8 = 3;
pub const EXIT_USAGE: u8 = 4;
const SCHEMA_VERSION: u32 = 1;

const USAGE: &str =
    "usage: preserve health [--config FILE] [--ledger FILE] [--format text|json] [--now UNIX_SECONDS]\n";

#[derive(Serialize)]
struct Report<'a> {
    schema_version: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    exit_code: u8,
    #[serde(flatten)]
    health: &'a Health,
}

struct Options {
    config: PathBuf,
    ledger: Option<PathBuf>,
    json: bool,
    now: Option<u64>,
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut options = Options { config: PathBuf::from(DEFAULT_CONFIG), ledger: None, json: false, now: None };
    let mut args = args.iter();
    while let Some(&flag) = args.next() {
        let mut value = |what: &str| args.next().copied().ok_or_else(|| format!("{flag} needs {what}"));
        match flag {
            "--config" => options.config = value("a file")?.into(),
            "--ledger" => options.ledger = Some(value("a file")?.into()),
            "--format" => {
                options.json = match value("text or json")? {
                    "json" => true,
                    "text" => false,
                    other => return Err(format!("unknown format {}", p_reserve_core::text::shown(other))),
                }
            }
            "--now" => {
                options.now = Some(
                    value("seconds")?.parse().map_err(|_| "--now takes whole seconds since the epoch".to_owned())?,
                )
            }
            other => return Err(format!("unknown argument {}", p_reserve_core::text::shown(other))),
        }
    }
    Ok(options)
}

/// Run the verb; returns the process exit code.
pub fn run(args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            let _ = write!(err, "preserve health: {message}\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    match health(&options) {
        Ok(health) => {
            let code = health.exit_code();
            let written = if options.json {
                serde_json::to_writer(
                    &mut *out,
                    &Report { schema_version: SCHEMA_VERSION, kind: "health", exit_code: code, health: &health },
                )
                .map_err(std::io::Error::from)
                .and_then(|()| writeln!(out))
            } else {
                text(&health, out)
            };
            match written {
                Ok(()) => code,
                Err(e) => {
                    let _ = writeln!(err, "preserve health: cannot write the report: {e}");
                    EXIT_FAILED
                }
            }
        }
        Err(message) => {
            let _ = writeln!(err, "preserve health: {}", p_reserve_core::text::for_log(&message));
            EXIT_FAILED
        }
    }
}

fn health(options: &Options) -> Result<Health, String> {
    let explicit = options.config.as_path() != std::path::Path::new(DEFAULT_CONFIG);
    let from = crate::site::Targets::of_this_system();
    let config = match Config::load(&options.config, &from).map_err(|e| e.to_string())? {
        Some(config) => config,
        None if explicit => return Err(format!("{} does not exist", options.config.display())),
        None => Config { from: from.clone(), ..Config::default() },
    };
    let path = options.ledger.as_deref().unwrap_or(config.ledger_path());
    let file = Textfile::new(path, config.prefix()).map_err(|e| e.to_string())?;
    let ledger = file.load().map_err(|e| e.to_string())?;
    let now = options.now.map_or_else(SystemTime::now, |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
    assess_declared(&config, &ledger, now, config.from.limits())
}

/// The health of the declared pairs (every pair of the ledger where none is declared) and of the targets, by the one
/// rule: `preserve health` and the daemon's `health` and `status` both come through here.
///
/// `site` is [`Targets::limits`](crate::site::Targets::limits), asked by the caller (pledge may take its time): on a
/// Mac the site's two limits judge every pair; where no answer gives them, the built-in ones do and every pair says so
/// and is at least a warning.
pub(crate) fn assess_declared(
    config: &Config,
    ledger: &p_reserve_core::Ledger,
    now: SystemTime,
    site: Option<Option<Limits>>,
) -> Result<Health, String> {
    let mut declared = config.declared()?;
    if declared.is_empty() {
        let limits = config.default_limits()?;
        declared = ledger.pairs().map(|(pair, _)| (pair.clone(), limits)).collect();
    }
    if let Some(Some(site)) = site {
        for (_, limits) in &mut declared {
            limits.fresh_within = site.fresh_within;
            limits.stale_after = site.stale_after;
        }
    }
    // the declared targets; a file that declares none says of those the ledger has maintenance of
    let targets: Vec<&str> = if config.target.is_empty() {
        let known: BTreeSet<&str> = ledger.maintenance_entries().map(|(target, _, _)| target).collect();
        known.into_iter().collect()
    } else {
        config.target.iter().map(|t| t.name.as_str()).collect()
    };
    let health =
        assess(ledger, declared.iter().map(|(pair, limits)| (pair, limits)), now).with_targets(ledger, targets);
    Ok(if site == Some(None) { health.limits_unknown() } else { health })
}

fn level_word(level: Level) -> &'static str {
    match level {
        Level::Ok => "ok",
        Level::Warning => "warning",
        Level::Critical => "critical",
    }
}

fn reason_words(reason: &Reason) -> String {
    match reason {
        Reason::Overdue => "overdue".to_owned(),
        Reason::Stale => "stale".to_owned(),
        Reason::LastRun(outcome) => format!("last run {}", outcome.name()),
        Reason::Interrupted => "the last run began and never ended".to_owned(),
        Reason::Cause(cause) => match p_reserve_core::snapshot::fda::explain(*cause) {
            Some(words) => format!("the last run failed, {}: {words}", cause.name()),
            None => format!("the last run failed: {}", cause.name()),
        },
        Reason::Unreadable(count) => format!("{count} files could not be read"),
        Reason::NeverRun => "no run on record".to_owned(),
        Reason::LimitsUnknown => "the site's limits are not known: judged by the built-in ones".to_owned(),
    }
}

fn when(secs: u64) -> String {
    humantime::format_rfc3339_seconds(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)).to_string()
}

/// One line for a target of which something is on record.
fn target_line(target: &TargetHealth) -> Option<String> {
    let tasks: Vec<String> = [("prune", &target.prune), ("check", &target.check), ("restore test", &target.verify)]
        .into_iter()
        .filter_map(|(name, task)| {
            let task = task.as_ref()?;
            let cause = task.cause.map_or_else(String::new, |cause| format!(" ({})", cause.name()));
            Some(format!("{name} {}{cause} {}", task.result.name(), when(task.at)))
        })
        .collect();
    (!tasks.is_empty())
        .then(|| format!("  target {}: {}; {}", target.target, level_word(target.level), tasks.join("; ")))
}

fn text(health: &Health, out: &mut impl Write) -> std::io::Result<()> {
    writeln!(out, "{}", level_word(health.level))?;
    for pair in &health.pairs {
        let last = pair.last_success.map_or_else(|| "never".to_owned(), when);
        let why: Vec<String> = pair.reasons.iter().map(reason_words).collect();
        writeln!(
            out,
            "  {} -> {}: {} (last success {last}){}{}",
            pair.source,
            pair.target,
            level_word(pair.level),
            if why.is_empty() { "" } else { "; " },
            why.join("; ")
        )?;
    }
    for line in health.targets.iter().filter_map(target_line) {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use p_reserve_core::ledger::Run;
    use p_reserve_core::{Ledger, Pair};

    use super::*;
    use crate::site::Without;
    use crate::site::model::{Model, answer};

    #[test]
    fn on_a_mac_the_sites_limits_judge_the_last_backup_and_without_them_no_pair_is_ok() {
        let pledge = Model::new(Ok(answer()));
        let from = pledge.mac(Path::new("/nonexistent"), Path::new("/nonexistent/agent.sock"));
        let config = Config { from, ..Config::default() };
        let done = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut ledger = Ledger::default();
        ledger.record(Pair::new("home", "site"), Run::stored(1, 0), done);
        // the answer's: fresh within 26 hours, stale after 72; another site's: an hour and two
        let judged = |after: u64| {
            let health =
                assess_declared(&config, &ledger, done + Duration::from_secs(after * 3600), config.from.limits())
                    .unwrap();
            (health.level, health.pairs[0].reasons.clone())
        };
        assert_eq!(judged(25), (Level::Ok, Vec::new()));
        assert_eq!(judged(27), (Level::Warning, vec![Reason::Overdue]));
        let mut short = answer();
        short.limits = crate::site::Limits::of_hours(1, 2);
        pledge.says(Ok(short));
        assert_eq!(judged(3), (Level::Critical, vec![Reason::Stale]));

        pledge.says(Err(Without::Unreachable));
        assert_eq!(judged(1), (Level::Warning, vec![Reason::LimitsUnknown]));
        assert_eq!(judged(73), (Level::Critical, vec![Reason::Stale, Reason::LimitsUnknown]));
    }
}
