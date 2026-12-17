//! `apply <report.json>` and `revert <revert-file>`: the changes a report's
//! findings recommend, written through a ledger that is the revert file.
//!
//! Each `Change` carries the value it replaces; `apply` checks it against the
//! live value and skips (and reports) one that has moved since the report. A
//! thread is never left in a state p-usher counts as a violation (a FIFO or RR thread whose
//! affinity meets housekeeping), judged on the state after the change. The ledger is
//! written before each knob changes, so a probe's `probe status` and
//! `probe restore` see it too; `revert` is the restore of that one ledger.

use std::path::{Path, PathBuf};

use p_roc::change::{Applied, Change};
use p_roc::cpus::{self, Isolation};
use p_roc::ledger::{Ledger, LedgerError, Lock};
use p_roc::sys::Knobs;
use p_roc::usher;
use p_roc::{CpuSet, Error as RocError, Policy};
use serde::{Deserialize, Serialize};

use crate::env::Env;
use crate::error::Error;
use crate::observe;
use crate::probe::session::{self, Hands};
use crate::probe::store::{self, KEPT_TOOL, Which};
use crate::report::{Cost, Finding, Metric, Mode, Report, SCHEMA_VERSION, Severity, Subject};

/// A report file is read to at most this size.
const MAX_REPORT: u64 = 64 << 20;

/// Arguments of `apply`.
#[derive(Clone, Debug)]
pub struct Args {
    /// The report to read the changes from.
    pub report: PathBuf,
    /// Only the findings with these ids; empty: every finding that carries changes.
    pub only: Vec<String>,
    /// Check and say what would be written; write nothing.
    pub dry_run: bool,
}

/// The part of a report `apply` reads.
#[derive(Deserialize)]
struct Input {
    schema_version: u32,
    subcommand: String,
    findings: Vec<InFinding>,
}

#[derive(Deserialize)]
struct InFinding {
    id: String,
    #[serde(default)]
    changes: Vec<Change>,
}

/// What became of one change.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    /// Written; `after` is the value read back.
    Applied,
    /// Dry run: it would be written.
    WouldApply,
    /// Not written, with the reason.
    Skipped,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Record<'a> {
    Source {
        report: String,
        subcommand: &'a str,
        dry_run: bool,
        allowed_cpus: &'a CpuSet,
        /// False when the allowed set is empty: p-usher evaluates no thread then, so the
        /// housekeeping rule skips nothing.
        housekeeping_rule: bool,
    },
    Change {
        finding: &'a str,
        change: &'a Change,
        outcome: Outcome,
        before: Option<String>,
        after: Option<String>,
        reason: Option<String>,
    },
    BootWarning {
        finding: &'a str,
        irq: u32,
        reason: String,
    },
    RevertFile {
        path: String,
        ledger: &'a str,
        command: String,
    },
}

/// The report file, read as a settings file is: a regular file, owned by root or the running
/// user, not writable by group or others; JSON without a repeated key.
fn read_report(path: &Path) -> Result<Input, Error> {
    let fail = |detail: String| Error::Config { path: path.display().to_string(), detail };
    let bytes = p_ermit::settings::read_checked(path, MAX_REPORT).map_err(|e| fail(e.to_string()))?;
    let value = p_ermit::json::parse_slice(&bytes).map_err(|e| fail(e.to_string()))?;
    let input: Input = serde_json::from_value(value).map_err(|e| fail(e.to_string()))?;
    if input.schema_version != SCHEMA_VERSION {
        return Err(fail(format!("schema version {}, this program reads {SCHEMA_VERSION}", input.schema_version)));
    }
    Ok(input)
}

/// p-usher's allowed set: its status file, else `/etc/p-usher.toml` (under `env.etc`).
fn allowed(env: &Env) -> Result<usher::AllowedSet, Error> {
    let path = env.etc.join("p-usher.toml");
    usher::allowed_set(
        &env.root,
        || {
            p_ermit::settings::read_toml_optional::<usher::Keys>(&path)
                .map_err(|e| Error::Config { path: path.display().to_string(), detail: e.to_string() })
        },
        |e: RocError| Error::Roc(e),
    )
}

/// Why `change` must not be written whatever the live value is: p-usher's own violation rule
/// (a FIFO or RR thread whose affinity meets housekeeping `h`) judged on the thread's state after
/// the change. Every FIFO or RR thread counts as a candidate, p-usher's exemptions are not read.
/// IRQ changes are outside the rule.
fn policy(change: &Change, h: &CpuSet, allowed: &CpuSet, k: &mut dyn Knobs) -> Option<String> {
    let would_violate = |cpus: &CpuSet, what: &str| {
        let on = cpus.intersection(h);
        (!on.is_empty()).then(|| format!("{what} {on}, outside p-usher's allowed set {allowed}"))
    };
    match change {
        // A thread whose policy cannot be read counts as a candidate.
        Change::SetAffinity { tid, to, .. } if k.policy(*tid).map_or(true, |(p, _)| is_rt(p)) => {
            would_violate(to, "moves a FIFO or RR thread onto")
        }
        Change::SetPolicy { tid, to, .. } if is_rt(to.0) => match k.affinity(*tid) {
            Ok(live) => would_violate(&live, "makes a thread FIFO or RR while its affinity holds"),
            Err(_) => None, // the live value check that follows skips it
        },
        _ => None,
    }
}

fn is_rt(p: Policy) -> bool {
    matches!(p, Policy::Fifo | Policy::Rr)
}

/// Where a static pinning will put an IRQ's affinity back at boot, for a change to `to`.
fn boot_warnings(env: &Env, irq: u32, to: &CpuSet) -> Vec<String> {
    let mut why = Vec::new();
    let (iso, _) = Isolation::read(&env.root);
    if !iso.irqaffinity.is_empty() && iso.irqaffinity != *to {
        why.push(format!("the command line holds irqaffinity={}, which the kernel applies at boot", iso.irqaffinity));
    }
    let names: Vec<String> = p_roc::irq::read_irqs(&env.root)
        .ok()
        .and_then(|s| s.items.into_iter().find(|i| i.irq == irq))
        .map(|i| i.actions)
        .unwrap_or_default();
    for e in env.config.irq_expectations().unwrap_or_default() {
        if e.cpus != *to && names.iter().any(|n| e.matches(n)) {
            why.push(format!("[irq] expected {:?} says {} and is the site's boot pinning", e.pattern, e.cpus));
        }
    }
    why
}

/// `apply`.
///
/// # Errors
/// [`Error::Config`] when the report cannot be read; [`Error::Refused`] when an `--only` names no
/// finding with changes, the lock is held, or the ledger cannot be written.
pub fn run(env: &Env, args: &Args, hands: Option<&mut Hands<'_>>) -> Result<Report, Error> {
    let input = read_report(&args.report)?;
    let chosen: Vec<&InFinding> = {
        for id in &args.only {
            if !input.findings.iter().any(|f| &f.id == id && !f.changes.is_empty()) {
                return Err(Error::Refused(format!("--only {id}: no finding of that id with changes in the report")));
            }
        }
        input
            .findings
            .iter()
            .filter(|f| !f.changes.is_empty() && (args.only.is_empty() || args.only.contains(&f.id)))
            .collect()
    };
    let mut report = Report::new(env, "apply", Cost::Light);
    report.mode = Mode::Probe;
    let allowed = allowed(env)?;
    report.push(&Record::Source {
        report: args.report.display().to_string(),
        subcommand: &input.subcommand,
        dry_run: args.dry_run,
        allowed_cpus: &allowed.cpus,
        housekeeping_rule: !allowed.cpus.is_empty(),
    });
    match hands {
        Some(h) => write(env, args, &chosen, &allowed.cpus, h, &mut report)?,
        None => session::with_system(env, |h| write(env, args, &chosen, &allowed.cpus, h, &mut report))?,
    }
    observe::finish(env, &mut report);
    Ok(report)
}

fn write(
    env: &Env,
    args: &Args,
    chosen: &[&InFinding],
    allowed: &CpuSet,
    hands: &mut Hands<'_>,
    report: &mut Report,
) -> Result<(), Error> {
    let dir = &env.config.probe.ledger_dir;
    let refuse = |e: LedgerError| Error::Refused(e.to_string());
    // A dry run reads and writes nothing, not even the lock.
    let lock = if args.dry_run {
        None
    } else {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|e| Error::Refused(format!("ledger directory {}: {e}", dir.display())))?;
        Some(Lock::take(dir).map_err(refuse)?)
    };
    let id = store::new_id(env);
    let mut ledger = match &lock {
        Some(l) => Some(Ledger::create(&dir.join(&id), l, &id, KEPT_TOOL, hands.knobs).map_err(refuse)?),
        None => None,
    };
    // p-usher's housekeeping set H: the online CPUs minus the allowed set. With an empty allowed
    // set p-usher has no target and evaluates no thread, so H is empty and the rule skips nothing.
    let h = if allowed.is_empty() {
        CpuSet::default()
    } else {
        cpus::online(&env.root).map_err(Error::Roc)?.difference(allowed)
    };
    let mut skipped = Vec::new();
    for f in chosen {
        for change in &f.changes {
            let before = change.live(hands.knobs).ok();
            let (outcome, after, reason) = if let Some(why) = policy(change, &h, allowed, hands.knobs) {
                (Outcome::Skipped, None, Some(why))
            } else if before.as_deref() != Some(change.from_text().as_str()) {
                let why = match &before {
                    Some(live) => {
                        format!("moved since the report: live {live}, the report says {}", change.from_text())
                    }
                    None => "the live value cannot be read".into(),
                };
                (Outcome::Skipped, None, Some(why))
            } else if let Some(l) = ledger.as_mut() {
                match l.apply(change, hands.knobs).map_err(refuse)? {
                    Applied::Done { read_back } => (Outcome::Applied, Some(read_back), None),
                    other => (Outcome::Skipped, None, Some(format!("{other:?}"))),
                }
            } else {
                (Outcome::WouldApply, None, None)
            };
            if matches!(outcome, Outcome::Skipped) {
                skipped.push(f.id.clone());
            }
            if let (Change::SetIrqAffinity { irq, to, .. }, Outcome::Applied | Outcome::WouldApply) = (change, &outcome)
            {
                for reason in boot_warnings(env, *irq, to) {
                    report.push(&Record::BootWarning { finding: &f.id, irq: *irq, reason });
                }
            }
            report.push(&Record::Change { finding: &f.id, change, outcome, before, after, reason });
        }
    }
    if let Some(l) = ledger.as_mut() {
        if l.plan().entries.is_empty() {
            // Nothing was written: no revert file stays open.
            l.restore(hands.knobs, false).map_err(refuse)?;
        } else {
            let path = dir.join(&id);
            report.push(&Record::RevertFile {
                path: path.display().to_string(),
                ledger: &id,
                command: format!("prover revert {}", path.display()),
            });
        }
    }
    if !skipped.is_empty() {
        skipped.sort();
        skipped.dedup();
        report.findings.push(Finding {
            id: "apply-skipped",
            severity: Severity::Warn,
            subject: Subject::Host,
            evidence: vec![Metric::new("findings", &skipped)],
            recommendation: "a change was not written (it moved since the report, or would leave a thread in p-usher's violation); take a new report".into(),
            changes: Vec::new(),
        });
    }
    Ok(())
}

/// `revert <revert-file>`: restores the ledger `apply` wrote. The argument is its directory or
/// its `plan.json`.
///
/// # Errors
/// As [`store::restore`].
pub fn revert(env: &Env, file: &Path, force: bool, hands: Option<&mut Hands<'_>>) -> Result<Report, Error> {
    let which = Which::Path(file.to_path_buf());
    let mut report = match hands {
        Some(h) => store::restore(env, h.knobs, &which, force)?,
        None => session::with_system(env, |h| store::restore(env, h.knobs, &which, force))?,
    };
    report.subcommand = "revert";
    Ok(report)
}
