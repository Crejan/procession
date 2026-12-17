//! The probe ledgers under `[probe] ledger_dir` as the subcommands see them:
//! `probe status`, `probe restore`, `revert`, the restore of what a dead probe
//! left, and the records a restore writes. The ledger itself is p-roc's.

use std::path::{Path, PathBuf};

use p_roc::ledger::{self, Entry, Ledger, LedgerError, Lock, Plan, State};
use p_roc::sys::Knobs;
use serde::Serialize;

use crate::env::Env;
use crate::error::Error;
use crate::observe;
use crate::report::{Cost, Finding, Metric, Mode, Report, Severity, Subject};

/// The ledger `apply` writes is its revert file: it is kept until `revert` or `probe restore <id>`
/// asks for it, not left behind by a dead probe.
pub const KEPT_TOOL: &str = "apply";

/// Where a ledger stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Every entry was handled.
    Restored,
    /// Its writer still runs.
    Running,
    /// A probe died and left it: the next probe restores it, `probe restore` applies it.
    Stale,
    /// A revert file of `apply`: it stays until it is asked for.
    Kept,
}

/// The standing of `plan`.
pub fn standing(plan: &Plan, k: &mut dyn Knobs) -> Standing {
    if plan.restored {
        Standing::Restored
    } else if plan.writer_alive(k) {
        Standing::Running
    } else if plan.tool == KEPT_TOOL {
        Standing::Kept
    } else {
        Standing::Stale
    }
}

/// Every directory under `dir` that holds a `plan.json`, by name. A missing `dir` has none.
#[must_use]
pub fn ledger_dirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<_> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.path().join("plan.json").exists())
        .map(|e| (p_roc::text::entry_name(&e), e.path()))
        .collect();
    out.sort();
    out
}

/// `20261124T101500Z-4711`: the UTC start time and the pid.
#[must_use]
pub fn new_id(env: &Env) -> String {
    let t = crate::report::rfc3339(env.clock.now()).replace(['-', ':'], "");
    format!("{t}-{}", std::process::id())
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Record<'a> {
    Ledger {
        id: &'a str,
        tool: &'a str,
        started_at: u64,
        writer_pid: u32,
        standing: Standing,
        entries: &'a [Entry],
    },
    LedgerUnreadable {
        id: &'a str,
        reason: String,
    },
    /// A ledger written in another boot: its entries were marked gone, no knob was written.
    LedgerOfAnotherBoot {
        ledger: &'a str,
        note: &'static str,
    },
    /// One entry a restore handled, and what the knob reads now against what it was before.
    Restored {
        ledger: &'a str,
        entry: &'a Entry,
        expected: Option<String>,
        live: Option<String>,
        side_effect: Option<&'static str>,
    },
}

/// Pushes the records of one restore into the report (and into `restored`), after a re-read of
/// every value it handled: the diff against what was recorded. Whether it was clean.
pub fn report_restore(report: &mut Report, id: &str, handled: &[Entry], k: &mut dyn Knobs) -> bool {
    let mut clean = true;
    for e in handled {
        let (expected, live, side_effect) = match &e.kind {
            ledger::Kind::Value { change, .. } => (Some(change.from_text()), change.live(k).ok(), change.side_effect()),
            ledger::Kind::Child { .. } => (None, None, None),
        };
        clean &= matches!(e.state, State::Restored | State::Gone);
        report.push(&Record::Restored { ledger: id, entry: e, expected, live, side_effect });
        if let Some(v) = report.values.last().cloned() {
            report.restored.push(v);
        }
    }
    clean
}

fn note_other_boot(report: &mut Report, id: &str) {
    report.push(&Record::LedgerOfAnotherBoot {
        ledger: id,
        note: "written in another boot: its values and processes mean nothing now, nothing was written back",
    });
}

/// A ledger directory that holds the marker `restored` is handled and is not read.
fn marked(path: &Path) -> bool {
    path.join("restored").exists()
}

/// The finding of a restore that left something open.
pub fn incomplete(id: &str) -> Finding {
    Finding {
        id: "probe-restore-incomplete",
        severity: Severity::Warn,
        subject: Subject::Host,
        evidence: vec![Metric::new("ledger", id)],
        recommendation: "an entry was skipped (its knob holds another value than the probe left) or failed; read the restored records, then `prover probe restore --force <id>` writes it regardless".into(),
        changes: Vec::new(),
    }
}

/// Restores every stale ledger under `dir`, holding `lock`: what a dead probe left, before the
/// next probe writes its own.
///
/// A ledger that holds the marker is skipped unread; one that cannot be read or restored does not
/// keep the others from being handled.
///
/// # Errors
/// Why the ledgers that could not be restored were not, all of them, after the others were
/// handled; the probe then does not start.
pub fn restore_stale(report: &mut Report, dir: &Path, lock: &Lock, k: &mut dyn Knobs) -> Result<(), String> {
    let mut refused = Vec::new();
    for (id, path) in ledger_dirs(dir).into_iter().filter(|(_, p)| !marked(p)) {
        let mut one = || -> Result<(), String> {
            let plan = ledger::read(&path).map_err(|e| format!("ledger {id}: {e}"))?;
            if standing(&plan, k) != Standing::Stale {
                return Ok(());
            }
            let mut l = Ledger::open(&path, lock).map_err(|e| format!("ledger {id}: {e}"))?;
            let r = l.restore(k, false).map_err(|e| format!("ledger {id}: {e}"))?;
            if r.other_boot {
                note_other_boot(report, &id);
            }
            if report_restore(report, &id, &r.handled, k) {
                Ok(())
            } else {
                Err(format!("the stale ledger {id} was not restored cleanly"))
            }
        };
        if let Err(e) = one() {
            refused.push(e);
        }
    }
    if refused.is_empty() { Ok(()) } else { Err(refused.join("; ")) }
}

/// `probe status`: every ledger and where it stands. Reads only, as the caller.
///
/// # Errors
/// Never; a ledger that cannot be read is a record.
pub fn status(env: &Env, k: &mut dyn Knobs) -> Result<Report, Error> {
    let mut report = Report::new(env, "probe status", Cost::Light);
    report.mode = Mode::Probe;
    for (id, path) in ledger_dirs(&env.config.probe.ledger_dir) {
        match ledger::read(&path) {
            Ok(plan) => {
                let s = standing(&plan, k);
                report.push(&Record::Ledger {
                    id: &id,
                    tool: &plan.tool,
                    started_at: plan.started_at,
                    writer_pid: plan.writer.pid,
                    standing: s,
                    entries: &plan.entries,
                });
            }
            Err(e) => report.push(&Record::LedgerUnreadable { id: &id, reason: e.to_string() }),
        }
    }
    observe::finish(env, &mut report);
    Ok(report)
}

/// Which ledgers `probe restore` and `revert` act on.
#[derive(Clone, Debug)]
pub enum Which {
    /// The ledger of this id under `ledger_dir`.
    Id(String),
    /// The ledger in this directory (a revert file).
    Path(PathBuf),
    /// Every stale ledger; a kept one only by its id.
    All,
}

/// `probe restore [--force] [<id> | --all]` and `revert`: takes the lock and restores.
///
/// # Errors
/// [`Error::Refused`] when the lock is held, or the ledger is not found or not trusted.
pub fn restore(env: &Env, k: &mut dyn Knobs, which: &Which, force: bool) -> Result<Report, Error> {
    let mut report = Report::new(env, "probe restore", Cost::Light);
    report.mode = Mode::Probe;
    let refuse = |m: String| Error::Refused(m);
    // A path is made absolute once: its parent holds the lock.
    let path_dir = match which {
        Which::Path(p) => {
            let dir =
                if p.file_name().is_some_and(|n| n == "plan.json") { p.parent().unwrap_or(p) } else { p.as_path() };
            Some(
                std::fs::canonicalize(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })
                    .map_err(|e| refuse(format!("{}: {e}", p.display())))?,
            )
        }
        _ => None,
    };
    let targets: Vec<(String, PathBuf)> = match (which, &path_dir) {
        (Which::Id(id), _) if id.contains('/') || id == "." || id == ".." => {
            return Err(refuse(format!("{id:?} is not a ledger id")));
        }
        (Which::Id(id), _) => vec![(id.clone(), env.config.probe.ledger_dir.join(id))],
        (_, Some(dir)) => {
            let id = dir.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            vec![(id, dir.clone())]
        }
        _ => ledger_dirs(&env.config.probe.ledger_dir),
    };
    // The lock is the configured ledger directory's, whatever the target is; a ledger outside it is
    // not one this program wrote and is refused.
    let lock_dir = env.config.probe.ledger_dir.clone();
    if let Some(dir) = &path_dir {
        let configured = std::fs::canonicalize(&lock_dir)
            .map_err(|e| refuse(format!("ledger directory {}: {e}", lock_dir.display())))?;
        if dir.parent() != Some(configured.as_path()) {
            return Err(refuse(format!("{} is not in the ledger directory {}", dir.display(), lock_dir.display())));
        }
    }
    let lock = Lock::take(&lock_dir).map_err(|e| refuse(e.to_string()))?;
    // `--all` skips a ledger that holds the marker without reading it and handles every other
    // ledger before it refuses for the ones it could not; a ledger asked for by name is read.
    let all = matches!(which, Which::All);
    let mut refused = Vec::new();
    for (id, path) in targets.into_iter().filter(|(_, p)| !(all && marked(p))) {
        let mut one = || -> Result<(), Error> {
            let plan = ledger::read(&path).map_err(|e| refuse(format!("ledger {id}: {e}")))?;
            if all && standing(&plan, k) != Standing::Stale {
                return Ok(());
            }
            if standing(&plan, k) == Standing::Running {
                return Err(refuse(format!("ledger {id}: its writer still runs")));
            }
            let mut l = Ledger::open(&path, &lock).map_err(|e| refuse(format!("ledger {id}: {e}")))?;
            let r = l.restore(k, force).map_err(|e| refuse(format!("ledger {id}: {e}")))?;
            if r.other_boot {
                note_other_boot(&mut report, &id);
            }
            if !report_restore(&mut report, &id, &r.handled, k) {
                report.findings.push(incomplete(&id));
            }
            Ok(())
        };
        match one() {
            Ok(()) => {}
            Err(e) if all => refused.push(e.to_string()),
            Err(e) => return Err(e),
        }
    }
    if !refused.is_empty() {
        return Err(refuse(refused.join("; ")));
    }
    observe::finish(env, &mut report);
    Ok(report)
}

/// Whether a ledger under `dir` that is neither restored nor a kept revert file exists, for the
/// finding `stale-probe`: the names of those.
#[must_use]
pub fn unrestored(dir: &Path) -> Vec<String> {
    ledger_dirs(dir)
        .into_iter()
        .filter(|(_, p)| !p.join("restored").exists())
        .filter(|(_, p)| ledger::read(p).map_or(true, |plan| plan.tool != KEPT_TOOL))
        .map(|(id, _)| id)
        .collect()
}

/// The revert files of `apply` that are not reverted: for each its directory and the number of
/// entries it holds, for the finding `applied-changes`.
#[must_use]
pub fn kept(dir: &Path) -> Vec<(PathBuf, usize)> {
    ledger_dirs(dir)
        .into_iter()
        .filter(|(_, p)| !p.join("restored").exists())
        .filter_map(|(_, p)| {
            ledger::read(&p).ok().filter(|plan| plan.tool == KEPT_TOOL).map(|plan| (p, plan.entries.len()))
        })
        .collect()
}

impl From<LedgerError> for Error {
    fn from(e: LedgerError) -> Self {
        Error::Refused(e.to_string())
    }
}
